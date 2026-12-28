use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Root(PathBuf);

impl Root {
    pub fn from_env() -> Self {
        Self(std::env::var_os("DCC_ROOT").map_or_else(|| PathBuf::from("/"), PathBuf::from))
    }

    #[cfg(test)]
    pub fn new(path: &Path) -> Self {
        Self(path.to_path_buf())
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }

    pub fn text(&self, relative: &str) -> Option<String> {
        read_text(&self.path(relative))
    }
}

pub fn user_config(file: &str) -> Option<PathBuf> {
    user_folder("XDG_CONFIG_HOME", ".config", file)
}

pub fn user_cache(file: &str) -> Option<PathBuf> {
    user_folder("XDG_CACHE_HOME", ".cache", file)
}

fn user_folder(variable: &str, fallback: &str, file: &str) -> Option<PathBuf> {
    let base = std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(fallback)))?;
    Some(base.join("dream-control-center").join(file))
}

pub fn read_text(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

pub fn read_number(path: &Path) -> Option<i64> {
    read_text(path)?.parse().ok()
}

pub fn sorted_entries(path: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(path) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    paths
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}
