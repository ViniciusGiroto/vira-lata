//! Music-reactive lighting: captures what is playing through `parec`, analyses
//! it and streams per-key colours. Also plays the computer-drawn
//! animations. Nothing is stored on the keyboard.

use std::{
    collections::VecDeque,
    f32::consts::TAU,
    io::Read,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use common::color::hsv;
use serde::{Deserialize, Serialize};

use crate::{
    animation::{self, Animator},
    boards::Board,
    device::{self, Keyboard, Transport},
    model::Rgb,
};

const RATE: u32 = 44_100;
const WINDOW: usize = 1024;
pub const BANDS: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Bars,
    Center,
    Pulse,
    Rings,
    Stream,
    Wheel,
}

pub const EFFECTS: [(Effect, &str); 6] = [
    (Effect::Bars, "Spectrum bars"),
    (Effect::Center, "Mirrored spectrum"),
    (Effect::Pulse, "Pulse"),
    (Effect::Rings, "Rings"),
    (Effect::Stream, "Stream"),
    (Effect::Wheel, "Wheel"),
];

#[derive(Clone, Debug)]
pub struct Options {
    pub effect: Effect,
    /// `None` uses the rainbow.
    pub color: Option<Rgb>,
    /// 0.0..=1.0
    pub brightness: f32,
}

#[derive(Default)]
struct Shared {
    frame: Vec<Rgb>,
    error: Option<String>,
    ended: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

enum Source {
    Music {
        child: Child,
        options: Arc<Mutex<Options>>,
    },
    Animation {
        stop: Arc<AtomicBool>,
        settings: Arc<Mutex<animation::Settings>>,
    },
}

/// Streams computer-drawn frames to the keyboard until dropped.
pub struct Player {
    source: Source,
    shared: Arc<Mutex<Shared>>,
}

impl Player {
    pub fn music(board: &'static Board, options: Options) -> Result<Self> {
        let mut child = Command::new("parec")
            .args(["-d", "@DEFAULT_MONITOR@", "--format=s16le", "--channels=1"])
            .args(["--latency-msec=30", "--client-name=redragon"])
            .arg(format!("--rate={RATE}"))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("cannot run parec (install pulseaudio-utils)")?;
        let audio = child.stdout.take().context("parec has no output")?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let options = Arc::new(Mutex::new(options));
        std::thread::spawn({
            let (shared, options) = (shared.clone(), options.clone());
            move || run_music(board, audio, shared, &options)
        });
        Ok(Self {
            source: Source::Music { child, options },
            shared,
        })
    }

    pub fn animation(board: &'static Board, settings: animation::Settings) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let settings = Arc::new(Mutex::new(settings));
        let stop = Arc::new(AtomicBool::new(false));
        std::thread::spawn({
            let (shared, settings, stop) = (shared.clone(), settings.clone(), stop.clone());
            move || run_animation(board, shared, &settings, &stop)
        });
        Self {
            source: Source::Animation { stop, settings },
            shared,
        }
    }

    pub fn is_animation(&self) -> bool {
        matches!(self.source, Source::Animation { .. })
    }

    pub fn set_options(&self, new: Options) {
        if let Source::Music { options, .. } = &self.source {
            *lock(options) = new;
        }
    }

    pub fn set_animation(&self, new: animation::Settings) {
        if let Source::Animation { settings, .. } = &self.source {
            *lock(settings) = new;
        }
    }

    /// Latest frame, the device error if any, and whether the source has ended.
    pub fn state(&self) -> (Vec<Rgb>, Option<String>, bool) {
        let shared = lock(&self.shared);
        (shared.frame.clone(), shared.error.clone(), shared.ended)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        match &mut self.source {
            Source::Music { child, .. } => {
                // Closes the pipe, which ends the streaming thread.
                let _ = child.kill();
                let _ = child.wait();
            }
            Source::Animation { stop, .. } => stop.store(true, Ordering::Relaxed),
        }
    }
}

/// Sends frames to the keyboard, reopening it after errors, and publishes them
/// for the on-screen preview.
struct Output<T: Transport, F: Fn() -> Result<Keyboard<T>>> {
    open: F,
    keyboard: Option<Keyboard<T>>,
    next_open: Instant,
    shared: Arc<Mutex<Shared>>,
}

impl<T: Transport, F: Fn() -> Result<Keyboard<T>>> Output<T, F> {
    fn new(shared: Arc<Mutex<Shared>>, open: F) -> Self {
        Self {
            open,
            keyboard: None,
            next_open: Instant::now(),
            shared,
        }
    }

