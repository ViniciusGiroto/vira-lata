//! The configuration file.

use std::path::PathBuf;

use anyhow::Result;
use common::files;

use crate::model::Config;

pub fn config_path() -> PathBuf {
    files::config_dir("fortrek").join("config.json")
}

pub fn load() -> Result<Option<Config>> {
    let mut config: Option<Config> = files::load_config(&config_path())?;
    if let Some(config) = &mut config {
        config.sanitize();
    }
    Ok(config)
}

pub fn save(config: &Config) -> Result<()> {
    files::write_atomic(&config_path(), &serde_json::to_vec_pretty(config)?)
}
