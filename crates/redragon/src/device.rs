//! hidraw access to the keyboards.

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    thread::sleep,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use common::hidraw::{self, HidRaw, RETRIES};
pub use common::hidraw::{Presence, Transport};

use crate::{
    boards::{BOARDS, Board, EffectKind},
    model::{Lighting, Macro, Profile},
    protocol::*,
};

/// Serialises multi-report transactions between the UI and the music thread.
static BUS: Mutex<()> = Mutex::new(());

const RETRY_DELAY: Duration = Duration::from_millis(200);
const READ_DELAY: Duration = Duration::from_millis(20);
const WRITE_DELAY: Duration = Duration::from_millis(50);

/// One plugged-in keyboard whose USB id belongs to a known board.
struct Unit {
    ids: (u16, u16),
    /// Interface with the vendor feature reports.
    control: Option<PathBuf>,
    /// Names the control interface; a new one is made on every connection.
    instance: PathBuf,
    /// Every interface, for reading key presses while recording.
    all: Vec<PathBuf>,
}

fn units() -> Vec<Unit> {
    // By USB device in sysfs.
    let mut units: BTreeMap<PathBuf, Unit> = BTreeMap::new();
    for node in hidraw::nodes() {
        let mut ids = BOARDS.iter().map(|b| (b.vid, b.pid));
        let Some(ids) = ids.find(|(vid, pid)| node.is(*vid, *pid)) else {
            continue;
        };
        // .../<usb device>/<usb interface>/<hid device>
        let Some(usb) = node.device.ancestors().nth(2).map(Path::to_owned) else {
            continue;
        };
        let unit = units.entry(usb).or_insert_with(|| Unit {
            ids,
            control: None,
            instance: PathBuf::new(),
            all: Vec::new(),
        });
        if node.has_report(REPORT_COMMAND) && node.has_report(REPORT_DATA) {
            unit.control = Some(node.path.clone());
            unit.instance = node.device;
        }
        unit.all.push(node.path);
    }
    units.into_values().collect()
}

/// Asks a keyboard which model it is.
fn identify(io: &impl Transport) -> io::Result<Option<[u8; 6]>> {
    let _bus = lock_bus();
    io.set_feature(&identify_report())?;
    sleep(READ_DELAY);
    let reply = io.get_feature(REPORT_COMMAND, IDENTIFY_REPLY_LEN)?;
    sleep(READ_DELAY);
    Ok(parse_signature(&reply))
}

fn lock_bus() -> MutexGuard<'static, ()> {
    BUS.lock().unwrap_or_else(|e| e.into_inner())
}

fn board_for(ids: (u16, u16), signature: Option<[u8; 6]>) -> Option<&'static Board> {
    BOARDS
        .iter()
        .copied()
        .find(|b| (b.vid, b.pid) == ids && Some(b.signature) == signature)
}

