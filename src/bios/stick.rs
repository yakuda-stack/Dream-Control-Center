use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use rustix::fs::{Advice, fadvise, statvfs};
use serde_json::Value;

use crate::root::file_name;

const TEMPORARY: &str = "dcc-copy.tmp";
const COLUMNS: &str = "NAME,PATH,TYPE,TRAN,FSTYPE,FSVER,LABEL,SIZE,MODEL,SERIAL,MOUNTPOINT";
const FORMAT: &str = include_str!("format.sh");
const SMALLEST_PART: u64 = 64_000_000;
const ATTEMPTS: u32 = 20;
const MOUNT_ATTEMPTS: u32 = 6;
const PAUSE: Duration = Duration::from_millis(500);
const LARGE: u64 = 130_000_000_000;
const LARGEST: u64 = 2_000_000_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stick {
    pub device: String,
    pub disk: String,
    pub serial: String,
    pub size: u64,
    pub name: String,
    pub mount: Option<PathBuf>,
    pub usable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyProblem {
    Cancelled,
    Changed,
    Busy,
    Tools,
    Format,
    Mount,
    Full,
    Exists,
    Failed,
}

pub fn list() -> Vec<Stick> {
    devices().map(|json| sticks(&json)).unwrap_or_default()
}

fn devices() -> Option<Value> {
    let output = Command::new("lsblk")
        .args(["-J", "-b", "-o", COLUMNS])
        .output()
        .ok()?;
    serde_json::from_slice(&output.stdout).ok()
}

pub fn copy(image: &Path, stick: &Stick) -> Result<(), CopyProblem> {
    let folder = match &stick.mount {
        Some(folder) => folder.clone(),
        None => mount(&stick.device).ok_or(CopyProblem::Mount)?,
    };
    copy_to(image, &folder)
}

pub fn format(stick: &Stick) -> Result<Stick, CopyProblem> {
    if !list()
        .iter()
        .any(|other| other.is_same_disk(stick) && !other.usable)
    {
        return Err(CopyProblem::Changed);
    }
    let status = Command::new("pkexec")
        .args(["sh", "-c", FORMAT, "dream-control-center", &stick.disk])
        .arg(stick.size.to_string())
        .arg(&stick.serial)
        .status()
        .map_err(|_| CopyProblem::Format)?;
    match status.code() {
        Some(0) => wait_until_formatted(stick, list, || sleep(PAUSE)).ok_or(CopyProblem::Format),
        Some(3) => Err(CopyProblem::Changed),
        Some(4) => Err(CopyProblem::Busy),
        Some(5) => Err(CopyProblem::Tools),
        Some(126) => Err(CopyProblem::Cancelled),
        _ => Err(CopyProblem::Format),
    }
}

fn wait_until_formatted(
    stick: &Stick,
    mut look: impl FnMut() -> Vec<Stick>,
    pause: impl Fn(),
) -> Option<Stick> {
    let mut last = None;
    for _ in 0..ATTEMPTS {
        last = look().into_iter().find(|other| other.is_same_disk(stick));
        if last.as_ref().is_some_and(|other| other.usable) {
            return last;
        }
        pause();
    }
    last.filter(|other| other.device != other.disk)
        .map(|other| Stick {
            usable: true,
            ..other
        })
}

fn mount(device: &str) -> Option<PathBuf> {
    for _ in 0..MOUNT_ATTEMPTS {
        let _ = Command::new("udisksctl")
            .args(["mount", "-b", device])
            .output();
        let folder = list()
            .into_iter()
            .find(|stick| stick.device == device)
            .and_then(|stick| stick.mount);
        if folder.is_some() {
            return folder;
        }
        sleep(PAUSE);
    }
    None
}

fn copy_to(image: &Path, folder: &Path) -> Result<(), CopyProblem> {
    let failed = |_| CopyProblem::Failed;
    let target = folder.join(file_name(image));
    if target.exists() {
        return if same(image, &target).map_err(failed)? {
            Ok(())
        } else {
            Err(CopyProblem::Exists)
        };
    }
    let size = fs::metadata(image).map_err(failed)?.len();
    let space = statvfs(folder).map_err(|_| CopyProblem::Failed)?;
    if space.f_bavail * space.f_frsize < size {
        return Err(CopyProblem::Full);
    }
    let temporary = folder.join(TEMPORARY);
    let result = write(image, &temporary).and_then(|()| {
        if same(image, &temporary)? {
            fs::rename(&temporary, &target)?;
            File::open(folder)?.sync_all()
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    });
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(failed)
}

fn write(source: &Path, target: &Path) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(target)?;
    io::copy(&mut File::open(source)?, &mut file)?;
    file.flush()?;
    file.sync_all()?;
    let _ = fadvise(&file, 0, None, Advice::DontNeed);
    Ok(())
}

fn same(left: &Path, right: &Path) -> io::Result<bool> {
    let (mut left, mut right) = (File::open(left)?, File::open(right)?);
    if left.metadata()?.len() != right.metadata()?.len() {
        return Ok(false);
    }
    let mut first = vec![0; 1024 * 1024];
    let mut second = vec![0; 1024 * 1024];
    loop {
        let count = left.read(&mut first)?;
        if count == 0 {
            return Ok(true);
        }
        right.read_exact(&mut second[..count])?;
        if first[..count] != second[..count] {
            return Ok(false);
        }
    }
}

fn sticks(json: &Value) -> Vec<Stick> {
    let mut found = Vec::new();
    for disk in json["blockdevices"].as_array().into_iter().flatten() {
        let size = size_of(disk);
        if disk["tran"].as_str() != Some("usb") || carries_system(disk) || size == 0 {
            continue;
        }
        let parts = disk["children"].as_array();
        let fat: Vec<Stick> = parts
            .map_or(std::slice::from_ref(disk), Vec::as_slice)
            .iter()
            .filter(|part| is_fat32(part) && size_of(part) >= SMALLEST_PART)
            .map(|part| stick(disk, part, true))
            .collect();
        if !fat.is_empty() {
            found.extend(fat);
        } else if size <= LARGEST {
            let part = parts
                .and_then(|parts| parts.iter().max_by_key(|part| size_of(part)))
                .unwrap_or(disk);
            found.push(stick(disk, part, false));
        }
    }
    found
}

fn stick(disk: &Value, part: &Value, usable: bool) -> Stick {
    let label = field(part, "label");
    let model = field(disk, "model");
    let name = if label.is_empty() { model } else { label };
    let amount = size_of(if usable { part } else { disk }) as f64 / 1e9;
    let format = match field(part, "fstype").as_str() {
        _ if usable => String::new(),
        "" => String::new(),
        "vfat" => format!(", {}", field(part, "fsver")),
        "exfat" => ", exFAT".into(),
        "ntfs" => ", NTFS".into(),
        other => format!(", {other}"),
    };
    let mount = field(part, "mountpoint");
    Stick {
        device: field(part, "path"),
        disk: field(disk, "path"),
        serial: field(disk, "serial"),
        size: size_of(disk),
        name: format!("{name} ({amount:.0} GB{format})")
            .trim()
            .to_string(),
        mount: (!mount.is_empty()).then(|| PathBuf::from(mount)),
        usable,
    }
}

impl Stick {
    fn is_same_disk(&self, other: &Self) -> bool {
        self.disk == other.disk && self.size == other.size && self.serial == other.serial
    }

    pub fn is_large(&self) -> bool {
        self.size > LARGE
    }
}

fn is_fat32(part: &Value) -> bool {
    let version = field(part, "fsver");
    field(part, "fstype") == "vfat" && (version.is_empty() || version == "FAT32")
}

fn size_of(device: &Value) -> u64 {
    device["size"]
        .as_u64()
        .or_else(|| device["size"].as_str()?.parse().ok())
        .unwrap_or(0)
}

fn carries_system(device: &Value) -> bool {
    let mount = field(device, "mountpoint");
    let system = mount == "/"
        || ["/boot", "/efi", "/home", "/usr", "/var", "[SWAP]"]
            .iter()
            .any(|start| mount.starts_with(start));
    system
        || device["children"]
            .as_array()
            .is_some_and(|parts| parts.iter().any(carries_system))
}

fn field(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn real_partitions_stand_below_their_disk() {
        let Some(json) = devices() else {
            return;
        };
        for device in json["blockdevices"].as_array().into_iter().flatten() {
            assert_ne!(field(device, "type"), "part", "{device}");
        }
    }

    #[test]
    fn lists_only_usb_sticks() {
        let json = json!({"blockdevices": [
            {"path": "/dev/nvme0n1", "tran": "nvme", "size": 1_000_000_000_000_u64, "children": [
                {"path": "/dev/nvme0n1p1", "fstype": "vfat", "size": 1_000_000_000_u64, "mountpoint": "/boot"}]},
            {"path": "/dev/sda", "tran": "usb", "model": "Ultra Fit ", "serial": "A1", "size": 32_000_000_000_u64, "children": [
                {"path": "/dev/sda1", "fstype": "vfat", "fsver": "FAT32", "label": "BIOS", "size": 16_000_000_000_u64, "mountpoint": "/run/media/a/BIOS"},
                {"path": "/dev/sda2", "fstype": "exfat", "size": 16_000_000_000_u64}]},
            {"path": "/dev/sdb", "tran": "usb", "model": "Whole", "fstype": "vfat", "size": 8_000_000_000_u64},
            {"path": "/dev/sdc", "tran": "usb", "model": "Linux", "size": 9_000_000_000_u64, "children": [
                {"path": "/dev/sdc1", "fstype": "vfat", "size": 1_000_000_000_u64, "mountpoint": "/boot/efi"}]},
            {"path": "/dev/sdd", "tran": "usb", "model": "Card reader", "size": 0},
            {"path": "/dev/sde", "tran": "usb", "model": "Ventoy", "size": 64_000_000_000_u64, "children": [
                {"path": "/dev/sde1", "fstype": "exfat", "size": 63_900_000_000_u64, "mountpoint": "/run/media/a/Ventoy"},
                {"path": "/dev/sde2", "fstype": "vfat", "fsver": "FAT16", "size": 33_000_000_u64}]},
            {"path": "/dev/sdf", "tran": "usb", "model": "Backup", "size": 4_000_000_000_000_u64, "children": [
                {"path": "/dev/sdf1", "fstype": "ntfs", "size": 4_000_000_000_000_u64}]}
        ]});
        let found = sticks(&json);
        let short: Vec<_> = found
            .iter()
            .map(|stick| (stick.disk.as_str(), stick.name.as_str(), stick.usable))
            .collect();
        assert_eq!(
            short,
            [
                ("/dev/sda", "BIOS (16 GB)", true),
                ("/dev/sdb", "Whole (8 GB)", true),
                ("/dev/sde", "Ventoy (64 GB, exFAT)", false),
            ]
        );
        assert_eq!(found[0].device, "/dev/sda1");
        assert!(!found[2].is_large());
    }

    fn sandisk(device: &str, usable: bool) -> Stick {
        Stick {
            device: device.into(),
            disk: "/dev/sdb".into(),
            serial: "A1".into(),
            size: 61_500_000_000,
            name: "SanDisk".into(),
            mount: None,
            usable,
        }
    }

    #[test]
    fn waits_until_the_new_format_is_known() {
        let before = sandisk("/dev/sdb", false);
        let mut answers = vec![
            vec![sandisk("/dev/sdb1", true)],
            vec![sandisk("/dev/sdb1", false)],
            vec![],
        ];
        let found = wait_until_formatted(&before, || answers.pop().unwrap(), || {});
        assert_eq!(found, Some(sandisk("/dev/sdb1", true)));
        let silent = wait_until_formatted(&before, || vec![sandisk("/dev/sdb1", false)], || {});
        assert_eq!(silent, Some(sandisk("/dev/sdb1", true)));
        assert_eq!(wait_until_formatted(&before, Vec::new, || {}), None);
        let mut other = sandisk("/dev/sdb1", true);
        other.serial = "B2".into();
        assert_eq!(
            wait_until_formatted(&before, || vec![other.clone()], || {}),
            None
        );
    }

    #[test]
    fn copies_and_keeps_other_files() {
        let folder = tempfile::tempdir().unwrap();
        let stick = folder.path().join("stick");
        fs::create_dir(&stick).unwrap();
        fs::write(stick.join("photo.jpg"), "photo").unwrap();
        let image = folder.path().join("E7E51AMS.1A94");
        fs::write(&image, vec![3; 3_000_000]).unwrap();
        assert_eq!(copy_to(&image, &stick), Ok(()));
        assert_eq!(copy_to(&image, &stick), Ok(()));
        assert!(same(&image, &stick.join("E7E51AMS.1A94")).unwrap());
        assert_eq!(fs::read_dir(&stick).unwrap().count(), 2);
    }

    #[test]
    fn never_replaces_a_different_file() {
        let folder = tempfile::tempdir().unwrap();
        let stick = folder.path().join("stick");
        fs::create_dir(&stick).unwrap();
        let image = folder.path().join("BIOS.ROM");
        fs::write(&image, "new").unwrap();
        fs::write(stick.join("BIOS.ROM"), "old").unwrap();
        assert_eq!(copy_to(&image, &stick), Err(CopyProblem::Exists));
        assert_eq!(fs::read_to_string(stick.join("BIOS.ROM")).unwrap(), "old");
    }
}
