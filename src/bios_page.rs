use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;

use slint::{ComponentHandle, SharedString};

use crate::app::{AppWindow, Bios, BiosCopy, BiosFile, BiosReport, BiosSearch, model};
use crate::bios::downloads::Watch;
use crate::bios::image::{self, Fit, Image};
use crate::bios::report::{Own, Report};
use crate::bios::stick::{self, CopyProblem, Stick};
use crate::bios::vendor::{self, Found};
use crate::bios::web::SendProblem;
use crate::bios::{Problem, Release, State, firmware, web};
use crate::board;
use crate::root::{Root, file_name, user_cache};
use crate::settings::{self, Flag};

struct Work {
    release: Option<Release>,
    image: Option<PathBuf>,
    source: Option<PathBuf>,
    sticks: Vec<Stick>,
    to_format: Option<Stick>,
    broken: Option<Problem>,
}

static WORK: Mutex<Work> = Mutex::new(Work {
    release: None,
    image: None,
    source: None,
    sticks: Vec::new(),
    to_format: None,
    broken: None,
});

static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
static LOOKING: AtomicBool = AtomicBool::new(false);

fn work() -> MutexGuard<'static, Work> {
    WORK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn watching() -> MutexGuard<'static, Option<Watch>> {
    WATCH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn connect(window: &AppWindow) {
    let bios = window.global::<Bios>();
    let weak = window.as_weak();
    bios.on_open(move || {
        if let Some(window) = weak.upgrade() {
            show_board(&window);
            refresh_sticks(&weak);
            if window.global::<Bios>().get_search() == BiosSearch::Idle {
                search(&weak);
            }
        }
    });
    let weak = window.as_weak();
    bios.on_search_again(move || search(&weak));
    let weak = window.as_weak();
    bios.on_open_page(move || {
        if let (Some(window), Some(watch)) = (weak.upgrade(), Watch::start()) {
            *watching() = Some(watch);
            window.global::<Bios>().set_waiting(true);
        }
        let root = Root::from_env();
        let page = vendor::page(&board::detect(&root), &crate::system::cpu_name(&root));
        open_in_browser(page);
    });
    bios.set_auto_report(settings::is_on(Flag::AutoReport));
    bios.on_set_auto_report(|on| settings::set(Flag::AutoReport, on));
    let weak = window.as_weak();
    bios.on_send_report(move || {
        if let Some(window) = weak.upgrade() {
            send_report(&window);
        }
    });
    let weak = window.as_weak();
    bios.on_open_issue(move || {
        if let Some(report) = weak.upgrade().and_then(|window| current_report(&window)) {
            open_in_browser(report.issue_page());
        }
    });
    let weak = window.as_weak();
    bios.on_load(move || load(&weak));
    let weak = window.as_weak();
    bios.on_choose(move || choose(&weak));
    let weak = window.as_weak();
    bios.on_refresh(move || {
        refresh_sticks(&weak);
        look_for_download(&weak);
    });
    let weak = window.as_weak();
    bios.on_copy_file(move || copy(&weak));
    let weak = window.as_weak();
    bios.on_ask_format(move || ask_format(&weak));
    let weak = window.as_weak();
    bios.on_format_and_copy(move || format_and_copy(&weak));
    let weak = window.as_weak();
    bios.on_restart(move || restart(&weak));
}

fn open_in_browser(page: String) {
    thread::spawn(move || Command::new("xdg-open").arg(page).status());
}

fn current_report(window: &AppWindow) -> Option<Report> {
    let bios = window.global::<Bios>();
    let board = board::detect(&Root::from_env());
    let work = work();
    if let Some((release, problem)) = work.release.as_ref().zip(work.broken) {
        return Report::broken(&board, release, problem);
    }
    if !bios.get_can_report() {
        return Report::new(&board, None);
    }
    let own = Own {
        archive: work.source.as_deref()?,
        image: work.image.as_deref()?,
        sha256: &bios.get_checksum(),
    };
    Report::new(&board, Some(&own))
}

fn send_report(window: &AppWindow) {
    let bios = window.global::<Bios>();
    if bios.get_report() == BiosReport::Sending {
        return;
    }
    let Some(report) = current_report(window) else {
        return;
    };
    bios.set_report(BiosReport::Sending);
    let weak = window.as_weak();
    thread::spawn(move || {
        let result = report.send();
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.global::<Bios>().set_report(match result {
                Ok(()) => BiosReport::Sent,
                Err(SendProblem::Offline) => BiosReport::Offline,
                Err(SendProblem::TooMany) => BiosReport::TooMany,
                Err(SendProblem::Refused) => BiosReport::Refused,
            });
        });
    });
}

