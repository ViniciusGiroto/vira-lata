//! Guided hardware test: lights keys one at a time and asks the user to press
//! the one they see, then optionally checks settings saved on the keyboard.

use std::{
    io::{IsTerminal, Write},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use redragon::{
    boards::{Board, EffectKind, KeyDef},
    device::{self, Keyboard, Transport},
    keycodes::hid_name,
    model::{Action, Profile, Rgb},
    recorder::Recorder,
    store,
};
use rustix::termios::{LocalModes, OptionalActions, Termios, tcgetattr, tcsetattr};
use serde::Serialize;

const ENTER: u8 = 0x28;
const ESC: u8 = 0x29;
const BACKSPACE: u8 = 0x2A;
const LEFT_CTRL: u8 = 0xE0;
const RIGHT_CTRL: u8 = 0xE4;
const KEY_C: u8 = 0x06;
/// Pressing a key at least this long is a command instead of an answer.
const HOLD: Duration = Duration::from_millis(900);
/// The keyboard goes back to its own effect when frames stop coming.
const FRAME: Duration = Duration::from_millis(40);

const RED: Rgb = [255, 0, 0];
const GREEN: Rgb = [0, 255, 0];
const BLUE: Rgb = [0, 0, 255];
const YELLOW: Rgb = [255, 255, 0];
const WHITE: Rgb = [255, 255, 255];
const OFF: Rgb = [0, 0, 0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Tap(u8),
    Hold(u8),
}

#[derive(Serialize)]
struct KeyResult {
    key: &'static str,
    matrix: usize,
    led: usize,
    expected: String,
    /// "ok", "dark", or the name of the key that lit up instead.
    result: String,
}

#[derive(Default, Serialize)]
struct Report {
    /// What the user saw for red, green and blue.
    stream_colors: Vec<String>,
    stream_keys: Vec<KeyResult>,
    /// Pattern name and the keys the user marked as wrong.
    saved_patterns: Vec<(String, Vec<String>)>,
    /// Requested key and what it sent after remapping.
    saved_remaps: Vec<(String, String)>,
    restored: Option<bool>,
}

/// Turns off echo so the pressed keys do not end up on the shell prompt.
struct QuietTerminal(Termios);

impl QuietTerminal {
    fn new() -> Result<Self> {
        ensure!(
            std::io::stdin().is_terminal(),
            "run this in a terminal window"
        );
        let saved = tcgetattr(std::io::stdin()).context("cannot read the terminal settings")?;
        let mut quiet = saved.clone();
        // Ctrl+C is handled in `ask`, so that saved settings are always restored.
        let modes = LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG;
        quiet.local_modes.remove(modes);
        tcsetattr(std::io::stdin(), OptionalActions::Now, &quiet)
            .context("cannot change the terminal settings")?;
        Ok(Self(saved))
    }
}

impl Drop for QuietTerminal {
    fn drop(&mut self) {
        // `Flush` drops the keys typed meanwhile.
        tcsetattr(std::io::stdin(), OptionalActions::Flush, &self.0).ok();
    }
}

/// First complete key press after position `from` in the log.
fn first_answer(log: &[(u8, bool, Instant)], from: usize, now: Instant) -> Option<Answer> {
    for (i, (hid, down, at)) in log.iter().enumerate().skip(from) {
        if !down {
            continue;
        }
        let up = log.iter().skip(i).find(|(h, d, _)| h == hid && !d);
        let held = up.map_or(now, |(_, _, t)| *t).duration_since(*at);
        if held >= HOLD {
            return Some(Answer::Hold(*hid));
        }
        // A short press counts once released; until then it may become a hold.
        return up.map(|_| Answer::Tap(*hid));
    }
    None
}

fn interrupted(log: &[(u8, bool, Instant)]) -> bool {
    let mut ctrl = false;
    log.iter().any(|(hid, down, _)| {
        if matches!(*hid, LEFT_CTRL | RIGHT_CTRL) {
            ctrl = *down;
        }
        ctrl && *hid == KEY_C && *down
    })
}

struct Session<'a, T: Transport> {
    board: &'static Board,
    keyboard: &'a Keyboard<T>,
    keys: Recorder,
    seen: usize,
}

