//! Wire format of Redragon keyboards with a Sinowealth controller, reverse
//! engineered from the K614-RGB's `KeyboardDrv.exe` 1.6.6. See `docs/PROTOCOL.md` for the full description.
//!
//! Everything here is pure: it turns the model into bytes and back.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail, ensure};
use common::bytes::{get, put};

use crate::{
    boards::{Board, EffectKind, KeyDef},
    keycodes::{LIGHT, MEDIA, MOUSE},
    model::*,
};

pub const REPORT_COMMAND: u8 = 0x05;
pub const REPORT_DATA: u8 = 0x06;
pub const REPORT_MUSIC: u8 = 0x08;
pub const COMMAND_LEN: usize = 6;
pub const DATA_LEN: usize = 0x408;
pub const MUSIC_LEN: usize = 0x17E;
/// Offset of the payload inside a data report.
pub const PAYLOAD: usize = 8;
pub const PAGE: usize = 0x400;

/// Asks for the signature that tells models with the same USB id apart.
const CMD_IDENTIFY: u8 = 0x81;
pub const IDENTIFY_REPLY_LEN: usize = 8;

pub const READ_FLAG: u8 = 0x80;
pub const CMD_PROFILE: u8 = 0x03;
pub const CMD_KEYS: u8 = 0x04;
pub const CMD_MACRO: u8 = 0x05;
pub const CMD_PALETTE: u8 = 0x08;
pub const CMD_KEY_COLORS: u8 = 0x09;

pub const ADDR_PROFILE: u8 = 0xB6;
pub const ADDR_PALETTE: u8 = 0xB8;
pub const ADDR_KEY_COLORS: [u8; 2] = [0xBC, 0xC0];
pub const ADDR_KEYS: u8 = 0xD4;
pub const ADDR_MACRO: [u8; 4] = [0xDC, 0xE0, 0xE4, 0xE8];

pub const PROFILE_LEN: usize = 0x88;
/// Colours per plane in a custom group.
const PLANE: usize = 0x7E;
const MATRIX_SLOTS: usize = 0x84;
const FN_TABLE: usize = 0x210;
const FN_SLOTS: usize = 0x30;

pub const MACRO_SIZE: usize = 0x80;
const SLOTS_PER_PAGE: usize = PAGE / MACRO_SIZE;
pub const MACRO_SLOTS: usize = SLOTS_PER_PAGE * ADDR_MACRO.len();

// ---------------------------------------------------------------- framing

pub fn command_report(cmd: u8, addr: u8) -> [u8; COMMAND_LEN] {
    [REPORT_COMMAND, cmd, addr, 0, 0, 0]
}

pub fn identify_report() -> [u8; COMMAND_LEN] {
    command_report(CMD_IDENTIFY, 0)
}

pub fn parse_signature(reply: &[u8]) -> Option<[u8; 6]> {
    match reply {
        [REPORT_COMMAND, 1, signature @ ..] => signature.try_into().ok(),
        _ => None,
    }
}

pub fn data_report(cmd: u8, addr: u8, payload: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        payload.len() <= PAGE,
        "{} bytes do not fit in a report",
        payload.len()
    );
    // The driver sets the page-size byte for every block except the profile.
    let size = if cmd == CMD_PROFILE { 0 } else { 0x40 };
    let mut report = vec![REPORT_DATA, cmd, addr, 0, size, 0, 0, 0];
    report.extend(payload);
    report.resize(DATA_LEN, 0);
    Ok(report)
}

pub fn parse_data_report(report: &[u8], cmd: u8, len: usize) -> Result<Vec<u8>> {
    let payload = report
        .get(PAYLOAD..PAYLOAD + len)
        .with_context(|| format!("short reply: {} bytes", report.len()))?;
    ensure!(
        report.starts_with(&[REPORT_DATA, cmd | READ_FLAG]),
        "unexpected reply header {:02x?}",
        report.get(..PAYLOAD).unwrap_or_default()
    );
    Ok(payload.to_vec())
}

// ---------------------------------------------------------------- profile

const P_CUSTOM: usize = 12;
const P_EFFECT: usize = 13;
const P_GROUP: usize = P_EFFECT + 1;
const P_MODES: usize = 30;
const P_MAGIC: usize = 70;
const GROUP_BASE: u8 = 0x20;
const COLOR_RANDOM: u8 = 7;
/// Built-in effects that fit before the magic.
pub const EFFECT_SLOTS: usize = (P_MAGIC - P_MODES) / 2;

