//! Files on disk: configuration, exported profiles and the device backup.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use common::files::{self, write_atomic};
use serde::{Deserialize, Serialize};

use crate::{
    boards::Board,
    device::{self, Snapshot},
    model::{Action, Config, Macro, Profile, Settings},
};

pub fn config_path() -> PathBuf {
    files::config_dir("redragon").join("config.json")
}

/// Folder for things kept about one keyboard.
pub fn data_dir(board: &Board) -> PathBuf {
    files::data_dir("redragon").join(board.id)
}

pub fn backup_path(board: &Board) -> PathBuf {
    data_dir(board).join("original-settings.json")
}

pub fn load() -> Result<Option<Config>> {
    let mut config: Option<Config> = files::load_config(&config_path())?;
    if let Some(config) = &mut config {
        config.sanitize();
    }
    Ok(config)
}

pub fn save(config: &Config) -> Result<()> {
    write_atomic(&config_path(), &serde_json::to_vec(config)?)
}

#[derive(Serialize, Deserialize)]
struct Backup {
    keyboard: String,
    profile: Vec<u8>,
    keys: Vec<u8>,
}

pub fn save_backup(path: &Path, board: &Board, snapshot: &Snapshot) -> Result<()> {
    let backup = Backup {
        keyboard: board.id.into(),
        profile: snapshot.profile.clone(),
        keys: snapshot.keys.clone(),
    };
    write_atomic(path, &serde_json::to_vec(&backup)?)
}

pub fn load_backup(path: &Path, board: &Board) -> Result<Snapshot> {
    let text = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let backup: Backup = serde_json::from_slice(&text).context("invalid backup file")?;
    check_keyboard(&backup.keyboard, board)?;
    Ok(Snapshot {
        profile: backup.profile,
        keys: backup.keys,
    })
}

/// Reads the device, and keeps the very first state seen as the backup.
pub fn read_with_backup(board: &'static Board) -> Result<Snapshot> {
    let snapshot = device::open(board)?.read()?;
    let path = backup_path(board);
    if !path.exists() {
        save_backup(&path, board, &snapshot)?;
    }
    Ok(snapshot)
}

/// A profile together with the macros it uses.
#[derive(Serialize, Deserialize)]
struct Bundle {
    keyboard: String,
    profile: Profile,
    macros: Vec<Macro>,
}

pub fn export_profile(path: &Path, board: &Board, config: &Settings, index: usize) -> Result<()> {
    let profile = config.profiles.get(index).context("no such profile")?;
    let profile = profile.clone();
    let macros = config
        .macros
        .iter()
        .filter(|m| profile.keys.values().any(|a| *a == Action::Macro(m.id)))
        .cloned()
        .collect();
    write_atomic(
        path,
        &serde_json::to_vec_pretty(&Bundle {
            keyboard: board.id.into(),
            profile,
            macros,
        })?,
    )
}

/// Adds the profile to `config`, giving its macros fresh ids.
pub fn import_profile(path: &Path, board: &Board, config: &mut Settings) -> Result<()> {
    let text = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let bundle: Bundle = serde_json::from_slice(&text).context("not a profile file")?;
    check_keyboard(&bundle.keyboard, board)?;
    merge_bundle(bundle, board, config);
    Ok(())
}

/// Keys are stored by position, which means nothing on another model.
fn check_keyboard(id: &str, board: &Board) -> Result<()> {
    let name = crate::boards::find(id).map_or(id, |b| b.name);
    ensure!(id == board.id, "this file is for another keyboard: {name}");
    Ok(())
}

fn merge_bundle(mut bundle: Bundle, board: &Board, config: &mut Settings) {
    bundle.profile.sanitize(board);
    let mut ids = std::collections::BTreeMap::new();
    for mut mac in bundle.macros {
        let id = config.next_macro_id();
        ids.insert(mac.id, id);
        mac.id = id;
        config.macros.push(mac);
    }
    bundle.profile.keys.retain(|_, action| match action {
        Action::Macro(id) => match ids.get(id) {
            Some(new) => {
                *id = *new;
                true
            }
            None => false,
        },
        _ => true,
    });
    config.profiles.push(bundle.profile);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{boards::BOARDS, model::Repeat};

    #[test]
    fn imported_macros_get_fresh_ids() {
        let mac = |id, name: &str| Macro {
            id,
            name: name.into(),
            repeat: Repeat::Times(1),
            events: vec![],
        };
        let board = BOARDS[0];
        let mut config = Settings {
            macros: vec![mac(1, "mine")],
            ..Settings::new(board)
        };
        let mut profile = Profile::new("imported", board);
        profile.keys.insert(3, Action::Macro(1));
        profile.keys.insert(4, Action::Macro(77));
        merge_bundle(
            Bundle {
                keyboard: board.id.into(),
                profile,
                macros: vec![mac(1, "theirs")],
            },
            board,
            &mut config,
        );
        assert_eq!(config.macros[1].id, 2);
        let imported = config.profiles.get(1).unwrap();
        assert_eq!(imported.keys.get(&3), Some(&Action::Macro(2)));
        assert_eq!(imported.keys.get(&4), None);
    }

    #[test]
    fn files_for_other_keyboards_are_refused() {
        assert!(check_keyboard(BOARDS[0].id, BOARDS[0]).is_ok());
        assert!(check_keyboard("k999", BOARDS[0]).is_err());
    }

    #[test]
    fn settings_of_unknown_keyboards_are_kept() {
        let mut config = Config::default();
        let settings = config.settings(BOARDS[0]).clone();
        config.keyboards.insert("k999".into(), settings);
        let text = serde_json::to_vec(&config).unwrap();
        let mut loaded: Config = serde_json::from_slice(&text).unwrap();
        loaded.sanitize();
        assert_eq!(loaded, config);
    }

    #[test]
    fn config_survives_json() {
        let mut config = Config::default();
        let settings = config.settings(BOARDS[0]);
        settings
            .profiles
            .get_or_first_mut(0)
            .keys
            .insert(5, Action::Disabled);
        let text = serde_json::to_vec(&config).unwrap();
        assert_eq!(serde_json::from_slice::<Config>(&text).unwrap(), config);
    }
}