impl<T: Transport> Session<'_, T> {
    /// Waits for a key, showing `frame` meanwhile (`None` leaves the lights alone).
    fn ask(&mut self, frame: Option<&[Rgb]>) -> Result<Answer> {
        loop {
            if let Some(frame) = frame {
                self.keyboard.stream(frame)?;
            }
            std::thread::sleep(FRAME);
            let log = self.keys.raw();
            if interrupted(&log) {
                bail!("stopped with Ctrl+C");
            }
            if let Some(answer) = first_answer(&log, self.seen, Instant::now()) {
                self.wait_release(answer, frame)?;
                return Ok(answer);
            }
        }
    }

    /// Consumes the answer, so that its release is not taken for the next one.
    fn wait_release(&mut self, answer: Answer, frame: Option<&[Rgb]>) -> Result<()> {
        let (Answer::Tap(hid) | Answer::Hold(hid)) = answer;
        loop {
            let log = self.keys.raw();
            let last = log.iter().rev().find(|(h, ..)| *h == hid);
            if last.is_none_or(|(_, down, _)| !down) {
                self.seen = log.len();
                return Ok(());
            }
            if let Some(frame) = frame {
                self.keyboard.stream(frame)?;
            }
            std::thread::sleep(FRAME);
        }
    }

    fn colors(&mut self, report: &mut Report) -> Result<()> {
        println!("\nSTEP 1 of 3 - Colours");
        println!("The whole keyboard changes colour three times. Tap what you see:");
        println!("  1 red   2 green   3 blue   4 something else   5 nothing changed\n");
        for (i, color) in [RED, GREEN, BLUE].into_iter().enumerate() {
            print!("  Colour {} of 3: ", i + 1);
            std::io::stdout().flush()?;
            let seen = loop {
                match self.ask(Some(&vec![color; self.board.keys.len()]))? {
                    Answer::Tap(0x1E) => break "red",
                    Answer::Tap(0x1F) => break "green",
                    Answer::Tap(0x20) => break "blue",
                    Answer::Tap(0x21) => break "other",
                    Answer::Tap(0x22) => break "nothing",
                    _ => {}
                }
            };
            println!("{seen}");
            report.stream_colors.push(seen.into());
        }
        Ok(())
    }

    fn each_key(&mut self, report: &mut Report) -> Result<()> {
        println!("\nSTEP 2 of 3 - Every key");
        println!("One key lights up in white at a time. TAP the key you see lit.");
        println!("  Hold Esc        no key is lit");
        println!("  Hold Enter      the Fn key is lit (it cannot be read when tapped)");
        println!("  Hold Backspace  go back one key");
        println!("Tapping Win may open the overview; tap it again to close it.\n");
        let mut results: Vec<KeyResult> = Vec::new();
        let mut retry = None;
        let count = self.board.keys.len();
        while let Some(key) = self.board.keys.get(results.len()) {
            let lit = |i| if i == key.index { WHITE } else { OFF };
            let frame: Vec<Rgb> = (0..count).map(lit).collect();
            print!("  {:2} of {count}: ", key.index + 1);
            std::io::stdout().flush()?;
            let answer = self.ask(Some(&frame))?;
            if answer == Answer::Hold(BACKSPACE) {
                println!("going back");
                results.pop();
                retry = None;
                continue;
            }
            let result = match judge(key, answer) {
                Some(result) => result,
                None => {
                    println!("hold only Esc, Enter or Backspace");
                    continue;
                }
            };
            // A single mismatch may be a slip, so ask for the same key once more.
            if result != "ok" && retry.as_ref() != Some(&result) {
                println!("{result}? Please answer again for the same light.");
                retry = Some(result);
                continue;
            }
            retry = None;
            println!("{} -> {result}", name(key));
            results.push(KeyResult {
                key: name(key),
                matrix: key.matrix,
                led: key.led,
                expected: hid_name(key.hid),
                result,
            });
        }
        report.stream_keys = results;
        Ok(())
    }

    /// Saves patterns and two swapped keys, then lets the user mark mistakes.
    fn saved(&mut self, report: &mut Report) -> Result<()> {
        let mut profile = Profile::new("Calibration", self.board);
        let index = |hid| {
            let key = self.board.keys.iter().position(|k| k.hid == hid);
            key.with_context(|| format!("there is no {} key", hid_name(hid)))
        };
        let (q, one) = (index(0x14)?, index(0x1E)?);
        profile.keys.insert(q, Action::Key { mods: 0, hid: 0x1E });
        profile.keys.insert(one, Action::Key { mods: 0, hid: 0x14 });

        for (group, (title, pattern)) in patterns(self.board).into_iter().enumerate() {
            println!("\n  Saving pattern {}…", group + 1);
            profile.lighting.mode = self.board.first(EffectKind::Custom);
            profile.lighting.group = group;
            *profile.lighting.layout_mut().context("no such layout")? = pattern.clone();
            self.keyboard.apply(&profile, &[])?;
            println!("  {title}. It should look like this:\n");
            draw(self.board, &pattern);
            println!("\n  Tap every key whose colour is wrong. Hold Enter when done.");
            let mut wrong: Vec<String> = Vec::new();
            loop {
                match self.ask(None)? {
                    Answer::Hold(ENTER) => break,
                    Answer::Hold(_) => {}
                    Answer::Tap(hid) => {
                        // Q and 1 are swapped while this test runs.
                        let hid = match hid {
                            0x14 => 0x1E,
                            0x1E => 0x14,
                            other => other,
                        };
                        let label = hid_name(hid);
                        if !wrong.contains(&label) {
                            println!("    wrong: {label}");
                            wrong.push(label);
                        }
                    }
                }
            }
            report.saved_patterns.push((title.into(), wrong));
        }

        println!("\n  Q and 1 are swapped now.");
        for (label, expected) in [("Q", 0x1E), ("1", 0x14)] {
            print!("  Tap the {label} key: ");
            std::io::stdout().flush()?;
            let (Answer::Tap(sent) | Answer::Hold(sent)) = self.ask(None)?;
            let verdict = if sent == expected { "ok" } else { "WRONG" };
            println!("it sent {} - {verdict}", hid_name(sent));
            report.saved_remaps.push((label.into(), hid_name(sent)));
        }
        Ok(())
    }
}

