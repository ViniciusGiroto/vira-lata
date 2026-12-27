#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::panic_in_result_fn,
        reason = "a failing test is supposed to panic"
    )
)]

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use common::color::{parse_hex, to_hex};
use fortrek::{
    device::{self, Presence},
    keys::{MEDIA, parse_chord, parse_macro},
    model::*,
    protocol::{self, DPI},
    service::Service,
    store,
};
use signal_hook::consts::{SIGINT, SIGTERM};

const HELP: &str = "\
fortrek - configure the Fortrek M5 Pro mouse

  fortrek probe                 say whether the mouse is there (no writes)
  fortrek show                  print the active profile
  fortrek profiles              list the profiles
  fortrek use PROFILE           make a profile the active one
  fortrek apply [PROFILE]       write a profile to the mouse
  fortrek run [PROFILE]         write it, and keep running for shortcuts, media keys and macros
  fortrek reset                 put the active profile back to the defaults
  fortrek udev-rule             print the udev rule that grants access
  fortrek --version             print the version

Changing the active profile (use \"apply\" or \"run\" afterwards):

  fortrek set button 1-6 ACTION
  fortrek set dpi 1-6 VALUE|on|off [RRGGBB]
  fortrek set stage 1-6
  fortrek set light fixed|cyclic|static|off [SECONDS]
  fortrek set wheel scroll|volume
  fortrek set fire MILLISECONDS
  fortrek macro NAME \"STEPS\" [TIMES|held|toggle]

ACTION is left, right, middle, back, forward, double-click, fire, dpi-loop, dpi-up,
dpi-down, show-desktop, off, key:ctrl+c, media:NAME or macro:NAME.
STEPS are separated by spaces: ctrl+c, +shift (press), -shift (release), 50ms (wait).
";

fn number(text: &str) -> Result<usize> {
    match text.parse() {
        Ok(n @ 1..=6) => Ok(n - 1),
        _ => bail!("{text} is not a number from 1 to 6"),
    }
}

fn parse_action(text: &str, macros: &[Macro]) -> Result<Action> {
    if let Some(keys) = text.strip_prefix("key:") {
        parse_chord(keys)?;
        return Ok(Action::Keys(keys.into()));
    }
    if let Some(name) = text.strip_prefix("media:") {
        return match MEDIA.iter().find(|(id, ..)| *id == name) {
            Some((.., usage)) => Ok(Action::Media(*usage)),
            None => {
                let known: Vec<_> = MEDIA.iter().map(|(id, ..)| *id).collect();
                bail!("unknown media key {name}; known: {}", known.join(", "))
            }
        };
    }
    if let Some(name) = text.strip_prefix("macro:") {
        return match macros.iter().find(|m| m.name == name) {
            Some(m) => Ok(Action::Macro(m.id)),
            None => bail!("no macro called {name}"),
        };
    }
    match BUILT_IN.iter().find(|(id, ..)| *id == text) {
        Some((.., action)) => Ok(action.clone()),
        None => bail!("unknown action {text}; see `fortrek help`"),
    }
}

fn set(config: &mut Config, args: &[&str]) -> Result<()> {
    let macros = config.macros.clone();
    let profile = config.profile_mut();
    match args {
        ["button", button, action] => {
            let slot = profile.buttons.get_mut(number(button)?);
            *slot.context("no such button")? = parse_action(action, &macros)?;
        }
        ["dpi", stage, value, color @ ..] => {
            let index = number(stage)?;
            let current = profile.stage == index;
            let stage = profile.stages.get_mut(index).context("no such stage")?;
            match *value {
                "on" => stage.enabled = true,
                "off" => {
                    ensure!(!current, "this is the stage in use; `set stage` first");
                    stage.enabled = false;
                }
                value => match DPI.iter().position(|(dpi, _)| dpi.to_string() == value) {
                    Some(dpi) => stage.dpi = dpi,
                    None => {
                        let known: Vec<_> = DPI.iter().map(|(d, _)| d.to_string()).collect();
                        bail!("the mouse has these resolutions: {}", known.join(", "))
                    }
                },
            }
            match color {
                [] => {}
                [hex] => stage.color = parse_hex(hex).context("a colour looks like FF8000")?,
                _ => bail!("too many arguments"),
            }
        }
        ["stage", stage] => {
            let index = number(stage)?;
            let stage = profile.stages.get_mut(index).context("no such stage")?;
            stage.enabled = true;
            profile.stage = index;
        }
        ["light", mode, seconds @ ..] => {
            profile.light.mode = match *mode {
                "fixed" => LightMode::Fixed,
                "cyclic" => LightMode::Cyclic,
                "static" => LightMode::Static,
                "off" => LightMode::Off,
                other => bail!("unknown light {other}"),
            };
            match seconds {
                [] => {}
                [seconds] => profile.light.seconds = number(seconds)? as u8 + 1,
                _ => bail!("too many arguments"),
            }
        }
        ["wheel", "scroll"] => profile.wheel = Wheel::Scroll,
        ["wheel", "volume"] => profile.wheel = Wheel::Volume,
        ["fire", ms] => {
            let ms = ms.parse().ok().filter(|ms| FIRE_MS.contains(ms));
            profile.fire_ms = ms.context("the pause has to be from 8 to 300 milliseconds")?;
        }
        _ => bail!("see `fortrek help` for what can be set"),
    }
    Ok(())
}

fn set_macro(config: &mut Config, name: &str, steps: &str, repeat: Option<&str>) -> Result<()> {
    parse_macro(steps)?;
    let repeat = match repeat {
        None => Repeat::Times(1),
        Some("held") => Repeat::WhileHeld,
        Some("toggle") => Repeat::Toggle,
        Some(times) => match times.parse() {
            Ok(n) if n > 0 => Repeat::Times(n),
            _ => bail!("repeat with a number, \"held\" or \"toggle\""),
        },
    };
    let id = config.next_macro_id();
    match config.macros.iter_mut().find(|m| m.name == name) {
        Some(m) => (m.steps, m.repeat) = (steps.into(), repeat),
        None => config.macros.push(Macro {
            id,
            name: name.into(),
            steps: steps.into(),
            repeat,
        }),
    }
    Ok(())
}

fn find(config: &Config, name: &str) -> Result<usize> {
    match config.profiles.iter().position(|p| p.name == name) {
        Some(index) => Ok(index),
        None => bail!("no profile called {name}"),
    }
}

fn show(config: &Config) {
    let profile = config.profile();
    println!("profile: {}", profile.name);
    for (i, (action, button)) in profile.buttons.iter().zip(BUTTONS).enumerate() {
        println!(
            "button {} ({button}): {}",
            i + 1,
            action.describe(&config.macros)
        );
    }
    println!("wheel: {:?}", profile.wheel);
    for (i, stage) in profile.stages.iter().enumerate() {
        println!(
            "dpi {}: {} {}{}{}",
            i + 1,
            stage.resolution(),
            to_hex(stage.color),
            if stage.enabled { "" } else { " (off)" },
            if i == profile.stage { " (in use)" } else { "" },
        );
    }
    println!(
        "light: {:?}, {} s",
        profile.light.mode, profile.light.seconds
    );
    println!("fire: {} ms", profile.fire_ms);
    for m in &config.macros {
        println!("macro {}: {} ({:?})", m.name, m.steps, m.repeat);
    }
}

/// Set by Ctrl+C, which then does not end the program at once, so that `Service` can
/// let go of held keys.
fn stop_signal() -> Result<Arc<AtomicBool>> {
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM] {
        signal_hook::flag::register(signal, stop.clone())?;
    }
    Ok(stop)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let load = || Ok::<_, anyhow::Error>(store::load()?.unwrap_or_default());
    match args[..] {
        [] | ["help" | "--help" | "-h"] => print!("{HELP}"),
        ["--version" | "-V"] => println!("fortrek {}", env!("CARGO_PKG_VERSION")),
        ["udev-rule"] => print!("{}", fortrek::UDEV_RULE),
        ["probe"] => {
            let state = match device::presence() {
                Presence::Ready => "connected",
                Presence::NoPermission => "connected, no permission",
                Presence::Missing => "not connected",
            };
            println!("{}: {state}", fortrek::NAME);
            if let Some(node) = device::find() {
                println!("commands go to {}", node.display());
            }
        }
        ["show"] => show(&load()?),
        ["profiles"] => {
            let config = load()?;
            for (i, profile) in config.profiles.iter().enumerate() {
                let mark = if i == config.active { "*" } else { " " };
                println!("{mark} {}", profile.name);
            }
        }
        ["use", name] => {
            let mut config = load()?;
            config.active = find(&config, name)?;
            store::save(&config)?;
        }
        ["set", ref rest @ ..] => {
            let mut config = load()?;
            set(&mut config, rest)?;
            store::save(&config)?;
        }
        ["macro", name, steps] | ["macro", name, steps, _] => {
            let mut config = load()?;
            set_macro(&mut config, name, steps, args.get(3).copied())?;
            store::save(&config)?;
        }
        ["reset"] => {
            let mut config = load()?;
            let name = config.profile().name.clone();
            *config.profile_mut() = Profile::new(name);
            store::save(&config)?;
        }
        [verb @ ("apply" | "run")] | [verb @ ("apply" | "run"), _] => {
            let config = load()?;
            let index = match args.get(1) {
                Some(name) => find(&config, name)?,
                None => config.active,
            };
            let profile = config.profiles.get(index).context("no such profile")?;
            profile.check(&config.macros)?;
            device::send(&device::open()?, &protocol::encode(profile)?)?;
            println!("applied {}", profile.name);
            if verb == "run" {
                let stop = stop_signal()?;
                let service = Service::start(profile, &config.macros)?;
                println!("Running. Press Ctrl+C to stop.");
                while !stop.load(Ordering::Relaxed) {
                    if let Some(error) = service.failure() {
                        bail!(error);
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            } else if profile.needs_service() {
                println!("Its shortcuts, media keys and macros need `fortrek run` or the app.");
            }
        }
        _ => bail!("unknown command\n\n{HELP}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_the_command_line() {
        let mut config = Config::default();
        set_macro(&mut config, "greet", "h i", Some("held")).unwrap();
        for args in [
            &["button", "4", "key:ctrl+c"][..],
            &["button", "5", "macro:greet"],
            &["dpi", "1", "1600", "#FF8000"],
            &["dpi", "6", "off"],
            &["stage", "1"],
            &["light", "static"],
            &["wheel", "volume"],
            &["fire", "20"],
        ] {
            set(&mut config, args).unwrap();
        }
        let profile = config.profile();
        assert_eq!(profile.buttons[3], Action::Keys("ctrl+c".into()));
        assert_eq!(profile.buttons[4], Action::Macro(1));
        assert_eq!(DPI[profile.stages[0].dpi].0, 1600);
        assert_eq!(profile.stages[0].color, [0xFF, 0x80, 0]);
        assert!(!profile.stages[5].enabled);
        assert_eq!((profile.stage, profile.fire_ms), (0, 20));

        for args in [
            &["button", "7", "left"][..],
            &["button", "1", "media:nope"],
            &["dpi", "1", "1700"],
            &["dpi", "1", "off"],
            &["fire", "2"],
            &["light", "static", "9"],
        ] {
            assert!(set(&mut config, args).is_err(), "{args:?}");
        }
    }
}
