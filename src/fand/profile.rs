use std::fs;

use super::config::{self, Curve, FanSetting, Sensor};
use crate::hwmon::{Fan, FanKind};
use crate::root::user_config;

const FILE: &str = "fan-profile";
const VERSION: &str = "v2";
const MIN_TEMP_GAP: f32 = 2.0;
const MIN_POINTS: usize = 2;
const MAX_POINTS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Quiet,
    Normal,
    Fast,
    Own,
}

impl Profile {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Quiet, "quiet"),
        (Self::Normal, "normal"),
        (Self::Fast, "fast"),
        (Self::Own, "own"),
    ];

    fn word(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(profile, _)| *profile == self)
            .map_or("normal", |(_, word)| word)
    }

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, known)| *known == word)
            .map(|(profile, _)| *profile)
    }

    fn curve(self) -> Curve {
        match self {
            Self::Quiet => vec![(30.0, 20), (50.0, 28), (65.0, 42), (78.0, 65), (90.0, 100)],
            Self::Normal | Self::Own => {
                vec![(30.0, 30), (45.0, 40), (60.0, 55), (72.0, 78), (85.0, 100)]
            }
            Self::Fast => vec![(30.0, 45), (42.0, 58), (55.0, 72), (66.0, 88), (75.0, 100)],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub controlled: bool,
    pub profile: Profile,
    pub sensor: Sensor,
    own: Option<Curve>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FanDraft {
    pub chip: String,
    pub index: u32,
    pub kind: FanKind,
    pub source: Source,
    pub group: Option<u32>,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: u32,
    pub name: String,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Fan(usize),
    Group(usize),
}

#[derive(Debug)]
pub struct Draft {
    pub fans: Vec<FanDraft>,
    pub groups: Vec<Group>,
    pub selected: Target,
    pub free: bool,
    saved: Vec<FanDraft>,
}

impl Source {
    fn curve(&self) -> Curve {
        match (&self.own, self.profile) {
            (Some(own), Profile::Own) => own.clone(),
            _ => self.profile.curve(),
        }
    }
}

impl Draft {
    pub fn load(free: bool) -> Self {
        let text = user_config(FILE).and_then(|path| fs::read_to_string(path).ok());
        let mut draft = Self::parse(&text.unwrap_or_default());
        draft.free = free;
        draft
    }

    pub fn save(&self) {
        let Some(path) = user_config(FILE) else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Err(error) = fs::write(&path, self.format()) {
            eprintln!("{}: {error}", path.display());
        }
    }

    fn parse(text: &str) -> Self {
        let mut lines = text.lines();
        let mut groups = Vec::new();
        let mut saved = Vec::new();
        match lines.next() {
            Some(VERSION) => {
                for line in lines {
                    if let Some(group) = parse_group(line) {
                        groups.push(group);
                    } else if let Some(fan) = parse_fan(line) {
                        saved.push(fan);
                    }
                }
            }
            Some(word) => {
                let profile = Profile::from_word(word).unwrap_or(Profile::Normal);
                saved = lines
                    .filter_map(|line| parse_first_version(line, profile))
                    .collect();
            }
            None => {}
        }
        Self {
            fans: Vec::new(),
            groups,
            selected: Target::Fan(0),
            free: false,
            saved,
        }
    }

    fn format(&self) -> String {
        let mut text = format!("{VERSION}\n");
        for group in &self.groups {
            text.push_str(&format!(
                "group {} {} {}\n",
                group.id,
                format_source(&group.source),
                group.name.trim()
            ));
        }
        for fan in &self.fans {
            let group = fan.group.map_or("-".to_string(), |id| id.to_string());
            let hidden = if fan.hidden { " hidden" } else { "" };
            text.push_str(&format!(
                "fan {} {} {} {group}{hidden}\n",
                fan.chip,
                fan.index,
                format_source(&fan.source)
            ));
        }
        text
    }

    pub fn add_missing(&mut self, headers: &[Fan]) {
        for header in headers {
            let known = |fan: &&FanDraft| fan.chip == header.chip && fan.index == header.channel;
            if let Some(fan) = self.fans.iter_mut().find(|fan| known(&&**fan)) {
                fan.hidden &= header.rpm == 0;
                continue;
            }
            let saved = self.saved.iter().find(known);
            let group = saved
                .and_then(|fan| fan.group)
                .filter(|id| self.groups.iter().any(|group| group.id == *id));
            self.fans.push(FanDraft {
                chip: header.chip.clone(),
                index: header.channel,
                kind: header.kind,
                source: saved.map_or_else(
                    || Source {
                        controlled: header.rpm > 0 && header.kind != FanKind::Pump,
                        profile: Profile::Normal,
                        sensor: Sensor::Cpu,
                        own: None,
                    },
                    |fan| fan.source.clone(),
                ),
                group,
                hidden: header.rpm == 0 && saved.is_some_and(|fan| fan.hidden),
            });
        }
    }

    pub fn select(&mut self, target: Target) {
        let exists = match target {
            Target::Fan(index) => index < self.fans.len(),
            Target::Group(index) => index < self.groups.len(),
        };
        if exists {
            self.selected = target;
        }
    }

    pub fn source(&self) -> Option<&Source> {
        match self.selected {
            Target::Fan(index) => self.fans.get(index).map(|fan| &fan.source),
            Target::Group(index) => self.groups.get(index).map(|group| &group.source),
        }
    }

    fn source_mut(&mut self) -> Option<&mut Source> {
        match self.selected {
            Target::Fan(index) => self.fans.get_mut(index).map(|fan| &mut fan.source),
            Target::Group(index) => self.groups.get_mut(index).map(|group| &mut group.source),
        }
    }

    pub fn pick(&mut self, profile: Profile) {
        let Some(source) = self.source_mut() else {
            return;
        };
        if profile == Profile::Own && source.own.is_none() {
            source.own = Some(source.curve());
        }
        source.profile = profile;
    }

    pub fn pick_sensor(&mut self, sensor: Sensor) {
        if let Some(source) = self.source_mut() {
            source.sensor = sensor;
        }
    }

    pub fn set_controlled(&mut self, controlled: bool) {
        if let Some(source) = self.source_mut() {
            source.controlled = controlled;
        }
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        let Target::Fan(index) = self.selected else {
            return;
        };
        let Some(fan) = self.fans.get_mut(index) else {
            return;
        };
        fan.hidden = hidden;
        if hidden {
            fan.group = None;
            fan.source.controlled = false;
            let next = self.fans.iter().position(|fan| !fan.hidden);
            self.selected = Target::Fan(next.unwrap_or(0));
        }
    }

    pub fn add_group(&mut self) {
        let id = (1..)
            .find(|id| !self.groups.iter().any(|group| group.id == *id))
            .unwrap_or(1);
        self.groups.push(Group {
            id,
            name: String::new(),
            source: Source {
                controlled: true,
                profile: Profile::Normal,
                sensor: Sensor::Cpu,
                own: None,
            },
        });
        self.selected = Target::Group(self.groups.len() - 1);
    }

    pub fn remove_group(&mut self) {
        let Target::Group(index) = self.selected else {
            return;
        };
        if index >= self.groups.len() {
            return;
        }
        let id = self.groups.remove(index).id;
        for fan in &mut self.fans {
            if fan.group == Some(id) {
                fan.group = None;
            }
        }
        let next = self.fans.iter().position(|fan| !fan.hidden);
        self.selected = Target::Fan(next.unwrap_or(0));
    }

    pub fn rename_group(&mut self, name: &str) {
        if let Target::Group(index) = self.selected
            && let Some(group) = self.groups.get_mut(index)
        {
            group.name = name.replace(['\n', '\r'], " ");
        }
    }

    pub fn set_member(&mut self, fan: usize, member: bool) {
        let Target::Group(index) = self.selected else {
            return;
        };
        if let (Some(group), Some(fan)) = (self.groups.get(index), self.fans.get_mut(fan)) {
            fan.group = member.then_some(group.id);
        }
    }

    pub fn move_point(&mut self, point: usize, temp: f32, percent: f32) {
        self.edit_curve(|curve, limits| {
            if point < curve.len() {
                let (temp_range, percent_range) =
                    limits.around(curve, point.checked_sub(1), point + 1);
                curve[point] = (
                    temp.round().max(temp_range.0).min(temp_range.1),
                    whole_percent(percent)
                        .max(percent_range.0)
                        .min(percent_range.1),
                );
            }
        });
    }

    pub fn add_point(&mut self, temp: f32, percent: f32) {
        self.edit_curve(|curve, limits| {
            let next = curve.partition_point(|known| known.0 < temp);
            let (temp_range, percent_range) = limits.around(curve, next.checked_sub(1), next);
            if curve.len() >= MAX_POINTS || temp_range.0 > temp_range.1 {
                return;
            }
            let point = (
                temp.round().max(temp_range.0).min(temp_range.1),
                whole_percent(percent)
                    .max(percent_range.0)
                    .min(percent_range.1),
            );
            curve.insert(next, point);
        });
    }

    pub fn remove_point(&mut self, point: usize) {
        self.edit_curve(|curve, _| {
            if curve.len() > MIN_POINTS && point < curve.len() {
                curve.remove(point);
            }
        });
    }

    fn edit_curve(&mut self, change: impl FnOnce(&mut Curve, Limits)) {
        let limits = Limits {
            min: self.min_percent(),
            free: self.free,
        };
        let Some(source) = self.source_mut() else {
            return;
        };
        if source.profile != Profile::Own {
            return;
        }
        let mut curve = config::raise_to(source.curve(), limits.min);
        change(&mut curve, limits);
        source.own = Some(curve);
    }

    pub fn kind(&self) -> FanKind {
        match self.selected {
            Target::Fan(index) => self.fans.get(index).map_or(FanKind::Other, |fan| fan.kind),
            Target::Group(_) => FanKind::Other,
        }
    }

    pub fn min_percent(&self) -> u8 {
        config::min_percent(self.kind())
    }

    pub fn selected_curve(&self) -> Curve {
        self.source().map_or_else(Vec::new, |source| {
            config::raise_to(source.curve(), self.min_percent())
        })
    }

    pub fn settings(&self) -> Vec<FanSetting> {
        self.fans
            .iter()
            .map(|fan| (fan, self.source_of(fan)))
            .filter(|(_, source)| source.controlled)
            .map(|(fan, source)| FanSetting {
                chip: fan.chip.clone(),
                index: fan.index,
                sensor: source.sensor.clone(),
                curve: config::raise_to(source.curve(), config::min_percent(fan.kind)),
            })
            .collect()
    }

    pub fn group_of(&self, fan: usize) -> Option<usize> {
        let id = self.fans.get(fan)?.group?;
        self.groups.iter().position(|group| group.id == id)
    }

    fn source_of<'a>(&'a self, fan: &'a FanDraft) -> &'a Source {
        self.groups
            .iter()
            .find(|group| Some(group.id) == fan.group)
            .map_or(&fan.source, |group| &group.source)
    }
}

struct Limits {
    min: u8,
    free: bool,
}

impl Limits {
    fn around(&self, curve: &Curve, before: Option<usize>, after: usize) -> ((f32, f32), (u8, u8)) {
        let before = before.and_then(|index| curve.get(index));
        let after = curve.get(after);
        let temps = (
            before.map_or(0.0, |point| point.0 + MIN_TEMP_GAP),
            after.map_or(100.0, |point| point.0 - MIN_TEMP_GAP),
        );
        let percents = if self.free {
            (self.min, 100)
        } else {
            (
                before.map_or(self.min, |point| point.1),
                after.map_or(100, |point| point.1),
            )
        };
        (temps, percents)
    }
}

fn whole_percent(percent: f32) -> u8 {
    percent.round().clamp(0.0, 100.0) as u8
}

fn format_source(source: &Source) -> String {
    let state = if source.controlled { "on" } else { "bios" };
    let curve = source.own.as_deref().map_or("-".to_string(), |curve| {
        config::format_curve(curve).replace(' ', ",")
    });
    format!(
        "{state} {}/{} {curve}",
        source.profile.word(),
        source.sensor.word()
    )
}

fn parse_source<'a>(parts: &mut impl Iterator<Item = &'a str>) -> Option<Source> {
    let controlled = parts.next()? == "on";
    let word = parts.next()?;
    let (profile, sensor) = word.split_once('/').unwrap_or((word, "cpu"));
    let profile = Profile::from_word(profile)?;
    let sensor = Sensor::from_word(sensor)?;
    let points: Vec<&str> = parts.next()?.split(',').collect();
    Some(Source {
        controlled,
        profile,
        sensor,
        own: own_curve(&points),
    })
}

fn own_curve(points: &[&str]) -> Option<Curve> {
    config::parse_curve(points)
        .ok()
        .filter(|curve| (MIN_POINTS..=MAX_POINTS).contains(&curve.len()))
}

fn parse_group(line: &str) -> Option<Group> {
    let mut parts = line.strip_prefix("group ")?.splitn(5, ' ');
    let id = parts.next()?.parse().ok()?;
    let source = parse_source(&mut parts)?;
    Some(Group {
        id,
        name: parts.next().unwrap_or_default().to_string(),
        source,
    })
}

fn parse_fan(line: &str) -> Option<FanDraft> {
    let mut parts = line.strip_prefix("fan ")?.split_whitespace();
    Some(FanDraft {
        chip: parts.next()?.to_string(),
        index: parts.next()?.parse().ok()?,
        kind: FanKind::Other,
        source: parse_source(&mut parts)?,
        group: parts.next().and_then(|id| id.parse().ok()),
        hidden: parts.next() == Some("hidden"),
    })
}

fn parse_first_version(line: &str, profile: Profile) -> Option<FanDraft> {
    let mut parts = line.split_whitespace();
    let chip = parts.next()?.to_string();
    let index = parts.next()?.parse().ok()?;
    let controlled = parts.next()? == "on";
    let points: Vec<&str> = parts.collect();
    Some(FanDraft {
        chip,
        index,
        kind: FanKind::Other,
        source: Source {
            controlled,
            profile,
            sensor: Sensor::Cpu,
            own: own_curve(&points),
        },
        group: None,
        hidden: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers() -> Vec<Fan> {
        let header = |kind, channel, rpm| Fan {
            kind,
            number: 0,
            rpm,
            chip: "nct6687".into(),
            channel,
        };
        vec![
            header(FanKind::Cpu, 1, 900),
            header(FanKind::Pump, 2, 2100),
            header(FanKind::System, 3, 700),
            header(FanKind::System, 4, 0),
        ]
    }

    fn open(text: &str) -> Draft {
        let mut draft = Draft::parse(text);
        draft.add_missing(&headers());
        draft
    }

    #[test]
    fn pump_and_empty_headers_stay_with_the_bios() {
        let indexes: Vec<u32> = open("").settings().iter().map(|fan| fan.index).collect();
        assert_eq!(indexes, [1, 3]);
    }

    #[test]
    fn profile_changes_only_the_selected_fan() {
        let mut draft = open("");
        draft.select(Target::Fan(2));
        draft.pick(Profile::Fast);
        let settings = draft.settings();
        assert_eq!(settings[0].curve, Profile::Normal.curve());
        assert_eq!(settings[1].curve, Profile::Fast.curve());
    }

    #[test]
    fn group_sets_all_members_and_gives_them_back() {
        let mut draft = open("");
        draft.add_group();
        draft.set_member(0, true);
        draft.set_member(1, true);
        draft.pick(Profile::Quiet);
        let settings = draft.settings();
        assert_eq!(settings.len(), 3);
        assert_eq!(settings[0].curve, Profile::Quiet.curve());
        assert!(
            settings[1]
                .curve
                .iter()
                .all(|point| point.1 >= config::MIN_PUMP_PERCENT)
        );
        assert_eq!(settings[2].curve, Profile::Normal.curve());
        assert_eq!(draft.group_of(0), Some(0));
        assert_eq!(draft.group_of(2), None);
        draft.remove_group();
        assert_eq!(draft.settings(), open("").settings());
        assert_eq!(draft.selected, Target::Fan(0));
    }

    #[test]
    fn a_fan_is_only_in_one_group() {
        let mut draft = open("");
        draft.add_group();
        draft.set_member(0, true);
        draft.add_group();
        draft.set_member(0, true);
        assert_eq!(draft.fans[0].group, Some(2));
    }

    #[test]
    fn points_keep_their_order() {
        let mut draft = open("");
        draft.pick(Profile::Own);
        draft.move_point(1, 99.0, 100.0);
        assert_eq!(draft.selected_curve()[1], (58.0, 55));
        draft.move_point(0, -5.0, 0.0);
        assert_eq!(draft.selected_curve()[0], (0.0, config::MIN_PERCENT));
    }

    #[test]
    fn free_curves_may_get_slower_again() {
        let mut draft = open("");
        draft.free = true;
        draft.pick(Profile::Own);
        draft.move_point(1, 40.0, 100.0);
        draft.move_point(2, 60.0, 80.0);
        assert_eq!(draft.selected_curve()[1], (40.0, 100));
        assert_eq!(draft.selected_curve()[2], (60.0, 80));
        draft.move_point(2, 60.0, 0.0);
        assert_eq!(draft.selected_curve()[2].1, config::MIN_PERCENT);
    }

    #[test]
    fn points_can_be_added_and_removed() {
        let mut draft = open("");
        draft.pick(Profile::Own);
        draft.add_point(52.0, 50.0);
        assert_eq!(draft.selected_curve()[2], (52.0, 50));
        draft.add_point(52.0, 90.0);
        assert_eq!(draft.selected_curve().len(), 7);
        for _ in 0..20 {
            draft.remove_point(0);
        }
        assert_eq!(draft.selected_curve().len(), MIN_POINTS);
        for temp in 0..50 {
            draft.add_point(temp as f32 * 2.0, 100.0);
        }
        let curve = draft.selected_curve();
        assert!(curve.len() <= MAX_POINTS);
        assert!(
            curve
                .windows(2)
                .all(|pair| pair[0].0 + MIN_TEMP_GAP <= pair[1].0)
        );
    }

    #[test]
    fn ready_profiles_cannot_be_edited() {
        let mut draft = open("");
        let before = draft.selected_curve();
        draft.move_point(1, 50.0, 50.0);
        draft.add_point(52.0, 50.0);
        draft.remove_point(0);
        assert_eq!(draft.selected_curve(), before);
    }

    #[test]
    fn own_starts_with_the_profile_that_was_shown() {
        let mut draft = open("");
        draft.pick(Profile::Fast);
        let shown = draft.selected_curve();
        draft.pick(Profile::Own);
        assert_eq!(draft.selected_curve(), shown);
    }

    #[test]
    fn saved_choice_comes_back() {
        let mut first = open("");
        first.pick(Profile::Own);
        first.add_point(52.0, 50.0);
        first.add_group();
        first.rename_group("Front und Deckel");
        first.set_member(2, true);
        first.pick(Profile::Fast);
        first.pick_sensor(Sensor::Own(vec!["nvme#2/temp1".into(), "gpu".into()]));
        first.add_group();
        let second = open(&first.format());
        assert_eq!(second.groups, first.groups);
        assert_eq!(second.fans, first.fans);
        assert_eq!(second.settings(), first.settings());
    }

    #[test]
    fn first_version_file_still_works() {
        let draft = open(
            "fast\nnct6687 1 on \nnct6687 2 bios \nnct6687 3 on 30:25 45:40 60:55 72:78 85:100\n",
        );
        let settings = draft.settings();
        assert_eq!(settings.len(), 2);
        assert!(
            settings
                .iter()
                .all(|fan| fan.curve == Profile::Fast.curve())
        );
    }

    #[test]
    fn file_without_sensor_means_processor() {
        let draft = open("v2\nfan nct6687 1 on fast - -\n");
        assert_eq!(draft.settings()[0].sensor, Sensor::Cpu);
        assert_eq!(draft.settings()[0].curve, Profile::Fast.curve());
    }

    #[test]
    fn hidden_fan_leaves_its_group_until_it_turns() {
        let mut first = open("");
        first.add_group();
        first.set_member(3, true);
        assert!(first.settings().iter().any(|fan| fan.index == 4));
        first.select(Target::Fan(3));
        first.set_hidden(true);
        assert_eq!(first.selected, Target::Fan(0));
        assert!(!first.settings().iter().any(|fan| fan.index == 4));
        let mut second = open(&first.format());
        assert!(second.fans[3].hidden);
        let mut headers = headers();
        headers[3].rpm = 800;
        second.add_missing(&headers);
        assert!(!second.fans[3].hidden);
    }

    #[test]
    fn settings_survive_the_config_file() {
        let settings = open("").settings();
        assert_eq!(config::parse(&config::format(&settings)).unwrap(), settings);
    }
}
