use std::fs;

use crate::root::user_config;

const FILE: &str = "settings";

#[derive(Clone, Copy)]
pub enum Flag {
    FreeCurves,
    NoTray,
    AutoReport,
}

impl Flag {
    fn word(self) -> &'static str {
        match self {
            Self::FreeCurves => "free-curves",
            Self::NoTray => "no-tray",
            Self::AutoReport => "auto-report",
        }
    }
}

pub fn is_on(flag: Flag) -> bool {
    lines().iter().any(|line| line == flag.word())
}

pub fn set(flag: Flag, on: bool) {
    let Some(path) = user_config(FILE) else {
        return;
    };
    let mut lines = lines();
    lines.retain(|line| line != flag.word());
    if on {
        lines.push(flag.word().to_string());
    }
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Err(error) = fs::write(&path, lines.join("\n")) {
        eprintln!("{}: {error}", path.display());
    }
}

fn lines() -> Vec<String> {
    user_config(FILE)
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| {
            text.lines()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect()
        })
        .unwrap_or_default()
}
