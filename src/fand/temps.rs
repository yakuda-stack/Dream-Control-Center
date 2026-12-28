use super::config::Sensor;
use crate::gpu;
use crate::hwmon::{self, FanKind, Sensors, TempKind};
use crate::root::Root;

pub const FULL_SPEED_FROM: f32 = 95.0;
pub const GPU_KEY: &str = "gpu";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Temps {
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub board: Option<f32>,
    pub own: Vec<(String, f32)>,
}

impl Temps {
    pub fn read(root: &Root, wanted: &[Sensor]) -> Self {
        let own: Vec<&String> = wanted
            .iter()
            .filter_map(|sensor| match sensor {
                Sensor::Own(keys) => Some(keys),
                _ => None,
            })
            .flatten()
            .collect();
        let with_gpu = own.iter().any(|key| *key == GPU_KEY)
            || wanted
                .iter()
                .any(|sensor| matches!(sensor, Sensor::Gpu | Sensor::CpuGpu | Sensor::GpuBoard));
        let gpu = with_gpu.then(|| gpu::read(root)).flatten();
        let mut temps = Self::new(&hwmon::read(root), gpu.and_then(|gpu| gpu.temp));
        temps.own.retain(|(key, _)| own.contains(&key));
        temps
    }

    pub fn new(sensors: &Sensors, gpu: Option<f32>) -> Self {
        let gpu = gpu.filter(|temp| (1.0..=125.0).contains(temp));
        Self {
            cpu: sensors.cpu_temp,
            gpu,
            board: sensors
                .temps
                .iter()
                .filter(|temp| temp.kind != TempKind::Ssd)
                .map(|temp| temp.celsius)
                .max_by(f32::total_cmp),
            own: sensors
                .readings
                .iter()
                .map(|reading| (reading.key.clone(), reading.celsius))
                .chain(gpu.map(|temp| (GPU_KEY.to_string(), temp)))
                .collect(),
        }
    }

    pub fn smoothed(self, last: &Self) -> Self {
        Self {
            cpu: smooth(last.cpu, self.cpu),
            gpu: smooth(last.gpu, self.gpu),
            board: smooth(last.board, self.board),
            own: self
                .own
                .into_iter()
                .filter_map(|(key, temp)| {
                    let temp = smooth(last.own_temp(&key), Some(temp))?;
                    Some((key, temp))
                })
                .collect(),
        }
    }

    fn own_temp(&self, key: &str) -> Option<f32> {
        self.own
            .iter()
            .find(|(known, _)| known == key)
            .map(|(_, temp)| *temp)
    }

    pub fn for_fan(&self, sensor: &Sensor, kind: FanKind) -> Option<(Sensor, f32)> {
        let cpu = self.cpu.map(|temp| (Sensor::Cpu, temp));
        let gpu = self.gpu.map(|temp| (Sensor::Gpu, temp));
        let board = self.board.map(|temp| (Sensor::Board, temp));
        let chosen = match sensor {
            Sensor::Cpu => cpu.clone(),
            Sensor::Gpu => gpu,
            Sensor::CpuGpu => hotter(cpu.clone(), gpu),
            Sensor::CpuBoard => hotter(cpu.clone(), board),
            Sensor::GpuBoard => hotter(gpu, board),
            Sensor::Board => board,
            Sensor::Own(keys) => keys
                .iter()
                .filter_map(|key| {
                    let temp = self.own_temp(key)?;
                    Some((Sensor::Own(vec![key.clone()]), temp))
                })
                .max_by(|first, second| first.1.total_cmp(&second.1)),
        };
        match kind {
            FanKind::Cpu | FanKind::Pump => hotter(cpu, chosen),
            _ => chosen.or(cpu),
        }
    }

    pub fn too_hot(&self) -> bool {
        [self.cpu, self.gpu]
            .into_iter()
            .flatten()
            .chain(self.own.iter().map(|(_, temp)| *temp))
            .any(|temp| temp >= FULL_SPEED_FROM)
    }
}

fn hotter(first: Option<(Sensor, f32)>, second: Option<(Sensor, f32)>) -> Option<(Sensor, f32)> {
    match (first, second) {
        (Some(first), Some(second)) if second.1 > first.1 => Some(second),
        (first, second) => first.or(second),
    }
}

fn smooth(last: Option<f32>, temp: Option<f32>) -> Option<f32> {
    let temp = temp?;
    Some(match last {
        Some(_) if temp >= FULL_SPEED_FROM => temp,
        Some(last) if temp > last => last + (temp - last) * 0.5,
        Some(last) => last + (temp - last) * 0.15,
        None => temp,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPS: Temps = Temps {
        cpu: Some(50.0),
        gpu: Some(70.0),
        board: Some(38.0),
        own: Vec::new(),
    };

    #[test]
    fn short_temperature_drops_are_smoothed() {
        assert_eq!(smooth(None, Some(50.0)), Some(50.0));
        assert_eq!(smooth(Some(50.0), Some(60.0)), Some(55.0));
        assert!(smooth(Some(60.0), Some(50.0)) > Some(58.0));
        assert_eq!(smooth(Some(60.0), Some(96.0)), Some(96.0));
        assert_eq!(smooth(Some(60.0), None), None);
    }

    #[test]
    fn case_fan_follows_its_sensor() {
        let temp = |sensor| TEMPS.for_fan(&sensor, FanKind::System).unwrap().1;
        assert_eq!(temp(Sensor::Cpu), 50.0);
        assert_eq!(temp(Sensor::Gpu), 70.0);
        assert_eq!(temp(Sensor::CpuGpu), 70.0);
        assert_eq!(temp(Sensor::CpuBoard), 50.0);
        assert_eq!(temp(Sensor::GpuBoard), 70.0);
        assert_eq!(temp(Sensor::Board), 38.0);
    }

    #[test]
    fn processor_fan_never_ignores_the_processor() {
        assert_eq!(
            TEMPS.for_fan(&Sensor::Board, FanKind::Cpu),
            Some((Sensor::Cpu, 50.0))
        );
        assert_eq!(
            TEMPS.for_fan(&Sensor::Gpu, FanKind::Pump),
            Some((Sensor::Gpu, 70.0))
        );
    }

    #[test]
    fn missing_graphics_card_falls_back_to_the_processor() {
        let temps = Temps { gpu: None, ..TEMPS };
        assert_eq!(
            temps.for_fan(&Sensor::Gpu, FanKind::System),
            Some((Sensor::Cpu, 50.0))
        );
    }

    #[test]
    fn hottest_own_sensor_counts_and_may_disappear() {
        let own = |key: &str| Sensor::Own(vec![key.into()]);
        let both = Sensor::Own(vec!["nvme/temp1".into(), "nct6687/temp2".into()]);
        let mut temps = TEMPS;
        assert_eq!(
            temps.for_fan(&both, FanKind::System),
            Some((Sensor::Cpu, 50.0))
        );
        temps.own.push(("nvme/temp1".into(), 41.0));
        assert_eq!(
            temps.for_fan(&both, FanKind::System),
            Some((own("nvme/temp1"), 41.0))
        );
        temps.own.push(("nct6687/temp2".into(), 61.0));
        assert_eq!(
            temps.for_fan(&both, FanKind::System),
            Some((own("nct6687/temp2"), 61.0))
        );
    }
}
