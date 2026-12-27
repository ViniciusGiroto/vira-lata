//! User-facing configuration: profiles and macros.

use anyhow::{Result, ensure};
pub use common::color::Rgb;
use common::non_empty::NonEmpty;
use serde::{Deserialize, Serialize};

use crate::{
    keys::{MEDIA, parse_chord, parse_macro},
    protocol::DPI,
};

pub const BUTTONS: [&str; 6] = [
    "Left",
    "Wheel",
    "Right",
    "Side, front",
    "Side, back",
    "Behind the wheel",
];
pub const STAGES: usize = 6;
pub const FIRE_MS: std::ops::RangeInclusive<u16> = 8..=300;
pub const SECONDS: std::ops::RangeInclusive<u8> = 1..=6;

/// Colours of the cyclic light, in the order of its switches.
pub const CYCLE: [(&str, Rgb); 7] = [
    ("Yellow", [0xFF, 0xFF, 0x00]),
    ("Blue", [0x00, 0x00, 0xFF]),
    ("Magenta", [0xFF, 0x00, 0xFF]),
    ("Green", [0x00, 0xFF, 0x00]),
    ("Red", [0xFF, 0x00, 0x00]),
    ("Cyan", [0x00, 0xFF, 0xFF]),
    ("White", [0xFF, 0xFF, 0xFF]),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Left,
    Middle,
    Right,
    Back,
    Forward,
    DpiLoop,
    DpiUp,
    DpiDown,
    ShowDesktop,
    DoubleClick,
    /// Clicks quickly while held.
    Fire,
    Off,
    /// The rest only work while a `Service` is running.
    ///
    /// Held down as long as the button is; see `keys::parse_chord`.
    Keys(String),
    /// Consumer control usage.
    Media(u16),
    /// Macro id.
    Macro(u32),
}

/// Functions the mouse performs by itself, with their command-line names.
pub const BUILT_IN: &[(&str, &str, Action)] = &[
    ("left", "Left click", Action::Left),
    ("right", "Right click", Action::Right),
    ("middle", "Middle click", Action::Middle),
    ("back", "Back", Action::Back),
    ("forward", "Forward", Action::Forward),
    ("double-click", "Double click", Action::DoubleClick),
    ("fire", "Fire", Action::Fire),
    ("dpi-loop", "Next DPI", Action::DpiLoop),
    ("dpi-up", "DPI up", Action::DpiUp),
    ("dpi-down", "DPI down", Action::DpiDown),
    ("show-desktop", "Show desktop", Action::ShowDesktop),
    ("off", "Off", Action::Off),
];

impl Action {
    /// Whether the computer has to carry it out.
    pub fn is_software(&self) -> bool {
        matches!(self, Action::Keys(_) | Action::Media(_) | Action::Macro(_))
    }

