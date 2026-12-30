//! An air conditioner on SmartThings: what the service says about it, and what to tell it.
use crate::date::{self, Date, DAY};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// What the settings keep: which air conditioner of the account; empty takes the first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Climate {
    pub unit: String,
}

/// The texts of this module in each language, apart from the program's own catalog, so that new versions of that come in
/// without touching these. One line is `English = translation`, as there.
const TEXTS: &[(&str, &str)] = &[
    ("cs", include_str!("ac_lang/cs.txt")),
    ("de", include_str!("ac_lang/de.txt")),
    ("es", include_str!("ac_lang/es.txt")),
    ("fr", include_str!("ac_lang/fr.txt")),
    ("hu", include_str!("ac_lang/hu.txt")),
    ("it", include_str!("ac_lang/it.txt")),
    ("ja", include_str!("ac_lang/ja.txt")),
    ("ko", include_str!("ac_lang/ko.txt")),
    ("pl", include_str!("ac_lang/pl.txt")),
    ("pt", include_str!("ac_lang/pt.txt")),
    ("ru", include_str!("ac_lang/ru.txt")),
    ("tr", include_str!("ac_lang/tr.txt")),
    ("vi", include_str!("ac_lang/vi.txt")),
    ("zh-cn", include_str!("ac_lang/zh-cn.txt")),
    ("zh-tw", include_str!("ac_lang/zh-tw.txt")),
];

/// A text in the user's language. What this module does not have is asked of the program's catalog, which falls back to English.
pub fn t(en: &'static str) -> &'static str {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    type Catalog = HashMap<&'static str, HashMap<&'static str, &'static str>>;
    static ALL: OnceLock<Catalog> = OnceLock::new();
    let all = ALL.get_or_init(|| TEXTS.iter().map(|(code, file)| (*code, file.lines().filter_map(|l| l.split_once(" = ")).map(|(k, v)| (k.trim_end(), v.trim())).collect())).collect());
    all.get(crate::i18n::language_code()).and_then(|m| m.get(en)).copied().unwrap_or_else(|| crate::i18n::tr(en))
}

/// One that can be controlled.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub id: String,
    pub name: String,
}

/// What it is doing. Lists hold what this model can do, in the words of the service.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ac {
    pub name: String,
    pub on: bool,
    pub mode: String,
    pub modes: Vec<String>,
    pub target: Option<f32>,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub room: Option<f32>,
    pub fan: String,
    pub fans: Vec<String>,
    /// Extras of Samsung, such as `windFree`.
    pub extra: String,
    pub extras: Vec<String>,
    /// Where the air goes: `fixed`, or how it swings.
    pub swing: String,
    pub swings: Vec<String>,
    /// The switches this model has, and whether they are on.
    pub switches: Vec<(Switch, bool)>,
    pub humidity: Option<f32>,
    /// Degrees Fahrenheit instead of Celsius.
    pub fahrenheit: bool,
    /// Schedules the unit keeps, and how many it can keep. 0: it keeps none.
    pub plans: Vec<Plan>,
    pub plan_room: usize,
}

/// A schedule kept by the unit itself: it runs with the computer off, and the SmartThings app shows it too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub id: String,
    pub enabled: bool,
    pub steps: Vec<Step>,
}

/// One moment of a schedule.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// The first time it happens, in seconds since 1970 on the unit's clock, which is UTC.
    pub at: i64,
    /// The days it repeats on, Monday first. None: it happens once.
    pub days: [bool; 7],
    /// What it starts with, or nothing when this step switches it off.
    pub start: Option<Start>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub mode: String,
    pub target: Option<f32>,
    pub fan: String,
}

/// The names of the days at the service, Monday first like [`Date::weekday`].
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const RESERVATION: &str = "samsungce.airConditionerReservation";

/// A schedule being written: what to do, when, and how to start.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    /// The schedule it changes; a new one when there is none.
    pub id: Option<String>,
    pub on: bool,
    pub off: bool,
    /// Minutes after midnight on the user's clock.
    pub on_at: i64,
    pub off_at: i64,
    pub days: [bool; 7],
    pub mode: String,
    pub target: f32,
    pub fan: String,
}

