use crate::board::{Board, Vendor};
use crate::hwmon::{FanAccess, Sensors};
use crate::root::Root;

const NEW_MSI_CHIPSETS: [&str; 4] = ["B840", "B850", "X870", "Z890"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Nothing,
    Search,
    Install,
    Commands,
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnosis {
    pub plan: Plan,
    pub distro: String,
    pub signed_only: bool,
    pub can_boost: bool,
    pub commands: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Arch,
    Debian,
    Fedora,
    Other,
}

pub fn diagnose(root: &Root, board: &Board, sensors: &Sensors, searched: bool) -> Diagnosis {
    let release = root.text("etc/os-release").unwrap_or_default();
    let family = family(&release);
    let read_only_nct6687 = sensors
        .fan_chips
        .iter()
        .any(|chip| chip.starts_with("nct668"));
    let msi_without_chip =
        sensors.fan_access == FanAccess::Missing && searched && board.vendor == Vendor::Msi;
    let plan = match sensors.fan_access {
        FanAccess::Controllable => Plan::Nothing,
        _ if read_only_nct6687 || msi_without_chip => match family {
            Family::Arch => Plan::Install,
            _ => Plan::Commands,
        },
        FanAccess::Missing if !searched => Plan::Search,
        _ => Plan::Manual,
    };
    Diagnosis {
        plan,
        distro: field(&release, "PRETTY_NAME").unwrap_or_else(|| "Linux".to_string()),
        signed_only: signed_only(root),
        can_boost: board.vendor == Vendor::Msi
            && NEW_MSI_CHIPSETS
                .iter()
                .any(|chipset| board.model.to_uppercase().contains(chipset))
            && root
                .text("sys/module/nct6687/parameters/msi_fan_brute_force")
                .is_none_or(|value| value != "Y"),
        commands: commands(family),
    }
}

fn family(release: &str) -> Family {
    let ids = format!(
        " {} {} ",
        field(release, "ID").unwrap_or_default(),
        field(release, "ID_LIKE").unwrap_or_default()
    );
    let is = |name: &str| ids.contains(&format!(" {name} "));
    if is("arch") {
        Family::Arch
    } else if is("debian") || is("ubuntu") {
        Family::Debian
    } else if is("fedora") {
        Family::Fedora
    } else {
        Family::Other
    }
}

fn field(release: &str, name: &str) -> Option<String> {
    release
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .map(|value| value.trim_matches('"').to_string())
}

fn signed_only(root: &Root) -> bool {
    root.text("sys/module/module/parameters/sig_enforce")
        .is_some_and(|value| value == "Y")
        || root
            .text("sys/kernel/security/lockdown")
            .is_some_and(|value| {
                value.contains("[integrity]") || value.contains("[confidentiality]")
            })
}

fn commands(family: Family) -> String {
    let install = match family {
        Family::Arch => {
            "sudo pacman -S --needed base-devel git dkms $(cat /usr/lib/modules/$(uname -r)/pkgbase)-headers\n\
             git clone https://aur.archlinux.org/nct6687d-dkms-git.git\n\
             cd nct6687d-dkms-git\n\
             makepkg -si\n"
        }
        Family::Debian => {
            "sudo apt install git build-essential linux-headers-$(uname -r) dkms dh-dkms\n\
             git clone https://github.com/Fred78290/nct6687d\n\
             cd nct6687d\n\
             make deb\n\
             sudo dpkg -i ../nct6687d-dkms_*.deb\n"
        }
        Family::Fedora => {
            "sudo dnf install git make automake gcc gcc-c++ kernel-devel kernel-headers dkms\n\
             git clone https://github.com/Fred78290/nct6687d\n\
             cd nct6687d\n\
             make akmod\n"
        }
        Family::Other => {
            "git clone https://github.com/Fred78290/nct6687d\n\
             cd nct6687d\n\
             make dkms/install\n"
        }
    };
    format!(
        "{install}\
         echo 'blacklist nct6683' | sudo tee /etc/modprobe.d/dream-control-center.conf\n\
         echo 'nct6687' | sudo tee /etc/modules-load.d/dream-control-center.conf\n\
         sudo modprobe -r nct6683\n\
         sudo modprobe nct6687"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{board, hwmon};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn system(vendor: &str, model: &str, id: &str, chip: Option<(&str, u32)>) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("sys/class/dmi/id/board_vendor", vendor);
        write("sys/class/dmi/id/board_name", model);
        write("etc/os-release", id);
        if let Some((name, mode)) = chip {
            write("sys/class/hwmon/hwmon0/name", name);
            write("sys/class/hwmon/hwmon0/fan1_input", "900");
            write("sys/class/hwmon/hwmon0/pwm1", "100");
            let pwm = dir.path().join("sys/class/hwmon/hwmon0/pwm1");
            fs::set_permissions(pwm, fs::Permissions::from_mode(mode)).unwrap();
        }
        dir
    }

    fn check(dir: &tempfile::TempDir, searched: bool) -> Diagnosis {
        let root = Root::new(dir.path());
        diagnose(&root, &board::detect(&root), &hwmon::read(&root), searched)
    }

    const MSI: &str = "Micro-Star International Co., Ltd.";
    const CACHY: &str = "ID=cachyos\nID_LIKE=arch\nPRETTY_NAME=\"CachyOS\"";

    #[test]
    fn working_fans_need_nothing() {
        let dir = system(
            MSI,
            "MAG X870 TOMAHAWK WIFI (MS-7E51)",
            CACHY,
            Some(("nct6687", 0o644)),
        );
        let diagnosis = check(&dir, false);
        assert_eq!(diagnosis.plan, Plan::Nothing);
        assert!(diagnosis.can_boost);
        assert!(!diagnosis.signed_only);
    }

    #[test]
    fn read_only_msi_board_gets_the_driver() {
        let chip = Some(("nct6687", 0o444));
        let arch = system(MSI, "MAG B550 TOMAHAWK", CACHY, chip);
        assert_eq!(check(&arch, false).plan, Plan::Install);
        assert_eq!(check(&arch, false).distro, "CachyOS");
        assert!(!check(&arch, false).can_boost);
        let ubuntu = system(MSI, "MAG B550 TOMAHAWK", "ID=ubuntu\nID_LIKE=debian", chip);
        assert_eq!(check(&ubuntu, false).plan, Plan::Commands);
        assert!(check(&ubuntu, false).commands.contains("make deb"));
    }

    #[test]
    fn missing_chip_is_searched_first() {
        let msi = system(MSI, "MAG B550 TOMAHAWK", CACHY, None);
        assert_eq!(check(&msi, false).plan, Plan::Search);
        assert_eq!(check(&msi, true).plan, Plan::Install);
        let other = system("ASUSTeK COMPUTER INC.", "PRIME", CACHY, None);
        assert_eq!(check(&other, true).plan, Plan::Manual);
    }

    #[test]
    fn only_real_enforcement_counts() {
        let dir = system(MSI, "MAG B550 TOMAHAWK", CACHY, None);
        let security = dir.path().join("sys/kernel/security");
        fs::create_dir_all(&security).unwrap();
        fs::write(
            security.join("lockdown"),
            "[none] integrity confidentiality",
        )
        .unwrap();
        assert!(!check(&dir, false).signed_only);
        fs::write(
            security.join("lockdown"),
            "none [integrity] confidentiality",
        )
        .unwrap();
        assert!(check(&dir, false).signed_only);
    }
}
