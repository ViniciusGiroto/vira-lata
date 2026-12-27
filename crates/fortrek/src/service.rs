//! Carries out shortcuts, media keys and macros while a program is running.

use std::{
    fs::TryLockError,
    io::Read,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use common::hidraw::{HidRaw, Transport, wait};

use crate::{
    device,
    engine::Engine,
    model::{Macro, Profile},
    protocol::{Report, parse_button},
};

/// How often to look whether to stop.
const IDLE: Duration = Duration::from_millis(100);

pub struct Service {
    stop: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
}

impl Service {
    /// Starts listening. The profile has to be on the mouse already.
    pub fn start(profile: &Profile, macros: &[Macro]) -> Result<Self> {
        let engine = Engine::new(profile, macros)?;
        let mouse = device::open()?;
        // Two listeners would do everything twice.
        match mouse.0.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                bail!("another program is already handling the mouse's shortcuts and macros")
            }
            Err(TryLockError::Error(e)) => return Err(e).context("cannot lock the mouse"),
        }
        let stop = Arc::new(AtomicBool::new(false));
        let error = Arc::new(Mutex::new(None));
        let thread = std::thread::spawn({
            let (stop, error) = (stop.clone(), error.clone());
            move || {
                if let Err(e) = listen(mouse, engine, &stop) {
                    *error.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{e:#}"));
                }
            }
        });
        Ok(Self {
            stop,
            error,
            thread: Some(thread),
        })
    }

    /// Whether it ended by itself, for example because the mouse was unplugged.
    pub fn failure(&self) -> Option<String> {
        if !self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
            return None;
        }
        let error = self.error.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Some(error.unwrap_or_else(|| "stopped unexpectedly".into()))
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

fn send(mouse: &HidRaw, reports: &[Report]) -> Result<()> {
    for report in reports {
        mouse
            .set_feature(report)
            .context("sending to the mouse failed")?;
    }
    Ok(())
}

fn listen(mouse: HidRaw, mut engine: Engine, stop: &AtomicBool) -> Result<()> {
    let result = pump(&mouse, &mut engine, stop);
    let released = send(&mouse, &engine.release());
    result.and(released)
}

fn pump(mouse: &HidRaw, engine: &mut Engine, stop: &AtomicBool) -> Result<()> {
    let mut buf = [0; 64];
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        let timeout = engine
            .next()
            .map_or(IDLE, |at| at.saturating_duration_since(now).min(IDLE));
        let ready = wait(&[&mouse.0], timeout).context("waiting for the mouse failed")?;
        if ready.contains(&true) {
            let len = (&mouse.0)
                .read(&mut buf)
                .context("the mouse was disconnected")?;
            if let Some((button, pressed)) = parse_button(buf.get(..len).unwrap_or_default()) {
                send(mouse, &engine.button(button, pressed, Instant::now()))?;
            }
        }
        send(mouse, &engine.tick(Instant::now()))?;
    }
    Ok(())
}