fn show_board(window: &AppWindow) {
    let bios = window.global::<Bios>();
    let root = Root::from_env();
    let board = board::detect(&root);
    bios.set_vendor(board.vendor_name.into());
    bios.set_tool(vendor::tool(board.vendor).into());
    let weak = window.as_weak();
    thread::spawn(move || {
        let risks = firmware::risks(&root);
        let _ = weak.upgrade_in_event_loop(move |window| {
            let bios = window.global::<Bios>();
            bios.set_secure_boot(risks.secure_boot);
            bios.set_encrypted(risks.encrypted);
            bios.set_bitlocker(risks.bitlocker);
            bios.set_can_restart(risks.can_restart);
        });
    });
}

fn search(weak: &slint::Weak<AppWindow>) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    let bios = window.global::<Bios>();
    if bios.get_search() == BiosSearch::Running {
        return;
    }
    let board = board::detect(&Root::from_env());
    bios.set_search(BiosSearch::Running);
    let weak = weak.clone();
    thread::spawn(move || {
        let result = vendor::look_up(&board);
        let automatic = vendor::domain(board.vendor).is_some();
        let _ = weak.upgrade_in_event_loop(move |window| show_result(&window, result, automatic));
    });
}

fn show_result(window: &AppWindow, result: Result<Found, Problem>, automatic: bool) {
    let bios = window.global::<Bios>();
    match result {
        Ok(found) => {
            bios.set_latest(found.latest.version.as_str().into());
            bios.set_latest_date(found.latest.date.as_str().into());
            bios.set_notes(found.latest.notes.as_str().into());
            bios.set_reported(found.reported.as_str().into());
            work().release = Some(found.latest);
            bios.set_search(match found.state {
                State::Newer => BiosSearch::Newer,
                State::Current => BiosSearch::Current,
                State::Unknown => BiosSearch::Unknown,
            });
        }
        Err(problem) => {
            work().release = None;
            bios.set_latest(SharedString::default());
            bios.set_search(match problem {
                Problem::Offline => BiosSearch::Offline,
                Problem::NotListed if !automatic => BiosSearch::Manual,
                Problem::NotListed => BiosSearch::NotListed,
                _ => BiosSearch::Refused,
            });
            if problem != Problem::Offline && bios.get_auto_report() && !bios.get_can_report() {
                send_report(window);
            }
        }
    }
}

fn load(weak: &slint::Weak<AppWindow>) {
    let Some(release) = work().release.clone() else {
        return;
    };
    if !start_file(weak) {
        return;
    }
    let weak = weak.clone();
    thread::spawn(move || {
        let result = fetch(&weak, &release);
        show_file(&weak, result, None);
    });
}

fn fetch(weak: &slint::Weak<AppWindow>, release: &Release) -> Result<Image, Problem> {
    let board = board::detect(&Root::from_env());
    let domain = vendor::download_domain(board.vendor).ok_or(Problem::NotListed)?;
    let folder = user_cache("bios").ok_or(Problem::Disk)?;
    std::fs::create_dir_all(&folder).map_err(|_| Problem::Disk)?;
    let name = release.url.rsplit('/').next().unwrap_or_default();
    let archive = folder.join(name);
    let mut shown = 0.0;
    web::download(
        &release.url,
        domain,
        &release.sha256,
        &archive,
        |progress| {
            if progress - shown >= 0.01 || progress >= 1.0 {
                shown = progress;
                let _ = weak.upgrade_in_event_loop(move |window| {
                    window.global::<Bios>().set_progress(progress);
                });
            }
        },
    )?;
    let unpacked = folder.join(archive.file_stem().unwrap_or_default());
    image::prepare(&archive, &unpacked, &board)
}

fn choose(weak: &slint::Weak<AppWindow>) {
    let weak = weak.clone();
    thread::spawn(move || {
        let Some(source) = rfd::FileDialog::new().pick_file() else {
            return;
        };
        let started = weak.clone();
        let _ = weak.upgrade_in_event_loop(move |_| {
            if !start_file(&started) {
                return;
            }
            thread::spawn(move || {
                let board = board::detect(&Root::from_env());
                let result = user_cache("bios/chosen")
                    .ok_or(Problem::Disk)
                    .and_then(|folder| image::prepare(&source, &folder, &board));
                show_own_file(&started, result, source);
            });
        });
    });
}

