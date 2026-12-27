//! Animations drawn by the computer. The firmware's effects assume a full-size
//! keyboard; these only know the 63 keys that exist.

use std::f32::consts::TAU;

use common::color::hsv;
use serde::{Deserialize, Serialize};

use crate::{
    boards::Board,
    model::{MAX_BRIGHTNESS, Rgb, SPEED_LEVELS},
    snake::Snake,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Animation {
    Snake,
    Rain,
    Ripples,
    Wave,
    Twinkle,
}

pub const ANIMATIONS: [(Animation, &str); 5] = [
    (Animation::Snake, "Snake"),
    (Animation::Rain, "Rain"),
    (Animation::Ripples, "Ripples"),
    (Animation::Wave, "Wave"),
    (Animation::Twinkle, "Twinkle"),
];

/// How fast time passes at each speed level.
const PACE: [f32; SPEED_LEVELS as usize] = [0.5, 1.0, 1.6, 2.5];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub animation: Animation,
    /// 1..=SPEED_LEVELS
    pub speed: u8,
    /// 1..=MAX_BRIGHTNESS
    pub brightness: u8,
    /// `None` uses the rainbow.
    pub color: Option<Rgb>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            animation: Animation::Snake,
            speed: 2,
            brightness: MAX_BRIGHTNESS,
            color: None,
        }
    }
}

impl Settings {
    pub fn sanitize(&mut self) {
        self.speed = self.speed.clamp(1, SPEED_LEVELS);
        self.brightness = self.brightness.clamp(1, MAX_BRIGHTNESS);
    }

    fn paint(&self, hue: f32, value: f32) -> Rgb {
        let value = value.clamp(0.0, 1.0) * f32::from(self.brightness) / f32::from(MAX_BRIGHTNESS);
        match self.color {
            None => hsv(hue, 1.0, value),
            Some(color) => color.map(|c| (f32::from(c) * value) as u8),
        }
    }
}

/// Something that appears at a point and then ages: a drop, ripple or star.
struct Spark {
    x: f32,
    y: f32,
    hue: f32,
    age: f32,
}

pub struct Animator {
    board: &'static Board,
    current: Option<Animation>,
    time: f32,
    snake: Snake,
    sparks: Vec<Spark>,
    next_spark: f32,
    random: u32,
}

impl Animator {
    pub fn new(board: &'static Board) -> Self {
        Self {
            board,
            current: None,
            time: 0.0,
            snake: Snake::new(board),
            sparks: Vec::new(),
            next_spark: 0.0,
            random: 0x9E37_79B9,
        }
    }
}

const RAIN_SPEED: f32 = 220.0;
const RAIN_TAIL: f32 = 110.0;
const RIPPLE_SPEED: f32 = 230.0;
const RIPPLE_LIFE: f32 = 1.8;
const TWINKLE_LIFE: f32 = 1.2;

