use crate::root::Root;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuTicks {
    busy: u64,
    total: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    pub used_gib: f32,
    pub total_gib: f32,
}

impl Memory {
    pub fn percent(self) -> f32 {
        if self.total_gib > 0.0 {
            self.used_gib / self.total_gib * 100.0
        } else {
            0.0
        }
    }
}

pub fn cpu_name(root: &Root) -> String {
    root.text("proc/cpuinfo")
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("model name"))
                .and_then(|line| line.split_once(':'))
                .map(|(_, name)| clean_cpu_name(name))
        })
        .unwrap_or_default()
}

fn clean_cpu_name(raw: &str) -> String {
    let name = raw.replace("(R)", "").replace("(TM)", "");
    let name = name.split(" @").next().unwrap_or_default();
    name.split_whitespace()
        .filter(|word| {
            !matches!(*word, "AMD" | "Intel" | "CPU" | "Processor") && !word.ends_with("-Core")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn cpu_ticks(root: &Root) -> Option<CpuTicks> {
    parse_ticks(&root.text("proc/stat")?)
}

fn parse_ticks(text: &str) -> Option<CpuTicks> {
    let values: Vec<u64> = text
        .lines()
        .next()?
        .strip_prefix("cpu ")?
        .split_whitespace()
        .take(8)
        .filter_map(|value| value.parse().ok())
        .collect();
    let idle = values.get(3)? + values.get(4)?;
    let total: u64 = values.iter().sum();
    Some(CpuTicks {
        busy: total - idle,
        total,
    })
}

pub fn cpu_load(before: Option<CpuTicks>, now: Option<CpuTicks>) -> Option<f32> {
    let (before, now) = (before?, now?);
    let total = now
        .total
        .checked_sub(before.total)
        .filter(|total| *total > 0)?;
    Some(now.busy.saturating_sub(before.busy) as f32 / total as f32 * 100.0)
}

pub fn memory(root: &Root) -> Option<Memory> {
    parse_memory(&root.text("proc/meminfo")?)
}

fn parse_memory(text: &str) -> Option<Memory> {
    let field = |name: &str| -> Option<f32> {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    let total = field("MemTotal")?;
    let available = field("MemAvailable")?;
    let gib = 1024.0 * 1024.0;
    Some(Memory {
        used_gib: (total - available) / gib,
        total_gib: total / gib,
    })
}

pub fn disk_used_percent() -> Option<f32> {
    let info = rustix::fs::statvfs("/").ok()?;
    let used = info.f_blocks.saturating_sub(info.f_bfree);
    let usable = used + info.f_bavail;
    (usable > 0).then(|| used as f32 / usable as f32 * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_cpu_names() {
        assert_eq!(
            clean_cpu_name(" AMD Ryzen 7 9700X 8-Core Processor"),
            "Ryzen 7 9700X"
        );
        assert_eq!(
            clean_cpu_name(" Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"),
            "Core i7-8700K"
        );
    }

    #[test]
    fn calculates_load_between_samples() {
        let before = parse_ticks("cpu  100 0 100 700 100 0 0 0 0 0\n");
        let now = parse_ticks("cpu  125 0 125 850 100 0 0 0 0 0\n");
        assert_eq!(cpu_load(before, now), Some(25.0));
        assert_eq!(cpu_load(None, now), None);
        assert_eq!(cpu_load(now, now), None);
    }

    #[test]
    fn reads_memory() {
        let memory =
            parse_memory("MemTotal: 33554432 kB\nMemFree: 1 kB\nMemAvailable: 25165824 kB\n")
                .unwrap();
        assert_eq!((memory.used_gib, memory.total_gib), (8.0, 32.0));
        assert_eq!(memory.percent(), 25.0);
    }
}
