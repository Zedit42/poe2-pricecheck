#!/usr/bin/env python3
"""Lists public items that nothing outside the tests uses.

Why this exists: `leagues::current` was written, unit tested, and reported as
done for two rounds while nothing called it. Every request went to `Standard`
and the challenge league was ignored. Module tests could not see it: a test
calls the function it tests, which is what a test is.

How: cut the test region off every file, mask the declarations, then look for
the name anywhere in what is left. A name that appears nowhere is either a bug
(wired up nowhere) or API surface kept on purpose. The baseline holds the second
kind; anything not in it fails.

Counting bare name occurrences rather than calls is deliberate. Writing
`leagues::current(` as a call is not the only way to use a function: it can be
passed as a value (`.and_then(crate::age::parse_utc)`), which the first version
of this script missed. Being slightly conservative is right here -- the failure
mode this guards against is "nothing mentions it at all", not "someone used it
in an unusual way".

Usage:
    scripts/dead_public.py            # report, fail on entries not in baseline
    scripts/dead_public.py --write    # rewrite the baseline
    scripts/dead_public.py --selftest # prove the matcher finds a dead item
"""

import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "..", "src")
BASELINE = os.path.join(HERE, "dead_public.baseline")

TEST_ATTR = re.compile(r"^\s*#\[cfg\(test\)\]")
PUB_FN = re.compile(r"^(\s*pub\s+(?:async\s+)?fn\s+)([A-Za-z_][A-Za-z0-9_]*)")
IMPL_START = re.compile(r"^\s*impl\b")
DECL_MARK = "__decl__"


def strip_tests(lines):
    """Everything from the first `#[cfg(test)]` to the end."""
    for i, line in enumerate(lines):
        if TEST_ATTR.match(line):
            return lines[:i]
    return lines


def declared(lines):
    """Public functions as `(name, is_method, line_index, name_span)`.

    Brace depth decides. `impl Overlay {` is read at depth 0 and its body is at
    depth 1, so an item line inside it is scanned while `depth == 1`: the test
    is `depth == impl_depth`. The first version used `depth + 1 == impl_depth`
    and classified every method as a free function.
    """
    out = []
    depth = 0
    impl_depths = []
    for i, line in enumerate(lines):
        if IMPL_START.match(line):
            impl_depths.append(depth + 1)
        m = PUB_FN.match(line)
        if m:
            is_method = bool(impl_depths) and impl_depths[-1] == depth
            out.append((m.group(2), is_method, i, m.span(2)))
        depth += line.count("{") - line.count("}")
        while impl_depths and depth < impl_depths[-1]:
            impl_depths.pop()
    return out


def mask(lines, decls):
    """Blanks each declaration's name so it cannot count as its own use.

    Without this, `pub fn current(` contains `current`, so every declaration
    scores one hit and the answer is always "nothing is dead". Measured: the
    first version reported `324 public item, 0 with no call site`, including
    `leagues::current`, which was known to be unwired. The tool said nothing was
    dead because it counted definitions as uses -- the same mistake as trusting a
    module test to prove a call site.
    """
    out = list(lines)
    for _n, _m, at, span in decls:
        line = out[at]
        out[at] = line[: span[0]] + DECL_MARK + line[span[1] :]
    return out


def mentions(text, name):
    return len(re.findall(r"(?<![A-Za-z0-9_])" + re.escape(name) + r"(?![A-Za-z0-9_])", text))


def scan(files):
    """`[(label, name)]` for every public item with no use outside the tests."""
    per_file, decls, total = {}, {}, 0
    for path, lines in files.items():
        live = strip_tests(lines)
        d = declared(live)
        decls[path] = d
        per_file[path] = mask(live, d)
        total += len(d)
    corpus = "\n".join("\n".join(v) for v in per_file.values())
    dead = []
    for path, d in decls.items():
        for name, is_method, _at, _span in d:
            if mentions(corpus, name) == 0:
                dead.append((f"{path}: {name} ({'method' if is_method else 'fn'})", name))
    return sorted(dead), total


def read_sources():
    out = {}
    for f in sorted(x for x in os.listdir(SRC) if x.endswith(".rs")):
        with open(os.path.join(SRC, f), encoding="utf-8") as fh:
            out[f] = fh.read().splitlines()
    return out


def selftest():
    """A fixture with one wired function and one dead one.

    The gate is only worth having if it can see the case it was written for, so
    it is asked to find a known-dead item rather than trusted.
    """
    files = {
        "a.rs": [
            "pub struct Thing;",
            "impl Thing {",
            "    pub fn used(&self) -> u8 { 1 }",
            "    pub fn never(&self) -> u8 { 2 }",
            "}",
            "pub fn free_used() -> u8 { 3 }",
            "pub fn free_dead() -> u8 { 4 }",
            "pub fn passed_as_value() -> u8 { 5 }",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() { Thing.used(); Thing.never(); free_used(); free_dead(); }",
            "}",
        ],
        "b.rs": [
            "pub fn caller() {",
            "    let _ = crate::a::Thing.used();",
            "    let _ = crate::a::free_used();",
            "    let _: fn() -> u8 = crate::a::passed_as_value;",
            "}",
        ],
    }
    dead, total = scan(files)
    names = sorted(n for _l, n in dead)
    # `caller` is itself never called, and reporting it is correct: the fixture
    # has no main. What matters is that `used`, `free_used` and
    # `passed_as_value` are NOT reported.
    want = ["caller", "free_dead", "never"]
    ok = names == want
    print(f"selftest: {total} public item, dead = {names}")
    print(f"selftest: expected {want} -> {'PASS' if ok else 'FAIL'}")
    return 0 if ok else 1


def main():
    argv = sys.argv[1:]
    if "--selftest" in argv:
        return selftest()

    dead, total = scan(read_sources())

    if "--write" in argv:
        with open(BASELINE, "w", encoding="utf-8") as fh:
            fh.write("# Public items nothing outside the tests uses.\n")
            fh.write("# Each is API surface kept on purpose, or a bug not yet found.\n")
            fh.write("# Add a line only with a reason; the list should shrink.\n")
            for label, _n in dead:
                fh.write(label + "\n")
        print(f"baseline written: {len(dead)} entry, {total} public item scanned")
        return 0

    known = set()
    if os.path.exists(BASELINE):
        with open(BASELINE, encoding="utf-8") as fh:
            for line in fh:
                if line.strip() and not line.startswith("#"):
                    known.add(line.strip())

    labels = {label for label, _n in dead}
    new = sorted(labels - known)
    gone = sorted(known - labels)

    print(f"dead public scan: {total} public item, {len(dead)} with no use")
    for label in sorted(labels):
        print(f"  {'NEW ' if label in new else '    '} {label}")
    for g in gone:
        print(f"  gone {g}  (remove it from the baseline)")

    if new:
        print(f"\n{len(new)} item(s) are used nowhere outside their own tests.")
        print("Either call it, delete it, or add it to scripts/dead_public.baseline")
        print("with a reason.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
