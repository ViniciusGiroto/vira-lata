//! Files kept for a driver.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

fn base(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback)
        })
}

/// `~/.config/DRIVER`
pub fn config_dir(driver: &str) -> PathBuf {
    base("XDG_CONFIG_HOME", ".config").join(driver)
}

/// `~/.local/share/DRIVER`
pub fn data_dir(driver: &str) -> PathBuf {
    base("XDG_DATA_HOME", ".local/share").join(driver)
}

/// Replaces a file in one step, so that a crash cannot leave half of it. Only the
/// user can read the result, because macros may hold things like passwords.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let write = || {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    };
    write()
        .inspect_err(|_| {
            fs::remove_file(&tmp).ok();
        })
        .with_context(|| format!("cannot write {}", path.display()))
}

/// Renames a file that cannot be used, without replacing one set aside before.
fn set_aside(path: &Path) -> Result<PathBuf> {
    let mut aside = path.with_extension("json.bad");
    let mut n = 1;
    while aside.exists() {
        n += 1;
        aside = path.with_extension(format!("json.bad{n}"));
    }
    fs::rename(path, &aside).with_context(|| format!("cannot move {}", path.display()))?;
    Ok(aside)
}

/// `None` when there is no configuration yet. An unreadable file is moved aside
/// instead of being overwritten later.
pub fn load_config<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if !path.exists() {
        return Ok(None);
    }
    let loaded = fs::read(path)
        .map_err(anyhow::Error::new)
        .and_then(|text| Ok(serde_json::from_slice(&text)?));
    match loaded {
        Ok(config) => Ok(Some(config)),
        Err(e) => {
            let aside = set_aside(path)?;
            Err(e.context(format!(
                "unusable configuration, moved to {}",
                aside.display()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn saves_loads_and_sets_bad_files_aside() {
        let dir = std::env::temp_dir().join(format!("viralata-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let load = || load_config::<Vec<u8>>(&path);
        assert_eq!(load().unwrap(), None);
        write_atomic(&path, b"[1, 2]").unwrap();
        assert_eq!(load().unwrap(), Some(vec![1, 2]));
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no temporary file");
        fs::write(&path, "nonsense").unwrap();
        assert!(load().is_err());
        assert!(!path.exists() && dir.join("config.json.bad").exists());
        fs::write(&path, "more nonsense").unwrap();
        assert!(load().is_err());
        let kept = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
        assert_eq!(kept("config.json.bad"), "nonsense");
        assert_eq!(kept("config.json.bad2"), "more nonsense");
        fs::remove_dir_all(dir).unwrap();
    }
}