fn look_for_download(weak: &slint::Weak<AppWindow>) {
    let waiting = weak.upgrade().is_some_and(|window| {
        let bios = window.global::<Bios>();
        bios.get_waiting() && bios.get_file() != BiosFile::Loading && !is_copying(&bios)
    });
    if !waiting || LOOKING.swap(true, Ordering::Relaxed) {
        return;
    }
    let weak = weak.clone();
    thread::spawn(move || {
        let board = board::detect(&Root::from_env());
        let found =
            user_cache("bios/found").and_then(|folder| watching().as_mut()?.look(&board, &folder));
        LOOKING.store(false, Ordering::Relaxed);
        let Some((source, result)) = found else {
            return;
        };
        let shown = weak.clone();
        let _ = weak.upgrade_in_event_loop(move |_| {
            if start_file(&shown) {
                thread::spawn(move || show_own_file(&shown, result, source));
            }
        });
    });
}

fn start_file(weak: &slint::Weak<AppWindow>) -> bool {
    let Some(window) = weak.upgrade() else {
        return false;
    };
    let bios = window.global::<Bios>();
    if bios.get_file() == BiosFile::Loading || is_copying(&bios) {
        return false;
    }
    {
        let mut work = work();
        work.image = None;
        work.broken = None;
    }
    bios.set_broken_entry(false);
    bios.set_can_report(false);
    bios.set_report(BiosReport::None);
    bios.set_progress(0.0);
    bios.set_file(BiosFile::Loading);
    bios.set_copy(BiosCopy::None);
    bios.set_compared(false);
    bios.set_understood(false);
    true
}

fn show_own_file(weak: &slint::Weak<AppWindow>, result: Result<Image, Problem>, source: PathBuf) {
    let checksum = web::hash_of(&source).unwrap_or_default();
    show_file(weak, result, Some((source, checksum)));
}

fn show_file(
    weak: &slint::Weak<AppWindow>,
    result: Result<Image, Problem>,
    own: Option<(PathBuf, String)>,
) {
    let _ = weak.upgrade_in_event_loop(move |window| {
        let bios = window.global::<Bios>();
        let broken = result.as_ref().err().copied().filter(|problem| {
            own.is_none()
                && !bios.get_reported().is_empty()
                && !matches!(problem, Problem::Offline | Problem::Disk)
        });
        work().broken = broken;
        bios.set_broken_entry(broken.is_some());
        let state = match result {
            Ok(image) => {
                bios.set_file_name(file_name(&image.path).into());
                let state = if image.fit == Fit::Yes {
                    BiosFile::Ready
                } else {
                    BiosFile::Unsure
                };
                let (source, checksum) = own.unzip();
                let checksum = checksum.unwrap_or_default();
                let mut work = work();
                let is_zip = source.as_ref().is_some_and(|source| {
                    source
                        .extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
                });
                let listed = work
                    .release
                    .as_ref()
                    .is_some_and(|release| release.sha256.eq_ignore_ascii_case(&checksum));
                bios.set_can_report(is_zip && !listed);
                work.image = Some(image.path);
                work.source = source;
                bios.set_checksum(checksum.into());
                bios.set_waiting(false);
                state
            }
            Err(Problem::Offline) => BiosFile::Offline,
            Err(Problem::Refused | Problem::NotListed) => BiosFile::Refused,
            Err(Problem::Damaged) => BiosFile::Damaged,
            Err(Problem::WrongBoard) => BiosFile::WrongBoard,
            Err(Problem::NoImage) => BiosFile::NoImage,
            Err(Problem::Disk) => BiosFile::Disk,
        };
        bios.set_file(state);
        let new_version = state == BiosFile::Ready && bios.get_can_report();
        if bios.get_auto_report() && (new_version || broken.is_some()) {
            send_report(&window);
        }
    });
}

fn refresh_sticks(weak: &slint::Weak<AppWindow>) {
    let weak = weak.clone();
    thread::spawn(move || {
        let found = stick::list();
        let _ = weak.upgrade_in_event_loop(move |window| show_sticks(&window, found));
    });
}

fn is_copying(bios: &Bios) -> bool {
    matches!(bios.get_copy(), BiosCopy::Running | BiosCopy::Formatting)
}

