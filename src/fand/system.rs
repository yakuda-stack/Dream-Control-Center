use std::process::Command;

const PKEXEC_DISMISSED: i32 = 126;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Cancelled,
    Failed,
}

pub fn run(command: &mut Command) -> Result<(), Failure> {
    let status = command.status().map_err(|_| Failure::Failed)?;
    match status.code() {
        Some(0) => Ok(()),
        Some(PKEXEC_DISMISSED) => Err(Failure::Cancelled),
        _ => Err(Failure::Failed),
    }
}

pub fn is_active(unit: &str) -> bool {
    Command::new("systemctl")
        .args(["is-active", "--quiet", unit])
        .status()
        .is_ok_and(|status| status.success())
}