    fn show(&mut self, frame: Vec<Rgb>) {
        let mut error = None;
        if self.keyboard.is_none() && Instant::now() >= self.next_open {
            self.next_open = Instant::now() + Duration::from_secs(1);
            match (self.open)() {
                Ok(keyboard) => self.keyboard = Some(keyboard),
                Err(e) => error = Some(format!("{e:#}")),
            }
        }
        let mut sent = false;
        if let Some(keyboard) = &self.keyboard {
            match keyboard.stream(&frame) {
                Ok(()) => sent = true,
                Err(e) => {
                    error = Some(format!("{e:#}"));
                    self.keyboard = None;
                }
            }
        }
        let mut shared = lock(&self.shared);
        shared.frame = frame;
        if sent || error.is_some() {
            shared.error = error;
        }
    }
}

fn run_music(
    board: &'static Board,
    mut audio: impl Read,
    shared: Arc<Mutex<Shared>>,
    options: &Mutex<Options>,
) {
    let mut bytes = [0; WINDOW * 2];
    let mut analyzer = Analyzer::default();
    let mut renderer = Renderer::new(board);
    let mut output = Output::new(shared.clone(), || device::open(board));
    while audio.read_exact(&mut bytes).is_ok() {
        let samples: Vec<f32> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
            .collect();
        analyzer.feed(&samples);
        let options = lock(options).clone();
        output.show(renderer.render(&analyzer, &options, WINDOW as f32 / RATE as f32));
    }
    lock(&shared).ended = true;
}

fn run_animation(
    board: &'static Board,

    shared: Arc<Mutex<Shared>>,
    settings: &Mutex<animation::Settings>,
    stop: &AtomicBool,
) {
    let mut animator = Animator::new(board);
    let mut output = Output::new(shared, || device::open(board));
    let mut last = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let dt = last.elapsed().as_secs_f32();
        last = Instant::now();
        let settings = lock(settings).clone();
        output.show(animator.frame(dt, &settings));
        std::thread::sleep(Duration::from_millis(33));
    }
}

/// Radix-2 FFT of real samples, as real and imaginary parts. Their number must be a
/// power of two.
fn fft(samples: &[f32]) -> Vec<(f32, f32)> {
    let n = samples.len();
    let shift = usize::BITS - n.trailing_zeros();
    let mut data: Vec<(f32, f32)> = (0..n)
        .map(|i| i.reverse_bits().checked_shr(shift).unwrap_or(0))
        .map(|i| (samples.get(i).copied().unwrap_or_default(), 0.0))
        .collect();
    let mut half = 1;
    while half < n {
        for block in data.chunks_exact_mut(2 * half) {
            let Some((low, high)) = block.split_at_mut_checked(half) else {
                continue;
            };
            for (k, (a, b)) in low.iter_mut().zip(high).enumerate() {
                let (s, c) = (-TAU * k as f32 / (2 * half) as f32).sin_cos();
                let turned = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                *b = (a.0 - turned.0, a.1 - turned.1);
                *a = (a.0 + turned.0, a.1 + turned.1);
            }
        }
        half *= 2;
    }
    data
}

struct Analyzer {
    /// Smoothed band levels, 0.0..=1.0, low to high frequency.
    bands: [f32; BANDS],
    /// Running peak, so quiet and loud sources both use the full range.
    peak: f32,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self {
            bands: [0.0; BANDS],
            peak: 0.0,
        }
    }
}

/// Peaks below this are treated as silence instead of being amplified.
const NOISE_FLOOR: f32 = 0.002;

impl Analyzer {
    fn feed(&mut self, samples: &[f32]) {
        let n = samples.len();
        let windowed: Vec<f32> = samples
            .iter()
            .enumerate()
            .map(|(i, s)| s * (0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()))
            .collect();
        let spectrum = fft(&windowed);

        let (low, high) = (45.0f32, 14_000.0f32);
        let edge = |band: usize| {
            let hz = low * (high / low).powf(band as f32 / BANDS as f32);
            (hz * n as f32 / RATE as f32) as usize
        };
        let levels: [f32; BANDS] = std::array::from_fn(|band| {
            let from = edge(band).max(1);
            let to = edge(band + 1).max(from + 1);
            let max = spectrum
                .iter()
                .take(to)
                .skip(from)
                .map(|(re, im)| re.hypot(*im) * 4.0 / n as f32)
                .fold(0.0, f32::max);
            // Music has less energy in the treble; tilt it back up.
            max * (1.0 + band as f32 * 0.35)
        });
        let loudest = levels.iter().copied().fold(0.0, f32::max);
        self.peak = (self.peak * 0.995).max(loudest).max(NOISE_FLOOR);
        for (band, level) in self.bands.iter_mut().zip(levels) {
            let level = (level / self.peak).sqrt();
            let level = if loudest < NOISE_FLOOR { 0.0 } else { level };
            *band = level.max(*band * 0.82);
        }
    }

