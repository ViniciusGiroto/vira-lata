//! Bytes on the wire; see `docs/PROTOCOL.md`.

use anyhow::{Context, Result};

use crate::{
    keys::LEFT_CLICK,
    model::{Action, LightMode, Profile, Rgb, Wheel},
};

pub const VID: u16 = 0x18F8;
pub const PID: u16 = 0x0FC0;

/// Feature report for every command.
pub const REPORT_COMMAND: u8 = 7;
/// Input report about buttons without a function of their own.
pub const REPORT_BUTTON: u8 = 6;

pub type Report = [u8; 8];

const CMD_DPI: u8 = 0x09;
const CMD_BUTTON: u8 = 0x10;
const CMD_WHEEL: u8 = 0x11;
const CMD_FIRE: u8 = 0x12;
const CMD_LIGHT: u8 = 0x13;
const CMD_COLOR: u8 = 0x14;
const CMD_KEYS: u8 = 0x15;
const CMD_CLICKS: u8 = 0x16;
const CMD_MEDIA: u8 = 0x17;

/// The mouse's numbers for the buttons, in the order of `model::BUTTONS`.
const BUTTON_IDS: [u8; 6] = [1, 2, 3, 5, 4, 8];

/// Resolutions and the numbers the mouse knows them by.
pub const DPI: [(u16, u8); 12] = [
    (200, 1),
    (400, 2),
    (600, 3),
    (800, 4),
    (1000, 5),
    (1200, 6),
    (1600, 7),
    (2000, 9),
    (2400, 11),
    (3200, 13),
    (4000, 14),
    (4800, 15),
];

fn command<const N: usize>(cmd: u8, data: [u8; N]) -> Report {
    #[expect(clippy::disallowed_macros, reason = "checked when compiling")]
    const {
        assert!(N <= 6, "a report has room for six bytes");
    }
    let mut report = [REPORT_COMMAND, cmd, 0, 0, 0, 0, 0, 0];
    for (to, from) in report.iter_mut().skip(2).zip(data) {
        *to = from;
    }
    report
}

fn function(action: &Action) -> u8 {
    match action {
        // The mouse only reports the press, and the computer does the rest.
        Action::Keys(_) | Action::Media(_) | Action::Macro(_) => 0,
        Action::Left => 1,
        Action::Middle => 2,
        Action::Right => 3,
        Action::Back => 4,
        Action::Forward => 5,
        Action::DpiLoop => 6,
        Action::ShowDesktop => 7,
        Action::DoubleClick => 8,
        Action::Fire => 9,
        Action::Off => 10,
        Action::DpiUp => 11,
        Action::DpiDown => 12,
    }
}

fn bits(flags: impl IntoIterator<Item = bool>) -> u8 {
    let flags = flags.into_iter().enumerate();
    flags.fold(0, |mask, (i, on)| mask | u8::from(on) << i)
}

fn stage_color(stage: u8, color: Rgb) -> Report {
    // Four bits each, and 0 is the brightest.
    let [r, g, b] = color.map(|c| 15 - (c >> 4));
    command(CMD_COLOR, [stage << 5 | g, r << 4 | b])
}

/// Commands that write only the colours of the stages, and leave the resolutions and
/// the stage in use alone.
pub fn encode_colors(profile: &Profile) -> Vec<Report> {
    let stages = profile.stages.iter().enumerate();
    stages.map(|(i, s)| stage_color(i as u8, s.color)).collect()
}

/// Commands that write a whole profile, in the vendor program's order.
pub fn encode(profile: &Profile) -> Result<Vec<Report>> {
    let mut reports = Vec::new();
    for (id, action) in BUTTON_IDS.iter().zip(&profile.buttons) {
        reports.push(command(CMD_BUTTON, [*id, function(action)]));
    }
    let wheel = u8::from(profile.wheel == Wheel::Volume);
    reports.push(command(CMD_WHEEL, [wheel]));

    let light = &profile.light;
    let time = 6u8.saturating_sub(light.seconds);
    let mode = match light.mode {
        LightMode::Fixed => 0x80 | time,
        LightMode::Cyclic => 0x90 | time,
        LightMode::Static => 0x86,
        LightMode::Off => 0x87,
    };
    reports.push(command(CMD_LIGHT, [bits(light.cycle), mode]));

    let enabled = bits(profile.stages.iter().map(|s| s.enabled));
    for (i, stage) in profile.stages.iter().enumerate() {
        let i = i as u8;
        let (_, number) = DPI.get(stage.dpi).context("unknown resolution")?;
        let dpi = number << 4 | 8 | i;
        let current = 0x40 + profile.stage as u8;
        reports.push(command(CMD_DPI, [current, dpi, enabled]));
        reports.push(stage_color(i, stage.color));
    }

    let [high, low] = (profile.fire_ms / 8).to_be_bytes();
    reports.push(command(CMD_FIRE, [high, low]));
    Ok(reports)
}

/// The colour the mouse can show that is closest to `color` from below.
pub fn shown(color: Rgb) -> Rgb {
    color.map(|c| (c >> 4) * 17)
}

