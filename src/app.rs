use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::bios_page;
use crate::driver_page;
use crate::fand::config::FanSetting;
use crate::fand::conflict::{self, Blocker, Mode};
use crate::fand::service;
use crate::fand::system::Failure;
use crate::fans_page;
use crate::hwmon::{ChipKind, FanAccess, FanKind, TempKind};
use crate::instance;
use crate::root::Root;
use crate::snapshot::{Reader, Snapshot};
use crate::tray;

slint::include_modules!();

const REFRESH: Duration = Duration::from_secs(2);
const FIRST_SAMPLE: Duration = Duration::from_millis(400);
const BLOCKER_CHECK_EVERY: u32 = 5;

type RowData = (Blocker, BlockerState, String);

static CHECK_NOW: AtomicBool = AtomicBool::new(false);
static CHANGING_FANS: AtomicBool = AtomicBool::new(false);

pub fn run() -> Result<(), slint::PlatformError> {
    if instance::wake_running() {
        return Ok(());
    }
    let window = AppWindow::new()?;
    slint::set_xdg_app_id("dream-control-center")?;
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    connect_blocker_actions(&window);
    fans_page::connect(&window);
    driver_page::connect(&window);
    bios_page::connect(&window);
    let tray = tray::connect(&window)?;
    start_reader(window.as_weak(), tray.as_weak());
    window.show()?;
    let result = slint::run_event_loop_until_quit();
    instance::stop_listening();
    fans_page::save();
    result
}

fn connect_blocker_actions(window: &AppWindow) {
    window.on_confirm_stop({
        let weak = window.as_weak();
        move |permanent| {
            let weak = weak.clone();
            let mode = if permanent {
                Mode::Permanent
            } else {
                Mode::Temporary
            };
            thread::spawn(move || {
                let Some(blocker) = conflict::active(&Root::from_env()).into_iter().next() else {
                    return;
                };
                let result = conflict::stop(&blocker, mode);
                finish(&weak, &blocker, result, Problem::Stop);
            });
        }
    });
    window.on_open_picker({
        let weak = window.as_weak();
        move || {
            let weak = weak.clone();
            thread::spawn(move || {
                let units = conflict::running_services();
                let _ = weak.upgrade_in_event_loop(move |window| {
                    window.set_picker_units(model(units.into_iter().map(SharedString::from)));
                    window.set_picker_open(true);
                });
            });
        }
    });
    window.on_block_unit({
        let weak = window.as_weak();
        move |unit| {
            let weak = weak.clone();
            let blocker = Blocker {
                name: unit.to_string(),
                unit: unit.to_string(),
            };
            thread::spawn(move || {
                let result = conflict::stop(&blocker, Mode::Temporary);
                finish(&weak, &blocker, result, Problem::Stop);
            });
        }
    });
    window.on_restart_blocker({
        let weak = window.as_weak();
        move |unit| {
            let weak = weak.clone();
            thread::spawn(move || {
                let Some(entry) = conflict::stopped()
                    .into_iter()
                    .find(|entry| entry.blocker.unit == unit.as_str())
                else {
                    return;
                };
                let result = conflict::start(&entry);
                finish(&weak, &entry.blocker, result, Problem::Start);
            });
        }
    });
}

fn finish(
    window: &slint::Weak<AppWindow>,
    blocker: &Blocker,
    result: Result<(), Failure>,
    problem: Problem,
) {
    let failed = result == Err(Failure::Failed);
    let name = SharedString::from(blocker.name.as_str());
    check_now();
    let _ = window.upgrade_in_event_loop(move |window| {
        window.set_problem(if failed { problem } else { Problem::None });
        window.set_problem_name(name);
    });
}

pub fn check_now() {
    CHECK_NOW.store(true, Ordering::Relaxed);
}

pub fn while_changing_fans<T>(work: impl FnOnce() -> T) -> T {
    CHANGING_FANS.store(true, Ordering::Relaxed);
    let result = work();
    CHANGING_FANS.store(false, Ordering::Relaxed);
    check_now();
    result
}

fn start_reader(window: slint::Weak<AppWindow>, tray: slint::Weak<Tray>) {
    thread::spawn(move || {
        let root = Root::from_env();
        let mut reader = Reader::new(root.clone());
        thread::sleep(FIRST_SAMPLE);
        let mut tick: u32 = 0;
        let mut shown_rows: Vec<RowData> = Vec::new();
        loop {
            if !tray::is_visible() {
                thread::sleep(FIRST_SAMPLE);
                continue;
            }
            let mut changed_rows = None;
            let mut applied: Option<Option<Vec<FanSetting>>> = None;
            if !CHANGING_FANS.load(Ordering::Relaxed)
                && (CHECK_NOW.swap(false, Ordering::Relaxed)
                    || tick.is_multiple_of(BLOCKER_CHECK_EVERY))
            {
                let service = service::applied();
                let active = service.is_some();
                let _ = tray.upgrade_in_event_loop(move |tray| tray.set_active(active));
                applied = Some(service);
                let rows = blocker_rows(&root);
                if rows != shown_rows {
                    shown_rows.clone_from(&rows);
                    changed_rows = Some(rows);
                }
            }
            tick = tick.wrapping_add(1);
            let snapshot = reader.read();
            if window
                .upgrade_in_event_loop(move |window| {
                    show(&window, &snapshot);
                    fans_page::update(&window, &snapshot, applied);
                    driver_page::update(&window, &snapshot);
                    if let Some(rows) = changed_rows {
                        show_blockers(&window, rows);
                    }
                })
                .is_err()
            {
                break;
            }
            thread::sleep(REFRESH);
        }
    });
}

