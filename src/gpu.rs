use std::path::Path;
use std::process::Command;

use crate::root::{Root, file_name, read_number, read_text, sorted_entries};

#[derive(Clone, Debug, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub load: Option<f32>,
    pub temp: Option<f32>,
}

pub fn read(root: &Root) -> Option<Gpu> {
    if root.path("proc/driver/nvidia/version").exists()
        && let Some(gpu) = nvidia()
    {
        return Some(gpu);
    }
    from_sysfs(root)
}

fn nvidia() -> Option<Gpu> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,utilization.gpu,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    parse_nvidia(&String::from_utf8_lossy(&output.stdout))
}

fn parse_nvidia(text: &str) -> Option<Gpu> {
    let mut fields = text.lines().next()?.split(',').map(str::trim);
    let name = fields.next().filter(|name| !name.is_empty())?;
    Some(Gpu {
        name: name
            .trim_start_matches("NVIDIA ")
            .trim_start_matches("GeForce ")
            .to_string(),
        load: fields.next().and_then(|value| value.parse().ok()),
        temp: fields.next().and_then(|value| value.parse().ok()),
    })
}

fn from_sysfs(root: &Root) -> Option<Gpu> {
    let device = sorted_entries(&root.path("sys/class/drm"))
        .into_iter()
        .filter(|path| {
            file_name(path)
                .strip_prefix("card")
                .is_some_and(|rest| rest.parse::<u32>().is_ok())
        })
        .map(|path| path.join("device"))
        .max_by_key(|device| read_number(&device.join("mem_info_vram_total")).unwrap_or(0))?;
    Some(Gpu {
        name: name(root, &device),
        load: read_number(&device.join("gpu_busy_percent")).map(|value| value as f32),
        temp: sorted_entries(&device.join("hwmon"))
            .iter()
            .find_map(|hwmon| read_number(&hwmon.join("temp1_input")))
            .map(|value| value as f32 / 1000.0),
    })
}

fn name(root: &Root, device: &Path) -> String {
    let id = |file: &str| {
        read_text(&device.join(file))
            .map(|text| text.trim_start_matches("0x").to_lowercase())
            .unwrap_or_default()
    };
    let (vendor, model) = (id("vendor"), id("device"));
    ["usr/share/hwdata/pci.ids", "usr/share/misc/pci.ids"]
        .iter()
        .find_map(|path| root.text(path))
        .and_then(|table| lookup(&table, &vendor, &model))
        .unwrap_or_else(|| {
            match vendor.as_str() {
                "1002" => "AMD",
                "10de" => "NVIDIA",
                "8086" => "Intel",
                _ => "",
            }
            .to_string()
        })
}

fn lookup(table: &str, vendor: &str, model: &str) -> Option<String> {
    if vendor.is_empty() || model.is_empty() {
        return None;
    }
    let entry = table
        .lines()
        .skip_while(|line| !line.starts_with(vendor))
        .skip(1)
        .take_while(|line| line.starts_with('\t') || line.starts_with('#'))
        .find_map(|line| line.strip_prefix('\t')?.strip_prefix(model))?
        .trim();
    let short = match (entry.find('['), entry.rfind(']')) {
        (Some(start), Some(end)) if start < end => &entry[start + 1..end],
        _ => entry,
    };
    Some(short.trim_start_matches("Radeon ").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const TABLE: &str = "1001  Kolter\n\t7550  Wrong\n1002  AMD\n\t7550  Navi 48 [Radeon RX 9070/9070 XT/9070 GRE]\n\t\t1002 7550  Sub\n\t164e  Raphael\n10de  NVIDIA\n";

    #[test]
    fn finds_name_for_right_vendor() {
        assert_eq!(
            lookup(TABLE, "1002", "7550").as_deref(),
            Some("RX 9070/9070 XT/9070 GRE")
        );
        assert_eq!(lookup(TABLE, "1002", "164e").as_deref(), Some("Raphael"));
        assert_eq!(lookup(TABLE, "10de", "7550"), None);
    }

    #[test]
    fn prefers_card_with_most_memory() {
        let dir = tempfile::tempdir().unwrap();
        for (card, memory, load) in [("card0", "536870912", "1"), ("card1", "17095983104", "3")] {
            let device = dir.path().join("sys/class/drm").join(card).join("device");
            fs::create_dir_all(&device).unwrap();
            fs::write(device.join("mem_info_vram_total"), memory).unwrap();
            fs::write(device.join("gpu_busy_percent"), load).unwrap();
            fs::write(device.join("vendor"), "0x1002").unwrap();
        }
        let gpu = from_sysfs(&Root::new(dir.path())).unwrap();
        assert_eq!(gpu.load, Some(3.0));
        assert_eq!(gpu.name, "AMD");
    }

    #[test]
    fn parses_nvidia_output() {
        let gpu = parse_nvidia("NVIDIA GeForce RTX 4070, 12, 45\n").unwrap();
        assert_eq!(
            (gpu.name.as_str(), gpu.load, gpu.temp),
            ("RTX 4070", Some(12.0), Some(45.0))
        );
        assert_eq!(parse_nvidia(""), None);
    }
}
