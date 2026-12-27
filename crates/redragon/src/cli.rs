//! Command-line entry points, mostly for diagnostics and recovery.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use redragon::{
    animation::Animator,
    boards::{self, BOARDS, Board},
    device::{self, Presence},
    model::{Config, Lighting},
    protocol, store,
};

const HELP: &str = "\
redragon - configure Redragon keyboards

  redragon list             show the supported keyboards
  redragon probe            read the keyboard and print its settings (no writes)
  redragon backup [FILE]    save lighting settings and key assignments
  redragon restore [FILE]   write such a backup back to the keyboard
  redragon apply [PROFILE]  write a saved profile (default: the active one)
  redragon animate          play the chosen animation without the window
  redragon calibrate        check every key and colour with your help
  redragon udev-rule        print the udev rule that grants access
  redragon --version        print the version

Commands use the connected keyboard, preferring the one last shown in the Vira-lata app.
Add --keyboard ID to choose another; \"redragon list\" shows the ids.
";

/// The keyboard to act on: the requested one, or else a connected one.
fn choose(wanted: Option<&str>, config: Option<&Config>) -> Result<&'static Board> {
    if let Some(id) = wanted {
        return match boards::find(id) {
            Some(board) => Ok(board),
            None => bail!("unknown keyboard {id}; see `redragon list`"),
        };
    }
    let connected = device::scan();
    let last = config.map(Config::active_board);
    let preferred = connected
        .iter()
        .find(|(b, _)| last.is_some_and(|l| l.id == b.id));
    match preferred.or(connected.first()) {
        Some((_, Presence::NoPermission)) => bail!(
            "no permission to open the keyboard; install the rule printed by `redragon udev-rule`"
        ),
        Some((board, _)) => Ok(board),
        None => bail!("no supported keyboard is connected"),
    }
}

fn list() {
    let connected = device::scan();
    for board in BOARDS {
        let state = match connected.iter().find(|(b, _)| b.id == board.id) {
            Some((_, Presence::Ready)) => "connected",
            Some(_) => "connected, no permission",
            None => "not connected",
        };
        println!("{:12} {} ({state})", board.id, board.name);
    }
}

fn probe(board: &'static Board) -> Result<()> {
    println!("keyboard: {}", board.name);
    let snapshot = device::open(board)?.read()?;
    let mut light = Lighting::new(board);
    protocol::decode_profile(board, &snapshot.profile, &mut light);
    println!("profile block: {:02x?}", snapshot.profile);
    println!("effect: {}", board.effect(light.mode).name);
    let mode = light.current().context("unknown effect")?;
    println!(
        "speed {}, brightness {}, colour {}",
        mode.speed + 1,
        mode.brightness,
        if mode.random {
            "multicolour".into()
        } else {
            (mode.color + 1).to_string()
        }
    );
    let keys = protocol::decode_keys(board, &snapshot.keys);
    println!("keys with a non-factory function: {}", keys.len());
    for (index, action) in keys {
        let label = board.keys.get(index).map_or("?", |key| key.label);
        println!("  {label}: {}", action.describe());
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<()> {
    let mut wanted = None;
    let mut rest = Vec::new();
    let mut given = args.iter();
    while let Some(arg) = given.next() {
        if arg == "--keyboard" {
            let id = given.next();
            wanted = Some(id.context("--keyboard needs an id; see `redragon list`")?);
        } else {
            rest.push(arg);
        }
    }
    let args = rest;
    let command = args.first().map_or("help", |a| a.as_str());

    // These need no keyboard.
    match command {
        "list" => {
            list();
            return Ok(());
        }
        "udev-rule" => {
            print!("{}", redragon::UDEV_RULE);
            return Ok(());
        }
        "--version" | "-V" => {
            println!("redragon {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            return Ok(());
        }
        "probe" | "backup" | "restore" | "apply" | "animate" | "calibrate" => {}
        other => bail!("unknown command {other}\n\n{HELP}"),
    }

    let config = store::load()?;
    let board = choose(wanted.map(String::as_str), config.as_ref())?;
    let argument = args.get(1);
    let file = || argument.map_or_else(|| store::backup_path(board), PathBuf::from);
    match command {
        "probe" => probe(board),
        "calibrate" => crate::calibrate::run(board),
        "backup" => {
            let path = file();
            if path.exists() {
                bail!("{} already exists", path.display());
            }
            store::save_backup(&path, board, &device::open(board)?.read()?)?;
            println!("saved {}", path.display());
            Ok(())
        }
        "restore" => {
            let snapshot = store::load_backup(&file(), board)?;
            device::open(board)?.restore(&snapshot)?;
            println!("restored");
            Ok(())
        }
        "apply" => {
            let Some(settings) = config.as_ref().and_then(|c| c.keyboards.get(board.id)) else {
                bail!("there are no saved profiles for the {} yet", board.name);
            };
            let profile = match argument {
                None => settings.profiles.get_or_first(settings.active),
                Some(name) => match settings.profiles.iter().find(|p| p.name == **name) {
                    Some(profile) => profile,
                    None => bail!("no profile called {name}"),
                },
            };
            store::read_with_backup(board)?;
            device::open(board)?.apply(profile, &settings.macros)?;
            println!("applied {}", profile.name);
            Ok(())
        }
        "animate" => {
            let settings = config.unwrap_or_default().settings(board).animation.clone();
            let keyboard = device::open(board)?;
            let mut animator = Animator::new(board);
            println!("Running. Press Ctrl+C to stop.");
            let step = std::time::Duration::from_millis(33);
            loop {
                keyboard.stream(&animator.frame(step.as_secs_f32(), &settings))?;
                std::thread::sleep(step);
            }
        }
        other => bail!("unknown command {other}"),
    }
}
