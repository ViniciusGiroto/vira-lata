//! Names of keys, and the small language macros are written in.
//!
//! `ctrl+c` presses and releases a combination, `+shift` presses without
//! releasing, `-shift` releases, and `50ms` waits. Steps are separated by spaces.

use anyhow::{Result, bail, ensure};

pub const LEFT_CLICK: u8 = 0xF0;
pub const RIGHT_CLICK: u8 = 0xF1;
pub const MIDDLE_CLICK: u8 = 0xF2;

/// HID keyboard usages, and the vendor's own codes for mouse buttons.
#[rustfmt::skip]
const NAMED: &[(&str, u8)] = &[
    ("ctrl", 0xE0), ("shift", 0xE1), ("alt", 0xE2), ("win", 0xE3),
    ("rctrl", 0xE4), ("rshift", 0xE5), ("altgr", 0xE6), ("rwin", 0xE7),
    ("enter", 0x28), ("esc", 0x29), ("backspace", 0x2A), ("tab", 0x2B), ("space", 0x2C),
    ("minus", 0x2D), ("equal", 0x2E), ("lbracket", 0x2F), ("rbracket", 0x30), ("backslash", 0x31),
    ("semicolon", 0x33), ("quote", 0x34), ("grave", 0x35), ("comma", 0x36), ("period", 0x37),
    ("slash", 0x38), ("capslock", 0x39), ("printscreen", 0x46), ("scrolllock", 0x47),
    ("pause", 0x48), ("insert", 0x49), ("home", 0x4A), ("pageup", 0x4B), ("delete", 0x4C),
    ("end", 0x4D), ("pagedown", 0x4E), ("right", 0x4F), ("left", 0x50), ("down", 0x51),
    ("up", 0x52), ("numlock", 0x53), ("menu", 0x65),
    ("lclick", LEFT_CLICK), ("rclick", RIGHT_CLICK), ("mclick", MIDDLE_CLICK),
];

fn key(name: &str) -> Result<u8> {
    let name = name.to_ascii_lowercase();
    if let [c] = name.as_bytes() {
        match c {
            b'a'..=b'z' => return Ok(0x04 + c - b'a'),
            b'1'..=b'9' => return Ok(0x1E + c - b'1'),
            b'0' => return Ok(0x27),
            _ => {}
        }
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        && (1..=12).contains(&n)
    {
        return Ok(0x3A + n - 1);
    }
    match NAMED.iter().find(|(known, _)| *known == name) {
        Some((_, code)) => Ok(*code),
        None => bail!("unknown key \"{name}\""),
    }
}

/// Keys joined with `+`, in the order to press them.
pub fn parse_chord(text: &str) -> Result<Vec<u8>> {
    let keys = text
        .trim()
        .split('+')
        .map(key)
        .collect::<Result<Vec<_>>>()?;
    // The mouse can hold six keys down at once.
    ensure!(keys.len() <= 6, "at most six keys can be pressed together");
    Ok(keys)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Down(u8),
    Up(u8),
    /// Milliseconds.
    Wait(u16),
}

pub fn parse_macro(text: &str) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    for word in text.split_whitespace() {
        if let Some(name) = word.strip_prefix('+') {
            steps.push(Step::Down(key(name)?));
        } else if let Some(name) = word.strip_prefix('-') {
            steps.push(Step::Up(key(name)?));
        } else if let Some(ms) = word.strip_suffix("ms").and_then(|n| n.parse().ok()) {
            steps.push(Step::Wait(ms));
        } else {
            let keys = parse_chord(word)?;
            steps.extend(keys.iter().map(|k| Step::Down(*k)));
            steps.extend(keys.iter().rev().map(|k| Step::Up(*k)));
        }
    }
    ensure!(!steps.is_empty(), "the macro is empty");
    Ok(steps)
}

/// Consumer control usages the vendor program offers.
pub const MEDIA: &[(&str, &str, u16)] = &[
    ("play", "Play/Pause", 0xCD),
    ("next", "Next", 0xB5),
    ("previous", "Previous", 0xB6),
    ("stop", "Stop", 0xB7),
    ("mute", "Mute", 0xE2),
    ("volume-up", "Volume up", 0xE9),
    ("volume-down", "Volume down", 0xEA),
    ("browser", "Browser", 0x223),
    ("mail", "Mail", 0x18A),
    ("player", "Player", 0x183),
    ("calculator", "Calculator", 0x192),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords() {
        assert_eq!(parse_chord("Ctrl+C").unwrap(), [0xE0, 0x06]);
        assert_eq!(parse_chord("f12").unwrap(), [0x45]);
        assert_eq!(parse_chord("0").unwrap(), [0x27]);
        assert!(parse_chord("ctrl+").is_err());
        assert!(parse_chord("f13").is_err());
        assert!(parse_chord("a+b+c+d+e+f+g").is_err());
    }

    #[test]
    fn macros() {
        use Step::*;
        assert_eq!(
            parse_macro("+shift a 50ms -shift ctrl+v").unwrap(),
            [
                Down(0xE1),
                Down(4),
                Up(4),
                Wait(50),
                Up(0xE1),
                Down(0xE0),
                Down(0x19),
                Up(0x19),
                Up(0xE0),
            ]
        );
        assert!(parse_macro("  ").is_err());
        assert!(parse_macro("50 ms").is_err());
    }
}
