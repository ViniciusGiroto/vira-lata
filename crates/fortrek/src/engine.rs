//! Turns button presses into the commands that carry out shortcuts, media keys
//! and macros. Free of I/O and clocks, so that it can be tested.

use std::time::{Duration, Instant};

use anyhow::Result;

use crate::{
    keys::{LEFT_CLICK, Step, parse_chord, parse_macro},
    model::{Action, Macro, Profile, Repeat},
    protocol::{Report, hold_clicks, hold_keys, press_media},
};

/// Shortest time between two steps, as in the vendor program.
const STEP: Duration = Duration::from_millis(10);

enum Task {
    None,
    Keys(Vec<u8>),
    Media(u16),
    Macro { steps: Vec<Step>, repeat: Repeat },
}

struct Playing {
    next: usize,
    at: Instant,
    /// Passes left after this one; `None` for no limit.
    left: Option<u16>,
}

struct Button {
    task: Task,
    /// Its macro, while that is running.
    playing: Option<Playing>,
}

pub struct Engine {
    buttons: Vec<Button>,
    /// Keys held down, with the button responsible.
    held: Vec<(usize, u8)>,
}

impl Engine {
    pub fn new(profile: &Profile, macros: &[Macro]) -> Result<Self> {
        profile.check(macros)?;
        let task = |action: &Action| {
            let task = match action {
                Action::Keys(keys) => Task::Keys(parse_chord(keys)?),
                Action::Media(usage) => Task::Media(*usage),
                Action::Macro(id) => match macros.iter().find(|m| m.id == *id) {
                    Some(m) => Task::Macro {
                        steps: parse_macro(&m.steps)?,
                        repeat: m.repeat,
                    },
                    None => Task::None,
                },
                _ => Task::None,
            };
            let playing = None;
            Ok(Button { task, playing })
        };
        let buttons = profile
            .buttons
            .iter()
            .map(task)
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            buttons,
            held: Vec::new(),
        })
    }

    /// Commands for the difference between `before` and what is held now.
    fn update(&self, before: &[(usize, u8)]) -> Vec<Report> {
        let split = |held: &[(usize, u8)]| -> (Vec<u8>, Vec<u8>) {
            let mut codes: Vec<u8> = Vec::new();
            for (_, code) in held {
                if !codes.contains(code) {
                    codes.push(*code);
                }
            }
            codes.into_iter().partition(|c| *c < LEFT_CLICK)
        };
        let ((old_keys, old_clicks), (keys, clicks)) = (split(before), split(&self.held));
        let mut reports = Vec::new();
        if old_keys != keys {
            reports.push(hold_keys(&keys));
        }
        if old_clicks != clicks {
            reports.push(hold_clicks(&clicks));
        }
        reports
    }

    pub fn button(&mut self, button: usize, pressed: bool, now: Instant) -> Vec<Report> {
        let before = self.held.clone();
        let Some(Button { task, playing }) = self.buttons.get_mut(button) else {
            return Vec::new();
        };
        match task {
            Task::None => {}
            Task::Keys(keys) => {
                self.held.retain(|(b, _)| *b != button);
                if pressed {
                    self.held.extend(keys.iter().map(|k| (button, *k)));
                }
            }
            Task::Media(usage) => {
                if pressed {
                    return vec![press_media(*usage)];
                }
            }
            Task::Macro { repeat, .. } => match (*repeat, pressed) {
                (Repeat::WhileHeld, false) | (Repeat::Toggle, true) if playing.is_some() => {
                    *playing = None;
                    self.held.retain(|(b, _)| *b != button);
                }
                (_, true) if playing.is_none() => {
                    let left = match *repeat {
                        Repeat::Times(n) => Some(n.saturating_sub(1)),
                        Repeat::WhileHeld | Repeat::Toggle => None,
                    };
                    *playing = Some(Playing {
                        next: 0,
                        at: now,
                        left,
                    });
                }
                _ => {}
            },
        }
        self.update(&before)
    }

    /// Carries out the macro steps that are due.
    pub fn tick(&mut self, now: Instant) -> Vec<Report> {
        let mut reports = Vec::new();
        for button in 0..self.buttons.len() {
            let before = self.held.clone();
            self.step(button, now);
            reports.extend(self.update(&before));
        }
        reports
    }

    /// Carries out the next step of a button's macro, if it is due.
    fn step(&mut self, button: usize, now: Instant) {
        let Some(Button {
            task,
            playing: slot,
        }) = self.buttons.get_mut(button)
        else {
            return;
        };
        let (Task::Macro { steps, .. }, Some(playing)) = (task, slot.as_mut()) else {
            return;
        };
        if playing.at > now {
            return;
        }
        if playing.next >= steps.len() {
            playing.next = 0;
            playing.left = match playing.left {
                Some(0) => {
                    *slot = None;
                    // Also releases what the macro forgot.
                    return self.held.retain(|(b, _)| *b != button);
                }
                left => left.map(|n| n.saturating_sub(1)),
            };
        }
        let Some(step) = steps.get(playing.next) else {
            *slot = None; // an empty macro
            return;
        };
        playing.next += 1;
        playing.at = now
            + match step {
                Step::Wait(ms) => Duration::from_millis((*ms).into()).max(STEP),
                _ => STEP,
            };
        match step {
            // A repeating macro may press a key again without letting go.
            Step::Down(code) if self.held.contains(&(button, *code)) => {}
            Step::Down(code) => self.held.push((button, *code)),
            Step::Up(code) => self.held.retain(|held| *held != (button, *code)),
            Step::Wait(_) => {}
        }
    }

    /// When `tick` has something to do next.
    pub fn next(&self) -> Option<Instant> {
        let playing = self.buttons.iter().filter_map(|b| b.playing.as_ref());
        playing.map(|p| p.at).min()
    }

    /// Lets go of everything.
    pub fn release(&mut self) -> Vec<Report> {
        let before = std::mem::take(&mut self.held);
        self.buttons.iter_mut().for_each(|b| b.playing = None);
        self.update(&before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(steps: &str, repeat: Repeat) -> Engine {
        let mut profile = Profile::new("t");
        profile.buttons[3] = Action::Macro(1);
        profile.buttons[4] = Action::Keys("ctrl+c".into());
        profile.buttons[5] = Action::Media(0xCD);
        let macros = [Macro {
            id: 1,
            name: "m".into(),
            steps: steps.into(),
            repeat,
        }];
        Engine::new(&profile, &macros).unwrap()
    }

    /// Runs up to `ticks` due steps and collects what is sent.
    fn play(engine: &mut Engine, ticks: usize) -> Vec<Report> {
        let mut sent = Vec::new();
        for _ in 0..ticks {
            let Some(at) = engine.next() else { break };
            sent.extend(engine.tick(at));
        }
        sent
    }

    #[test]
    fn shortcuts_are_held_with_the_button() {
        let (mut e, now) = (engine("a", Repeat::Times(1)), Instant::now());
        assert_eq!(e.button(4, true, now), [hold_keys(&[0xE0, 6])]);
        assert_eq!(e.button(4, false, now), [hold_keys(&[])]);
        assert_eq!(e.button(5, true, now), [press_media(0xCD)]);
        assert!(e.button(5, false, now).is_empty());
        assert!(e.button(0, true, now).is_empty());
    }

    #[test]
    fn macros_repeat_and_end() {
        let mut e = engine("a 50ms lclick", Repeat::Times(2));
        let now = Instant::now();
        assert!(e.button(3, true, now).is_empty());
        let once = [
            hold_keys(&[4]),
            hold_keys(&[]),
            hold_clicks(&[LEFT_CLICK]),
            hold_clicks(&[]),
        ];
        assert_eq!(play(&mut e, 100), [once, once].concat());
        assert!(e.next().is_none());
    }

    #[test]
    fn waits_are_respected() {
        let (mut e, now) = (engine("50ms a", Repeat::Times(1)), Instant::now());
        e.button(3, true, now);
        assert!(e.tick(now).is_empty());
        assert!(e.tick(now + Duration::from_millis(49)).is_empty());
        assert_eq!(e.tick(now + Duration::from_millis(50)), [hold_keys(&[4])]);
    }

    #[test]
    fn stopping_releases_what_is_held() {
        let (mut e, now) = (engine("+shift a", Repeat::WhileHeld), Instant::now());
        e.button(3, true, now);
        play(&mut e, 1);
        assert_eq!(e.button(3, false, now), [hold_keys(&[])]);
        assert!(e.next().is_none());

        let mut e = engine("+shift a", Repeat::Toggle);
        e.button(3, true, now);
        play(&mut e, 1);
        assert!(e.button(3, false, now).is_empty());
        assert_eq!(e.button(3, true, now), [hold_keys(&[])]);
        assert!(e.next().is_none());
    }

    #[test]
    fn repeated_presses_do_not_pile_up() {
        let mut e = engine("+shift", Repeat::Toggle);
        e.button(3, true, Instant::now());
        assert_eq!(play(&mut e, 1000), [hold_keys(&[0xE1])]);
        assert_eq!(e.held.len(), 1);
    }

    #[test]
    fn macros_do_not_leave_keys_down() {
        let mut e = engine("+shift", Repeat::Times(1));
        e.button(3, true, Instant::now());
        assert_eq!(play(&mut e, 10), [hold_keys(&[0xE1]), hold_keys(&[])]);
    }
}
