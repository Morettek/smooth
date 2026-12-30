//! Air conditioner module: its panel above the island, and the words the other views of the module share.
use super::*;
use crate::climate::{self, Tie, Trouble, MINUS, THERMOMETER};
use smooth_core::ac::t as tr;
use smooth_core::ac::{Ac, Change, Plan, Step, Switch};

/// What the state of the connection means.
pub fn says(t: Tie) -> &'static str {
    match t {
        Tie::Off => tr("Not connected"),
        Tie::Waiting => tr("Connecting…"),
        Tie::SigningIn => tr("Sign in in the browser"),
        Tie::Good => tr("Connected"),
        Tie::Bad(Trouble::Key) => tr("The key is no longer valid"),
        Tie::Bad(Trouble::Refused) => tr("SmartThings does not allow it"),
        Tie::Bad(Trouble::Limit) => tr("Too many requests for now"),
        Tie::Bad(Trouble::Away) => tr("SmartThings does not answer"),
        Tie::Bad(Trouble::None) => tr("No air conditioner on this account"),
        Tie::Bad(Trouble::SignIn) => tr("Signing in did not work"),
    }
}
/// In the unit the device is set to: what it shows and what the remote shows should be the same.
pub fn degrees(t: f32) -> String {
    let s = if t.fract() == 0.0 { format!("{t:.0}°") } else { format!("{t:.1}°") };
    if smooth_core::i18n::decimal_comma() {
        s.replace('.', ",")
    } else {
        s
    }
}
pub fn glyph(a: Option<&Ac>) -> char {
    if a.is_some_and(|a| a.mode.starts_with("heat")) {
        g::SUN
    } else {
        THERMOMETER
    }
}
/// What it does, in words.
pub fn line(st: &State) -> String {
    let v = &st.climate;
    let Some(a) = v.ac.as_ref().filter(|_| v.tie == Tie::Good) else { return says(v.tie).into() };
    let room = a.room.map(|t| tr("Room {}").replace("{}", &degrees(t)));
    let damp = a.humidity.map(|h| smooth_core::i18n::percent(h.round()));
    let does = if a.on { word(&a.mode) } else { tr("Off").into() };
    [Some(does), room, damp].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}
