#!/usr/bin/env python3
"""Checks that the published executable carries a version resource.

Why a gate: the resource block is what lets the file say who made it, and an
unsigned executable that takes a global hotkey is exactly what a scanner
suspects. Measured 2026-12-15 on the published binary, the PE resource
directory was empty (RVA 0, size 0): no version block, no product name, no
manifest, no icon. Adding the block is a build change; whether it survived into
the artifact is a different question, and this answers that one from the file.

Exit status is non-zero when the block is missing, so CI fails rather than
publishing a build that looks anonymous.
"""

import struct
import sys


def read(d: bytes):
    pe = struct.unpack_from("<I", d, 0x3C)[0]
    if d[pe:pe + 4] != b"PE\0\0":
        raise SystemExit("not a PE file")
    nsec, = struct.unpack_from("<H", d, pe + 6)
    optsz, = struct.unpack_from("<H", d, pe + 20)
    opt = pe + 24
    magic, = struct.unpack_from("<H", d, opt)
    if magic == 0x20B:
        dd = opt + 112
    elif magic == 0x10B:
        dd = opt + 96
    else:
        raise SystemExit(f"unknown optional-header magic {magic:#x}")
    rva, size = struct.unpack_from("<II", d, dd + 2 * 8)

    # Walk the sections to turn the resource RVA into a file offset.
    sec = pe + 24 + optsz
    offset = None
    for i in range(nsec):
        s = sec + i * 40
        vsize, vaddr, rsize, rptr = struct.unpack_from("<IIII", d, s + 8)
        if vaddr <= rva < vaddr + max(vsize, rsize):
            offset = rptr + (rva - vaddr)
            break
    return rva, size, offset, d


def strings_in_resource(d: bytes, offset: int, size: int):
    """The version block is UTF-16; these are the fields it must carry."""
    blob = d[offset:offset + size]
    found = set()
    for name in (b"FileDescription", b"ProductName", b"CompanyName",
                 b"FileVersion", b"OriginalFilename", b"LegalCopyright"):
        if name.decode().encode("utf-16-le") in blob:
            found.add(name.decode())
    return found


def main(path: str) -> int:
    d = open(path, "rb").read()
    rva, size, offset, d = read(d)
    if rva == 0 or size == 0 or offset is None:
        print(f"FAIL: no resource directory (rva={rva:#x}, size={size})")
        return 1
    found = strings_in_resource(d, offset, size)
    need = {"FileDescription", "ProductName", "CompanyName",
            "FileVersion", "OriginalFilename", "LegalCopyright"}
    missing = need - found
    print(f"resource directory: rva={rva:#x} size={size} offset={offset:#x}")
    print(f"version strings present: {len(found)} of {len(need)}")
    for n in sorted(found):
        print(f"  {n}")
    if missing:
        print(f"FAIL: missing {sorted(missing)}")
        return 1
    print("OK: the executable names itself")
    return 0


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: pe_resource.py <exe>")
    sys.exit(main(sys.argv[1]))