/// Makes the mouse hold these keys, and no others, as a keyboard.
pub fn hold_keys(keys: &[u8]) -> Report {
    let mut held = [0; 6];
    for (to, from) in held.iter_mut().zip(keys) {
        *to = *from;
    }
    command(CMD_KEYS, held)
}

/// Makes the mouse hold these buttons, given as `LEFT_CLICK` and so on.
pub fn hold_clicks(clicks: &[u8]) -> Report {
    let held = clicks.iter().fold(0, |held, click| {
        let bit = u32::from(click.saturating_sub(LEFT_CLICK));
        held | 1u8.checked_shl(bit).unwrap_or(0)
    });
    command(CMD_CLICKS, [0, !held])
}

pub fn press_media(usage: u16) -> Report {
    command(CMD_MEDIA, usage.to_be_bytes())
}

/// A press (`true`) or release from an input report, with the position of the
/// button in `model::BUTTONS`.
pub fn parse_button(report: &[u8]) -> Option<(usize, bool)> {
    let [REPORT_BUTTON, button, state, ..] = *report else {
        return None;
    };
    let id = button.checked_sub(0xF0)?;
    let index = BUTTON_IDS.iter().position(|b| *b == id)?;
    Some((index, state != 0x80))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{MIDDLE_CLICK, RIGHT_CLICK};

    /// What the code of the vendor program computes from its default settings.
    #[test]
    fn colors_alone_do_not_touch_the_resolutions() {
        let mut profile = Profile::new("t");
        profile.stages[2].color = [0xFF, 0x80, 0x00];
        let reports = encode_colors(&profile);
        assert_eq!(reports.len(), 6);
        assert!(reports.iter().all(|r| r[1] == CMD_COLOR));
        assert_eq!(reports[2], [7, 0x14, 2 << 5 | 7, 0x0F, 0, 0, 0, 0]);
        let all = encode(&profile).unwrap();
        assert!(reports.iter().all(|r| all.contains(r)));
    }

    #[test]
    fn default_profile_matches_the_vendor_program() {
        let sent = encode(&Profile::new("t")).unwrap();
        let expected: [&[u8]; 21] = [
            &[7, 0x10, 1, 1],
            &[7, 0x10, 2, 2],
            &[7, 0x10, 3, 3],
            &[7, 0x10, 5, 5],
            &[7, 0x10, 4, 4],
            &[7, 0x10, 8, 6],
            &[7, 0x11, 0],
            &[7, 0x13, 0x7F, 0x92],
            &[7, 0x09, 0x41, 0x58, 0x3F],
            &[7, 0x14, 0x00, 0x0F],
            &[7, 0x09, 0x41, 0x69, 0x3F],
            &[7, 0x14, 0x2F, 0xF0],
            &[7, 0x09, 0x41, 0x9A, 0x3F],
            &[7, 0x14, 0x4F, 0x00],
            &[7, 0x09, 0x41, 0xDB, 0x3F],
            &[7, 0x14, 0x60, 0xFF],
            &[7, 0x09, 0x41, 0xEC, 0x3F],
            &[7, 0x14, 0x8F, 0x0F],
            &[7, 0x09, 0x41, 0xFD, 0x3F],
            &[7, 0x14, 0xA0, 0x00],
            &[7, 0x12, 0, 6],
        ];
        assert_eq!(sent.len(), expected.len());
        for (sent, expected) in sent.iter().zip(expected) {
            let mut full = [0; 8];
            full[..expected.len()].copy_from_slice(expected);
            assert_eq!(*sent, full);
        }
    }

    #[test]
    fn light_modes() {
        let mut profile = Profile::new("t");
        let mut sent = |mode, seconds| {
            profile.light.mode = mode;
            profile.light.seconds = seconds;
            encode(&profile).unwrap()[7][3]
        };
        assert_eq!(sent(LightMode::Fixed, 6), 0x80);
        assert_eq!(sent(LightMode::Cyclic, 1), 0x95);
        assert_eq!(sent(LightMode::Static, 1), 0x86);
        assert_eq!(sent(LightMode::Off, 1), 0x87);
    }

    #[test]
    fn software_reports() {
        assert_eq!(hold_keys(&[0xE0, 6]), [7, 0x15, 0xE0, 6, 0, 0, 0, 0]);
        assert_eq!(hold_keys(&[4; 9])[7], 4);
        assert_eq!(hold_clicks(&[])[3], 0xFF);
        assert_eq!(hold_clicks(&[LEFT_CLICK, MIDDLE_CLICK])[3], 0xFA);
        assert_eq!(hold_clicks(&[RIGHT_CLICK])[3], 0xFD);
        assert_eq!(press_media(0x223)[1..4], [0x17, 0x02, 0x23]);
    }

    #[test]
    fn button_reports() {
        assert_eq!(parse_button(&[6, 0xF5, 0]), Some((3, true)));
        assert_eq!(parse_button(&[6, 0xF8, 0x80]), Some((5, false)));
        assert_eq!(parse_button(&[6, 0xF7, 0]), None);
        assert_eq!(parse_button(&[6, 0x05, 0]), None);
        assert_eq!(parse_button(&[3, 0xF5, 0]), None);
        assert_eq!(parse_button(&[6]), None);
    }
}
