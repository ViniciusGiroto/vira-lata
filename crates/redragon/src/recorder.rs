//! Macro recording from the keyboard's own input reports, which gives physical
//! keys and real timing. Runs only between `start` and `stop`.

use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Result;
use common::hidraw::wait;

use crate::{boards::Board, device, model::MacroEvent, protocol::MAX_DELAY_MS};

type Log = Arc<Mutex<Vec<(u8, bool, Instant)>>>;

pub struct Recorder {
    stop: Arc<AtomicBool>,
    log: Log,
}

/// Pause given to the last event, which has no successor to measure against.
const FINAL_DELAY_MS: u32 = 20;

impl Recorder {
    pub fn start(board: &'static Board) -> Result<Self> {
        let inputs = device::open_inputs(board)?;
        let stop = Arc::new(AtomicBool::new(false));
        let log = Log::default();
        std::thread::spawn({
            let (stop, log) = (stop.clone(), log.clone());
            move || record(inputs, &stop, &log)
        });
        Ok(Self { stop, log })
    }

    /// Every press (`true`) and release so far, with the time it was seen.
    pub fn raw(&self) -> Vec<(u8, bool, Instant)> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Events so far. `fixed_delay` replaces the measured pauses.
    pub fn events(&self, fixed_delay: Option<u32>) -> Vec<MacroEvent> {
        let log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.iter()
            .enumerate()
            .map(|(i, (hid, down, at))| MacroEvent {
                hid: *hid,
                down: *down,
                delay_ms: fixed_delay.unwrap_or_else(|| match log.get(i + 1) {
                    Some((_, _, next)) => {
                        (next.duration_since(*at).as_millis() as u32).min(MAX_DELAY_MS)
                    }
                    None => FINAL_DELAY_MS,
                }),
            })
            .collect()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Keys held according to one report, or `None` if it is not a keyboard report.
fn pressed(report: &[u8], has_id: bool) -> Option<BTreeSet<u8>> {
    let bits = |bytes: &[u8], first: u8| -> Vec<u8> {
        let set = bytes.iter().enumerate().flat_map(|(at, byte)| {
            (0..8)
                .filter(move |i| byte >> i & 1 == 1)
                .map(move |i| at * 8 + i)
        });
        set.filter_map(|i| u8::try_from(usize::from(first) + i).ok())
            .collect()
    };
    match (has_id, report) {
        // Boot layout: modifiers, reserved, six keys (1..=3 are error codes).
        (false, [mods, _, keys @ ..]) if keys.len() == 6 => Some(
            bits(&[*mods], 0xE0)
                .into_iter()
                .chain(keys.iter().copied().filter(|k| *k > 3))
                .collect(),
        ),
        // Bitmap of usages 0x04.. for keys beyond the first six.
        (true, [4, map @ ..]) => Some(bits(map, 0x04).into_iter().collect()),
        _ => None,
    }
}

fn record(inputs: Vec<(File, bool)>, stop: &AtomicBool, log: &Log) {
    let files: Vec<&File> = inputs.iter().map(|(file, _)| file).collect();
    let mut held = vec![BTreeSet::new(); inputs.len()];
    let mut buf = [0; 64];
    while !stop.load(Ordering::Relaxed) {
        let Ok(ready) = wait(&files, Duration::from_millis(50)) else {
            return;
        };
        for (((mut file, has_id), held), ready) in inputs
            .iter()
            .map(|(f, id)| (f, *id))
            .zip(&mut held)
            .zip(ready)
        {
            if !ready {
                continue;
            }
            let Ok(len) = file.read(&mut buf) else {
                return; // unplugged
            };
            let Some(now) = pressed(buf.get(..len).unwrap_or_default(), has_id) else {
                continue;
            };
            let at = Instant::now();
            let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
            log.extend(held.difference(&now).map(|hid| (*hid, false, at)));
            log.extend(now.difference(held).map(|hid| (*hid, true, at)));
            *held = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_report() {
        let keys = pressed(&[0x02, 0, 4, 5, 0, 0, 0, 0], false).unwrap();
        assert_eq!(keys, BTreeSet::from([0xE1, 4, 5]));
    }

    #[test]
    fn bitmap_report_and_other_reports() {
        let mut report = [0; 16];
        report[0] = 4;
        report[2] = 1;
        assert_eq!(pressed(&report, true).unwrap(), BTreeSet::from([12]));
        // Longer than there are usages.
        let mut report = [0xFF; 64];
        report[0] = 4;
        assert_eq!(pressed(&report, true).unwrap().len(), 0x100 - 4);
        // Report 7 is the mouse, which happens to be 8 bytes long.
        assert!(pressed(&[7, 1, 0, 0, 0, 0, 0, 0], true).is_none());
    }
}
