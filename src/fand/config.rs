use std::fs;
use std::path::{Path, PathBuf};

use crate::hwmon::FanKind;

pub const DEFAULT_PATH: &str = "/etc/dream-control-center/fans.conf";
pub const MIN_PERCENT: u8 = 20;
pub const MIN_PUMP_PERCENT: u8 = 60;

pub type Curve = Vec<(f32, u8)>;

pub fn path() -> PathBuf {
    std::env::var_os("DCC_FAN_CONFIG").map_or_else(|| PathBuf::from(DEFAULT_PATH), PathBuf::from)
}

const OWN_SENSOR: &str = "own=";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sensor {
    Cpu,
    Gpu,
    CpuGpu,
    CpuBoard,
    GpuBoard,
    Board,
    Own(Vec<String>),
}

impl Sensor {
    pub fn word(&self) -> String {
        match self {
            Self::Cpu => "cpu".to_string(),
            Self::Gpu => "gpu".to_string(),
            Self::CpuGpu => "hottest".to_string(),
            Self::CpuBoard => "cpu+board".to_string(),
            Self::GpuBoard => "gpu+board".to_string(),
            Self::Board => "board".to_string(),
            Self::Own(keys) => format!("{OWN_SENSOR}{}", keys.join(",")),
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "cpu" => Some(Self::Cpu),
            "gpu" => Some(Self::Gpu),
            "hottest" => Some(Self::CpuGpu),
            "cpu+board" => Some(Self::CpuBoard),
            "gpu+board" => Some(Self::GpuBoard),
            "board" => Some(Self::Board),
            _ => word
                .strip_prefix(OWN_SENSOR)
                .map(|keys| {
                    keys.split(',')
                        .filter(|key| !key.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .filter(|keys| !keys.is_empty())
                .map(Self::Own),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FanSetting {
    pub chip: String,
    pub index: u32,
    pub sensor: Sensor,
    pub curve: Curve,
}

pub fn load(path: &Path) -> Result<Vec<FanSetting>, String> {
    match fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub fn parse(text: &str) -> Result<Vec<FanSetting>, String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(parse_line)
        .collect()
}

fn parse_line(line: &str) -> Result<FanSetting, String> {
    let mut parts = line.split_whitespace();
    let chip = parts
        .next()
        .ok_or_else(|| format!("missing chip name: {line}"))?;
    let index = parts
        .next()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| format!("missing fan number: {line}"))?;
    let mut points: Vec<&str> = parts.collect();
    let sensor = points.first().and_then(|word| Sensor::from_word(word));
    if sensor.is_some() {
        points.remove(0);
    }
    let curve = parse_curve(&points)?;
    Ok(FanSetting {
        chip: chip.to_string(),
        index,
        sensor: sensor.unwrap_or(Sensor::Cpu),
        curve,
    })
}

pub fn parse_curve(points: &[&str]) -> Result<Curve, String> {
    let mut curve = points
        .iter()
        .map(|point| parse_point(point))
        .collect::<Result<Curve, _>>()?;
    if curve.is_empty() {
        return Err("no curve points".to_string());
    }
    curve.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(curve)
}

fn parse_point(text: &str) -> Result<(f32, u8), String> {
    let (temp, percent) = text
        .split_once(':')
        .ok_or_else(|| format!("bad point: {text}"))?;
    let temp: f32 = temp
        .parse()
        .ok()
        .filter(|temp: &f32| temp.is_finite())
        .ok_or_else(|| format!("bad temperature: {text}"))?;
    let percent: u8 = percent
        .parse()
        .map_err(|_| format!("bad percent: {text}"))?;
    Ok((temp, percent.clamp(MIN_PERCENT, 100)))
}

pub fn format(settings: &[FanSetting]) -> String {
    settings
        .iter()
        .map(|fan| {
            format!(
                "{} {} {} {}\n",
                fan.chip,
                fan.index,
                fan.sensor.word(),
                format_curve(&fan.curve)
            )
        })
        .collect()
}

pub fn format_curve(curve: &[(f32, u8)]) -> String {
    curve
        .iter()
        .map(|(temp, percent)| format!("{temp}:{percent}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn min_percent(kind: FanKind) -> u8 {
    match kind {
        FanKind::Pump => MIN_PUMP_PERCENT,
        _ => MIN_PERCENT,
    }
}

pub fn raise_to(mut curve: Curve, min: u8) -> Curve {
    for point in &mut curve {
        point.1 = point.1.max(min);
    }
    curve
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_chip_fan_and_curve() {
        let settings = parse("# fans\nnct6687 1 30:20 50:40 70:80\n").unwrap();
        assert_eq!(
            settings,
            [FanSetting {
                chip: "nct6687".into(),
                index: 1,
                sensor: Sensor::Cpu,
                curve: vec![(30.0, 20), (50.0, 40), (70.0, 80)],
            }]
        );
    }

    #[test]
    fn sorts_points_and_raises_low_speeds() {
        let settings = parse("nct6687 2 70:80 30:5").unwrap();
        assert_eq!(settings[0].curve, [(30.0, MIN_PERCENT), (70.0, 80)]);
    }

    #[test]
    fn reads_the_sensor() {
        let settings = parse("nct6687 3 gpu 30:20 70:80").unwrap();
        assert_eq!(settings[0].sensor, Sensor::Gpu);
        assert_eq!(parse(&format(&settings)).unwrap(), settings);
        let settings = parse("nct6687 3 own=nvme#2/temp1,gpu 30:20").unwrap();
        assert_eq!(
            settings[0].sensor,
            Sensor::Own(vec!["nvme#2/temp1".into(), "gpu".into()])
        );
        assert_eq!(parse(&format(&settings)).unwrap(), settings);
        let settings = parse("nct6687 3 gpu+board 30:20").unwrap();
        assert_eq!(settings[0].sensor, Sensor::GpuBoard);
        assert_eq!(parse(&format(&settings)).unwrap(), settings);
        assert!(parse("nct6687 3 own= 30:20").is_err());
        assert!(parse("nct6687 3 gpu").is_err());
        assert!(parse("nct6687 3 moon 30:20").is_err());
    }

    #[test]
    fn rejects_broken_lines() {
        assert!(parse("nct6687").is_err());
        assert!(parse("nct6687 x 30:20").is_err());
        assert!(parse("nct6687 1").is_err());
        assert!(parse("nct6687 1 30-20").is_err());
    }

    #[test]
    fn missing_file_means_no_settings() {
        let path = Path::new("/nonexistent/dream-control-center/fans.conf");
        assert_eq!(load(path).unwrap(), []);
    }
}
