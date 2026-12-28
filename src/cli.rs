use std::thread;
use std::time::Duration;

use crate::fand::conflict::{self, Mode};
use crate::root::Root;
use crate::snapshot::{Reader, Snapshot};

const HELP: &str = "Dream Control Center

  --report         print what was detected (no serial numbers) and exit
  --version        print the version and exit
  --help           print this help and exit
  --fan-daemon     run the fan curves (used by the system service)
  --fan-restore    hand all fans back to the BIOS and exit
  --fan-blockers   list programs that control the fans and exit
  --fan-stop-blockers  stop those programs (asks for the password)";

pub fn handle_args() -> bool {
    match std::env::args().nth(1).as_deref() {
        Some("--version") => println!("dream-control-center {}", env!("CARGO_PKG_VERSION")),
        Some("--report") => {
            let mut reader = Reader::new(Root::from_env());
            thread::sleep(Duration::from_millis(500));
            println!("{}", report(&reader.read()));
        }
        Some("--help") => println!("{HELP}"),
        Some("--fan-daemon") => std::process::exit(crate::fand::run(&crate::fand::config::path())),
        Some("--fan-blockers") => {
            let blockers = conflict::active(&Root::from_env());
            if blockers.is_empty() {
                println!("no other fan control running");
            }
            for blocker in blockers {
                println!("{} ({})", blocker.name, blocker.unit);
            }
        }
        Some("--fan-stop-blockers") => {
            for blocker in conflict::active(&Root::from_env()) {
                match conflict::stop(&blocker, Mode::Temporary) {
                    Ok(()) => println!("{} stopped", blocker.name),
                    Err(_) => println!("{} could not be stopped", blocker.name),
                }
            }
        }
        Some("--fan-restore") => {
            let restored = crate::fand::restore_bios(&Root::from_env());
            println!("{restored} fan controls handed back to the BIOS");
        }
        _ => return false,
    }
    true
}

fn report(snapshot: &Snapshot) -> String {
    let board = &snapshot.board;
    let sensors = &snapshot.sensors;
    let mut lines = vec![
        format!("dream-control-center {}", env!("CARGO_PKG_VERSION")),
        format!(
            "Board:      {} {} ({:?})",
            board.vendor_name, board.model, board.vendor
        ),
        format!("BIOS:       {} ({})", board.bios_version, board.bios_date),
        format!(
            "CPU:        {}, {}",
            snapshot.cpu_name,
            value(sensors.cpu_temp, "°C")
        ),
    ];
    if let Some(gpu) = &snapshot.gpu {
        lines.push(format!(
            "GPU:        {}, {}, {}",
            gpu.name,
            value(gpu.load, "%"),
            value(gpu.temp, "°C")
        ));
    }
    lines.push(format!("Fan access: {:?}", sensors.fan_access));
    lines.push(format!("Fan chips:  {}", sensors.fan_chips.join(", ")));
    for fan in &sensors.fans {
        lines.push(format!("  {:?} {}: {} RPM", fan.kind, fan.number, fan.rpm));
    }
    lines.push(format!("  without signal: {}", sensors.silent_fans));
    for temp in &sensors.temps {
        lines.push(format!(
            "  {:?} {}: {:.1} °C",
            temp.kind, temp.number, temp.celsius
        ));
    }
    lines.join("\n")
}

fn value(number: Option<f32>, unit: &str) -> String {
    number.map_or_else(|| "unknown".into(), |number| format!("{number:.0} {unit}"))
}
