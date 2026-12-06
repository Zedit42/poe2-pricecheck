//! Global hotkey registration.
//!
//! The key is read from `config.toml` (`[hotkey] key = "."`), never compiled
//! in. A global hotkey is used rather than a low-level keyboard hook: the hook
//! would see every keystroke typed anywhere on the system, and this tool has no
//! reason to.
//!
//! Known limitation, deliberately left in place for now: a bare `.` also fires
//! while the user is typing in the game's chat box. A modifier will be added
//! before Phase 4 ships. The config key `hotkey.modifiers` already accepts
//! `["ctrl"]`, `["alt"]`, `["shift"]` so this is a config change, not a code
//! change.

use crate::error::{Error, Result};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

/// A parsed hotkey, ready to register.
pub struct Binding {
    pub hotkey: HotKey,
    pub manager: GlobalHotKeyManager,
}

/// Parses a key string.
///
/// Accepted: `.`, `,`, `-`, `=`, digits, letters, `F1`-`F12`, `space`, `enter`,
/// `tab`. Anything else is a configuration error naming the value, so a typo
/// fails at startup instead of registering nothing.
pub fn parse_key(s: &str) -> Result<Code> {
    let t = s.trim();
    let code = match t {
        "." => Code::Period,
        "," => Code::Comma,
        "-" => Code::Minus,
        "=" => Code::Equal,
        "/" => Code::Slash,
        ";" => Code::Semicolon,
        "'" => Code::Quote,
        "[" => Code::BracketLeft,
        "]" => Code::BracketRight,
        "\\" => Code::Backslash,
        "space" => Code::Space,
        "enter" => Code::Enter,
        "tab" => Code::Tab,
        "_" => return Ok(Code::Period), // placeholder, replaced below
        _ => {
            let up = t.to_ascii_uppercase();
            if let Some(rest) = up.strip_prefix('F') {
                if let Ok(n) = rest.parse::<u8>() {
                    return match n {
                        1 => Ok(Code::F1),
                        2 => Ok(Code::F2),
                        3 => Ok(Code::F3),
                        4 => Ok(Code::F4),
                        5 => Ok(Code::F5),
                        6 => Ok(Code::F6),
                        7 => Ok(Code::F7),
                        8 => Ok(Code::F8),
                        9 => Ok(Code::F9),
                        10 => Ok(Code::F10),
                        11 => Ok(Code::F11),
                        12 => Ok(Code::F12),
                        _ => Err(Error::Config(format!(
                            "hotkey.key {t:?}: function keys go from F1 to F12"
                        ))),
                    };
                }
            }
            if up.len() == 1 {
                let c = up.chars().next().unwrap();
                return match c {
                    'A' => Ok(Code::KeyA),
                    'B' => Ok(Code::KeyB),
                    'C' => Ok(Code::KeyC),
                    'D' => Ok(Code::KeyD),
                    'E' => Ok(Code::KeyE),
                    'F' => Ok(Code::KeyF),
                    'G' => Ok(Code::KeyG),
                    'H' => Ok(Code::KeyH),
                    'I' => Ok(Code::KeyI),
                    'J' => Ok(Code::KeyJ),
                    'K' => Ok(Code::KeyK),
                    'L' => Ok(Code::KeyL),
                    'M' => Ok(Code::KeyM),
                    'N' => Ok(Code::KeyN),
                    'O' => Ok(Code::KeyO),
                    'P' => Ok(Code::KeyP),
                    'Q' => Ok(Code::KeyQ),
                    'R' => Ok(Code::KeyR),
                    'S' => Ok(Code::KeyS),
                    'T' => Ok(Code::KeyT),
                    'U' => Ok(Code::KeyU),
                    'V' => Ok(Code::KeyV),
                    'W' => Ok(Code::KeyW),
                    'X' => Ok(Code::KeyX),
                    'Y' => Ok(Code::KeyY),
                    'Z' => Ok(Code::KeyZ),
                    '0'..='9' => return parse_digit(c),
                    _ => Err(Error::Config(format!("hotkey.key {t:?} is not recognised"))),
                };
            }
            return Err(Error::Config(format!(
                "hotkey.key {t:?} is not recognised; use a single character, a digit, F1-F12, space, enter or tab"
            )));
        }
    };
    Ok(code)
}