    fn bass(&self) -> f32 {
        self.bands.iter().take(4).copied().fold(0.0, f32::max)
    }

    fn level(&self) -> f32 {
        self.bands.iter().sum::<f32>() / BANDS as f32
    }

    /// Interpolated level at `x` in 0.0..=1.0.
    fn at(&self, x: f32) -> f32 {
        let pos = x.clamp(0.0, 1.0) * (BANDS - 1) as f32;
        let i = (pos as usize).min(BANDS - 2);
        let t = pos - i as f32;
        let band = |i| self.bands.get(i).copied().unwrap_or_default();
        band(i) * (1.0 - t) + band(i + 1) * t
    }
}

struct Renderer {
    board: &'static Board,
    time: f32,
    history: VecDeque<f32>,
}

impl Renderer {
    fn new(board: &'static Board) -> Self {
        Self {
            board,
            time: 0.0,
            history: VecDeque::new(),
        }
    }

    fn render(&mut self, audio: &Analyzer, options: &Options, dt: f32) -> Vec<Rgb> {
        self.time += dt;
        self.history.push_front(audio.bass());
        self.history.truncate(48);
        let past = |frames: f32| {
            self.history
                .get(frames as usize)
                .copied()
                .unwrap_or_default()
        };
        let (width, height) = (self.board.width, self.board.height);
        self.board
            .keys
            .iter()
            .map(|key| {
                let (x, y) = key.center();
                let (x, y) = (x / width, y / height);
                let (dx, dy) = ((x - 0.5) * 2.0, (y - 0.5) * 2.0 * height / width);
                let radius = dx.hypot(dy);
                // Five rows; the bar covers a row gradually.
                let bar = |level: f32| (level * 5.0 - (1.0 - y) * 5.0 + 0.5).clamp(0.0, 1.0);
                let (hue, value) = match options.effect {
                    Effect::Bars => (x, bar(audio.at(x))),
                    Effect::Center => (dx.abs(), bar(audio.at(dx.abs()))),
                    Effect::Pulse => (self.time * 0.05, audio.bass().powi(2)),
                    Effect::Rings => (radius - self.time * 0.2, past(radius * 30.0).powi(2)),
                    Effect::Stream => (x - self.time * 0.1, past(x * 40.0).powi(2)),
                    Effect::Wheel => (dy.atan2(dx) / TAU + self.time * 0.3, audio.level().sqrt()),
                };
                let value = value * options.brightness;
                match options.color {
                    None => hsv(hue, 1.0, value),
                    Some(color) => color.map(|c| (f32::from(c) * value) as u8),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32) -> Vec<f32> {
        (0..WINDOW)
            .map(|i| 0.5 * (TAU * hz * i as f32 / RATE as f32).sin())
            .collect()
    }

    fn loudest(analyzer: &Analyzer) -> usize {
        (0..BANDS)
            .max_by(|a, b| analyzer.bands[*a].total_cmp(&analyzer.bands[*b]))
            .unwrap()
    }

    #[test]
    fn tones_land_in_the_right_bands() {
        let mut low = Analyzer::default();
        low.feed(&tone(100.0));
        let mut high = Analyzer::default();
        high.feed(&tone(8000.0));
        assert!(loudest(&low) < 4, "{:?}", low.bands);
        assert!(loudest(&high) > 10, "{:?}", high.bands);
    }

    #[test]
    fn silence_is_dark_and_music_is_not() {
        let board = crate::boards::BOARDS[0];
        for (effect, name) in EFFECTS {
            let options = Options {
                effect,
                color: None,
                brightness: 1.0,
            };
            let mut analyzer = Analyzer::default();
            let mut renderer = Renderer::new(board);
            analyzer.feed(&[0.0; WINDOW]);
            let dark = renderer.render(&analyzer, &options, 0.02);
            assert!(dark.iter().flatten().all(|c| *c == 0), "{name}");
            for _ in 0..50 {
                analyzer.feed(&tone(120.0));
                renderer.render(&analyzer, &options, 0.02);
            }
            let lit = renderer.render(&analyzer, &options, 0.02);
            assert_eq!(lit.len(), board.keys.len());
            assert!(lit.iter().flatten().any(|c| *c > 100), "{name}");
        }
    }
}
