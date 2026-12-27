//! User-facing configuration: profiles, lighting, key assignments and macros.

use std::collections::BTreeMap;

pub use common::color::Rgb;
use common::non_empty::NonEmpty;
use serde::{Deserialize, Serialize};

use crate::{
    animation,
    boards::{BOARDS, Board, DEFAULT_BOARD, KeyDef},
    keycodes::{LIGHT, MEDIA, MOUSE, hid_name},
};

pub const GROUP_COUNT: usize = 5;
pub const PALETTE_SIZE: usize = 7;
pub const SPEED_LEVELS: u8 = 4;
pub const MAX_BRIGHTNESS: u8 = 4;

pub const DEFAULT_PALETTE: [Rgb; PALETTE_SIZE] = [
    [0xFF, 0x00, 0x00],
    [0x00, 0x00, 0xFF],
    [0x00, 0xFF, 0x00],
    [0x80, 0x00, 0xFF],
    [0xFA, 0xC6, 0x03],
    [0xFA, 0x03, 0x6A],
    [0xFA, 0x00, 0xFA],
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeSettings {
    /// 0..SPEED_LEVELS
    pub speed: u8,
    /// 1..=MAX_BRIGHTNESS. Zero would be a second, confusing way to say "Off".
    pub brightness: u8,
    /// Selected palette slot.
    pub color: u8,
    /// Multicolour ("random") instead of the selected palette slot.
    pub random: bool,
    pub palette: [Rgb; PALETTE_SIZE],
}

impl Default for ModeSettings {
    fn default() -> Self {
        Self {
            speed: 2,
            brightness: 3,
            color: 0,
            random: true,
            palette: DEFAULT_PALETTE,
        }
    }
}

impl ModeSettings {
    /// The colour in the selected slot.
    pub fn slot(&self) -> Rgb {
        let slot = self.palette.get(usize::from(self.color));
        slot.copied().unwrap_or_default()
    }

    pub fn slot_mut(&mut self) -> Option<&mut Rgb> {
        self.palette.get_mut(usize::from(self.color))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lighting {
    /// Position in the board's `effects`, like the entries of `modes`.
    pub mode: usize,
    pub modes: Vec<ModeSettings>,
    pub group: usize,
    /// `GROUP_COUNT` colour maps, one entry per key of the board.
    pub groups: Vec<Vec<Rgb>>,
}

impl Lighting {
    pub fn new(board: &Board) -> Self {
        let groups = board
            .default_layouts
            .iter()
            .map(|lit| {
                let color = |key: &KeyDef| {
                    if !key.is_fn() && lit.contains(&key.hid) {
                        [0xFF, 0, 0]
                    } else {
                        [0, 0, 0]
                    }
                };
                board.keys.iter().map(color).collect()
            })
            .collect();
        Self {
            mode: board.default_effect,
            modes: vec![ModeSettings::default(); board.effects.len()],
            group: 0,
            groups,
        }
    }

    /// Settings of the chosen effect.
    pub fn current(&self) -> Option<&ModeSettings> {
        self.modes.get(self.mode)
    }

    pub fn current_mut(&mut self) -> Option<&mut ModeSettings> {
        self.modes.get_mut(self.mode)
    }

    /// Colours of the chosen custom layout, by key.
    pub fn layout(&self) -> &[Rgb] {
        self.groups.get(self.group).map_or(&[], Vec::as_slice)
    }

    pub fn layout_mut(&mut self) -> Option<&mut Vec<Rgb>> {
        self.groups.get_mut(self.group)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Disabled,
    /// `mods` is the HID modifier bitmap (bit 0 = left Ctrl … bit 7 = right Win).
    Key {
        mods: u8,
        hid: u8,
    },
    Media(u16),
    Mouse(u8),
    /// Macro id.
    Macro(u32),
    Light(u32),
    /// Anything read from the device that this program does not understand.
    Raw(u32),
}

impl Action {
    /// What the key does, in words.
    pub fn describe(&self) -> String {
        match self {
            Action::Disabled => "Disabled".into(),
            Action::Key { mods, hid } => {
                let mut parts: Vec<String> = (0..8)
                    .filter(|bit| mods >> bit & 1 == 1)
                    .map(|bit| hid_name(0xE0 + bit))
                    .collect();
                if *hid != 0 {
                    parts.push(hid_name(*hid));
                }
                parts.join(" + ")
            }
            Action::Media(usage) => lookup(MEDIA, *usage),
            Action::Mouse(button) => lookup(MOUSE, *button),
            Action::Light(code) => lookup(LIGHT, *code),
            Action::Macro(id) => format!("Macro {id}"),
            Action::Raw(_) if let Some(slot) = crate::protocol::stored_macro_slot(self) => {
                format!("Macro stored on the keyboard ({})", slot + 1)
            }
            Action::Raw(code) => format!("Unknown function {code:08X}"),
        }
    }
}

fn lookup<T: PartialEq + Copy>(table: &[(T, &str)], value: T) -> String {
    table
        .iter()
        .find(|(v, _)| *v == value)
        .map_or("Unknown".into(), |(_, name)| (*name).to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    Times(u16),
    UntilRelease,
    UntilAnyKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroEvent {
    /// HID usage, or 0xF0..=0xF2 for a mouse button.
    pub hid: u8,
    pub down: bool,
    /// Pause after this event, in milliseconds.
    pub delay_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Macro {
    pub id: u32,
    pub name: String,
    pub repeat: Repeat,
    pub events: Vec<MacroEvent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub lighting: Lighting,
    /// Key index -> action. Keys that are absent keep their factory function.
    pub keys: BTreeMap<usize, Action>,
}

impl Profile {
    pub fn new(name: impl Into<String>, board: &Board) -> Self {
        Self {
            name: name.into(),
            lighting: Lighting::new(board),
            keys: BTreeMap::new(),
        }
    }

    /// Clamps out-of-range values from hand-edited files so indexing cannot panic.
    pub fn sanitize(&mut self, board: &Board) {
        let light = &mut self.lighting;
        light.mode = light.mode.min(board.effects.len() - 1);
        light.group = light.group.min(GROUP_COUNT - 1);
        light
            .modes
            .resize(board.effects.len(), ModeSettings::default());
        for mode in &mut light.modes {
            mode.speed = mode.speed.min(SPEED_LEVELS - 1);
            mode.brightness = mode.brightness.clamp(1, MAX_BRIGHTNESS);
            mode.color = mode.color.min(PALETTE_SIZE as u8 - 1);
        }
        light.groups.resize(GROUP_COUNT, Vec::new());
        for group in &mut light.groups {
            group.resize(board.keys.len(), [0, 0, 0]);
        }
        self.keys
            .retain(|index, _| board.keys.get(*index).is_some_and(|k| !k.is_fn()));
    }
}

/// Everything kept for one keyboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub active: usize,
    pub profiles: NonEmpty<Profile>,
    pub macros: Vec<Macro>,
    pub animation: animation::Settings,
}

impl Settings {
    pub fn new(board: &Board) -> Self {
        Self {
            active: 0,
            profiles: NonEmpty::new(Profile::new("Profile 1", board)),
            macros: Vec::new(),
            animation: animation::Settings::default(),
        }
    }

    pub fn sanitize(&mut self, board: &Board) {
        self.animation.sanitize();
        self.active = self.active.min(self.profiles.last_index());
        for profile in self.profiles.iter_mut() {
            profile.sanitize(board);
        }
    }

    pub fn next_macro_id(&self) -> u32 {
        let unused = |id: &u32| self.macros.iter().all(|m| m.id != *id);
        (1..=u32::MAX).find(unused).unwrap_or_default()
    }
}

/// The configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Id of the keyboard shown last.
    pub active: String,
    /// Settings by board id. Unknown ids are kept, for newer versions.
    pub keyboards: BTreeMap<String, Settings>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            active: DEFAULT_BOARD.id.into(),
            keyboards: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn sanitize(&mut self) {
        for board in BOARDS {
            if let Some(settings) = self.keyboards.get_mut(board.id) {
                settings.sanitize(board);
            }
        }
    }

    pub fn active_board(&self) -> &'static Board {
        crate::boards::find(&self.active).unwrap_or(DEFAULT_BOARD)
    }

    /// Settings of a board, created with defaults when there are none.
    pub fn settings(&mut self, board: &Board) -> &mut Settings {
        self.keyboards
            .entry(board.id.into())
            .or_insert_with(|| Settings::new(board))
    }
}
