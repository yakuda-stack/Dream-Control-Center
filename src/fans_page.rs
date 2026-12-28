use std::cell::RefCell;
use std::thread;

use slint::{ComponentHandle, Model, SharedString};

use crate::app::{
    AppWindow, CurvePoint, FanCard, Fans, GroupCard, MemberRow, Names, ProfileKind, SensorKind,
    SensorRow, chip_type, fan_type, model, while_changing_fans,
};
use crate::fand::config::{Curve, FanSetting, Sensor};
use crate::fand::conflict;
use crate::fand::profile::{Draft, Profile, Source, Target};
use crate::fand::service;
use crate::fand::system::Failure;
use crate::fand::temps::{GPU_KEY, Temps};
use crate::hwmon::{ChipKind, Fan, Reading};
use crate::root::Root;
use crate::settings::{self, Flag};
use crate::snapshot::Snapshot;

#[derive(Default)]
struct Page {
    draft: Option<Draft>,
    headers: Vec<Fan>,
    temps: Temps,
    readings: Vec<Reading>,
    chosen: Vec<String>,
    show_hidden: bool,
    applied: Option<Vec<FanSetting>>,
    unsaved: bool,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::default();
}

pub fn connect(window: &AppWindow) {
    let fans = window.global::<Fans>();
    fans.set_free_curves(settings::is_on(Flag::FreeCurves));
    connect_selection(window, &fans);
    connect_curve(window, &fans);
    let weak = window.as_weak();
    fans.on_apply(move || {
        save();
        let settings = PAGE.with_borrow(|page| {
            page.draft
                .as_ref()
                .map_or_else(Vec::new, |draft| draft.settings())
        });
        start_work(&weak, move || {
            if settings.is_empty() {
                service::reset()
            } else if conflict::active(&Root::from_env()).is_empty() {
                service::apply(&settings)
            } else {
                Err(Failure::Failed)
            }
        });
    });
    let weak = window.as_weak();
    fans.on_reset(move || start_work(&weak, service::reset));
}

fn connect_selection(window: &AppWindow, fans: &Fans) {
    let weak = window.as_weak();
    fans.on_select_fan(move |id| edit(&weak, |draft| draft.select(Target::Fan(position(id)))));
    let weak = window.as_weak();
    fans.on_select_group(move |id| edit(&weak, |draft| draft.select(Target::Group(position(id)))));
    let weak = window.as_weak();
    fans.on_add_group(move || edit(&weak, Draft::add_group));
    let weak = window.as_weak();
    fans.on_remove_group(move || edit(&weak, Draft::remove_group));
    let weak = window.as_weak();
    fans.on_rename_group(move |name| edit(&weak, |draft| draft.rename_group(&name)));
    let weak = window.as_weak();
    fans.on_set_member(move |id, member| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            edit(&weak, |draft| draft.set_member(position(id), member));
        });
    });
    let weak = window.as_weak();
    fans.on_set_hidden(move |hidden| edit(&weak, |draft| draft.set_hidden(hidden)));
    let weak = window.as_weak();
    fans.on_toggle_hidden(move || {
        PAGE.with_borrow_mut(|page| page.show_hidden = !page.show_hidden);
        if let Some(window) = weak.upgrade() {
            show(&window);
        }
    });
    let weak = window.as_weak();
    fans.on_set_controlled(move |controlled| {
        edit(&weak, |draft| draft.set_controlled(controlled));
    });
}