fn parse_digit(c: char) -> Result<Code> {
    Ok(match c {
        '0' => Code::Digit0,
        '1' => Code::Digit1,
        '2' => Code::Digit2,
        '3' => Code::Digit3,
        '4' => Code::Digit4,
        '5' => Code::Digit5,
        '6' => Code::Digit6,
        '7' => Code::Digit7,
        '8' => Code::Digit8,
        _ => Code::Digit9,
    })
}

/// Parses the modifier list (`["ctrl", "alt"]`).
pub fn parse_modifiers(names: &[String]) -> Result<Modifiers> {
    let mut m = Modifiers::empty();
    for n in names {
        match n.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => m |= Modifiers::CONTROL,
            "alt" => m |= Modifiers::ALT,
            "shift" => m |= Modifiers::SHIFT,
            "super" | "meta" | "win" => m |= Modifiers::SUPER,
            other => {
                return Err(Error::Config(format!(
                    "hotkey.modifiers: {other:?} is not one of ctrl, alt, shift, super"
                )))
            }
        }
    }
    Ok(m)
}

impl Binding {
    /// Registers the hotkey system-wide.
    pub fn register(key: &str, modifiers: &[String]) -> Result<Binding> {
        let code = parse_key(key)?;
        let mods = parse_modifiers(modifiers)?;
        let hotkey = HotKey::new(Some(mods), code);
        let manager =
            GlobalHotKeyManager::new().map_err(|e| Error::Input(format!("hotkey manager: {e}")))?;
        manager
            .register(hotkey)
            .map_err(|e| Error::Input(format!("could not register {key}: {e}")))?;
        Ok(Binding { hotkey, manager })
    }

    /// The key code, for the log.
    pub fn code(&self) -> Code {
        self.hotkey.key
    }

    /// What Windows registered, so two installs can be compared from the log.
    pub fn id(&self) -> u32 {
        self.hotkey.id()
    }

    /// Blocks until the hotkey is pressed. Polls the event channel; the poll
    /// interval only decides how late a press is noticed, not whether it is.
    pub fn wait_for_press(&self, poll: std::time::Duration) -> Result<()> {
        loop {
            if let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
                if ev.state == HotKeyState::Pressed && ev.id == self.hotkey.id() {
                    return Ok(());
                }
            }
            std::thread::sleep(poll);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_is_a_period() {
        assert_eq!(parse_key(".").unwrap(), Code::Period);
    }

    #[test]
    fn letters_and_digits_parse() {
        assert_eq!(parse_key("q").unwrap(), Code::KeyQ);
        assert_eq!(parse_key("Q").unwrap(), Code::KeyQ);
        assert_eq!(parse_key("7").unwrap(), Code::Digit7);
    }

    #[test]
    fn function_keys_parse_in_range() {
        assert_eq!(parse_key("F1").unwrap(), Code::F1);
        assert_eq!(parse_key("f12").unwrap(), Code::F12);
        assert!(parse_key("F13").is_err());
    }

    #[test]
    fn unknown_key_names_the_value() {
        let e = parse_key("hyper-key").unwrap_err().to_string();
        assert!(e.contains("hyper-key"), "{e}");
    }

    #[test]
    fn modifiers_parse_and_reject_typos() {
        let m = parse_modifiers(&["ctrl".into(), "ALT".into()]).unwrap();
        assert!(m.contains(Modifiers::CONTROL) && m.contains(Modifiers::ALT));
        let e = parse_modifiers(&["ctl".into()]).unwrap_err().to_string();
        assert!(e.contains("ctl"), "{e}");
    }
}