/// Merges `light` into a profile block previously read from the keyboard, so
/// that fields we do not know about survive.
pub fn encode_profile(board: &Board, block: &mut [u8], light: &Lighting) -> Result<()> {
    let effect = board.effects.get(light.mode).context("unknown effect")?;
    ensure!(light.group < GROUP_COUNT, "unknown custom layout");
    put(block, 0, &[0])?;
    put(
        block,
        P_CUSTOM,
        &[u8::from(effect.kind == EffectKind::Custom)],
    )?;
    put(block, P_EFFECT, &[effect.hw])?;
    put(block, P_GROUP, &[GROUP_BASE + light.group as u8])?;
    put(block, 28, &[0xFF, 0xFF])?;
    for (i, mode) in light.modes.iter().enumerate().take(EFFECT_SLOTS) {
        if board.kind(i) != EffectKind::BuiltIn {
            continue; // has no settings
        }
        let color = if mode.random {
            COLOR_RANDOM
        } else {
            mode.color & 0x0F
        };
        let levels = mode.speed.saturating_add(1) << 4 | (mode.brightness & 0x0F);
        put(block, P_MODES + 2 * i, &[color, levels])?;
    }
    put(block, P_MAGIC, &[0x5A, 0xA5])
}

/// Reads mode, speed, brightness and colour slot. Palettes and per-key colours
/// are write-only in the original driver, so those keep their values.
pub fn decode_profile(board: &Board, block: &[u8], light: &mut Lighting) {
    if block.len() < P_MAGIC + 2 {
        return;
    }
    let Ok([effect, group]) = get(block, P_EFFECT) else {
        return;
    };
    let shown = board.effects.iter().position(|e| e.hw == effect);
    light.mode = shown.unwrap_or(light.mode);
    let group = group.wrapping_sub(GROUP_BASE);
    if usize::from(group) < GROUP_COUNT {
        light.group = group.into();
    }
    // The Windows driver stamps 5A A5 at P_MAGIC, but a keyboard it has never
    // written to has valid settings without the stamp, so do not require it.
    for (i, mode) in light.modes.iter_mut().enumerate() {
        if board.kind(i) != EffectKind::BuiltIn {
            continue;
        }
        let Ok([color, levels]) = get(block, P_MODES + 2 * i) else {
            continue;
        };
        if [color, levels] == [0xFF, 0xFF] {
            continue; // never set
        }
        let color = color & 0x0F;
        mode.random = color == COLOR_RANDOM;
        if color < COLOR_RANDOM {
            mode.color = color;
        }
        mode.speed = (levels >> 4).clamp(1, SPEED_LEVELS) - 1;
        // Some effects leave the factory with brightness 0, which looks broken.
        if levels & 0x0F != 0 {
            mode.brightness = (levels & 0x0F).min(MAX_BRIGHTNESS);
        }
    }
}

/// Seven RGB colours per mode; entry 0 belongs to effect 0 (off).
pub fn encode_palette(light: &Lighting) -> Vec<u8> {
    let mut out = vec![0; PALETTE_SIZE * 3];
    for mode in &light.modes {
        out.extend(mode.palette.iter().flatten());
    }
    out
}

/// Five groups of three 126-byte planes in B, G, R order, split in two pages.
pub fn encode_key_colors(board: &Board, light: &Lighting) -> Result<[Vec<u8>; 2]> {
    let mut out = vec![0; 2 * PAGE];
    for (g, group) in light.groups.iter().enumerate().take(GROUP_COUNT) {
        for (key, [r, gr, b]) in board.keys.iter().zip(group) {
            let base = g * 3 * PLANE + key.led;
            for (plane, value) in [b, gr, r].into_iter().enumerate() {
                put(&mut out, base + plane * PLANE, &[*value])?;
            }
        }
    }
    let (first, second) = out.split_at_checked(PAGE).context("too few pages")?;
    Ok([first.to_vec(), second.to_vec()])
}