/// Supported keyboards that are plugged in. Without permission a keyboard cannot
/// be asked for its model, so the first board with its USB id is reported.
pub fn scan() -> Vec<(&'static Board, Presence)> {
    // Answers by connection, so that a keyboard is asked only once.
    static KNOWN: Mutex<Option<HashMap<PathBuf, Option<[u8; 6]>>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_default();
    let units = units();
    known.retain(|instance, _| units.iter().any(|u| u.instance == *instance));

    let mut found: Vec<(&'static Board, Presence)> = Vec::new();
    for unit in &units {
        let Some(control) = &unit.control else {
            continue;
        };
        let (board, presence) = match hidraw::open(control) {
            Ok(io) => {
                if !known.contains_key(&unit.instance)
                    && let Ok(signature) = identify(&io)
                {
                    known.insert(unit.instance.clone(), signature);
                }
                let signature = known.get(&unit.instance).copied().flatten();
                (board_for(unit.ids, signature), Presence::Ready)
            }
            Err(e) if hidraw::denied(&e) => {
                let same_ids = |b: &&Board| (b.vid, b.pid) == unit.ids;
                let board = BOARDS.iter().copied().find(same_ids);
                (board, Presence::NoPermission)
            }
            Err(_) => continue,
        };
        if let Some(board) = board
            && !found.iter().any(|(b, _)| b.id == board.id)
        {
            found.push((board, presence));
        }
    }
    found
}

/// Finds a plugged-in `board`, making sure of its model.
fn connect(board: &'static Board) -> Result<(Unit, HidRaw)> {
    let mut problem = None;
    for unit in units() {
        let Some(control) = &unit.control else {
            continue;
        };
        if unit.ids != (board.vid, board.pid) {
            continue;
        }
        let io = match hidraw::open(control) {
            Ok(io) => io,
            Err(e) => {
                problem = Some(
                    anyhow::Error::new(e).context(format!("cannot open {}", control.display())),
                );
                continue;
            }
        };
        let answer = identify(&io).or_else(|_| {
            sleep(RETRY_DELAY);
            identify(&io)
        });
        match answer {
            Ok(signature) if signature == Some(board.signature) => return Ok((unit, io)),
            Ok(signature) => {
                problem = Some(anyhow::anyhow!(
                    "the connected keyboard is not a {} (signature: {})",
                    board.name,
                    signature.map_or("none".into(), |s| format!("{s:02x?}"))
                ));
            }
            Err(e) => problem = Some(anyhow::Error::new(e).context("identification failed")),
        }
    }
    Err(problem.unwrap_or_else(|| anyhow::anyhow!("{} not found", board.name)))
}

/// Opens every interface for reading input reports. The flag tells whether the
/// interface prefixes its reports with an id (the vendor one does).
pub fn open_inputs(board: &'static Board) -> Result<Vec<(File, bool)>> {
    let (unit, _) = connect(board)?;
    unit.all
        .iter()
        .map(|path| {
            let file =
                File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
            Ok((file, unit.control.as_ref() == Some(path)))
        })
        .collect()
}

pub struct Keyboard<T: Transport> {
    board: &'static Board,
    io: T,
}

pub struct Snapshot {
    pub profile: Vec<u8>,
    pub keys: Vec<u8>,
}

pub fn open(board: &'static Board) -> Result<Keyboard<impl Transport>> {
    let (_, io) = connect(board)?;
    Ok(Keyboard { board, io })
}

impl<T: Transport> Keyboard<T> {
    fn send(&self, report: &[u8]) -> Result<()> {
        hidraw::send(&self.io, report, RETRY_DELAY).with_context(|| {
            let command = report.get(1..3).unwrap_or_default();
            format!("command {command:02x?} failed")
        })
    }

    /// The keyboard sometimes refuses a read, so select the block again and retry.
    fn read_block(&self, cmd: u8, addr: u8, len: usize) -> Result<Vec<u8>> {
        for _ in 1..RETRIES {
            if let Ok(block) = self.try_read_block(cmd, addr, len) {
                return Ok(block);
            }
            sleep(RETRY_DELAY);
        }
        self.try_read_block(cmd, addr, len)
    }

    fn try_read_block(&self, cmd: u8, addr: u8, len: usize) -> Result<Vec<u8>> {
        self.send(&command_report(cmd | READ_FLAG, addr))?;
        sleep(READ_DELAY);
        let reply = self
            .io
            .get_feature(REPORT_DATA, DATA_LEN)
            .context("reading from the keyboard failed")?;
        parse_data_report(&reply, cmd, len)
    }

    fn write_block(&self, cmd: u8, addr: u8, payload: &[u8]) -> Result<()> {
        self.send(&data_report(cmd, addr, payload)?)?;
        sleep(WRITE_DELAY);
        Ok(())
    }

    pub fn read(&self) -> Result<Snapshot> {
        let _bus = lock_bus();
        self.read_unlocked()
    }

    fn read_unlocked(&self) -> Result<Snapshot> {
        let profile = self.read_block(CMD_PROFILE, ADDR_PROFILE, PROFILE_LEN)?;
        sleep(READ_DELAY);
        let keys = self.read_block(CMD_KEYS, ADDR_KEYS, PAGE)?;
        Ok(Snapshot { profile, keys })
    }

    /// Writes a whole profile, then reads the settings back to verify them.
    pub fn apply(&self, profile: &Profile, macros: &[Macro]) -> Result<()> {
        let _bus = lock_bus();
        let mut state = self.read_unlocked()?;
        // Encode everything first: an invalid macro must not leave a half-written device.
        let macro_pages = encode_keys(self.board, &mut state.keys, &profile.keys, macros)?;
        encode_profile(self.board, &mut state.profile, &profile.lighting)?;
        let key_colors = encode_key_colors(self.board, &profile.lighting)?;

        self.write_lighting(&profile.lighting, &key_colors)?;
        for (addr, page) in &macro_pages {
            self.write_block(CMD_MACRO, *addr, page)?;
        }
        self.write_state(&state)
    }

    fn write_lighting(&self, light: &Lighting, key_colors: &[Vec<u8>]) -> Result<()> {
        if self.board.kind(light.mode) != EffectKind::Custom {
            self.write_block(CMD_PALETTE, ADDR_PALETTE, &encode_palette(light))?;
        }
        for (addr, page) in ADDR_KEY_COLORS.iter().zip(key_colors) {
            self.write_block(CMD_KEY_COLORS, *addr, page)?;
        }
        Ok(())
    }

    fn write_state(&self, state: &Snapshot) -> Result<()> {
        self.write_block(CMD_KEYS, ADDR_KEYS, &state.keys)?;
        self.write_block(CMD_PROFILE, ADDR_PROFILE, &state.profile)?;
        let now = self.read_unlocked()?;
        ensure!(
            now.keys == state.keys,
            "the keyboard did not keep the key assignments"
        );
        ensure!(
            profile_settings(&now.profile)
                .is_some_and(|now| Some(now) == profile_settings(&state.profile)),
            "the keyboard did not keep the lighting settings"
        );
        Ok(())
    }

    /// Puts back a previously saved snapshot byte for byte.
    pub fn restore(&self, snapshot: &Snapshot) -> Result<()> {
        ensure!(
            snapshot.profile.len() == PROFILE_LEN && snapshot.keys.len() == PAGE,
            "invalid backup"
        );
        let _bus = lock_bus();
        self.read_unlocked()?;
        self.write_state(snapshot)
    }

    /// Shows one volatile frame of per-key colours.
    pub fn stream(&self, colors: &[[u8; 3]]) -> Result<()> {
        let report = music_report(self.board, colors)?;
        let _bus = lock_bus();
        self.io
            .set_feature(&report)
            .context("sending the light stream failed")
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::model::{Action, MacroEvent, Repeat};

    /// Minimal model of the firmware: addressable blocks behind the two reports.
    #[derive(Default)]
    struct Fake {
        blocks: RefCell<BTreeMap<u8, Vec<u8>>>,
        selected: RefCell<Option<(u8, u8)>>,
        writes: RefCell<Vec<(u8, u8)>>,
        drop_key_writes: bool,
    }

    impl Transport for Fake {
        fn set_feature(&self, r: &[u8]) -> io::Result<()> {
            match r[0] {
                REPORT_COMMAND => {
                    assert_eq!(r.len(), COMMAND_LEN);
                    *self.selected.borrow_mut() = Some((r[1], r[2]));
                }
                REPORT_DATA => {
                    assert_eq!(r.len(), DATA_LEN);
                    self.writes.borrow_mut().push((r[1], r[2]));
                    if !(self.drop_key_writes && r[1] == CMD_KEYS) {
                        self.blocks.borrow_mut().insert(r[2], r[PAYLOAD..].to_vec());
                    }
                }
                other => panic!("unexpected report {other}"),
            }
            Ok(())
        }

        fn get_feature(&self, id: u8, len: usize) -> io::Result<Vec<u8>> {
            assert_eq!((id, len), (REPORT_DATA, DATA_LEN));
            let (cmd, addr) = self.selected.borrow().unwrap();
            let mut out = vec![0; DATA_LEN];
            out[..3].copy_from_slice(&[REPORT_DATA, cmd, addr]);
            if let Some(block) = self.blocks.borrow().get(&addr) {
                out[PAYLOAD..].copy_from_slice(block);
            }
            Ok(out)
        }
    }

    fn profile_with_macro() -> (Profile, Vec<Macro>) {
        let mut profile = Profile::new("t", BOARDS[0]);
        profile.keys.insert(0, Action::Macro(1));
        let macros = vec![Macro {
            id: 1,
            name: "m".into(),
            repeat: Repeat::Times(1),
            events: vec![MacroEvent {
                hid: 4,
                down: true,
                delay_ms: 10,
            }],
        }];
        (profile, macros)
    }

    #[test]
    fn lookalikes_are_not_recognised() {
        let board = BOARDS[0];
        let ids = (board.vid, board.pid);
        assert!(board_for(ids, Some(board.signature)).is_some());
        assert!(board_for(ids, Some(*b"OTHER!")).is_none());
        assert!(board_for(ids, None).is_none());
    }

    #[test]
    fn apply_writes_blocks_in_driver_order() {
        let keyboard = Keyboard {
            board: BOARDS[0],
            io: Fake::default(),
        };
        let (profile, macros) = profile_with_macro();
        keyboard.apply(&profile, &macros).unwrap();
        assert_eq!(
            *keyboard.io.writes.borrow(),
            [
                (CMD_PALETTE, 0xB8),
                (CMD_KEY_COLORS, 0xBC),
                (CMD_KEY_COLORS, 0xC0),
                (CMD_MACRO, 0xDC),
                (CMD_KEYS, 0xD4),
                (CMD_PROFILE, 0xB6),
            ]
        );
    }

    #[test]
    fn invalid_macro_writes_nothing() {
        let keyboard = Keyboard {
            board: BOARDS[0],
            io: Fake::default(),
        };
        let (profile, _) = profile_with_macro();
        assert!(keyboard.apply(&profile, &[]).is_err());
        assert!(keyboard.io.writes.borrow().is_empty());
    }

    #[test]
    fn lost_write_is_reported() {
        let keyboard = Keyboard {
            board: BOARDS[0],
            io: Fake {
                drop_key_writes: true,
                ..Default::default()
            },
        };
        let (profile, macros) = profile_with_macro();
        assert!(keyboard.apply(&profile, &macros).is_err());
    }

    #[test]
    fn restore_undoes_apply() {
        let keyboard = Keyboard {
            board: BOARDS[0],
            io: Fake::default(),
        };
        keyboard.apply(&Profile::new("a", BOARDS[0]), &[]).unwrap();
        let before = keyboard.read().unwrap();
        let (profile, macros) = profile_with_macro();
        keyboard.apply(&profile, &macros).unwrap();
        assert_ne!(keyboard.read().unwrap().keys, before.keys);
        keyboard.restore(&before).unwrap();
        assert_eq!(keyboard.read().unwrap().keys, before.keys);
    }
}