fn blocker_rows(root: &Root) -> Vec<RowData> {
    let active = conflict::active(root);
    let unknown = active.is_empty() && conflict::unknown_control(root);
    let mut rows: Vec<RowData> = active
        .into_iter()
        .map(|blocker| (blocker, BlockerState::Running, String::new()))
        .collect();
    if unknown {
        let nameless = Blocker {
            name: String::new(),
            unit: String::new(),
        };
        rows.push((nameless, BlockerState::Unknown, String::new()));
    }
    rows.extend(conflict::stopped().into_iter().map(|entry| {
        let state = match entry.mode {
            Mode::Temporary => BlockerState::Stopped,
            Mode::Permanent => BlockerState::Disabled,
        };
        (entry.blocker, state, entry.date)
    }));
    rows
}

fn show_blockers(window: &AppWindow, rows: Vec<RowData>) {
    let running = rows
        .iter()
        .find(|(_, state, _)| *state == BlockerState::Running)
        .map(|(blocker, _, _)| SharedString::from(blocker.name.as_str()))
        .unwrap_or_default();
    if running.is_empty() {
        window.set_stop_prompt_open(false);
    }
    window.set_blocker_name(running);
    window.set_blocker_rows(model(rows.into_iter().map(|(blocker, state, date)| {
        BlockerRow {
            name: blocker.name.into(),
            state,
            unit: blocker.unit.into(),
            date: date.into(),
        }
    })));
}

fn show(window: &AppWindow, snapshot: &Snapshot) {
    let board = &snapshot.board;
    let sensors = &snapshot.sensors;
    let overview = window.global::<Overview>();
    overview.set_board_name(
        format!("{} {}", board.vendor_name, board.model)
            .trim()
            .into(),
    );
    overview.set_bios_version(board.bios_version.as_str().into());
    overview.set_bios_date(board.bios_date.as_str().into());
    overview.set_cpu(gauge(
        &snapshot.cpu_name,
        snapshot.cpu_load,
        sensors.cpu_temp,
    ));
    overview.set_gpu(match &snapshot.gpu {
        Some(gpu) => gauge(&gpu.name, gpu.load, gpu.temp),
        None => gauge("", None, None),
    });
    overview.set_has_gpu(snapshot.gpu.is_some());
    if let Some(memory) = snapshot.memory {
        overview.set_memory_percent(memory.percent());
        overview.set_memory_used(memory.used_gib);
        overview.set_memory_total(memory.total_gib);
    }
    overview.set_disk_percent(snapshot.disk_percent.unwrap_or(-1.0));
    overview.set_silent_fans(sensors.silent_fans);
    overview.set_access(match sensors.fan_access {
        FanAccess::Controllable => Access::Controllable,
        FanAccess::ReadOnly => Access::ReadOnly,
        FanAccess::Missing => Access::Missing,
    });
    overview.set_fans(model(sensors.fans.iter().map(|fan| FanRow {
        kind: fan_type(fan.kind),
        number: fan.number,
        rpm: fan.rpm,
    })));
    overview.set_temps(model(sensors.temps.iter().map(|temp| TempRow {
        kind: match temp.kind {
            TempKind::Board => TempType::Board,
            TempKind::Vrm => TempType::Vrm,
            TempKind::Chipset => TempType::Chipset,
            TempKind::Ssd => TempType::Ssd,
        },
        number: temp.number,
        celsius: temp.celsius,
    })));
    overview.set_ready(true);
}

pub fn fan_type(kind: FanKind) -> FanType {
    match kind {
        FanKind::Cpu => FanType::Cpu,
        FanKind::Pump => FanType::Pump,
        FanKind::System => FanType::System,
        FanKind::Other => FanType::Other,
    }
}

pub fn chip_type(kind: ChipKind) -> ChipType {
    match kind {
        ChipKind::Cpu => ChipType::Cpu,
        ChipKind::Gpu => ChipType::Gpu,
        ChipKind::Ssd => ChipType::Ssd,
        ChipKind::Memory => ChipType::Memory,
        ChipKind::Board => ChipType::Board,
        ChipKind::Other => ChipType::Other,
    }
}

fn gauge(name: &str, load: Option<f32>, temp: Option<f32>) -> GaugeData {
    GaugeData {
        name: SharedString::from(name),
        load: load.unwrap_or(-1.0),
        temp: temp.unwrap_or(-1.0),
    }
}

pub fn model<T: Clone + 'static>(rows: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(rows.collect::<Vec<_>>())))
}