/// Direct per-key colours for the volatile music stream (R, G, B by matrix slot).
pub fn music_report(board: &Board, colors: &[Rgb]) -> Result<Vec<u8>> {
    let mut report = vec![0; MUSIC_LEN];
    put(&mut report, 0, &[REPORT_MUSIC, 0x0A, 0x7A, 0x01])?;
    for (key, color) in board.keys.iter().zip(colors) {
        put(&mut report, 4 + key.matrix * 3, color)?;
    }
    Ok(report)
}

// ---------------------------------------------------------------- keys

fn encode_key(mods: u8, hid: u8) -> u32 {
    if hid == 0 && mods.count_ones() == 1 {
        // A lone modifier has its own encoding.
        (0xE0 + mods.trailing_zeros()) << 24 | 0x06
    } else {
        u32::from(hid) << 24 | u32::from(mods) << 16
    }
}

pub fn default_code(key: &KeyDef) -> u32 {
    match key.hid {
        0xE0..=0xE7 => encode_key(1 << (key.hid - 0xE0), 0),
        hid => encode_key(0, hid),
    }
}

/// `macros` maps macro ids to `(slot, repeat)`.
fn encode_action(action: &Action, macros: &BTreeMap<u32, (usize, Repeat)>) -> Result<u32> {
    Ok(match action {
        Action::Disabled => 0,
        Action::Key { mods, hid } => match hid {
            0xE0..=0xE7 => encode_key(mods | 1 << (hid - 0xE0), 0),
            _ => encode_key(*mods, *hid),
        },
        // Usage is stored big endian in bytes 2..4.
        Action::Media(usage) => u32::from(usage.swap_bytes()) << 16 | 0x04,
        Action::Mouse(button) => 0x0700_0000 | u32::from(*button),
        Action::Macro(id) => {
            let Some((slot, repeat)) = macros.get(id) else {
                bail!("macro {id} does not exist");
            };
            let mode = match repeat {
                Repeat::Times(_) => 1,
                Repeat::UntilAnyKey => 2,
                Repeat::UntilRelease => 4,
            };
            (*slot as u32) << 24 | mode << 16 | 0x10
        }
        Action::Light(code) | Action::Raw(code) => *code,
    })
}

/// The bytes of a profile block this program sets; the rest is the firmware's.
/// `None` if the block is too short.
pub fn profile_settings(block: &[u8]) -> Option<(&[u8], &[u8])> {
    Some((
        block.get(P_CUSTOM..=P_GROUP)?,
        block.get(P_MODES..P_MAGIC + 2)?,
    ))
}

fn decode_action(code: u32) -> Action {
    let bytes = code.to_le_bytes();
    let media = u16::from_be_bytes([bytes[2], bytes[3]]);
    match bytes {
        [0, 0, 0, 0] => Action::Disabled,
        [0, 0, mods, hid] => Action::Key { mods, hid },
        [6, 0, 0, hid @ 0xE0..=0xE7] => Action::Key { mods: 0, hid },
        [4, 0, ..] if MEDIA.iter().any(|(usage, _)| *usage == media) => Action::Media(media),
        [button, 0, 0, 7] if MOUSE.iter().any(|(b, _)| *b == button) => Action::Mouse(button),
        _ if LIGHT.iter().any(|(c, _)| *c == code) => Action::Light(code),
        _ => Action::Raw(code),
    }
}

/// Byte offset of a key's entry. A matrix entry of type 2 is an indirection:
/// the real function lives in the Fn table, at the index in byte 3.
fn key_offset(matrix: &[u8], key: &KeyDef) -> Option<usize> {
    let at = key.matrix * 4;
    let [kind, _, _, index] = get(matrix, at).ok()?;
    if kind != 2 {
        return Some(at);
    }
    let index = usize::from(index);
    (index < FN_SLOTS).then_some(FN_TABLE + index * 4)
}

/// Slot of a macro found on the device, whose contents are unknown to us.
pub fn stored_macro_slot(action: &Action) -> Option<usize> {
    match action {
        Action::Raw(code) if code & 0xFF == 0x10 => {
            Some((code >> 24) as usize).filter(|slot| *slot < MACRO_SLOTS)
        }
        _ => None,
    }
}

fn assigned_macros(keys: &BTreeMap<usize, Action>) -> Vec<u32> {
    let mut ids = Vec::new();
    for action in keys.values() {
        if let Action::Macro(id) = action
            && !ids.contains(id)
        {
            ids.push(*id);
        }
    }
    ids
}

