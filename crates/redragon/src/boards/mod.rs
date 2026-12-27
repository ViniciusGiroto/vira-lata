//! What differs from one keyboard to another.
//!
//! To support another model that speaks the same protocol, add a file like
//! `k614.rs` and list it in `BOARDS`; see `docs/ADDING-A-KEYBOARD.md`.

mod k614;

pub static BOARDS: &[&Board] = &[&k614::BOARD];
/// Shown when no keyboard has been used yet.
pub static DEFAULT_BOARD: &Board = &k614::BOARD;

pub struct Board {
    /// Key in the configuration file and on the command line. Never change it.
    pub id: &'static str,
    pub name: &'static str,
    pub vid: u16,
    pub pid: u16,
    /// Answer to the identification command. Many keyboards share one USB id, so
    /// nothing is written unless this matches.
    pub signature: [u8; 6],
    /// Size of the drawing that the key positions refer to.
    pub width: f32,
    pub height: f32,
    /// Saved settings refer to keys by position here, so only append to it.
    pub keys: &'static [KeyDef],
    /// Where the narrower lower part of an ISO Enter key starts.
    pub enter_step: Option<(f32, f32)>,
    /// Built-in effects first. Settings refer to them by position.
    pub effects: &'static [Effect],
    pub default_effect: usize,
    pub default_layouts: [&'static [u8]; 5],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    BuiltIn,
    /// Shows the per-key colours.
    Custom,
    Off,
}

pub struct Effect {
    pub name: &'static str,
    pub kind: EffectKind,
    /// Number the firmware knows it by.
    pub hw: u8,
    /// Which controls it has.
    pub speed: bool,
    pub brightness: bool,
    pub color: bool,
}

const fn builtin(name: &'static str, hw: u8, speed: bool, color: bool) -> Effect {
    Effect {
        name,
        kind: EffectKind::BuiltIn,
        hw,
        speed,
        brightness: true,
        color,
    }
}

const fn custom(hw: u8) -> Effect {
    Effect {
        name: "Custom",
        kind: EffectKind::Custom,
        hw,
        speed: false,
        brightness: false,
        color: false,
    }
}

const fn off() -> Effect {
    Effect {
        name: "Off",
        kind: EffectKind::Off,
        hw: 0,
        speed: false,
        brightness: false,
        color: false,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct KeyDef {
    pub index: usize,
    pub label: &'static str,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    /// Default HID keyboard usage. `0` for the Fn key, which is never remapped.
    pub hid: u8,
    /// Slot in the key matrix (`column * 6 + row`), also used by streamed frames.
    pub matrix: usize,
    /// Slot in the per-key colour planes.
    pub led: usize,
}

impl KeyDef {
    pub fn is_fn(&self) -> bool {
        self.hid == 0
    }

    pub fn is_enter(&self) -> bool {
        self.hid == 0x28
    }

    pub fn center(&self) -> (f32, f32) {
        ((self.x1 + self.x2) / 2.0, (self.y1 + self.y2) / 2.0)
    }
}

#[expect(clippy::too_many_arguments, reason = "one per column of the tables")]
const fn k(
    index: usize,
    label: &'static str,
    x1: u16,
    y1: u16,
    x2: u16,
    y2: u16,
    hid: u8,
    matrix: usize,
    led: usize,
) -> KeyDef {
    KeyDef {
        index,
        label,
        x1: x1 as f32,
        y1: y1 as f32,
        x2: x2 as f32,
        y2: y2 as f32,
        hid,
        matrix,
        led,
    }
}

pub fn find(id: &str) -> Option<&'static Board> {
    BOARDS.iter().copied().find(|b| b.id == id)
}

impl Board {
    /// An effect that does not exist counts as off.
    pub fn effect(&self, effect: usize) -> &'static Effect {
        static NONE: Effect = off();
        self.effects.get(effect).unwrap_or(&NONE)
    }

    pub fn kind(&self, effect: usize) -> EffectKind {
        self.effect(effect).kind
    }

    /// Position of the first effect of a kind; every board has all kinds.
    pub fn first(&self, kind: EffectKind) -> usize {
        let found = self.effects.iter().position(|e| e.kind == kind);
        found.unwrap_or(self.default_effect)
    }

    /// Keys grouped in rows from top to bottom, each from left to right. A key
    /// two rows tall belongs to the upper one.
    pub fn rows(&self) -> Vec<Vec<&'static KeyDef>> {
        let mut keys: Vec<_> = self.keys.iter().collect();
        keys.sort_by(|a, b| a.y1.total_cmp(&b.y1));
        let mut rows: Vec<Vec<&KeyDef>> = Vec::new();
        for key in keys {
            match rows.last_mut() {
                Some(row) if row.first().is_some_and(|k| key.y1 - k.y1 < 20.0) => row.push(key),
                _ => rows.push(vec![key]),
            }
        }
        for row in &mut rows {
            row.sort_by(|a, b| a.x1.total_cmp(&b.x1));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn boards_are_consistent() {
        let ids: HashSet<_> = BOARDS.iter().map(|b| b.id).collect();
        assert_eq!(ids.len(), BOARDS.len(), "duplicate id");
        for board in BOARDS {
            let distinct = |f: fn(&KeyDef) -> usize| {
                board.keys.iter().map(f).collect::<HashSet<_>>().len() == board.keys.len()
            };
            assert!(distinct(|k| k.matrix) && distinct(|k| k.led));
            assert!(distinct(|k| k.hid.into()));
            for (i, key) in board.keys.iter().enumerate() {
                assert_eq!(key.index, i, "{}", key.label);
                assert!(key.matrix < 126 && key.led < 126, "{}", key.label);
                assert!(key.x2 <= board.width && key.y2 <= board.height);
            }

            let first_other = board
                .effects
                .iter()
                .position(|e| e.kind != EffectKind::BuiltIn);
            let builtin = first_other.unwrap();
            assert!(builtin <= crate::protocol::EFFECT_SLOTS);
            let rest = &board.effects[builtin..];
            assert!(rest.iter().all(|e| e.kind != EffectKind::BuiltIn));
            for kind in [EffectKind::Custom, EffectKind::Off] {
                assert_eq!(board.kind(board.first(kind)), kind);
            }
            assert!(board.default_effect < builtin);
        }
    }

    #[test]
    fn udev_rule_covers_every_board() {
        for board in BOARDS {
            let ids = format!(
                "ATTRS{{idVendor}}==\"{:04x}\", ATTRS{{idProduct}}==\"{:04x}\"",
                board.vid, board.pid
            );
            assert!(crate::UDEV_RULE.contains(&ids), "{}", board.id);
        }
    }

    #[test]
    fn k614_has_five_rows() {
        let sizes: Vec<_> = find("k614-rgb")
            .unwrap()
            .rows()
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(sizes, [14, 14, 13, 14, 8]);
    }
}