fn show_sticks(window: &AppWindow, found: Vec<Stick>) {
    let bios = window.global::<Bios>();
    if is_copying(&bios) {
        return;
    }
    let mut work = work();
    let shown = |sticks: &[Stick]| -> Vec<(String, String, bool)> {
        sticks
            .iter()
            .map(|stick| (stick.device.clone(), stick.name.clone(), stick.usable))
            .collect()
    };
    if shown(&found) != shown(&work.sticks) {
        let selected = chosen_stick(&bios, &work)
            .and_then(|old| found.iter().position(|stick| stick.device == old.device));
        if selected.is_none() {
            bios.set_copy(BiosCopy::None);
        }
        select_from(&bios, &found, selected.or((found.len() == 1).then_some(0)));
    }
    work.sticks = found;
}

fn select_from(bios: &Bios, sticks: &[Stick], selected: Option<usize>) {
    bios.set_sticks(model(
        sticks
            .iter()
            .map(|stick| SharedString::from(stick.name.as_str())),
    ));
    bios.set_fat32(model(sticks.iter().map(|stick| stick.usable)));
    bios.set_stick(selected.map_or(-1, |index| index as i32));
}

fn chosen_stick(bios: &Bios, work: &Work) -> Option<Stick> {
    let index = usize::try_from(bios.get_stick()).ok()?;
    work.sticks.get(index).cloned()
}

fn copy(weak: &slint::Weak<AppWindow>) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    let bios = window.global::<Bios>();
    let (stick, image) = {
        let work = work();
        (chosen_stick(&bios, &work), work.image.clone())
    };
    let (Some(stick), Some(image)) = (stick, image) else {
        return;
    };
    if is_copying(&bios) || !stick.usable {
        return;
    }
    bios.set_copy(BiosCopy::Running);
    let weak = weak.clone();
    thread::spawn(move || {
        let result = stick::copy(&image, &stick);
        show_copy(&weak, result);
    });
}

fn ask_format(weak: &slint::Weak<AppWindow>) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    let bios = window.global::<Bios>();
    let mut work = work();
    let Some(stick) = chosen_stick(&bios, &work).filter(|stick| !stick.usable) else {
        return;
    };
    bios.set_format_name(format!("{}, {}", stick.name, stick.disk).into());
    bios.set_format_large(stick.is_large());
    bios.set_format_agreed(false);
    bios.set_format_open(true);
    work.to_format = Some(stick);
}

fn format_and_copy(weak: &slint::Weak<AppWindow>) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    let bios = window.global::<Bios>();
    bios.set_format_open(false);
    let (stick, image) = {
        let mut work = work();
        (work.to_format.take(), work.image.clone())
    };
    let (Some(stick), Some(image)) = (stick, image) else {
        return;
    };
    if is_copying(&bios) || !bios.get_format_agreed() {
        return;
    }
    bios.set_copy(BiosCopy::Formatting);
    let weak = weak.clone();
    thread::spawn(move || {
        let result = stick::format(&stick).and_then(|stick| {
            let shown = stick.clone();
            let _ = weak.upgrade_in_event_loop(move |window| {
                let bios = window.global::<Bios>();
                bios.set_copy(BiosCopy::Running);
                select_from(&bios, std::slice::from_ref(&shown), Some(0));
                work().sticks = vec![shown];
            });
            stick::copy(&image, &stick)
        });
        show_copy(&weak, result);
    });
}

fn show_copy(weak: &slint::Weak<AppWindow>, result: Result<(), CopyProblem>) {
    let _ = weak.upgrade_in_event_loop(move |window| {
        window.global::<Bios>().set_copy(match result {
            Ok(()) => BiosCopy::Done,
            Err(CopyProblem::Cancelled) => BiosCopy::None,
            Err(CopyProblem::Changed) => BiosCopy::Changed,
            Err(CopyProblem::Busy) => BiosCopy::Busy,
            Err(CopyProblem::Tools) => BiosCopy::Tools,
            Err(CopyProblem::Format) => BiosCopy::FormatFailed,
            Err(CopyProblem::Mount) => BiosCopy::Mount,
            Err(CopyProblem::Full) => BiosCopy::Full,
            Err(CopyProblem::Exists) => BiosCopy::Exists,
            Err(CopyProblem::Failed) => BiosCopy::Failed,
        });
    });
}

fn restart(weak: &slint::Weak<AppWindow>) {
    let weak = weak.clone();
    thread::spawn(move || {
        let failed = !firmware::restart();
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.global::<Bios>().set_restart_failed(failed);
        });
    });
}