fn connect_curve(window: &AppWindow, fans: &Fans) {
    let weak = window.as_weak();
    fans.on_pick_profile(move |kind| edit(&weak, |draft| draft.pick(profile_of(kind))));
    let weak = window.as_weak();
    fans.on_pick_sensor(move |kind| edit(&weak, |draft| draft.pick_sensor(sensor_of(kind))));
    let weak = window.as_weak();
    fans.on_open_sensors(move || {
        PAGE.with_borrow_mut(|page| {
            page.chosen = match page.draft.as_ref().and_then(Draft::source) {
                Some(Source {
                    sensor: Sensor::Own(keys),
                    ..
                }) => keys
                    .iter()
                    .filter(|key| page.readings.iter().any(|reading| reading.key == **key))
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
        });
        if let Some(window) = weak.upgrade() {
            show(&window);
        }
    });
    let weak = window.as_weak();
    fans.on_toggle_sensor(move |key| {
        PAGE.with_borrow_mut(|page| {
            if page.chosen.iter().any(|known| *known == key.as_str()) {
                page.chosen.retain(|known| *known != key.as_str());
            } else {
                page.chosen.push(key.to_string());
            }
        });
        if let Some(window) = weak.upgrade() {
            show(&window);
        }
    });
    let weak = window.as_weak();
    fans.on_use_sensors(move || {
        let mut chosen = PAGE.with_borrow(|page| page.chosen.clone());
        chosen.sort();
        if !chosen.is_empty() {
            edit(&weak, |draft| draft.pick_sensor(Sensor::Own(chosen)));
        }
    });
    let weak = window.as_weak();
    fans.on_move_point(move |index, temp, percent| {
        edit(&weak, |draft| {
            draft.move_point(position(index), temp, percent)
        });
    });
    let weak = window.as_weak();
    fans.on_add_point(move |temp, percent| {
        edit(&weak, |draft| draft.add_point(temp, percent));
    });
    let weak = window.as_weak();
    fans.on_remove_point(move |index| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            edit(&weak, |draft| draft.remove_point(position(index)));
        });
    });
    let weak = window.as_weak();
    fans.on_set_free_curves(move |free| {
        settings::set(Flag::FreeCurves, free);
        if let Some(window) = weak.upgrade() {
            window.global::<Fans>().set_free_curves(free);
        }
        edit(&weak, |draft| draft.free = free);
    });
    fans.on_curve_line(|_, width, height| {
        PAGE.with_borrow(|page| {
            page.draft
                .as_ref()
                .map(|draft| line(&draft.selected_curve(), width, height))
                .unwrap_or_default()
                .into()
        })
    });
}

fn line(curve: &Curve, width: f32, height: f32) -> String {
    let (Some(first), Some(last)) = (curve.first(), curve.last()) else {
        return String::new();
    };
    let x = |temp: f32| temp / 100.0 * width;
    let y = |percent: u8| (1.0 - f32::from(percent) / 100.0) * height;
    let mut path = format!("M 0 {:.1}", y(first.1));
    for (temp, percent) in curve {
        path.push_str(&format!(" L {:.1} {:.1}", x(*temp), y(*percent)));
    }
    path.push_str(&format!(" L {width:.1} {:.1}", y(last.1)));
    path
}

fn position(id: i32) -> usize {
    usize::try_from(id).unwrap_or(usize::MAX)
}

pub fn save() {
    PAGE.with_borrow_mut(|page| {
        if let Some(draft) = &page.draft
            && page.unsaved
        {
            draft.save();
            page.unsaved = false;
        }
    });
}

pub fn update(window: &AppWindow, snapshot: &Snapshot, applied: Option<Option<Vec<FanSetting>>>) {
    PAGE.with_borrow_mut(|page| {
        let sensors = &snapshot.sensors;
        page.headers.clone_from(&sensors.headers);
        page.readings.clone_from(&sensors.readings);
        if let Some(gpu) = &snapshot.gpu
            && let Some(celsius) = gpu.temp
            && !page
                .readings
                .iter()
                .any(|reading| reading.kind == ChipKind::Gpu)
        {
            page.readings.push(Reading {
                key: GPU_KEY.to_string(),
                kind: ChipKind::Gpu,
                chip: String::new(),
                number: 0,
                label: gpu.name.clone(),
                celsius,
            });
        }
        page.temps = Temps::new(sensors, snapshot.gpu.as_ref().and_then(|gpu| gpu.temp));
        page.draft
            .get_or_insert_with(|| Draft::load(settings::is_on(Flag::FreeCurves)))
            .add_missing(&sensors.headers);
        if let Some(applied) = applied {
            page.applied = applied;
        }
    });
    save();
    show(window);
}

fn edit(window: &slint::Weak<AppWindow>, change: impl FnOnce(&mut Draft)) {
    PAGE.with_borrow_mut(|page| {
        if let Some(draft) = &mut page.draft {
            change(draft);
            page.unsaved = true;
        }
    });
    if let Some(window) = window.upgrade() {
        show(&window);
    }
}

