pub mod config;
pub mod conflict;
pub mod curve;
pub mod profile;
pub mod service;
pub mod system;
pub mod temps;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use self::config::Sensor;
use self::temps::Temps;
use crate::hwmon::{self, FanKind};
use crate::root::{Root, read_text};

const INTERVAL: Duration = Duration::from_secs(2);
const MAX_FAILED_TICKS: u32 = 3;
const MANUAL: &str = "1";

struct ControlledFan {
    chip: PathBuf,
    index: u32,
    kind: FanKind,
    sensor: Sensor,
    curve: config::Curve,
}

pub fn run(config_path: &Path) -> i32 {
    let root = Root::from_env();
    let settings = match config::load(config_path) {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    if settings.is_empty() {
        println!("no fan curves configured");
        return 0;
    }
    let fans = match resolve(&root, &settings) {
        Ok(fans) => fans,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let wanted: Vec<Sensor> = fans.iter().map(|fan| fan.sensor.clone()).collect();
    let mut temps = Temps::default();
    let mut failed = 0;
    loop {
        temps = Temps::read(&root, &wanted).smoothed(&temps);
        let result = if temps.cpu.is_some() {
            take_control(&fans).and_then(|()| apply(&fans, &temps))
        } else {
            Err("CPU temperature not readable".to_string())
        };
        match result {
            Ok(()) => failed = 0,
            Err(error) => {
                eprintln!("{error}");
                failed += 1;
                if failed >= MAX_FAILED_TICKS {
                    eprintln!("giving up, fans go back to the BIOS");
                    return 1;
                }
            }
        }
        thread::sleep(INTERVAL);
    }
}

pub fn restore_bios(root: &Root) -> usize {
    let mut restored = 0;
    for chip in hwmon::board_chips(root) {
        for index in writable_pwm_indexes(&chip.path) {
            let enable = chip.path.join(format!("pwm{index}_enable"));
            if enable.exists()
                && bios_modes(&chip.name)
                    .iter()
                    .any(|mode| fs::write(&enable, mode).is_ok())
            {
                restored += 1;
            }
        }
    }
    restored
}

fn bios_modes(chip: &str) -> &'static [&'static str] {
    match chip {
        "nct6683" | "nct6686" | "nct6687" => &["2", "99"],
        name if name.starts_with("nct6") => &["5"],
        _ => &["2"],
    }
}

fn resolve(root: &Root, settings: &[config::FanSetting]) -> Result<Vec<ControlledFan>, String> {
    let chips = hwmon::board_chips(root);
    settings
        .iter()
        .map(|setting| {
            let chip = chips
                .iter()
                .find(|chip| chip.name == setting.chip)
                .ok_or_else(|| format!("chip {} not found", setting.chip))?;
            if !writable_pwm_indexes(&chip.path).contains(&setting.index) {
                return Err(format!(
                    "{} fan {} is not controllable",
                    setting.chip, setting.index
                ));
            }
            let kind = hwmon::fan_kind(&chip.path, setting.index);
            Ok(ControlledFan {
                chip: chip.path.clone(),
                index: setting.index,
                kind,
                sensor: setting.sensor.clone(),
                curve: config::raise_to(setting.curve.clone(), config::min_percent(kind)),
            })
        })
        .collect()
}

fn take_control(fans: &[ControlledFan]) -> Result<(), String> {
    for fan in fans {
        let enable = fan.chip.join(format!("pwm{}_enable", fan.index));
        if read_text(&enable).as_deref() != Some(MANUAL) {
            write(&enable, MANUAL)?;
        }
    }
    Ok(())
}

fn apply(fans: &[ControlledFan], temps: &Temps) -> Result<(), String> {
    for fan in fans {
        let percent = match temps.for_fan(&fan.sensor, fan.kind) {
            Some((_, temp)) if !temps.too_hot() => curve::percent_at(&fan.curve, temp),
            _ => 100,
        };
        let value = (u32::from(percent) * 255 + 50) / 100;
        write(
            &fan.chip.join(format!("pwm{}", fan.index)),
            &value.to_string(),
        )?;
    }
    Ok(())
}

fn writable_pwm_indexes(chip: &Path) -> Vec<u32> {
    let Ok(entries) = fs::read_dir(chip) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let index = path
                .file_name()?
                .to_str()?
                .strip_prefix("pwm")?
                .parse::<u32>()
                .ok()?;
            let writable = path
                .metadata()
                .is_ok_and(|meta| meta.permissions().mode() & 0o200 != 0);
            writable.then_some(index)
        })
        .collect()
}

