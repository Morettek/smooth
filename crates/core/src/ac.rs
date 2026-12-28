//! An air conditioner on SmartThings: what the service says about it, and what to tell it.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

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
    })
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