impl Animator {
    /// Xorshift, 0.0..1.0. Good enough to scatter lights.
    fn random(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random >> 8) as f32 / (1 << 24) as f32
    }

    /// Ages the sparks and adds new ones on random keys every `interval` seconds.
    fn sparks(&mut self, dt: f32, interval: f32, life: f32) {
        for spark in &mut self.sparks {
            spark.age += dt;
        }
        self.sparks.retain(|s| s.age < life);
        self.next_spark -= dt;
        if self.next_spark <= 0.0 {
            self.next_spark = interval;
            let keys = self.board.keys;
            let Some(key) = keys.get((self.random() * keys.len() as f32) as usize) else {
                return;
            };
            let (x, y) = key.center();
            let hue = self.random();
            self.sparks.push(Spark {
                x,
                y,
                hue,
                age: 0.0,
            });
        }
    }

    /// Colours every key by the brightest spark on it.
    fn draw(&self, settings: &Settings, value: impl Fn(&Spark, f32, f32) -> f32) -> Vec<Rgb> {
        self.board
            .keys
            .iter()
            .map(|key| {
                let (x, y) = key.center();
                self.sparks
                    .iter()
                    .map(|s| (value(s, x, y), s.hue))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .map_or([0; 3], |(value, hue)| settings.paint(hue, value))
            })
            .collect()
    }

    pub fn frame(&mut self, dt: f32, settings: &Settings) -> Vec<Rgb> {
        if self.current != Some(settings.animation) {
            self.current = Some(settings.animation);
            self.sparks.clear();
            self.next_spark = 0.0;
        }
        let pace = PACE.get(usize::from(settings.speed.clamp(1, SPEED_LEVELS) - 1));
        let dt = dt * pace.unwrap_or(&1.0);
        self.time += dt;
        match settings.animation {
            Animation::Snake => {
                let mut frame = vec![[0; 3]; self.board.keys.len()];
                for (key, hue, value) in self.snake.step(dt) {
                    if let Some(color) = frame.get_mut(key) {
                        *color = settings.paint(hue, value);
                    }
                }
                frame
            }
            Animation::Rain => {
                self.sparks(dt, 0.16, (self.board.height + RAIN_TAIL) / RAIN_SPEED);
                self.draw(settings, |drop, x, y| {
                    let above = drop.age * RAIN_SPEED - y;
                    if (drop.x - x).abs() > 21.0 || above < 0.0 {
                        return 0.0;
                    }
                    (1.0 - above / RAIN_TAIL).max(0.0)
                })
            }
            Animation::Ripples => {
                self.sparks(dt, 0.7, RIPPLE_LIFE);
                self.draw(settings, |s, x, y| {
                    let from_ring = ((x - s.x).hypot(y - s.y) - s.age * RIPPLE_SPEED).abs();
                    (1.0 - from_ring / 45.0).max(0.0) * (1.0 - s.age / RIPPLE_LIFE)
                })
            }
            Animation::Wave => self
                .board
                .keys
                .iter()
                .map(|key| {
                    let (x, y) = key.center();
                    let phase = (x + y * 0.5) / self.board.width - self.time * 0.4;
                    // The rainbow moves by itself; one colour needs light and dark.
                    let value = match settings.color {
                        None => 1.0,
                        Some(_) => (0.5 + 0.5 * (phase * 2.0 * TAU).sin()).powi(2),
                    };
                    settings.paint(phase, value)
                })
                .collect(),
            Animation::Twinkle => {
                self.sparks(dt, 0.07, TWINKLE_LIFE);
                self.draw(settings, |s, x, y| {
                    if (s.x, s.y) != (x, y) {
                        return 0.0;
                    }
                    (s.age / TWINKLE_LIFE * TAU / 2.0).sin()
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boards::BOARDS;

    #[test]
    fn every_animation_moves_and_is_never_dark_for_long() {
        for (animation, name) in ANIMATIONS {
            for color in [None, Some([255, 0, 0])] {
                let settings = Settings {
                    animation,
                    color,
                    ..Default::default()
                };
                let mut animator = Animator::new(BOARDS[0]);
                let mut dark = 0;
                let mut last = Vec::new();
                let mut changes = 0;
                for _ in 0..1000 {
                    let frame = animator.frame(0.033, &settings);
                    assert_eq!(frame.len(), BOARDS[0].keys.len());
                    let lit = frame.iter().flatten().any(|c| *c > 60);
                    dark = if lit { 0 } else { dark + 1 };
                    assert!(dark < 20, "{name} went dark");
                    changes += usize::from(frame != last);
                    last = frame;
                }
                assert!(changes > 200, "{name} barely moves");
            }
        }
    }

    #[test]
    fn one_colour_stays_that_colour() {
        for (animation, _) in ANIMATIONS {
            let settings = Settings {
                animation,
                color: Some([0, 0, 255]),
                ..Default::default()
            };
            let mut animator = Animator::new(BOARDS[0]);
            for _ in 0..100 {
                let frame = animator.frame(0.033, &settings);
                assert!(frame.iter().all(|[r, g, _]| (*r, *g) == (0, 0)));
            }
        }
    }
}