fn write(path: &Path, value: &str) -> Result<(), String> {
    fs::write(path, value).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_board(files: &[(&str, &str)]) -> tempfile::TempDir {
        fake_chip("nct6687", files)
    }

    fn fake_chip(name: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let chip = dir.path().join("sys/class/hwmon/hwmon0");
        fs::create_dir_all(&chip).unwrap();
        fs::write(chip.join("name"), name).unwrap();
        for (file, value) in files {
            fs::write(chip.join(file), value).unwrap();
        }
        dir
    }

    fn cpu(temp: f32) -> Temps {
        Temps {
            cpu: Some(temp),
            ..Temps::default()
        }
    }

    fn chip_path(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("sys/class/hwmon/hwmon0")
    }

    #[test]
    fn applies_curve_to_pwm_file() {
        let dir = fake_board(&[("fan1_input", "900"), ("pwm1", "0"), ("pwm1_enable", "2")]);
        let root = Root::new(dir.path());
        let settings = config::parse("nct6687 1 30:20 50:40 70:80").unwrap();
        let fans = resolve(&root, &settings).unwrap();
        take_control(&fans).unwrap();
        apply(&fans, &cpu(60.0)).unwrap();
        assert_eq!(
            fs::read_to_string(chip_path(&dir).join("pwm1_enable")).unwrap(),
            MANUAL
        );
        assert_eq!(
            fs::read_to_string(chip_path(&dir).join("pwm1")).unwrap(),
            "153"
        );
    }

    #[test]
    fn pump_and_hot_processor_are_protected() {
        let dir = fake_board(&[
            ("pwm1", "0"),
            ("pwm1_enable", "2"),
            ("fan1_label", "Pump Fan"),
        ]);
        let settings = config::parse("nct6687 1 30:20 100:20").unwrap();
        let fans = resolve(&Root::new(dir.path()), &settings).unwrap();
        let pwm = chip_path(&dir).join("pwm1");
        apply(&fans, &cpu(40.0)).unwrap();
        assert_eq!(fs::read_to_string(&pwm).unwrap(), "153");
        apply(&fans, &cpu(95.0)).unwrap();
        assert_eq!(fs::read_to_string(&pwm).unwrap(), "255");
    }

    #[test]
    fn restore_sets_all_writable_fans_back_to_bios() {
        let dir = fake_board(&[
            ("pwm1", "150"),
            ("pwm1_enable", "1"),
            ("pwm2", "90"),
            ("pwm2_enable", "1"),
        ]);
        let restored = restore_bios(&Root::new(dir.path()));
        assert_eq!(restored, 2);
        assert_eq!(
            fs::read_to_string(chip_path(&dir).join("pwm2_enable")).unwrap(),
            "2"
        );
    }

    #[test]
    fn restore_uses_the_mode_of_the_chip() {
        let dir = fake_chip("nct6798", &[("pwm1", "150"), ("pwm1_enable", "1")]);
        assert_eq!(restore_bios(&Root::new(dir.path())), 1);
        assert_eq!(
            fs::read_to_string(chip_path(&dir).join("pwm1_enable")).unwrap(),
            "5"
        );
    }

    #[test]
    fn restore_leaves_the_graphics_card_alone() {
        let dir = fake_chip("amdgpu", &[("pwm1", "150"), ("pwm1_enable", "1")]);
        assert_eq!(restore_bios(&Root::new(dir.path())), 0);
        assert_eq!(
            fs::read_to_string(chip_path(&dir).join("pwm1_enable")).unwrap(),
            "1"
        );
    }

    #[test]
    fn unknown_fan_is_an_error() {
        let dir = fake_board(&[("pwm1", "0"), ("pwm1_enable", "2")]);
        let settings = config::parse("nct6687 4 30:20").unwrap();
        assert!(resolve(&Root::new(dir.path()), &settings).is_err());
    }
}