fn start_work(
    window: &slint::Weak<AppWindow>,
    work: impl FnOnce() -> Result<(), Failure> + Send + 'static,
) {
    if let Some(window) = window.upgrade() {
        let fans = window.global::<Fans>();
        fans.set_busy(true);
        fans.set_failed(false);
    }
    let window = window.clone();
    thread::spawn(move || {
        let failed = while_changing_fans(work) == Err(Failure::Failed);
        let applied = service::applied();
        let _ = window.upgrade_in_event_loop(move |window| {
            PAGE.with_borrow_mut(|page| page.applied = applied);
            let fans = window.global::<Fans>();
            fans.set_busy(false);
            fans.set_failed(failed);
            show(&window);
        });
    });
}

fn show(window: &AppWindow) {
    let fans = window.global::<Fans>();
    let changed = PAGE.with_borrow(|page| {
        let draft = page.draft.as_ref()?;
        let settings = draft.settings();
        fans.set_active(page.applied.is_some());
        fans.set_changed(match &page.applied {
            Some(applied) => *applied != settings,
            None => !settings.is_empty(),
        });
        show_lists(&fans, page, draft);
        Some(show_selected(window, draft, page))
    });
    if changed == Some(true) {
        fans.set_revision(fans.get_revision().wrapping_add(1));
    }
}

fn show_lists(fans: &Fans, page: &Page, draft: &Draft) {
    let card = |id: usize| {
        let fan = &draft.fans[id];
        let header = page
            .headers
            .iter()
            .find(|header| header.chip == fan.chip && header.channel == fan.index);
        let group = draft.group_of(id);
        FanCard {
            id: number(id),
            kind: fan_type(fan.kind),
            number: header.map_or(0, |header| header.number),
            rpm: header.map_or(0, |header| header.rpm),
            controlled: fan.source.controlled,
            profile: kind_of(fan.source.profile),
            hidden: fan.hidden,
            group: group.map_or(-1, number),
            group_name: group.map_or("", |id| draft.groups[id].name.trim()).into(),
            group_number: group.map_or(0, |id| i32::try_from(draft.groups[id].id).unwrap_or(0)),
        }
    };
    let cards = (0..draft.fans.len())
        .filter(|id| page.show_hidden || !draft.fans[*id].hidden)
        .map(card)
        .collect();
    let hidden = draft.fans.iter().filter(|fan| fan.hidden).count();
    fans.set_hidden_count(number(hidden));
    fans.set_show_hidden(page.show_hidden);
    let groups = draft
        .groups
        .iter()
        .enumerate()
        .map(|(id, group)| GroupCard {
            id: number(id),
            name: group.name.trim().into(),
            number: i32::try_from(group.id).unwrap_or(0),
            count: number(
                draft
                    .fans
                    .iter()
                    .filter(|fan| fan.group == Some(group.id))
                    .count(),
            ),
            controlled: group.source.controlled,
            profile: kind_of(group.source.profile),
        })
        .collect();
    let (selected_fan, selected_group) = match draft.selected {
        Target::Fan(id) => (number(id), -1),
        Target::Group(id) => (-1, number(id)),
    };
    let members = match draft.selected {
        Target::Fan(_) => Vec::new(),
        Target::Group(group) => (0..draft.fans.len())
            .filter(|id| !draft.fans[*id].hidden)
            .map(|id| {
                let fan = card(id);
                MemberRow {
                    id: fan.id,
                    kind: fan.kind,
                    number: fan.number,
                    on: draft.fans[id].group == draft.groups.get(group).map(|group| group.id),
                }
            })
            .collect(),
    };
    fans.set_found(!draft.fans.is_empty());
    fans.set_selected_fan(selected_fan);
    fans.set_selected_group(selected_group);
    if let Target::Fan(id) = draft.selected
        && id < draft.fans.len()
    {
        fans.set_current_fan(card(id));
    }
    if let Target::Group(id) = draft.selected
        && let Some(group) = draft.groups.get(id)
    {
        fans.set_group_number(i32::try_from(group.id).unwrap_or(0));
        if fans.get_group_name() != group.name.as_str() {
            fans.set_group_name(SharedString::from(group.name.as_str()));
        }
    }
    let sensors = page
        .readings
        .iter()
        .map(|reading| sensor_row(reading, page))
        .collect();
    fans.set_sensor_chosen(!page.chosen.is_empty());
    sync(&fans.get_sensors(), sensors, |rows| fans.set_sensors(rows));
    sync(&fans.get_cards(), cards, |rows| fans.set_cards(rows));
    sync(&fans.get_groups(), groups, |rows| fans.set_groups(rows));
    if !fans.get_members().iter().eq(members.iter().cloned()) {
        fans.set_members(model(members.into_iter()));
    }
}