impl Draft {
    /// A new one, starting the way the unit runs now.
    pub fn new(ac: &Ac) -> Self {
        let pick = |now: &str, all: &[String], or: &str| if all.iter().any(|x| x == now) { now.to_string() } else { all.first().map_or(or.into(), Clone::clone) };
        Self {
            id: None,
            on: true,
            off: false,
            on_at: 7 * 60,
            off_at: 8 * 60,
            days: [false; 7],
            mode: pick(&ac.mode, &ac.modes, "cool"),
            target: ac.target.unwrap_or(23.0),
            fan: pick(&ac.fan, &ac.fans, "auto"),
        }
    }
    /// One that is there, to be changed. `offset` turns the unit's clock into the user's.
    pub fn of(plan: &Plan, ac: &Ac, offset: i64) -> Self {
        let mut d = Self::new(ac);
        d.id = Some(plan.id.clone());
        d.on = false;
        for s in &plan.steps {
            d.days = s.days;
            let at = date::minutes(s.at + offset);
            match &s.start {
                Some(start) => {
                    (d.on, d.on_at) = (true, at);
                    d.mode.clone_from(&start.mode);
                    d.fan.clone_from(&start.fan);
                    d.target = start.target.unwrap_or(d.target);
                }
                None => (d.off, d.off_at) = (true, at),
            }
        }
        d
    }
    /// The steps to keep, each the first time it comes after `now`. Times in UTC; `offset` is the user's clock.
    pub fn steps(&self, now: i64, offset: i64) -> Vec<Step> {
        let start = Start { mode: self.mode.clone(), target: Some(self.target), fan: self.fan.clone() };
        let on = self.on.then(|| Step { at: first(now, offset, self.on_at, self.days), days: self.days, start: Some(start) });
        let off = self.off.then(|| Step { at: first(now, offset, self.off_at, self.days), days: self.days, start: None });
        on.into_iter().chain(off).collect()
    }
}

/// The first moment after `now`, in UTC, that is `minutes` after midnight on the user's clock and on one of `days`,
/// or on any day when there are none.
pub fn first(now: i64, offset: i64, minutes: i64, days: [bool; 7]) -> i64 {
    let here = now + offset;
    let today = Date::of(here);
    let any = !days.contains(&true);
    (0..8).map(|i| today.add(i)).find(|d| d.at(minutes) > here && (any || days[d.weekday()])).unwrap_or(today.add(1)).at(minutes) - offset
}

/// When a schedule acts next, on the user's clock, and whether it switches on then.
pub fn next(plans: &[Plan], now: i64, offset: i64) -> Option<(i64, bool)> {
    let steps = plans.iter().filter(|p| p.enabled).flat_map(|p| &p.steps);
    let when = |s: &Step| {
        let once = !s.days.contains(&true);
        if once {
            (s.at > now).then_some(s.at)
        } else {
            Some(first(now, offset, date::minutes(s.at + offset), s.days))
        }
    };
    steps.filter_map(|s| Some((when(s)? + offset, s.start.is_some()))).min()
}

/// Something that is only on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Runs for a while and switches the device off.
    Sleep,
    /// Dries itself after it was used.
    Clean,
    /// Measures also while the device is off.
    Sensor,
    Light,
    Beep,
    Ion,
}

/// How long good sleep lasts, in the number of the service. Its maker starts with eight hours too.
const NIGHT: i64 = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Power(bool),
    Mode(String),
    Target(f32),
    Fan(String),
    Extra(String),
    Swing(String),
    Set(Switch, bool),
    /// A new schedule.
    Add(Vec<Step>),
    /// A schedule that is there, with new steps.
    Edit(String, Vec<Step>),
    Delete(String),
    Enable(String, bool),
}

/// What is needed to ask: a key that lasts a day, or an app of one's own that gets new ones by itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Access {
    pub key: String,
    pub client: String,
    pub secret: String,
    /// Good for one new key only; the answer brings the next one.
    pub refresh: String,
    /// When the key ends, in seconds since 1970. 0: nobody knows.
    pub ends: i64,
}
impl Access {
    pub fn renews(&self) -> bool {
        !self.refresh.is_empty()
    }
    /// Ten minutes early, so that it does not end on the way.
    pub fn stale(&self, now: i64) -> bool {
        self.renews() && now > self.ends - 600
    }
    /// Take the key out of the answer to a request for one.
    pub fn renew(&mut self, answer: &str, now: i64) -> bool {
        let Ok(v) = serde_json::from_str::<Value>(answer) else { return false };
        let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(String::from);
        let Some(key) = text("access_token") else { return false };
        self.key = key;
        if let Some(r) = text("refresh_token") {
            self.refresh = r;
        }
        self.ends = now + v["expires_in"].as_i64().unwrap_or(86400);
        true
    }
}

