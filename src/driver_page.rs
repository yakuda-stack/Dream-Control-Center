use std::cell::Cell;
use std::thread;

use slint::ComponentHandle;

use crate::app::{AppWindow, Driver, DriverOutcome, DriverPlan, DriverStep, while_changing_fans};
use crate::driver::plan::{self, Plan};
use crate::driver::run::{self, Action, Outcome, Step};
use crate::root::Root;
use crate::snapshot::Snapshot;

thread_local! {
    static SEARCHED: Cell<bool> = const { Cell::new(false) };
}

pub fn connect(window: &AppWindow) {
    let driver = window.global::<Driver>();
    let weak = window.as_weak();
    driver.on_search(move || start(&weak, Action::Search));
    let weak = window.as_weak();
    driver.on_install(move || start(&weak, Action::Install));
    let weak = window.as_weak();
    driver.on_boost(move || start(&weak, Action::Boost));
    let weak = window.as_weak();
    driver.on_test(move || start(&weak, Action::Test));
}

pub fn update(window: &AppWindow, snapshot: &Snapshot) {
    let diagnosis = plan::diagnose(
        &Root::from_env(),
        &snapshot.board,
        &snapshot.sensors,
        SEARCHED.get(),
    );
    let driver = window.global::<Driver>();
    driver.set_plan(match diagnosis.plan {
        Plan::Nothing => DriverPlan::Nothing,
        Plan::Search => DriverPlan::Search,
        Plan::Install => DriverPlan::Install,
        Plan::Commands => DriverPlan::Commands,
        Plan::Manual => DriverPlan::Manual,
    });
    driver.set_distro(diagnosis.distro.into());
    driver.set_signed_only(diagnosis.signed_only);
    driver.set_can_boost(diagnosis.can_boost);
    driver.set_commands(diagnosis.commands.into());
}

fn start(window: &slint::Weak<AppWindow>, action: Action) {
    let Some(shown) = window.upgrade() else {
        return;
    };
    let driver = shown.global::<Driver>();
    if driver.get_running() {
        return;
    }
    driver.set_running(true);
    driver.set_step(DriverStep::Waiting);
    driver.set_outcome(DriverOutcome::None);
    driver.set_open(true);
    let window = window.clone();
    thread::spawn(move || {
        let steps = window.clone();
        let show_step = move |step| {
            let step = step_of(step);
            let _ =
                steps.upgrade_in_event_loop(move |window| window.global::<Driver>().set_step(step));
        };
        let report = while_changing_fans(|| run::run(action, show_step));
        let _ = window.upgrade_in_event_loop(move |window| {
            if action == Action::Search && report.outcome != Outcome::Cancelled {
                SEARCHED.set(true);
            }
            let driver = window.global::<Driver>();
            driver.set_running(false);
            driver.set_slow(report.slow);
            driver.set_fast(report.fast);
            driver.set_log(report.log.into());
            driver.set_outcome(outcome_of(report.outcome));
            if report.outcome == Outcome::Cancelled {
                driver.set_open(false);
                driver.set_outcome(DriverOutcome::None);
            }
        });
    });
}

fn step_of(step: Step) -> DriverStep {
    match step {
        Step::Search => DriverStep::Search,
        Step::Packages => DriverStep::Packages,
        Step::Build => DriverStep::Build,
        Step::Install => DriverStep::Install,
        Step::Load => DriverStep::Load,
        Step::Test => DriverStep::Test,
    }
}

fn outcome_of(outcome: Outcome) -> DriverOutcome {
    match outcome {
        Outcome::Cancelled => DriverOutcome::None,
        Outcome::Works => DriverOutcome::Works,
        Outcome::Silent => DriverOutcome::Silent,
        Outcome::Useless => DriverOutcome::Useless,
        Outcome::NoFans => DriverOutcome::NoFans,
        Outcome::Ready => DriverOutcome::Ready,
        Outcome::ReadOnly => DriverOutcome::ReadOnly,
        Outcome::Nothing => DriverOutcome::NothingFound,
        Outcome::Reboot => DriverOutcome::Reboot,
        Outcome::Headers => DriverOutcome::Headers,
        Outcome::Unloaded => DriverOutcome::Unloaded,
        Outcome::Failed => DriverOutcome::Failed,
    }
}