/// Writes key functions into a matrix previously read from the keyboard and
/// returns the `(address, contents)` of the macro pages to write. The Fn key and
/// Fn combinations are left alone, and so are pages holding macros that were
/// already on the keyboard and are still assigned, because we cannot read them.
pub fn encode_keys(
    board: &Board,
    matrix: &mut [u8],
    keys: &BTreeMap<usize, Action>,
    macros: &[Macro],
) -> Result<Vec<(u8, Vec<u8>)>> {
    ensure!(matrix.len() == PAGE, "bad key matrix size");
    let ids = assigned_macros(keys);
    let stored = keys.values().filter_map(stored_macro_slot);
    let taken: BTreeSet<usize> = stored.map(|slot| slot / SLOTS_PER_PAGE).collect();
    let free: Vec<usize> = (0..MACRO_SLOTS)
        .filter(|slot| !taken.contains(&(slot / SLOTS_PER_PAGE)))
        .collect();
    ensure!(
        ids.len() <= free.len(),
        "too many macros assigned: {} of {}",
        ids.len(),
        free.len()
    );
    let mut slots = BTreeMap::new();
    let mut pages: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    for (slot, id) in free.into_iter().zip(&ids) {
        let Some(mac) = macros.iter().find(|m| m.id == *id) else {
            bail!("a key uses a macro that no longer exists");
        };
        let page = pages
            .entry(slot / SLOTS_PER_PAGE)
            .or_insert_with(|| vec![0; PAGE]);
        put(
            page,
            slot % SLOTS_PER_PAGE * MACRO_SIZE,
            &encode_macro(mac)?,
        )?;
        slots.insert(*id, (slot, mac.repeat));
    }

    for key in board.keys.iter().filter(|k| !k.is_fn()) {
        let code = match keys.get(&key.index) {
            Some(action) => encode_action(action, &slots)?,
            None => default_code(key),
        };
        if let Some(at) = key_offset(matrix, key) {
            put(matrix, at, &code.to_le_bytes())?;
        }
    }

    let pages = pages.into_iter().map(|(page, data)| {
        let addr = ADDR_MACRO.get(page).context("no such macro page")?;
        Ok((*addr, data))
    });
    pages.collect()
}

/// Lists the keys whose function on the device differs from the factory one.
pub fn decode_keys(board: &Board, matrix: &[u8]) -> BTreeMap<usize, Action> {
    let mut keys = BTreeMap::new();
    if matrix.len() < FN_TABLE + FN_SLOTS * 4 {
        return keys;
    }
    for key in board.keys.iter().filter(|k| !k.is_fn()) {
        let entry = key_offset(matrix, key).and_then(|at| get(matrix, at).ok());
        let Some(code) = entry.map(u32::from_le_bytes) else {
            continue;
        };
        if code != default_code(key) {
            keys.insert(key.index, decode_action(code));
        }
    }
    keys
}

#[expect(clippy::disallowed_macros, reason = "checked when compiling")]
const _: () = assert!(MATRIX_SLOTS * 4 == FN_TABLE);

// ---------------------------------------------------------------- macros

/// Bytes one event takes on the device: long pauses need an extra 4-byte record.
fn event_size(event: &MacroEvent) -> usize {
    if event.delay_ms > 0x7F { 6 } else { 2 }
}

pub fn macro_size(mac: &Macro) -> usize {
    2 + mac.events.iter().map(event_size).sum::<usize>()
}

/// Longest pause offered. The format allows more (a 16-bit count of 100 ms).
pub const MAX_DELAY_MS: u32 = 60_000;
/// Usable bytes per slot: the last record stays zero so the list is terminated.
pub const MACRO_CAPACITY: usize = MACRO_SIZE - 2;