    pub fn describe(&self, macros: &[Macro]) -> String {
        match self {
            Action::Keys(keys) => keys.clone(),
            Action::Media(usage) => MEDIA.iter().find(|(.., u)| u == usage).map_or_else(
                || format!("Media {usage:#x}"),
                |(_, name, _)| (*name).into(),
            ),
            Action::Macro(id) => macros
                .iter()
                .find(|m| m.id == *id)
                .map_or_else(|| "Missing macro".into(), |m| m.name.clone()),
            _ => BUILT_IN
                .iter()
                .find(|(.., a)| a == self)
                .map_or_else(String::new, |(_, name, _)| (*name).into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    Times(u16),
    WhileHeld,
    /// Until the button is pressed again.
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Macro {
    pub id: u32,
    pub name: String,
    /// See `keys::parse_macro`.
    pub steps: String,
    pub repeat: Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wheel {
    Scroll,
    Volume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightMode {
    /// The colour of the DPI stage, timed by `seconds`.
    Fixed,
    /// One colour of `cycle` after another.
    Cyclic,
    /// The colour of the DPI stage.
    Static,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub mode: LightMode,
    /// Which colours of `CYCLE` take part.
    pub cycle: [bool; 7],
    pub seconds: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub enabled: bool,
    /// Position in `protocol::DPI`.
    pub dpi: usize,
    /// The mouse keeps the upper four bits of each component.
    pub color: Rgb,
}

impl Stage {
    /// In dots per inch.
    pub fn resolution(&self) -> u16 {
        DPI.get(self.dpi).map_or(0, |(dpi, _)| *dpi)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// In the order of `BUTTONS`.
    pub buttons: [Action; 6],
    pub wheel: Wheel,
    pub stages: [Stage; STAGES],
    /// Stage in use after applying.
    pub stage: usize,
    pub light: Light,
    /// Pause between the clicks of `Action::Fire`.
    pub fire_ms: u16,
}

impl Profile {
    /// The vendor program's defaults.
    pub fn new(name: impl Into<String>) -> Self {
        let stage = |dpi, color| Stage {
            enabled: true,
            dpi,
            color,
        };
        Self {
            name: name.into(),
            buttons: [
                Action::Left,
                Action::Middle,
                Action::Right,
                Action::Forward,
                Action::Back,
                Action::DpiLoop,
            ],
            wheel: Wheel::Scroll,
            stages: [
                stage(4, [0xFF, 0xFF, 0x00]),
                stage(5, [0x00, 0x00, 0xFF]),
                stage(7, [0xFF, 0x00, 0xFF]),
                stage(9, [0x00, 0xFF, 0x00]),
                stage(10, [0xFF, 0x00, 0x00]),
                stage(11, [0xFF, 0xFF, 0xFF]),
            ],
            stage: 1,
            light: Light {
                mode: LightMode::Cyclic,
                cycle: [true; 7],
                seconds: 4,
            },
            fire_ms: 50,
        }
    }

    /// Brings values from hand-edited files into range.
    pub fn sanitize(&mut self) {
        for stage in &mut self.stages {
            stage.dpi = stage.dpi.min(DPI.len() - 1);
        }
        self.stage = self.stage.min(STAGES - 1);
        if let Some(stage) = self.stages.get_mut(self.stage) {
            stage.enabled = true;
        }
        self.light.seconds = self.light.seconds.clamp(*SECONDS.start(), *SECONDS.end());
        if !self.light.cycle.contains(&true) {
            self.light.cycle = [true; 7];
        }
        self.fire_ms = self.fire_ms.clamp(*FIRE_MS.start(), *FIRE_MS.end());
    }

    /// Refuses what would leave the user without a usable mouse or a working button.
    pub fn check(&self, macros: &[Macro]) -> Result<()> {
        ensure!(
            self.buttons.contains(&Action::Left),
            "one of the buttons has to be the left click"
        );
        for (action, button) in self.buttons.iter().zip(BUTTONS) {
            let checked = match action {
                Action::Keys(keys) => parse_chord(keys).map(drop),
                Action::Macro(id) => match macros.iter().find(|m| m.id == *id) {
                    Some(m) => parse_macro(&m.steps).map(drop),
                    None => Err(anyhow::anyhow!("its macro was deleted")),
                },
                _ => Ok(()),
            };
            checked.map_err(|e| anyhow::anyhow!("button \"{button}\": {e}"))?;
        }
        Ok(())
    }

    pub fn needs_service(&self) -> bool {
        self.buttons.iter().any(Action::is_software)
    }
}

/// The configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub active: usize,
    pub profiles: NonEmpty<Profile>,
    pub macros: Vec<Macro>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            active: 0,
            profiles: NonEmpty::new(Profile::new("Profile 1")),
            macros: Vec::new(),
        }
    }
}

impl Config {
    pub fn sanitize(&mut self) {
        self.active = self.active.min(self.profiles.last_index());
        self.profiles.iter_mut().for_each(Profile::sanitize);
    }

    pub fn profile(&self) -> &Profile {
        self.profiles.get_or_first(self.active)
    }

    pub fn profile_mut(&mut self) -> &mut Profile {
        self.profiles.get_or_first_mut(self.active)
    }

    pub fn next_macro_id(&self) -> u32 {
        let unused = |id: &u32| self.macros.iter().all(|m| m.id != *id);
        (1..=u32::MAX).find(unused).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_left_click_is_required() {
        let mut profile = Profile::new("t");
        assert!(profile.check(&[]).is_ok());
        profile.buttons[0] = Action::Off;
        assert!(profile.check(&[]).is_err());
        profile.buttons[3] = Action::Left;
        assert!(profile.check(&[]).is_ok());
    }

    #[test]
    fn broken_software_actions_are_refused() {
        let mut profile = Profile::new("t");
        profile.buttons[3] = Action::Keys("ctrl+nope".into());
        assert!(profile.check(&[]).is_err());
        profile.buttons[3] = Action::Macro(1);
        assert!(profile.check(&[]).is_err());
    }

    #[test]
    fn sanitize_repairs_out_of_range_values() {
        let mut config = Config::default();
        let profile = config.profile_mut();
        profile.stages[0].dpi = 99;
        profile.stage = 9;
        profile.stages[5].enabled = false;
        profile.light.seconds = 0;
        profile.light.cycle = [false; 7];
        profile.fire_ms = 0;
        config.active = 4;
        config.sanitize();
        let profile = config.profile();
        assert_eq!(profile.stages[0].dpi, DPI.len() - 1);
        assert!(profile.stage == 5 && profile.stages[5].enabled);
        assert_eq!((profile.light.seconds, profile.fire_ms), (1, 8));
        assert_eq!(profile.light.cycle, [true; 7]);
    }

    #[test]
    fn config_survives_json() {
        let mut config = Config::default();
        config.profile_mut().buttons[4] = Action::Keys("ctrl+c".into());
        let text = serde_json::to_vec(&config).unwrap();
        assert_eq!(serde_json::from_slice::<Config>(&text).unwrap(), config);
    }
}
