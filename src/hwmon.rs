use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::root::{Root, file_name, read_number, read_text, sorted_entries};

const GPU_CHIPS: [&str; 4] = ["amdgpu", "nouveau", "i915", "xe"];
const CPU_CHIPS: [&str; 3] = ["k10temp", "zenpower", "coretemp"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanKind {
    Cpu,
    Pump,
    System,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fan {
    pub kind: FanKind,
    pub number: i32,
    pub rpm: i32,
    pub chip: String,
    pub channel: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TempKind {
    Board,
    Vrm,
    Chipset,
    Ssd,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Temp {
    pub kind: TempKind,
    pub number: i32,
    pub celsius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Cpu,
    Gpu,
    Ssd,
    Memory,
    Board,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub key: String,
    pub kind: ChipKind,
    pub chip: String,
    pub number: i32,
    pub label: String,
    pub celsius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanAccess {
    Controllable,
    ReadOnly,
    Missing,
}

#[derive(Clone, Debug)]
pub struct Sensors {
    pub cpu_temp: Option<f32>,
    pub fans: Vec<Fan>,
    pub headers: Vec<Fan>,
    pub silent_fans: i32,
    pub temps: Vec<Temp>,
    pub readings: Vec<Reading>,
    pub fan_access: FanAccess,
    pub fan_chips: Vec<String>,
}

pub struct Chip {
    pub path: PathBuf,
    pub name: String,
}

pub fn read(root: &Root) -> Sensors {
    let chips = chips(root);
    let mut fans = Vec::new();
    let mut headers = Vec::new();
    let mut fan_chips = Vec::new();
    let mut controllable = false;
    for chip in chips
        .iter()
        .filter(|chip| !GPU_CHIPS.contains(&chip.name.as_str()))
    {
        let found = chip_fans(chip);
        if !found.is_empty() {
            fan_chips.push(chip.name.clone());
            controllable |= has_writable_pwm(&chip.path);
        }
        headers.extend(
            found
                .iter()
                .filter(|fan| is_writable_pwm(&chip.path.join(format!("pwm{}", fan.channel))))
                .cloned(),
        );
        fans.extend(found);
    }
    let fan_access = match (fans.is_empty(), controllable) {
        (true, _) => FanAccess::Missing,
        (false, true) => FanAccess::Controllable,
        (false, false) => FanAccess::ReadOnly,
    };
    let total = fans.len();
    fans.retain(|fan| fan.rpm > 0);
    Sensors {
        cpu_temp: cpu_temp(&chips),
        headers,
        silent_fans: (total - fans.len()) as i32,
        fans,
        temps: board_temps(&chips),
        readings: readings(&chips),
        fan_access,
        fan_chips,
    }
}

pub fn board_chips(root: &Root) -> Vec<Chip> {
    let mut chips = chips(root);
    chips.retain(|chip| !GPU_CHIPS.contains(&chip.name.as_str()));
    chips
}

fn chips(root: &Root) -> Vec<Chip> {
    sorted_entries(&root.path("sys/class/hwmon"))
        .into_iter()
        .filter_map(|path| {
            let name = read_text(&path.join("name"))?;
            Some(Chip { path, name })
        })
        .collect()
}

fn inputs(chip: &Path, prefix: &str) -> Vec<(i32, i64, String)> {
    let mut found: Vec<(i32, i64, String)> = sorted_entries(chip)
        .iter()
        .filter_map(|path| {
            let name = file_name(path);
            let index: i32 = name
                .strip_prefix(prefix)?
                .strip_suffix("_input")?
                .parse()
                .ok()?;
            let value = read_number(path)?;
            let label = read_text(&chip.join(format!("{prefix}{index}_label"))).unwrap_or_default();
            Some((index, value, label))
        })
        .collect();
    found.sort_by_key(|entry| entry.0);
    found
}

fn chip_fans(chip: &Chip) -> Vec<Fan> {
    inputs(&chip.path, "fan")
        .into_iter()
        .map(|(index, rpm, label)| {
            let (kind, number) = fan_name(index, &label);
            Fan {
                kind,
                number,
                rpm: rpm as i32,
                chip: chip.name.clone(),
                channel: index.unsigned_abs(),
            }
        })
        .collect()
}

pub fn fan_kind(chip: &Path, channel: u32) -> FanKind {
    let label = read_text(&chip.join(format!("fan{channel}_label"))).unwrap_or_default();
    fan_name(channel as i32, &label).0
}

fn fan_name(index: i32, label: &str) -> (FanKind, i32) {
    let lower = label.to_lowercase();
    let number = trailing_number(&lower);
    if lower.contains("pump") {
        (FanKind::Pump, number.unwrap_or(0))
    } else if lower.contains("cpu") {
        (FanKind::Cpu, number.unwrap_or(0))
    } else if lower.contains("sys") || lower.contains("chassis") || lower.contains("cha") {
        (FanKind::System, number.unwrap_or(index))
    } else {
        (FanKind::Other, index)
    }
}

fn trailing_number(text: &str) -> Option<i32> {
    let digits: String = text
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.chars().rev().collect::<String>().parse().ok()
}

fn has_writable_pwm(chip: &Path) -> bool {
    sorted_entries(chip).iter().any(|path| {
        let name = file_name(path);
        name.strip_prefix("pwm")
            .is_some_and(|rest| rest.parse::<u32>().is_ok())
            && is_writable_pwm(path)
    })
}

fn is_writable_pwm(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.permissions().mode() & 0o200 != 0)
}

fn cpu_temp(chips: &[Chip]) -> Option<f32> {
    let chip = chips
        .iter()
        .find(|chip| CPU_CHIPS.contains(&chip.name.as_str()))?;
    let temps = inputs(&chip.path, "temp");
    let preferred = ["Tctl", "Package id 0", "Tdie"]
        .iter()
        .find_map(|wanted| temps.iter().find(|(_, _, label)| label == wanted));
    preferred
        .or_else(|| temps.first())
        .and_then(|(_, value, _)| celsius(*value))
}

fn board_temps(chips: &[Chip]) -> Vec<Temp> {
    let mut temps: Vec<Temp> = Vec::new();
    let mut ssd = 0;
    for chip in chips {
        let values = inputs(&chip.path, "temp");
        if chip.name == "nvme" {
            if let Some(value) = values.first().and_then(|(_, value, _)| celsius(*value)) {
                ssd += 1;
                temps.push(Temp {
                    kind: TempKind::Ssd,
                    number: ssd,
                    celsius: value,
                });
            }
            continue;
        }
        if GPU_CHIPS.contains(&chip.name.as_str()) || CPU_CHIPS.contains(&chip.name.as_str()) {
            continue;
        }
        for (_, value, label) in values {
            if let (Some(kind), Some(value)) = (temp_kind(&label), celsius(value))
                && !temps.iter().any(|temp| temp.kind == kind)
            {
                temps.push(Temp {
                    kind,
                    number: 0,
                    celsius: value,
                });
            }
        }
    }
    if ssd == 1 {
        temps
            .iter_mut()
            .filter(|temp| temp.kind == TempKind::Ssd)
            .for_each(|temp| temp.number = 0);
    }
    temps.sort_by_key(|temp| (temp.kind, temp.number));
    temps
}

fn readings(chips: &[Chip]) -> Vec<Reading> {
    let mut found = Vec::new();
    for (position, chip) in chips.iter().enumerate() {
        let same = |other: &&Chip| other.name == chip.name;
        let number = chips[..=position].iter().filter(same).count();
        let several = chips.iter().filter(same).count() > 1;
        let id = match number {
            1 => chip.name.clone(),
            _ => format!("{}#{number}", chip.name),
        };
        for (index, value, label) in inputs(&chip.path, "temp") {
            let Some(celsius) = celsius(value) else {
                continue;
            };
            found.push(Reading {
                key: format!("{id}/temp{index}"),
                kind: chip_kind(&chip.name),
                chip: chip.name.clone(),
                number: if several { number as i32 } else { 0 },
                label: if label.is_empty() {
                    format!("temp{index}")
                } else {
                    label
                },
                celsius,
            });
        }
    }
    found
}

fn chip_kind(name: &str) -> ChipKind {
    const BOARD: [&str; 7] = ["nct", "it8", "f71", "w83", "asus", "gigabyte", "acpitz"];
    match name {
        _ if CPU_CHIPS.contains(&name) => ChipKind::Cpu,
        _ if GPU_CHIPS.contains(&name) => ChipKind::Gpu,
        "nvme" | "drivetemp" => ChipKind::Ssd,
        "spd5118" | "jc42" => ChipKind::Memory,
        _ if BOARD.iter().any(|start| name.starts_with(start)) => ChipKind::Board,
        _ => ChipKind::Other,
    }
}

fn temp_kind(label: &str) -> Option<TempKind> {
    let lower = label.to_lowercase();
    if lower.contains("vrm") {
        Some(TempKind::Vrm)
    } else if lower.contains("pch") || lower.contains("chipset") {
        Some(TempKind::Chipset)
    } else if lower == "system" || lower == "motherboard" || lower == "systin" {
        Some(TempKind::Board)
    } else {
        None
    }
}

fn celsius(millidegrees: i64) -> Option<f32> {
    (1_000..=125_000)
        .contains(&millidegrees)
        .then(|| millidegrees as f32 / 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn chip(root: &Path, id: &str, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let path = root.join("sys/class/hwmon").join(id);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("name"), name).unwrap();
        for (file, value) in files {
            fs::write(path.join(file), value).unwrap();
        }
        path
    }

    #[test]
    fn reads_msi_board() {
        let dir = tempfile::tempdir().unwrap();
        chip(
            dir.path(),
            "hwmon0",
            "k10temp",
            &[
                ("temp1_input", "52125"),
                ("temp1_label", "Tctl"),
                ("temp3_input", "47000"),
                ("temp3_label", "Tccd1"),
            ],
        );
        chip(
            dir.path(),
            "hwmon1",
            "nct6687",
            &[
                ("fan1_input", "940"),
                ("fan1_label", "CPU Fan"),
                ("fan2_input", "2100"),
                ("fan2_label", "Pump Fan"),
                ("fan3_input", "720"),
                ("fan3_label", "System Fan #1"),
                ("fan4_input", "0"),
                ("fan4_label", "System Fan #2"),
                ("pwm1", "120"),
                ("temp1_input", "38000"),
                ("temp1_label", "System"),
            ],
        );
        chip(
            dir.path(),
            "hwmon2",
            "amdgpu",
            &[("fan1_input", "900"), ("pwm1", "50")],
        );
        chip(dir.path(), "hwmon3", "nvme", &[("temp1_input", "46850")]);

        let sensors = read(&Root::new(dir.path()));
        assert_eq!(sensors.cpu_temp, Some(52.125));
        assert_eq!(sensors.fan_access, FanAccess::Controllable);
        assert_eq!(sensors.fan_chips, ["nct6687"]);
        assert_eq!(sensors.silent_fans, 1);
        assert_eq!(
            sensors
                .fans
                .iter()
                .map(|fan| (fan.kind, fan.number, fan.rpm))
                .collect::<Vec<_>>(),
            [
                (FanKind::Cpu, 0, 940),
                (FanKind::Pump, 0, 2100),
                (FanKind::System, 1, 720)
            ]
        );
        assert_eq!(sensors.temps.len(), 2);
        assert_eq!(
            sensors
                .readings
                .iter()
                .map(|reading| (reading.key.as_str(), reading.label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("k10temp/temp1", "Tctl"),
                ("k10temp/temp3", "Tccd1"),
                ("nct6687/temp1", "System"),
                ("nvme/temp1", "temp1")
            ]
        );
    }

    #[test]
    fn read_only_pwm_is_not_controllable() {
        let dir = tempfile::tempdir().unwrap();
        let path = chip(
            dir.path(),
            "hwmon0",
            "nct6683",
            &[("fan1_input", "800"), ("pwm1", "120")],
        );
        fs::set_permissions(path.join("pwm1"), fs::Permissions::from_mode(0o444)).unwrap();
        assert_eq!(read(&Root::new(dir.path())).fan_access, FanAccess::ReadOnly);
    }

    #[test]
    fn gpu_fan_alone_means_missing() {
        let dir = tempfile::tempdir().unwrap();
        chip(
            dir.path(),
            "hwmon0",
            "amdgpu",
            &[("fan1_input", "800"), ("pwm1", "120")],
        );
        assert_eq!(read(&Root::new(dir.path())).fan_access, FanAccess::Missing);
    }

    #[test]
    fn same_chips_get_their_own_key() {
        let dir = tempfile::tempdir().unwrap();
        for id in ["hwmon0", "hwmon1"] {
            chip(dir.path(), id, "nvme", &[("temp1_input", "45000")]);
        }
        let readings = read(&Root::new(dir.path())).readings;
        assert_eq!(readings[0].key, "nvme/temp1");
        assert_eq!(readings[1].key, "nvme#2/temp1");
        assert_eq!(readings[1].number, 2);
    }

    #[test]
    fn ignores_impossible_temperatures() {
        assert_eq!(celsius(-128_000), None);
        assert_eq!(celsius(0), None);
        assert_eq!(celsius(255_000), None);
        assert_eq!(celsius(44_500), Some(44.5));
    }
}