fn name(key: &KeyDef) -> &'static str {
    match key.hid {
        0xE4 => "Right Ctrl",
        0xE5 => "Right Shift",
        _ => key.label,
    }
}

/// `None` when the answer is not one of the documented ones.
fn judge(key: &KeyDef, answer: Answer) -> Option<String> {
    Some(match answer {
        Answer::Hold(ESC) => "dark".into(),
        Answer::Hold(ENTER) if key.is_fn() => "ok".into(),
        Answer::Hold(ENTER) => "Fn".into(),
        Answer::Hold(_) => return None,
        Answer::Tap(hid) if hid == key.hid => "ok".into(),
        Answer::Tap(hid) => hid_name(hid),
    })
}

/// Between them, the two patterns tell apart neighbours in both directions, and
/// the first one also shows whether the colour channels are in the right order.
fn patterns(board: &Board) -> [(&'static str, Vec<Rgb>); 2] {
    let by_row = [RED, GREEN, BLUE, YELLOW, WHITE];
    let along_row = [RED, GREEN, BLUE];
    let mut rows = vec![OFF; board.keys.len()];
    let mut columns = rows.clone();
    for (row, by_row) in board.rows().iter().zip(by_row.into_iter().cycle()) {
        for (key, along_row) in row.iter().zip(along_row.into_iter().cycle()) {
            if let (Some(a), Some(b)) = (rows.get_mut(key.index), columns.get_mut(key.index)) {
                (*a, *b) = (by_row, along_row);
            }
        }
    }
    [
        ("Each row has one colour", rows),
        ("Red, green and blue alternate along each row", columns),
    ]
}

fn draw(board: &Board, pattern: &[Rgb]) {
    for row in board.rows() {
        print!("    ");
        for key in row {
            let [r, g, b] = pattern.get(key.index).copied().unwrap_or(OFF);
            print!("\x1b[30;48;2;{r};{g};{b}m {} \x1b[0m ", key.label);
        }
        println!();
    }
}

pub fn run(board: &'static Board) -> Result<()> {
    let keyboard = device::open(board)?;
    let original = store::read_with_backup(board)?;
    let _terminal = QuietTerminal::new()?;
    let mut session = Session {
        board,
        keyboard: &keyboard,
        keys: Recorder::start(board)?,
        seen: 0,
    };
    let mut report = Report::default();

    println!("{} calibration. Ctrl+C stops at any time.", board.name);
    println!("Answer on that keyboard. Steps 1 and 2 save nothing on the keyboard.");
    // Let go of the key that launched the program.
    std::thread::sleep(Duration::from_millis(500));
    session.seen = session.keys.raw().len();

    let result = steps(&mut session, &mut report, &original);
    let path = store::data_dir(board).join("calibration.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&report)?)?;
    summary(&report);
    println!("\nResults saved to {}", path.display());
    result
}

fn steps<T: Transport>(
    session: &mut Session<T>,
    report: &mut Report,
    original: &device::Snapshot,
) -> Result<()> {
    session.colors(report)?;
    if report.stream_colors.iter().all(|c| c == "nothing") {
        println!("\nTemporary colours do not work, so step 2 is skipped.");
    } else {
        session.each_key(report)?;
    }

    println!("\nSTEP 3 of 3 - Saved settings (optional)");
    println!("This writes test colours and swaps Q and 1 on the keyboard, then puts back");
    println!("the effect settings and key functions it has now.");
    println!("It cannot put back effect colours or custom layouts made on the keyboard:");
    println!("those would be replaced by the app's defaults.");
    println!("\n  Hold Enter to run it, or tap Esc to finish here.");
    loop {
        match session.ask(None)? {
            Answer::Hold(ENTER) => break,
            Answer::Tap(ESC) => return Ok(()),
            _ => {}
        }
    }
    let result = session.saved(report);
    println!("\n  Restoring your settings…");
    // Replace the test layouts too, then the exact original profile and keys.
    let clean = Profile::new("", session.board);
    let restored = session
        .keyboard
        .apply(&clean, &[])
        .and_then(|()| session.keyboard.restore(original));
    report.restored = Some(restored.is_ok());
    if let Err(e) = restored {
        println!("  Could not restore: {e:#}\n  Try `redragon restore`.");
    }
    result
}

fn summary(report: &Report) {
    println!("\nSUMMARY");
    println!(
        "  Colours red, green, blue were seen as: {}",
        report.stream_colors.join(", ")
    );
    let ok = report
        .stream_keys
        .iter()
        .filter(|k| k.result == "ok")
        .count();
    println!("  Keys correct: {ok} of {}", report.stream_keys.len());
    for key in report.stream_keys.iter().filter(|k| k.result != "ok") {
        println!("    {} lit: {}", key.key, key.result);
    }
    for (pattern, wrong) in &report.saved_patterns {
        println!("  {pattern}: {} wrong {}", wrong.len(), wrong.join(", "));
    }
    for (key, sent) in &report.saved_remaps {
        println!("  Remapped {key} sent {sent}");
    }
    if let Some(restored) = report.restored {
        println!(
            "  Settings restored: {}",
            if restored { "yes" } else { "NO" }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_and_holds() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let tap = [(4, true, t), (4, false, ms(80))];
        assert_eq!(first_answer(&tap, 0, ms(90)), Some(Answer::Tap(4)));
        assert_eq!(first_answer(&tap, 2, ms(90)), None);
        // Still down: undecided at first, a hold later.
        assert_eq!(first_answer(&tap[..1], 0, ms(300)), None);
        assert_eq!(first_answer(&tap[..1], 0, ms(950)), Some(Answer::Hold(4)));
    }

    #[test]
    fn ctrl_c_only_together() {
        let t = Instant::now();
        assert!(interrupted(&[(LEFT_CTRL, true, t), (KEY_C, true, t)]));
        assert!(!interrupted(&[
            (LEFT_CTRL, true, t),
            (LEFT_CTRL, false, t),
            (KEY_C, true, t),
        ]));
    }

    #[test]
    fn patterns_light_every_key() {
        for board in redragon::boards::BOARDS {
            for (_, pattern) in patterns(board) {
                assert_eq!(pattern.len(), board.keys.len());
                assert!(!pattern.contains(&OFF));
            }
        }
    }

    #[test]
    fn verdicts() {
        let esc = &redragon::boards::BOARDS[0].keys[0];
        assert_eq!(judge(esc, Answer::Tap(ESC)).unwrap(), "ok");
        assert_eq!(judge(esc, Answer::Hold(ESC)).unwrap(), "dark");
        assert_eq!(judge(esc, Answer::Tap(4)).unwrap(), "A");
        assert_eq!(judge(esc, Answer::Hold(4)), None);
    }
}
