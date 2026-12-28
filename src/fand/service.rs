use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::config::{self, FanSetting};
use super::system::{Failure, is_active, run};

pub const UNIT: &str = "dream-control-center-fand";
const COPY: &str = "/usr/local/lib/dream-control-center/dream-control-center";
const COPY_UNIT: &str = "/etc/systemd/system/dream-control-center-fand.service";
const PACKAGED: &str = "/usr/bin/dream-control-center";
const UNIT_TEXT: &str = include_str!("../../packaging/dream-control-center-fand.service");

const APPLY: &str = r#"
set -e
umask 022
unit=$1; config=$2; text=$3; copy=$4; copy_unit=$5; unit_text=$6; mode=$7
mkdir -p "$(dirname "$config")"
printf '%s' "$text" > "$config.new"
mv "$config.new" "$config"
if [ "$mode" = copy ]; then
    mkdir -p "$(dirname "$copy")"
    cat > "$copy.new"
    chmod 755 "$copy.new"
    mv "$copy.new" "$copy"
    printf '%s' "$unit_text" > "$copy_unit"
elif [ "$mode" = packaged ]; then
    rm -f "$copy" "$copy_unit"
fi
systemctl daemon-reload
systemctl enable "$unit"
systemctl reset-failed "$unit" 2>/dev/null || true
systemctl restart "$unit" || true
sleep 2
if ! systemctl is-active --quiet "$unit"; then
    systemctl disable --now "$unit"
    exit 1
fi
"#;

const RESET: &str = r#"
unit=$1; copy=$2; copy_unit=$3
systemctl disable --now "$unit" || exit 1
if [ -e "$copy_unit" ]; then
    rm -f "$copy" "$copy_unit"
    rmdir "$(dirname "$copy")" 2>/dev/null
    systemctl daemon-reload
fi
exit 0
"#;

pub fn applied() -> Option<Vec<FanSetting>> {
    is_active(UNIT).then(|| config::load(&config::path()).unwrap_or_default())
}

pub fn apply(settings: &[FanSetting]) -> Result<(), Failure> {
    let exe = std::env::current_exe().map_err(|_| Failure::Failed)?;
    let unit_text = UNIT_TEXT.replace(PACKAGED, COPY);
    let mode = if exe == Path::new(PACKAGED) {
        "packaged"
    } else if is_current(&exe, &unit_text) {
        "keep"
    } else {
        "copy"
    };
    let program = File::open(&exe).map_err(|_| Failure::Failed)?;
    let mut command = Command::new("pkexec");
    command
        .args(["sh", "-c", APPLY, "dream-control-center", UNIT])
        .arg(config::path())
        .arg(config::format(settings))
        .args([COPY, COPY_UNIT, &unit_text, mode])
        .stdin(Stdio::from(program));
    run(&mut command)
}

pub fn reset() -> Result<(), Failure> {
    let mut command = Command::new("pkexec");
    command.args([
        "sh",
        "-c",
        RESET,
        "dream-control-center",
        UNIT,
        COPY,
        COPY_UNIT,
    ]);
    run(&mut command)
}

fn is_current(exe: &Path, unit_text: &str) -> bool {
    let same_program = match (fs::read(exe), fs::read(PathBuf::from(COPY))) {
        (Ok(own), Ok(copy)) => own == copy,
        _ => false,
    };
    same_program && fs::read_to_string(COPY_UNIT).is_ok_and(|text| text == unit_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_points_to_the_protected_copy() {
        let text = UNIT_TEXT.replace(PACKAGED, COPY);
        assert_eq!(text.matches(COPY).count(), 2);
        assert!(!text.contains(PACKAGED));
    }
}