/// The air conditioners in a list of devices.
pub fn units(text: &str) -> Vec<Unit> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let cools = |d: &Value| {
        let main = d["components"].as_array().into_iter().flatten().find(|c| c["id"] == "main");
        main.is_some_and(|c| c["capabilities"].as_array().into_iter().flatten().any(|c| c["id"] == "airConditionerMode"))
    };
    let name = |d: &Value| ["label", "name"].iter().find_map(|k| d[*k].as_str().filter(|s| !s.trim().is_empty())).unwrap_or("").to_string();
    let all = v["items"].as_array().into_iter().flatten();
    all.filter(|d| cools(d)).filter_map(|d| Some(Unit { id: d["deviceId"].as_str()?.into(), name: name(d) })).collect()
}

/// The state of one, or nothing if this is not an answer about an air conditioner.
pub fn status(text: &str, name: &str) -> Option<Ac> {
    let v: Value = serde_json::from_str(text).ok()?;
    let main = &v["components"]["main"];
    // Listed for every model, but not there on this one.
    let absent: Vec<&str> = main["custom.disabledCapabilities"]["disabledCapabilities"]["value"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let at = |c: &str, a: &str| &main[c][a]["value"];
    let word = |c: &str, a: &str| at(c, a).as_str().unwrap_or("").to_string();
    let words = |c: &str, a: &str| at(c, a).as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>();
    // Where there is no value, some models say -1000.
    let number = |x: &Value| x.as_f64().map(|n| n as f32).filter(|n| *n > -100.0);
    let on = at("switch", "switch").as_str()? == "on";
    let fahrenheit = main["thermostatCoolingSetpoint"]["coolingSetpoint"]["unit"] == "F";
    let range = at("thermostatCoolingSetpoint", "coolingSetpointRange");
    let limit = |a: &str, b: &str, or: f32| number(&range[a]).or_else(|| number(at("custom.thermostatSetpointControl", b))).unwrap_or(or);
    let (min, max) = if fahrenheit { (60.0, 86.0) } else { (16.0, 30.0) };
    let (min, max) = (limit("minimum", "minimumSetpoint", min), limit("maximum", "maximumSetpoint", max));
    let swing = word("fanOscillationMode", "fanOscillationMode");
    let mut swings = words("fanOscillationMode", "supportedFanOscillationModes");
    if swings.is_empty() && !swing.is_empty() && !absent.contains(&"fanOscillationMode") {
        // Older ones swing without saying how.
        swings = ["fixed", "vertical", "horizontal", "all"].map(String::from).to_vec();
    }
    let flag = |s: Switch, c: &str, a: &str| at(c, a).as_str().filter(|_| !absent.contains(&c)).map(|x| (s, x != "off"));
    let night = at("custom.airConditionerTropicalNightMode", "acTropicalNightModeLevel").as_f64().filter(|_| !absent.contains(&"custom.airConditionerTropicalNightMode"));
    let switches = [
        night.map(|n| (Switch::Sleep, n > 0.0)),
        flag(Switch::Clean, "custom.autoCleaningMode", "autoCleaningMode"),
        flag(Switch::Sensor, "samsungce.alwaysOnSensing", "alwaysOn"),
        flag(Switch::Light, "samsungce.airConditionerLighting", "lighting"),
        flag(Switch::Beep, "samsungce.airConditionerBeep", "beep"),
        flag(Switch::Ion, "custom.spiMode", "spiMode"),
    ];
    Some(Ac {
        swing,
        swings,
        switches: switches.into_iter().flatten().collect(),
        humidity: number(at("relativeHumidityMeasurement", "humidity")).filter(|h| *h > 0.0),
        name: name.into(),
        on,
        mode: word("airConditionerMode", "airConditionerMode"),
        modes: words("airConditionerMode", "supportedAcModes"),
        target: number(at("thermostatCoolingSetpoint", "coolingSetpoint")),
        min: min.min(max),
        max: max.max(min),
        step: number(&range["step"]).filter(|s| *s > 0.0).unwrap_or(1.0),
        room: number(at("temperatureMeasurement", "temperature")),
        fan: word("airConditionerFanMode", "fanMode"),
        fans: words("airConditionerFanMode", "supportedAcFanModes"),
        extra: word("custom.airConditionerOptionalMode", "acOptionalMode"),
        extras: words("custom.airConditionerOptionalMode", "supportedAcOptionalMode"),
        fahrenheit,
        plans: if absent.contains(&RESERVATION) { vec![] } else { at(RESERVATION, "reservations").as_array().into_iter().flatten().filter_map(plan).collect() },
        plan_room: if absent.contains(&RESERVATION) { 0 } else { at(RESERVATION, "maxNumberOfReservations").as_u64().unwrap_or(0) as usize },
    })
}

fn plan(v: &Value) -> Option<Plan> {
    let steps = v["operations"].as_array()?.iter().filter_map(step).collect();
    Some(Plan { id: v["id"].as_str()?.into(), enabled: v["enabled"].as_bool().unwrap_or(true), steps })
}
fn step(v: &Value) -> Option<Step> {
    let at = parse_utc(v["triggerTime"].as_str()?)?;
    let mut days = [false; 7];
    for d in v["daysOfWeek"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some(i) = DAYS.iter().position(|x| *x == d) {
            days[i] = true;
        }
    }
    let commands = v["commands"].as_array()?;
    let find = |cap: &str| commands.iter().find(|c| c["capability"] == cap);
    let arg = |cap: &str| find(cap).map(|c| &c["arguments"][0]);
    let on = find("switch").is_some_and(|c| c["command"] == "on");
    let start = on.then(|| Start {
        mode: arg("airConditionerMode").and_then(Value::as_str).unwrap_or("").into(),
        target: arg("thermostatCoolingSetpoint").and_then(Value::as_f64).map(|t| t as f32),
        fan: arg("airConditionerFanMode").and_then(Value::as_str).unwrap_or("").into(),
    });
    Some(Step { at, days, start })
}
/// `2026-12-29T09:35:00Z`.
fn parse_utc(s: &str) -> Option<i64> {
    let day = Date::parse(s.get(..10)?)?;
    let (h, m): (i64, i64) = (s.get(11..13)?.parse().ok()?, s.get(14..16)?.parse().ok()?);
    (h < 24 && m < 60).then(|| day.at(h * 60 + m))
}
fn utc(at: i64) -> String {
    let m = date::minutes(at);
    format!("{}T{:02}:{:02}:00Z", Date::of(at.div_euclid(DAY) * DAY).key(), m / 60, m % 60)
}
/// The steps as the service writes them.
fn operations(steps: &[Step]) -> Value {
    let one = |cap: &str, command: &str, arg: Option<Value>| {
        let mut c = json!({ "component": "main", "capability": cap, "command": command });
        if let Some(a) = arg {
            c["arguments"] = json!([a]);
        }
        c
    };
    let list: Vec<Value> = steps
        .iter()
        .map(|s| {
            let commands = match &s.start {
                // In the order the SmartThings app writes them.
                Some(st) => {
                    let mut c = vec![one("switch", "on", None)];
                    if !st.mode.is_empty() {
                        c.push(one("airConditionerMode", "setAirConditionerMode", Some(json!(st.mode))));
                    }
                    if !st.fan.is_empty() {
                        c.push(one("airConditionerFanMode", "setFanMode", Some(json!(st.fan))));
                    }
                    if let Some(t) = st.target {
                        c.push(one("thermostatCoolingSetpoint", "setCoolingSetpoint", Some(json!(t as f64))));
                    }
                    c
                }
                None => vec![one("switch", "off", None)],
            };
            let mut op = json!({ "triggerTime": utc(s.at), "commands": commands });
            let days: Vec<&str> = DAYS.iter().zip(s.days).filter(|(_, on)| *on).map(|(d, _)| *d).collect();
            if !days.is_empty() {
                op["daysOfWeek"] = json!(days);
            }
            op
        })
        .collect();
    json!(list)
}

impl Change {
    /// Whether it is about the schedules.
    pub fn plan(&self) -> bool {
        matches!(self, Change::Add(_) | Change::Edit(..) | Change::Delete(_) | Change::Enable(..))
    }
}

/// Asks the unit to tell everything again. The service keeps its own copy of the schedules and only learns that
/// they changed this way.
pub fn refresh() -> String {
    json!({ "commands": [{ "component": "main", "capability": "refresh", "command": "refresh", "arguments": [] }] }).to_string()
}

impl Ac {
    /// Show a change before the service has heard of it.
    pub fn apply(&mut self, c: &Change) {
        match c {
            Change::Power(on) => self.on = *on,
            Change::Mode(m) => (self.on, self.mode) = (true, m.clone()),
            Change::Target(t) => self.target = Some(*t),
            Change::Fan(f) => self.fan.clone_from(f),
            Change::Extra(e) => self.extra.clone_from(e),
            Change::Swing(s) => self.swing.clone_from(s),
            Change::Set(s, on) => self.switches.iter_mut().filter(|x| x.0 == *s).for_each(|x| x.1 = *on),
            // A new one gets its name from the unit, so it shows once the unit has it.
            Change::Add(_) => {}
            Change::Edit(id, steps) => self.plans.iter_mut().filter(|p| p.id == *id).for_each(|p| p.steps.clone_from(steps)),
            Change::Delete(id) => self.plans.retain(|p| p.id != *id),
            Change::Enable(id, on) => self.plans.iter_mut().filter(|p| p.id == *id).for_each(|p| p.enabled = *on),
        }
    }
    pub fn swings(&self) -> bool {
        !matches!(self.swing.as_str(), "" | "fixed")
    }
    /// The temperature `steps` away, if it can go there.
    pub fn next(&self, steps: f32) -> Option<f32> {
        let now = self.target?;
        let to = (now + steps * self.step).clamp(self.min, self.max);
        (to != now).then_some(to)
    }
    /// What has to be sent for a change made now.
    pub fn needs(&self, c: Change) -> Vec<Change> {
        // It takes a mode only while it is on.
        match c {
            Change::Mode(_) if !self.on => vec![Change::Power(true), c],
            c => vec![c],
        }
    }
}

/// Of several changes of the same thing only the last counts, in the order they were first made.
pub fn queue(all: &mut Vec<Change>, new: Vec<Change>) {
    let same = |a: &Change, b: &Change| match (a, b) {
        (Change::Set(a, _), Change::Set(b, _)) => a == b,
        (Change::Enable(a, _), Change::Enable(b, _)) => a == b,
        // Each one about schedules counts.
        (Change::Add(_) | Change::Edit(..) | Change::Delete(_), _) | (_, Change::Add(_) | Change::Edit(..) | Change::Delete(_)) => false,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    };
    for c in new {
        match all.iter_mut().find(|x| same(x, &c)) {
            Some(x) => *x = c,
            None => all.push(c),
        }
    }
}

/// The request that carries them out.
pub fn commands(all: &[Change]) -> String {
    let one = |capability: &str, command: &str, arguments: Vec<Value>| json!({ "component": "main", "capability": capability, "command": command, "arguments": arguments });
    let list: Vec<Value> = all
        .iter()
        .map(|c| match c {
            Change::Power(on) => one("switch", if *on { "on" } else { "off" }, vec![]),
            Change::Mode(m) => one("airConditionerMode", "setAirConditionerMode", vec![json!(m)]),
            Change::Target(t) if t.fract() == 0.0 => one("thermostatCoolingSetpoint", "setCoolingSetpoint", vec![json!(*t as i64)]),
            Change::Target(t) => one("thermostatCoolingSetpoint", "setCoolingSetpoint", vec![json!(t)]),
            Change::Fan(f) => one("airConditionerFanMode", "setFanMode", vec![json!(f)]),
            Change::Swing(s) => one("fanOscillationMode", "setFanOscillationMode", vec![json!(s)]),
            Change::Set(s, on) => {
                let word = if *on { "on" } else { "off" };
                match s {
                    Switch::Sleep => one("custom.airConditionerTropicalNightMode", "setAcTropicalNightModeLevel", vec![json!(if *on { NIGHT } else { 0 })]),
                    Switch::Clean => one("custom.autoCleaningMode", "setAutoCleaningMode", vec![json!(word)]),
                    // It counts who asked for it, and stays on until each of them lets go.
                    Switch::Sensor => one("samsungce.alwaysOnSensing", word, vec![json!("devicePlugin")]),
                    Switch::Light => one("samsungce.airConditionerLighting", "setLightingLevel", vec![json!(word)]),
                    Switch::Beep => one("samsungce.airConditionerBeep", word, vec![]),
                    Switch::Ion => one("custom.spiMode", "setSpiMode", vec![json!(word)]),
                }
            }
            Change::Extra(e) => one("custom.airConditionerOptionalMode", "setAcOptionalMode", vec![json!(e)]),
            Change::Add(steps) => one(RESERVATION, "addReservation", vec![operations(steps), json!(true)]),
            Change::Edit(id, steps) => one(RESERVATION, "updateReservation", vec![json!(id), operations(steps)]),
            Change::Delete(id) => one(RESERVATION, "deleteReservations", vec![json!([id])]),
            Change::Enable(id, on) => one(RESERVATION, if *on { "enableReservations" } else { "disableReservations" }, vec![json!([id])]),
        })
        .collect();
    json!({ "commands": list }).to_string()
}

/// `GET /path?code=…&state=… HTTP/1.1`, the way a browser comes back from signing in: the code, if it is the answer to our question.
pub fn code(request: &str, path: &str, state: &str) -> Option<Result<String, ()>> {
    let target = request.strip_prefix("GET ")?.split(' ').next()?;
    let query = target.strip_prefix(path)?.strip_prefix('?')?;
    let get = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)?.strip_prefix('='));
    if get("state") != Some(state) {
        return None;
    }
    // It is passed on as it came, still encoded.
    Some(get("code").filter(|c| !c.is_empty()).map(String::from).ok_or(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_of_the_module_has_every_text() {
        use std::collections::HashSet;
        let keys = |file: &str| -> HashSet<String> { file.lines().filter_map(|l| l.split_once(" = ")).map(|(k, _)| k.trim_end().to_string()).collect() };
        let first = keys(TEXTS[0].1);
        for (code, file) in TEXTS {
            assert_eq!(keys(file), first, "{code}: not the same texts as {}", TEXTS[0].0);
            for line in file.lines() {
                let (k, v) = line.split_once(" = ").unwrap_or_else(|| panic!("{code}: {line}"));
                assert!(!v.trim().is_empty() && k.matches("{}").count() == v.matches("{}").count(), "{code}: {k}");
            }
            assert!(crate::i18n::find(code).is_some(), "{code} is no language of the program");
        }
    }

    const STATUS: &str = r#"{"components":{"main":{
        "switch":{"switch":{"value":"off"}},
        "airConditionerMode":{"airConditionerMode":{"value":"cool"},"supportedAcModes":{"value":["auto","cool","dry","wind"]}},
        "thermostatCoolingSetpoint":{"coolingSetpoint":{"value":24,"unit":"C"}},
        "custom.thermostatSetpointControl":{"minimumSetpoint":{"value":18},"maximumSetpoint":{"value":-1000}},
        "temperatureMeasurement":{"temperature":{"value":27.5,"unit":"C"}},
        "airConditionerFanMode":{"fanMode":{"value":"low"},"supportedAcFanModes":{"value":["auto","low","high"]}},
        "custom.airConditionerOptionalMode":{"acOptionalMode":{"value":"off"},"supportedAcOptionalMode":{"value":["off","windFree"]}}
    }}}"#;

    #[test]
    fn reads_the_state() {
        let a = status(STATUS, "Room").unwrap();
        assert_eq!((a.on, a.mode.as_str(), a.target, a.room), (false, "cool", Some(24.0), Some(27.5)));
        assert_eq!((a.min, a.max, a.step), (18.0, 30.0, 1.0));
        assert_eq!((a.modes.len(), a.fans.len(), a.extras.len(), a.fahrenheit), (4, 3, 2, false));
        assert!(status("{}", "").is_none() && status("<html>", "").is_none());
        // One that can do next to nothing, with empty values.
        let bare = status(r#"{"components":{"main":{"switch":{"switch":{"value":"on"}},"airConditionerMode":{"supportedAcModes":{"value":null}}}}}"#, "").unwrap();
        assert!(bare.on && bare.modes.is_empty() && bare.next(1.0).is_none());
    }
    #[test]
    fn shows_only_what_the_model_has() {
        let a = status(
            r#"{"components":{"main":{"switch":{"switch":{"value":"on"}},
            "custom.disabledCapabilities":{"disabledCapabilities":{"value":["samsungce.airConditionerBeep"]}},
            "fanOscillationMode":{"fanOscillationMode":{"value":"vertical"},"supportedFanOscillationModes":{"value":null}},
            "custom.airConditionerTropicalNightMode":{"acTropicalNightModeLevel":{"value":0}},
            "samsungce.airConditionerBeep":{"beep":{"value":"on"}},
            "samsungce.airConditionerLighting":{"lighting":{"value":"on"}},
            "samsungce.alwaysOnSensing":{"alwaysOn":{"value":null}},
            "custom.autoCleaningMode":{"autoCleaningMode":{"value":"off"}}}}}"#,
            "",
        )
        .unwrap();
        assert_eq!(a.switches, [(Switch::Sleep, false), (Switch::Clean, false), (Switch::Light, true)]);
        assert!(a.swings() && a.swings.len() == 4);
        let mut all = vec![];
        queue(&mut all, vec![Change::Set(Switch::Light, false), Change::Set(Switch::Clean, true), Change::Set(Switch::Light, true), Change::Swing("fixed".into())]);
        assert_eq!(all, [Change::Set(Switch::Light, true), Change::Set(Switch::Clean, true), Change::Swing("fixed".into())]);
        let v: Value = serde_json::from_str(&commands(&all)).unwrap();
        assert_eq!(v["commands"][0], json!({"component":"main","capability":"samsungce.airConditionerLighting","command":"setLightingLevel","arguments":["on"]}));
    }
    /// The two schedules made in the SmartThings app on a real unit: off at 9:35 UTC, then on at 9:36, cooling.
    const PLANS: &str = r#"{"components":{"main":{"switch":{"switch":{"value":"on"}},
        "samsungce.airConditionerReservation":{"maxNumberOfReservations":{"value":10},"reservations":{"value":[
        {"id":"0","enabled":true,"operations":[{"triggerTime":"2026-12-29T09:35:00Z","commands":[{"component":"main","capability":"switch","command":"off"}]}]},
        {"id":"1","enabled":true,"operations":[{"triggerTime":"2026-12-29T09:36:00Z","commands":[{"component":"main","capability":"switch","command":"on"},{"component":"main","capability":"airConditionerMode","command":"setAirConditionerMode","arguments":["cool"]},{"component":"main","capability":"airConditionerFanMode","command":"setFanMode","arguments":["auto"]},{"component":"main","capability":"thermostatCoolingSetpoint","command":"setCoolingSetpoint","arguments":[20.0]}]}]}]}}}}}"#;
    const BRASILIA: i64 = -3 * 3600;

    #[test]
    fn reads_the_schedules_the_app_made() {
        let a = status(PLANS, "").unwrap();
        assert_eq!(a.plan_room, 10);
        let at = Date::new(2026, 12, 29).at(9 * 60 + 35);
        assert_eq!(a.plans[0], Plan { id: "0".into(), enabled: true, steps: vec![Step { at, days: [false; 7], start: None }] });
        assert_eq!(a.plans[1].steps[0].start, Some(Start { mode: "cool".into(), target: Some(20.0), fan: "auto".into() }));
        // What is written for them reads back the same.
        let again: Value = serde_json::from_str(&commands(&[Change::Add(a.plans[1].steps.clone())])).unwrap();
        let ops = &again["commands"][0]["arguments"][0];
        assert_eq!(ops[0]["triggerTime"], "2026-12-29T09:36:00Z");
        assert_eq!(step(&ops[0]).unwrap(), a.plans[1].steps[0]);
        // Without the capability, or a model that lists it as absent, there are none.
        assert_eq!(status(STATUS, "").unwrap().plan_room, 0);
    }
    #[test]
    fn the_first_time_comes_after_now() {
        // Tuesday 29 December 2026, 10:00 in Brasília.
        let now = Date::new(2026, 12, 29).at(13 * 60);
        assert_eq!(Date::new(2026, 12, 29).weekday(), 1);
        // 7:30 has passed: tomorrow. 22:00 is still to come: today, which is the next day in UTC.
        assert_eq!(first(now, BRASILIA, 7 * 60 + 30, [false; 7]), Date::new(2026, 12, 30).at(10 * 60 + 30));
        assert_eq!(first(now, BRASILIA, 22 * 60, [false; 7]), Date::new(2026, 12, 30).at(60));
        // Mondays only: next week.
        let monday = [true, false, false, false, false, false, false];
        assert_eq!(first(now, BRASILIA, 7 * 60 + 30, monday), Date::new(2027, 1, 4).at(10 * 60 + 30));
    }
    #[test]
    fn a_draft_makes_the_steps_and_comes_back() {
        let a = status(STATUS, "").unwrap();
        let now = Date::new(2026, 12, 29).at(13 * 60);
        let mut d = Draft::new(&a);
        (d.off, d.off_at, d.days[0], d.days[2]) = (true, 23 * 60, true, true);
        let steps = d.steps(now, BRASILIA);
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].start.as_ref().unwrap().mode, "cool");
        let plan = Plan { id: "3".into(), enabled: true, steps };
        let back = Draft::of(&plan, &a, BRASILIA);
        assert_eq!(back, Draft { id: Some("3".into()), ..d });
        // The next thing it does is switch on, tomorrow, Wednesday, at 7.
        assert_eq!(next(std::slice::from_ref(&plan), now, BRASILIA), Some((Date::new(2026, 12, 30).at(7 * 60), true)));
        assert_eq!(next(&[Plan { enabled: false, ..plan }], now, BRASILIA), None);
    }
    #[test]
    fn schedule_changes_are_not_merged() {
        let mut all = vec![];
        queue(&mut all, vec![Change::Delete("1".into()), Change::Delete("2".into()), Change::Enable("3".into(), false), Change::Enable("3".into(), true)]);
        assert_eq!(all, [Change::Delete("1".into()), Change::Delete("2".into()), Change::Enable("3".into(), true)]);
        let v: Value = serde_json::from_str(&commands(&all)).unwrap();
        assert_eq!(v["commands"][0], json!({"component":"main","capability":RESERVATION,"command":"deleteReservations","arguments":[["1"]]}));
        assert_eq!(v["commands"][2]["command"], "enableReservations");
    }
    #[test]
    fn finds_only_air_conditioners() {
        let list = r#"{"items":[
            {"deviceId":"1","label":"TV","components":[{"id":"main","capabilities":[{"id":"switch"}]}]},
            {"deviceId":"2","label":"","name":"Samsung AC","components":[{"id":"main","capabilities":[{"id":"switch"},{"id":"airConditionerMode"}]}]}]}"#;
        assert_eq!(units(list), [Unit { id: "2".into(), name: "Samsung AC".into() }]);
        assert!(units("nonsense").is_empty());
    }
    #[test]
    fn the_temperature_stays_in_range() {
        let mut a = status(STATUS, "").unwrap();
        assert_eq!(a.next(1.0), Some(25.0));
        a.apply(&Change::Target(18.0));
        assert_eq!(a.next(-1.0), None);
    }
    #[test]
    fn a_mode_switches_it_on_first() {
        let a = status(STATUS, "").unwrap();
        let mut all = vec![];
        queue(&mut all, vec![Change::Target(25.0)]);
        queue(&mut all, a.needs(Change::Mode("dry".into())));
        queue(&mut all, vec![Change::Target(23.0)]);
        assert_eq!(all, [Change::Target(23.0), Change::Power(true), Change::Mode("dry".into())]);
        let v: Value = serde_json::from_str(&commands(&all)).unwrap();
        assert_eq!(v["commands"][0], json!({"component":"main","capability":"thermostatCoolingSetpoint","command":"setCoolingSetpoint","arguments":[23]}));
        assert_eq!(v["commands"][1]["command"], "on");
        assert_eq!(v["commands"][2]["arguments"][0], "dry");
    }
    #[test]
    fn keys_are_renewed() {
        let mut a = Access { client: "c".into(), refresh: "old".into(), key: "k".into(), ends: 1000, ..Default::default() };
        assert!(!a.stale(300) && a.stale(500));
        assert!(!a.renew(r#"{"error":"invalid_grant"}"#, 500));
        assert_eq!(a.refresh, "old");
        assert!(a.renew(r#"{"access_token":"new","refresh_token":"next","expires_in":86399}"#, 500));
        assert_eq!((a.key.as_str(), a.refresh.as_str(), a.ends), ("new", "next", 86899));
        assert!(!Access { key: "day".into(), ..Default::default() }.stale(i64::MAX));
    }
    #[test]
    fn only_our_own_sign_in_counts() {
        let c = |r: &str| code(r, "/smooth", "s1");
        assert_eq!(c("GET /smooth?code=abc&state=s1 HTTP/1.1"), Some(Ok("abc".into())));
        assert_eq!(c("GET /smooth?error=access_denied&state=s1 HTTP/1.1"), Some(Err(())));
        assert_eq!(c("GET /smooth?code=abc&state=other HTTP/1.1"), None);
        assert_eq!(c("GET /favicon.ico HTTP/1.1"), None);
    }
}