fn show_selected(window: &AppWindow, draft: &Draft, page: &Page) -> bool {
    let fans = window.global::<Fans>();
    let temps = &page.temps;
    if let Some(source) = draft.source() {
        fans.set_controlled(source.controlled);
        fans.set_profile(kind_of(source.profile));
        fans.set_sensor(sensor_kind(&source.sensor));
        let (used, temp) = temps
            .for_fan(&source.sensor, draft.kind())
            .unwrap_or((Sensor::Cpu, -1.0));
        fans.set_temp_sensor(sensor_kind(&used));
        fans.set_temp(temp);
        let row = |key: &String| {
            let reading = page.readings.iter().find(|reading| reading.key == *key)?;
            Some(sensor_row(reading, page))
        };
        let counting = match &used {
            Sensor::Own(keys) => keys.first().and_then(row),
            _ => None,
        };
        let names: Vec<String> = match &source.sensor {
            Sensor::Own(keys) => keys
                .iter()
                .filter_map(row)
                .map(|row| window.global::<Names>().invoke_reading(row).to_string())
                .collect(),
            _ => Vec::new(),
        };
        fans.set_own_label(counting.map(|row| row.label).unwrap_or_default());
        fans.set_own_count(number(names.len()));
        fans.set_own_names(names.join(", ").into());
    }
    fans.set_has_gpu(temps.gpu.is_some());
    fans.set_has_board(temps.board.is_some());
    fans.set_min_percent(draft.min_percent().into());
    let points = draft
        .selected_curve()
        .into_iter()
        .map(|(temp, percent)| CurvePoint {
            temp,
            percent: percent.into(),
        })
        .collect();
    sync(&fans.get_points(), points, |rows| fans.set_points(rows))
}

fn sensor_row(reading: &Reading, page: &Page) -> SensorRow {
    SensorRow {
        key: reading.key.as_str().into(),
        kind: chip_type(reading.kind),
        chip: reading.chip.as_str().into(),
        number: reading.number,
        label: reading.label.as_str().into(),
        temp: reading.celsius.round(),
        chosen: page.chosen.contains(&reading.key),
    }
}

fn number(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(-1)
}

fn sync<T: Clone + PartialEq + 'static>(
    current: &slint::ModelRc<T>,
    rows: Vec<T>,
    replace: impl FnOnce(slint::ModelRc<T>),
) -> bool {
    if current.row_count() != rows.len() {
        replace(model(rows.into_iter()));
        return true;
    }
    let mut changed = false;
    for (index, row) in rows.into_iter().enumerate() {
        if current.row_data(index).as_ref() != Some(&row) {
            current.set_row_data(index, row);
            changed = true;
        }
    }
    changed
}

fn profile_of(kind: ProfileKind) -> Profile {
    match kind {
        ProfileKind::Quiet => Profile::Quiet,
        ProfileKind::Normal => Profile::Normal,
        ProfileKind::Fast => Profile::Fast,
        ProfileKind::Own => Profile::Own,
    }
}

fn kind_of(profile: Profile) -> ProfileKind {
    match profile {
        Profile::Quiet => ProfileKind::Quiet,
        Profile::Normal => ProfileKind::Normal,
        Profile::Fast => ProfileKind::Fast,
        Profile::Own => ProfileKind::Own,
    }
}

fn sensor_of(kind: SensorKind) -> Sensor {
    match kind {
        SensorKind::Cpu | SensorKind::Own => Sensor::Cpu,
        SensorKind::Gpu => Sensor::Gpu,
        SensorKind::CpuGpu => Sensor::CpuGpu,
        SensorKind::CpuBoard => Sensor::CpuBoard,
        SensorKind::GpuBoard => Sensor::GpuBoard,
        SensorKind::Board => Sensor::Board,
    }
}

fn sensor_kind(sensor: &Sensor) -> SensorKind {
    match sensor {
        Sensor::Cpu => SensorKind::Cpu,
        Sensor::Gpu => SensorKind::Gpu,
        Sensor::CpuGpu => SensorKind::CpuGpu,
        Sensor::CpuBoard => SensorKind::CpuBoard,
        Sensor::GpuBoard => SensorKind::GpuBoard,
        Sensor::Board => SensorKind::Board,
        Sensor::Own(_) => SensorKind::Own,
    }
}