pub fn encode_macro(mac: &Macro) -> Result<[u8; MACRO_SIZE]> {
    ensure!(!mac.events.is_empty(), "macro \"{}\" is empty", mac.name);
    ensure!(
        macro_size(mac) <= MACRO_CAPACITY,
        "macro \"{}\" is too long: {} of {MACRO_CAPACITY} bytes",
        mac.name,
        macro_size(mac)
    );
    let mut out = [0; MACRO_SIZE];
    let count = match mac.repeat {
        Repeat::Times(n) => n.max(1),
        _ => 1,
    };
    put(&mut out, 0, &count.to_be_bytes())?;
    let mut at = 2;
    for event in &mac.events {
        let flag = if event.down { 0 } else { 0x80 };
        let delay = event.delay_ms.min(MAX_DELAY_MS);
        if delay <= 0x7F {
            put(&mut out, at, &[flag | delay.max(3) as u8, event.hid])?;
            at += 2;
        } else {
            let [hi, lo] = ((delay / 100) as u16).to_be_bytes();
            let first = flag | (delay % 100).max(3) as u8;
            put(&mut out, at, &[first, event.hid, 0, 3, hi, lo])?;
            at += 6;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boards::BOARDS;

    fn board() -> &'static Board {
        BOARDS[0]
    }

    fn key(label: &str) -> &'static KeyDef {
        board().keys.iter().find(|k| k.label == label).unwrap()
    }

    fn factory_matrix() -> Vec<u8> {
        let mut matrix = vec![0; PAGE];
        encode_keys(board(), &mut matrix, &BTreeMap::new(), &[]).unwrap();
        matrix
    }

    fn mac(id: u32, repeat: Repeat, events: Vec<MacroEvent>) -> Macro {
        Macro {
            id,
            name: format!("m{id}"),
            repeat,
            events,
        }
    }

    fn ev(hid: u8, down: bool, delay_ms: u32) -> MacroEvent {
        MacroEvent {
            hid,
            down,
            delay_ms,
        }
    }

    #[test]
    fn signature_reply() {
        // As read from a K614-RGB.
        let reply = [5, 1, 0x46, 0x52, 0x38, 0x35, 0x34, 0x36];
        assert_eq!(parse_signature(&reply), Some(board().signature));
        assert_eq!(parse_signature(&[0; 8]), None);
    }

    #[test]
    fn data_report_framing() {
        let report = data_report(CMD_KEYS, ADDR_KEYS, &[0xAA; PAGE]).unwrap();
        assert_eq!(report.len(), 1032);
        assert_eq!(&report[..9], &[6, 4, 0xD4, 0, 0x40, 0, 0, 0, 0xAA]);
        let report = data_report(CMD_PROFILE, ADDR_PROFILE, &[1]).unwrap();
        assert_eq!(&report[..9], &[6, 3, 0xB6, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn reply_with_wrong_command_is_rejected() {
        let mut reply = vec![0; DATA_LEN];
        reply[0] = 6;
        reply[1] = 0x83;
        assert!(parse_data_report(&reply, CMD_PROFILE, PROFILE_LEN).is_ok());
        assert!(parse_data_report(&reply, CMD_KEYS, PAGE).is_err());
        assert!(parse_data_report(&reply[..20], CMD_PROFILE, PROFILE_LEN).is_err());
    }

    #[test]
    fn profile_round_trip_preserves_unknown_bytes() {
        let mut light = Lighting {
            mode: 0,
            group: 3,
            ..Lighting::new(board())
        };
        light.modes[0].random = false;
        light.modes[0].color = 4;
        light.modes[0].brightness = 1;
        light.modes[7].speed = 0;
        let mut block = vec![0x77; PROFILE_LEN];
        encode_profile(board(), &mut block, &light).unwrap();
        assert_eq!(block[P_EFFECT], 1);
        assert_eq!(block[P_GROUP], 0x23);
        assert_eq!(&block[30..32], &[4, 0x31]);
        assert_eq!(&block[70..72], &[0x5A, 0xA5]);
        assert_eq!(block[5], 0x77);
        assert_eq!(block[100], 0x77);

        let mut decoded = Lighting::new(board());
        decode_profile(board(), &block, &mut decoded);
        assert_eq!(decoded, light);
    }

    /// Start of the profile block read from a K614 in its factory state.
    #[rustfmt::skip]
    const FACTORY_PROFILE: [u8; 72] = [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x5A, 0xA5, 0x03, 0x03, 0x00, 0x00,
        0x00, 0x0B, 0x20, 0x01, 0x00, 0x00, 0x00, 0x00, 0x55, 0x55, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x44, 0x07, 0x44, 0x07, 0x44,
        0x07, 0x44, 0x00, 0x40, 0x07, 0x44, 0x07, 0x44, 0x07, 0x44, 0x00, 0x44,
        0x00, 0x04, 0x07, 0x44, 0x00, 0x44, 0x07, 0x44, 0x07, 0x44, 0x07, 0x04,
        0xFF, 0xFF, 0x07, 0x44, 0x07, 0x44, 0x07, 0x44, 0x07, 0x44, 0x07, 0x44,
    ];

    #[test]
    fn factory_profile_is_understood() {
        let mut light = Lighting::new(board());
        decode_profile(board(), &FACTORY_PROFILE, &mut light);
        assert_eq!((light.mode, light.group), (10, 0));
        let neon = &light.modes[10];
        assert_eq!((neon.speed, neon.brightness, neon.random), (3, 4, true));
        // Raindrops is stored with brightness 0, but must not come out dark.
        assert_eq!(light.modes[4].brightness, 3);
        // Static has a fixed colour; effect 16 is unset and keeps its defaults.
        assert!(!light.modes[0].random);
        assert_eq!(light.modes[15], ModeSettings::default());
    }

    #[test]
    fn custom_and_off_modes() {
        let mut block = vec![0; PROFILE_LEN];
        let mut light = Lighting {
            mode: board().first(EffectKind::Custom),
            ..Lighting::new(board())
        };
        encode_profile(board(), &mut block, &light).unwrap();
        assert_eq!((block[P_CUSTOM], block[P_EFFECT]), (1, 21));
        light.mode = board().first(EffectKind::Off);
        encode_profile(board(), &mut block, &light).unwrap();
        assert_eq!((block[P_CUSTOM], block[P_EFFECT]), (0, 0));
        decode_profile(board(), &block, &mut light);
        assert_eq!(light.mode, board().first(EffectKind::Off));
    }

    #[test]
    fn key_colors_use_bgr_planes_across_pages() {
        let mut light = Lighting::new(board());
        for group in &mut light.groups {
            group.fill([0, 0, 0]);
        }
        let esc = key("Esc");
        light.groups[0][esc.index] = [1, 2, 3];
        light.groups[4][esc.index] = [4, 5, 6];
        let [a, b] = encode_key_colors(board(), &light).unwrap();
        assert_eq!((a[21], a[21 + 126], a[21 + 252]), (3, 2, 1));
        let last = 4 * 378 + 21 - PAGE;
        assert_eq!((b[last], b[last + 126], b[last + 252]), (6, 5, 4));
    }

    #[test]
    fn palette_starts_with_a_blank_entry() {
        let palette = encode_palette(&Lighting::new(board()));
        assert_eq!(palette.len(), 23 * 21);
        assert!(palette[..21].iter().all(|b| *b == 0));
        assert_eq!(&palette[21..24], &[0xFF, 0, 0]);
        assert!(palette.len() <= PAGE);
    }

    #[test]
    fn known_key_codes_match_the_driver() {
        let none = BTreeMap::new();
        let code = |a| encode_action(&a, &none).unwrap();
        assert_eq!(code(Action::Key { mods: 0, hid: 4 }), 0x0400_0000);
        assert_eq!(code(Action::Key { mods: 1, hid: 6 }), 0x0601_0000);
        assert_eq!(code(Action::Key { mods: 0, hid: 0xE0 }), 0xE000_0006);
        assert_eq!(code(Action::Media(0x00E9)), 0xE900_0004);
        assert_eq!(code(Action::Media(0x0183)), 0x8301_0004);
        assert_eq!(code(Action::Mouse(0xF1)), 0x0700_00F1);
        assert_eq!(default_code(key("Win")), 0xE300_0006);
    }

    #[test]
    fn actions_survive_a_trip_through_the_matrix() {
        let actions = [
            Action::Disabled,
            Action::Key { mods: 5, hid: 0x4C },
            Action::Key { mods: 0, hid: 0xE4 },
            Action::Media(0x0192),
            Action::Mouse(0xF4),
            Action::Light(0x0B00_0300),
            Action::Raw(0x1234_5678),
        ];
        let keys: BTreeMap<_, _> = actions.into_iter().enumerate().collect();
        let mut matrix = factory_matrix();
        assert!(decode_keys(board(), &matrix).is_empty());
        encode_keys(board(), &mut matrix, &keys, &[]).unwrap();
        assert_eq!(decode_keys(board(), &matrix), keys);
    }

    #[test]
    fn fn_key_and_fn_tables_are_untouched() {
        let mut matrix = vec![0xEE; PAGE];
        encode_keys(board(), &mut matrix, &BTreeMap::new(), &[]).unwrap();
        let fn_at = key("Fn").matrix * 4;
        assert_eq!(&matrix[fn_at..fn_at + 4], &[0xEE; 4]);
        assert!(matrix[FN_TABLE..].iter().all(|b| *b == 0xEE));
    }

    #[test]
    fn indirect_entries_go_to_the_fn_table() {
        let mut matrix = factory_matrix();
        let q = key("Q");
        matrix[q.matrix * 4..][..4].copy_from_slice(&[2, 0, 0, 5]);
        let keys = BTreeMap::from([(q.index, Action::Media(0x00E9))]);
        encode_keys(board(), &mut matrix, &keys, &[]).unwrap();
        assert_eq!(&matrix[q.matrix * 4..][..4], &[2, 0, 0, 5]);
        assert_eq!(&matrix[FN_TABLE + 20..][..4], &[4, 0, 0, 0xE9]);
        assert_eq!(decode_keys(board(), &matrix), keys);
    }

    #[test]
    fn macro_encoding() {
        let m = mac(
            1,
            Repeat::Times(0x0102),
            vec![ev(4, true, 0), ev(4, false, 50), ev(5, true, 1234)],
        );
        let bytes = encode_macro(&m).unwrap();
        assert_eq!(
            &bytes[..13],
            &[1, 2, 0x03, 4, 0x80 | 50, 4, 34, 5, 0, 3, 0, 12, 0]
        );
        assert_eq!(macro_size(&m), 12);
    }

    #[test]
    fn oversized_and_empty_macros_are_refused() {
        assert!(encode_macro(&mac(1, Repeat::Times(1), vec![])).is_err());
        let fits = mac(1, Repeat::Times(1), vec![ev(4, true, 10); 62]);
        assert!(encode_macro(&fits).is_ok());
        let over = mac(1, Repeat::Times(1), vec![ev(4, true, 10); 63]);
        assert!(encode_macro(&over).is_err());
    }

    #[test]
    fn macros_are_packed_and_shared_between_keys() {
        let events = vec![ev(4, true, 10), ev(4, false, 10)];
        let macros: Vec<_> = (1..=9)
            .map(|id| mac(id, Repeat::UntilRelease, events.clone()))
            .collect();
        let mut keys: BTreeMap<_, _> = (0..9).map(|i| (i, Action::Macro(i as u32 + 1))).collect();
        keys.insert(20, Action::Macro(9));
        let mut matrix = factory_matrix();
        let pages = encode_keys(board(), &mut matrix, &keys, &macros).unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!((pages[0].0, pages[1].0), (0xDC, 0xE0));
        assert_eq!(&pages[1].1[..4], &[0, 1, 10, 4]);
        assert_eq!(&matrix[board().keys[8].matrix * 4..][..4], &[0x10, 0, 4, 8]);
        assert_eq!(
            &matrix[board().keys[20].matrix * 4..][..4],
            &[0x10, 0, 4, 8]
        );

        keys.insert(21, Action::Macro(99));
        assert!(encode_keys(board(), &mut matrix, &keys, &macros).is_err());
    }

    #[test]
    fn macros_already_on_the_keyboard_keep_their_page() {
        let macros = [mac(1, Repeat::Times(1), vec![ev(4, true, 10)])];
        let keys = BTreeMap::from([(0, Action::Raw(0x0301_0010)), (1, Action::Macro(1))]);
        let mut matrix = factory_matrix();
        let pages = encode_keys(board(), &mut matrix, &keys, &macros).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].0, 0xE0);
        assert_eq!(&matrix[board().keys[1].matrix * 4..][..4], &[0x10, 0, 1, 8]);
    }

    #[test]
    fn music_frame() {
        let mut colors = vec![[0; 3]; board().keys.len()];
        colors[0] = [9, 8, 7];
        let report = music_report(board(), &colors).unwrap();
        assert_eq!(report.len(), 382);
        assert_eq!(&report[..4], &[8, 0x0A, 0x7A, 1]);
        assert_eq!(&report[7..10], &[9, 8, 7]);
    }
}
