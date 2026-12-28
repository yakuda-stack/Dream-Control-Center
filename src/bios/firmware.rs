use std::fs;
use std::process::Command;

use crate::root::{Root, file_name, sorted_entries};

const EFI_GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
const ATTRIBUTES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Risks {
    pub secure_boot: bool,
    pub encrypted: bool,
    pub bitlocker: bool,
    pub can_restart: bool,
}

pub fn risks(root: &Root) -> Risks {
    Risks {
        secure_boot: variable(root, "SecureBoot") == Some(1),
        encrypted: sorted_entries(&root.path("sys/block")).iter().any(|disk| {
            file_name(disk).starts_with("dm-")
                && root
                    .text(&format!("sys/block/{}/dm/uuid", file_name(disk)))
                    .is_some_and(|uuid| uuid.starts_with("CRYPT-LUKS"))
        }),
        bitlocker: has_bitlocker(),
        can_restart: variable(root, "OsIndicationsSupported").is_some_and(|bits| bits & 1 == 1),
    }
}

pub fn restart() -> bool {
    Command::new("systemctl")
        .args(["reboot", "--firmware-setup"])
        .status()
        .is_ok_and(|status| status.success())
}

fn variable(root: &Root, name: &str) -> Option<u8> {
    let path = root.path(&format!("sys/firmware/efi/efivars/{name}-{EFI_GLOBAL}"));
    fs::read(path).ok()?.get(ATTRIBUTES).copied()
}

fn has_bitlocker() -> bool {
    Command::new("lsblk")
        .args(["-n", "-r", "-o", "FSTYPE"])
        .output()
        .is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.trim() == "BitLocker")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_firmware_state() {
        let folder = tempfile::tempdir().unwrap();
        let root = Root::new(folder.path());
        assert!(!risks(&root).can_restart);
        let variables = root.path("sys/firmware/efi/efivars");
        fs::create_dir_all(&variables).unwrap();
        fs::write(
            variables.join(format!("SecureBoot-{EFI_GLOBAL}")),
            [6, 0, 0, 0, 1],
        )
        .unwrap();
        fs::write(
            variables.join(format!("OsIndicationsSupported-{EFI_GLOBAL}")),
            [6, 0, 0, 0, 0x5d, 0, 0, 0, 0, 0, 0, 0],
        )
        .unwrap();
        fs::create_dir_all(root.path("sys/block/dm-0/dm")).unwrap();
        fs::write(
            root.path("sys/block/dm-0/dm/uuid"),
            "CRYPT-LUKS2-abc-root\n",
        )
        .unwrap();
        let risks = risks(&root);
        assert!(risks.secure_boot && risks.encrypted && risks.can_restart);
    }
}
