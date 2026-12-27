//! Import and export of the Windows driver's `.mck` macro files.

use anyhow::{Context, Result, ensure};
use common::bytes::{get, put};

use crate::{
    keycodes::{hid_to_vk, vk_to_hid},
    model::{Macro, MacroEvent, Repeat},
    protocol::MAX_DELAY_MS,
};

const SIZE: usize = 0x342;
const MAGIC: u32 = 0xFAFB_88A0;
const LOOP_TYPE: usize = 0x10;
const NAME: usize = 0x14;
const NAME_CHARS: usize = 40;
const LOOP_COUNT: usize = 0x68;
const EVENTS: usize = 0x6A;
const EVENT_SIZE: usize = 8;

pub fn decode(file: &[u8]) -> Result<Macro> {
    let file = file.get(..SIZE).context("not a macro file (too short)")?;
    let data: Vec<u8> = file.iter().map(|b| b.rotate_left(2)).collect();
    let u16_at = |at| get(&data, at).map(u16::from_le_bytes);
    let u32_at = |at| get(&data, at).map(u32::from_le_bytes);
    ensure!(u32_at(0)? == MAGIC, "not a macro file (bad signature)");

    let name: Vec<u16> = (0..NAME_CHARS)
        .map(|i| u16_at(NAME + 2 * i))
        .collect::<Result<_>>()?;
    let name = name.split(|c| *c == 0).next().unwrap_or_default();
    let repeat = match u32_at(LOOP_TYPE)? {
        1 => Repeat::UntilAnyKey,
        2 => Repeat::UntilRelease,
        _ => Repeat::Times(u16_at(LOOP_COUNT)?.max(1)),
    };
    let mut events = Vec::new();
    for at in (EVENTS..=SIZE - EVENT_SIZE).step_by(EVENT_SIZE) {
        let vk = u16_at(at)?;
        if vk == 0 {
            break;
        }
        let Some(hid) = vk_to_hid(vk) else {
            anyhow::bail!("the macro uses an unsupported key (VK 0x{vk:02X})");
        };
        events.push(MacroEvent {
            hid,
            down: u16_at(at + 2)? != 0,
            delay_ms: u32_at(at + 4)?.min(MAX_DELAY_MS),
        });
    }
    Ok(Macro {
        id: 0,
        name: String::from_utf16_lossy(name),
        repeat,
        events,
    })
}

pub fn encode(mac: &Macro) -> Result<Vec<u8>> {
    let capacity = (SIZE - EVENTS) / EVENT_SIZE - 1;
    ensure!(mac.events.len() <= capacity, "too many events to export");
    let mut data = vec![0; SIZE];
    put(&mut data, 0, &MAGIC.to_le_bytes())?;
    put(&mut data, 4, &mac.id.to_le_bytes())?;
    let (kind, count) = match mac.repeat {
        Repeat::Times(n) => (0u32, n),
        Repeat::UntilAnyKey => (1, 1),
        Repeat::UntilRelease => (2, 1),
    };
    put(&mut data, LOOP_TYPE, &kind.to_le_bytes())?;
    put(&mut data, LOOP_COUNT, &count.to_le_bytes())?;
    for (i, unit) in mac.name.encode_utf16().take(NAME_CHARS - 1).enumerate() {
        put(&mut data, NAME + 2 * i, &unit.to_le_bytes())?;
    }
    for (i, event) in mac.events.iter().enumerate() {
        let Some(vk) = hid_to_vk(event.hid) else {
            anyhow::bail!("HID 0x{:02X} has no Windows equivalent", event.hid);
        };
        let at = EVENTS + i * EVENT_SIZE;
        put(&mut data, at, &vk.to_le_bytes())?;
        put(&mut data, at + 2, &u16::from(event.down).to_le_bytes())?;
        put(&mut data, at + 4, &event.delay_ms.to_le_bytes())?;
    }
    Ok(data.iter().map(|b| b.rotate_right(2)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for repeat in [Repeat::Times(7), Repeat::UntilAnyKey, Repeat::UntilRelease] {
            let mac = Macro {
                id: 0,
                name: "Ação".into(),
                repeat,
                events: [0x04, 0xE0, 0xF1, 0x58]
                    .map(|hid| MacroEvent {
                        hid,
                        down: true,
                        delay_ms: 1500,
                    })
                    .to_vec(),
            };
            let bytes = encode(&mac).unwrap();
            assert_eq!(bytes.len(), SIZE);
            assert_eq!(decode(&bytes).unwrap(), mac);
        }
    }

    #[test]
    fn rejects_foreign_files() {
        assert!(decode(&[0; 10]).is_err());
        assert!(decode(&[0; SIZE]).is_err());
    }
}
