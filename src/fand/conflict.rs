use std::fs;
use std::process::Command;

use super::service;
use super::system::{Failure, is_active, run};
use crate::hwmon;
use crate::root::{Root, file_name, read_text, sorted_entries, user_config};

const STATE_FILE: &str = "stopped-blockers";

const PROTECTED: [&str; 24] = [
    "systemd-",
    "user@",
    "getty@",
    "serial-getty@",
    "dbus",
    "polkit",
    "display-manager",
    "sddm",
    "gdm",
    "lightdm",
    "lxdm",
    "ly",
    "greetd",
    "plasmalogin",
    "cosmic-greeter",
    "NetworkManager",
    "wpa_supplicant",
    "iwd",
    "connman",
    "dhcpcd",
    "sshd",
    "udisks2",
    "rtkit-daemon",
    "accounts-daemon",
];

const LIKELY: [&str; 9] = [
    "fan", "cool", "liquid", "openlink", "corsair", "nbfc", "thermal", "nzxt", "aio",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocker {
    pub name: String,
    pub unit: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Temporary,
    Permanent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub blocker: Blocker,
    pub mode: Mode,
    pub date: String,
}

fn builtin() -> Vec<Blocker> {
    vec![Blocker {
        name: "CoolerControl".to_string(),
        unit: "coolercontrold".to_string(),
    }]
}

pub fn active(root: &Root) -> Vec<Blocker> {
    let builtin = builtin();
    let mut found: Vec<Blocker> = builtin
        .iter()
        .filter(|blocker| is_active(&blocker.unit))
        .cloned()
        .collect();
    if unknown_control(root) {
        found.extend(
            read_saved()
                .into_iter()
                .map(|entry| entry.blocker)
                .filter(|blocker| !builtin.iter().any(|known| known.unit == blocker.unit))
                .filter(|blocker| is_active(&blocker.unit)),
        );
    }
    found
}

pub fn stopped() -> Vec<Stopped> {
    read_saved()
        .into_iter()
        .filter(|entry| !is_active(&entry.blocker.unit))
        .collect()
}

pub fn unknown_control(root: &Root) -> bool {
    fans_in_manual_mode(root) && !is_active(service::UNIT)
}

pub fn running_services() -> Vec<String> {
    Command::new("systemctl")
        .args([
            "list-units",
            "--type=service",
            "--state=running",
            "--no-legend",
            "--plain",
        ])
        .output()
        .map(|output| selectable(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default()
}

fn selectable(listing: &str) -> Vec<String> {
    let mut units: Vec<String> = listing
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter_map(|unit| unit.strip_suffix(".service"))
        .filter(|unit| *unit != service::UNIT && !is_protected(unit))
        .map(str::to_string)
        .collect();
    units.sort_by_key(|unit| (!is_likely(unit), unit.to_lowercase()));
    units
}

fn is_protected(unit: &str) -> bool {
    PROTECTED.iter().any(|entry| {
        if entry.ends_with(['-', '@']) {
            unit.starts_with(entry)
        } else {
            unit == *entry
                || unit.starts_with(&format!("{entry}-"))
                || unit.starts_with(&format!("{entry}@"))
        }
    })
}

fn is_likely(unit: &str) -> bool {
    let lower = unit.to_lowercase();
    LIKELY.iter().any(|word| lower.contains(word))
}

fn fans_in_manual_mode(root: &Root) -> bool {
    hwmon::board_chips(root).iter().any(|chip| {
        sorted_entries(&chip.path).iter().any(|path| {
            let name = file_name(path);
            name.starts_with("pwm")
                && name.ends_with("_enable")
                && read_text(path).as_deref() == Some("1")
        })
    })
}

pub fn stop(blocker: &Blocker, mode: Mode) -> Result<(), Failure> {
    let exe = std::env::current_exe().map_err(|_| Failure::Failed)?;
    let mut command = Command::new("pkexec");
    command
        .args([
            "sh",
            "-c",
            r#"systemctl stop "$1" || exit 1; if systemctl is-active --quiet "$4"; then systemctl restart "$4"; else "$2" --fan-restore; fi; [ "$3" != permanent ] || systemctl disable "$1""#,
            "dream-control-center",
        ])
        .arg(&blocker.unit)
        .arg(exe)
        .arg(mode_word(mode))
        .arg(service::UNIT);
    let result = run(&mut command);
    if is_active(&blocker.unit) {
        return Err(result.err().unwrap_or(Failure::Failed));
    }
    match result {
        Ok(()) => {
            remember(blocker, mode);
            Ok(())
        }
        Err(Failure::Cancelled) => Err(Failure::Cancelled),
        Err(Failure::Failed) => {
            remember(blocker, Mode::Temporary);
            Err(Failure::Failed)
        }
    }
}

pub fn start(entry: &Stopped) -> Result<(), Failure> {
    let unit = entry.blocker.unit.as_str();
    let mut command = Command::new("pkexec");
    command.arg("systemctl");
    match entry.mode {
        Mode::Temporary => command.args(["start", unit]),
        Mode::Permanent => command.args(["enable", "--now", unit]),
    };
    run(&mut command)?;
    if !is_active(unit) {
        return Err(Failure::Failed);
    }
    forget(unit);
    Ok(())
}

fn mode_word(mode: Mode) -> &'static str {
    match mode {
        Mode::Temporary => "temporary",
        Mode::Permanent => "permanent",
    }
}

fn today() -> String {
    Command::new("date")
        .arg("+%x")
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default()
}

fn read_saved() -> Vec<Stopped> {
    user_config(STATE_FILE)
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| parse_saved(&text))
        .unwrap_or_default()
}

fn parse_saved(text: &str) -> Vec<Stopped> {
    text.lines().filter_map(parse_saved_line).collect()
}

fn parse_saved_line(line: &str) -> Option<Stopped> {
    let mut parts: Vec<&str> = line.split('\t').collect();
    if parts.len() == 1 {
        parts = line.split_whitespace().collect();
    }
    let unit = parts.first().filter(|unit| !unit.is_empty())?.to_string();
    let mode = match parts.get(1).copied() {
        Some("permanent") => Mode::Permanent,
        Some("temporary") | None => Mode::Temporary,
        Some(_) => return None,
    };
    let name = parts
        .get(2)
        .map(|name| name.to_string())
        .or_else(|| {
            builtin()
                .into_iter()
                .find(|blocker| blocker.unit == unit)
                .map(|blocker| blocker.name)
        })
        .unwrap_or_else(|| unit.clone());
    let date = parts
        .get(3)
        .map(|date| date.to_string())
        .unwrap_or_default();
    Some(Stopped {
        blocker: Blocker { name, unit },
        mode,
        date,
    })
}

fn format_saved(entries: &[Stopped]) -> String {
    entries
        .iter()
        .map(|entry| {
            format!(
                "{}\t{}\t{}\t{}\n",
                entry.blocker.unit,
                mode_word(entry.mode),
                entry.blocker.name,
                entry.date
            )
        })
        .collect()
}

fn write_saved(entries: &[Stopped]) {
    let Some(path) = user_config(STATE_FILE) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Err(error) = fs::write(&path, format_saved(entries)) {
        eprintln!("{}: {error}", path.display());
    }
}

fn remember(blocker: &Blocker, mode: Mode) {
    let mut entries = read_saved();
    entries.retain(|entry| entry.blocker.unit != blocker.unit);
    entries.push(Stopped {
        blocker: blocker.clone(),
        mode,
        date: today(),
    });
    write_saved(&entries);
}

fn forget(unit: &str) {
    let mut entries = read_saved();
    entries.retain(|entry| entry.blocker.unit != unit);
    write_saved(&entries);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_chip(name: &str, enable: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let chip = dir.path().join("sys/class/hwmon/hwmon0");
        fs::create_dir_all(&chip).unwrap();
        fs::write(chip.join("name"), name).unwrap();
        fs::write(chip.join("pwm1_enable"), enable).unwrap();
        dir
    }

    #[test]
    fn manual_mode_is_detected() {
        let manual = fake_chip("nct6687", "1");
        assert!(fans_in_manual_mode(&Root::new(manual.path())));
        let automatic = fake_chip("nct6687", "2");
        assert!(!fans_in_manual_mode(&Root::new(automatic.path())));
    }

    #[test]
    fn graphics_card_fan_is_ignored() {
        let dir = fake_chip("amdgpu", "1");
        assert!(!fans_in_manual_mode(&Root::new(dir.path())));
    }

    #[test]
    fn saved_programs_survive_a_round_trip() {
        let entries = vec![Stopped {
            blocker: Blocker {
                name: "My Fan Tool".into(),
                unit: "my-fan-tool".into(),
            },
            mode: Mode::Permanent,
            date: "27.12.2026".into(),
        }];
        assert_eq!(parse_saved(&format_saved(&entries)), entries);
    }

    #[test]
    fn reads_older_state_files() {
        let first = parse_saved("coolercontrold");
        assert_eq!(first[0].blocker.name, "CoolerControl");
        assert_eq!(first[0].mode, Mode::Temporary);
        assert_eq!(
            parse_saved("coolercontrold permanent")[0].mode,
            Mode::Permanent
        );
        assert_eq!(
            parse_saved("coolercontrold\tpermanent\tCoolerControl")[0].date,
            ""
        );
    }

    #[test]
    fn important_services_cannot_be_selected() {
        let listing = "\
sddm.service loaded active running Display Manager
systemd-logind.service loaded active running Login
dbus-broker.service loaded active running Bus
NetworkManager.service loaded active running Network
user@1000.service loaded active running User
bluetooth.service loaded active running Bluetooth
lyrics.service loaded active running Lyrics
OpenLinkHub.service loaded active running Corsair
dream-control-center-fand.service loaded active running Own";
        assert_eq!(selectable(listing), ["OpenLinkHub", "bluetooth", "lyrics"]);
    }
}