/// Modes and speeds in the language of the user; one we do not know stays as the service calls it.
pub fn word(s: &str) -> String {
    match s {
        "auto" => tr("Auto"),
        "aIComfort" => "AI",
        "purify" | "airPurify" => tr("Air purifier"),
        "fixed" => tr("Still"),
        "vertical" => tr("Up and down"),
        "horizontal" => tr("Sideways"),
        "all" => tr("Both ways"),
        "quiet" => tr("Quiet"),
        "sleep" => tr("Good sleep"),
        "smart" => "Smart",
        "speed" => "MAX",
        "windFree" => "WindFree",
        "windFreeSleep" => "WindFree Sleep",
        "cool" => tr("Cool"),
        "heat" => tr("Heat"),
        "dry" => tr("Dry"),
        "wind" | "fan" | "fanOnly" => tr("Fan"),
        "low" => tr("Low"),
        "medium" => tr("Medium"),
        "high" => tr("High"),
        "turbo" => "Turbo",
        s => s,
    }
    .into()
}
/// What can be chosen from: the label of a row, all of it, what it is now, and how to change it.
type Choice<'x> = (&'static str, Vec<&'x String>, &'x str, fn(String) -> Change);
fn rows(a: &Ac) -> Vec<Choice<'_>> {
    // The ones that clean are not for choosing by hand, and six is what fits.
    fn some(all: &[String]) -> Vec<&String> {
        all.iter().filter(|m| !m.ends_with("Clean")).take(6).collect()
    }
    let rows: [Choice; 3] = [(tr("Mode"), some(&a.modes), &a.mode, Change::Mode), (tr("Fan speed"), some(&a.fans), &a.fan, Change::Fan), (tr("Air flow"), some(&a.swings), &a.swing, Change::Swing)];
    rows.into_iter().filter(|r| r.1.len() > 1).collect()
}
/// Everything that is on or off: its name, its state, whether it works while the device is off, and what a click does.
fn switches(a: &Ac) -> Vec<(String, bool, bool, Change)> {
    let extras = a.extras.iter().filter(|e| *e != "off").map(|e| {
        let on = a.extra == *e;
        (word(e), on, false, Change::Extra(if on { "off".into() } else { e.clone() }))
    });
    // Those that have a mode for the night need no second switch for it.
    let own = a.switches.iter().filter(|(s, _)| *s != Switch::Sleep || !a.extras.iter().any(|e| e == "sleep")).map(|&(s, on)| {
        let name = match s {
            Switch::Sleep => tr("Good sleep"),
            Switch::Clean => tr("Auto clean"),
            Switch::Sensor => tr("Always-on sensor"),
            Switch::Light => tr("Lighting"),
            Switch::Beep => tr("Beep"),
            Switch::Ion => tr("Air purifier"),
        };
        (name.to_string(), on, !matches!(s, Switch::Sleep | Switch::Ion), Change::Set(s, !on))
    });
    extras.chain(own).collect()
}
/// A schedule in words: when it acts, and on which days and how.
pub fn plan_words(st: &State, p: &Plan, offset: i64) -> (String, String) {
    let at = |s: &Step| st.clock(smooth_core::date::minutes(s.at + offset));
    let title: Vec<String> = p.steps.iter().map(|s| if s.start.is_some() { tr("Turns on {}") } else { tr("Turns off {}") }.replace("{}", &at(s))).collect();
    let mut sub = vec![];
    if let Some(s) = p.steps.first() {
        let picked: Vec<usize> = (0..7).filter(|i| s.days[*i]).collect();
        sub.push(match picked.len() {
            0 => {
                let d = Date::of(s.at + offset);
                format!("{} {}", weekday_short(d.weekday()).trim_end_matches('.'), d.d)
            }
            7 => tr("Every day").to_string(),
            _ => picked.iter().map(|i| weekday_short(*i).trim_end_matches('.').to_string()).collect::<Vec<_>>().join(", "),
        });
    }
    if let Some(start) = p.steps.iter().find_map(|s| s.start.as_ref()) {
        let words = [word(&start.mode), start.target.map(degrees).unwrap_or_default(), word(&start.fan)];
        sub.push(words.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    }
    if !p.enabled {
        sub.push(tr("Off").to_string());
    }
    (title.join(" · "), sub.join(" · "))
}
/// The next thing a schedule does, in words.
fn next(st: &State, a: &Ac) -> Option<String> {
    let (at, on) = smooth_core::ac::next(&a.plans, utc(st), climate::offset(st))?;
    let d = Date::of(at);
    let when = format!("{} {}", weekday_short(d.weekday()).trim_end_matches('.'), st.clock(smooth_core::date::minutes(at)));
    Some(tr("Next schedule: {}").replace("{}", &if on { tr("Turns on {}") } else { tr("Turns off {}") }.replace("{}", &when)))
}
const ROW: f32 = 68.0;
const SWITCH: f32 = 50.0;
fn rest(a: &Ac) -> f32 {
    let n = switches(a).len().div_ceil(2);
    rows(a).len() as f32 * ROW + if n > 0 { 12.0 + n as f32 * SWITCH } else { 0.0 }
}
/// How big the panel is.
pub fn size(st: &State, max: f32) -> (f32, f32) {
    let v = &st.climate;
    let h = match v.ac.as_ref() {
        None => PAD * 2.0 + 30.0 + 150.0,
        Some(a) => {
            let next = if next(st, a).is_some() { 26.0 } else { 0.0 };
            PAD * 2.0 + 30.0 + 96.0 + next + rest(a) + if matches!(v.tie, Tie::Bad(_)) { 28.0 } else { 0.0 }
        }
    };
    (440.0, h.min(max))
}
/// The head of the panel: power, the temperature and what it does.
pub fn draw(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let v = &st.climate;
    let gear = rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0);
    let name = v.ac.as_ref().map_or("", |x| x.name.as_str());
    let mut head = rect(a.x, a.y, a.w - 34.0, a.h);
    title(ui, &mut head, if name.is_empty() { tr("Air conditioner") } else { name }, "");
    a.cut_top(30.0);
    ui.icon_button(gear, g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Climate)));
    let Some(x) = &v.ac else {
        let foot = a.cut_bottom(36.0);
        ui.empty(a, THERMOMETER, says(v.tie), "SmartThings");
        ui.button(foot, None, tr("Open settings"), Kind::Normal, Act::Open(What::Settings(Page::Climate)));
        return;
    };
    if matches!(v.tie, Tie::Bad(_)) {
        ui.text(says(v.tie), a.cut_top(20.0), 12.5, 400, c.warn);
        a.cut_top(8.0);
    }
    let r = a.cut_top(96.0);
    ui.card(r);
    let mut q = r.inset(16.0, 0.0);
    let power = q.cut_left(48.0).center(48.0, 48.0);
    ui.p.fill(power, 24.0, if x.on { c.accent } else { c.track });
    ui.p.icon(g::POWER, power, 20.0, if x.on { c.on_accent } else { c.dim });
    ui.spot(power, tr("Power"), 24.0, climate::act(Change::Power(!x.on))).role = Role::Toggle(x.on);
    q.cut_left(18.0);
    for (glyph, label, by) in [(g::ADD, tr("Warmer"), 1.0), (MINUS, tr("Cooler"), -1.0)] {
        let b = q.cut_right(42.0).center(42.0, 42.0);
        q.cut_right(8.0);
        let to = x.next(by);
        ui.p.fill(b, 21.0, c.track);
        ui.p.icon(glyph, b, 15.0, if to.is_some() { c.text } else { c.faint });
        if let Some(t) = to {
            ui.spot(b, label, 21.0, climate::act(Change::Target(t)));
        }
    }
    let t = x.target.map_or("–".into(), degrees);
    ui.text(&t, rect(q.x, q.cy() - 33.0, q.w, 42.0), 34.0, 600, if x.on { c.text } else { c.dim });
    ui.text(&line(st), rect(q.x, q.cy() + 13.0, q.w, 18.0), 12.5, 400, c.dim);
    if let Some(next) = next(st, x) {
        let r = a.cut_top(26.0);
        let mut row = rect(r.x + 4.0, r.y + 8.0, r.w - 8.0, 18.0);
        ui.p.icon(g::CLOCK, row.cut_left(16.0), 12.0, c.dim);
        row.cut_left(6.0);
        ui.text(&next, row, 12.5, 400, c.dim);
        ui.spot(r, &next, 8.0, Act::Open(What::Settings(Page::Climate)));
    }
    ui.out.body = Some((a, rest(x)));
}
/// The part of the panel that scrolls: modes, speeds, the air flow and the switches.
pub fn body(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(x) = &st.climate.ac else { return };
    for (label, all, now, to) in rows(x) {
        a.cut_top(10.0);
        ui.text(label, a.cut_top(20.0), 12.5, 600, c.dim);
        a.cut_top(2.0);
        // A mode switches it on; the rest needs it to be on.
        let works = x.on || label == tr("Mode");
        let items: Vec<_> = all.into_iter().map(|m| (word(m), x.on && m == now, if works { climate::act(to(m.clone())) } else { Act::None })).collect();
        ui.segments(a.cut_top(36.0), &items);
    }
    a.cut_top(12.0);
    for two in switches(x).chunks(2) {
        for ((name, on, always, to), r) in two.iter().zip(a.cut_top(SWITCH).columns(2, 8.0)) {
            let r = rect(r.x, r.y, r.w, r.h - 8.0);
            let works = x.on || *always;
            let on = *on && works;
            ui.card(r);
            ui.text(name, rect(r.x + 13.0, r.y, r.w - 72.0, r.h), 13.0, 400, if works { c.text } else { c.faint });
            ui.toggle(r, 12.0, 16.0, on, name, if works { climate::act(to.clone()) } else { Act::None });
        }
    }
}
