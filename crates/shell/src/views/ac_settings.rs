//! Air conditioner module: its page in the settings.
use super::*;
use crate::climate::{self, AcAct, AcField, PlanAct, Tie, Trouble, RETURN, THERMOMETER};
use crate::views::widgets::ac_widgets::{degrees, plan_words, says, word};
use smooth_core::ac::t;
use smooth_core::ac::{Ac, Change, Draft};
use smooth_core::config::Zone;

pub fn page() -> (char, &'static str) {
    (THERMOMETER, t("Air conditioner"))
}
pub fn name() -> &'static str {
    t("Air conditioner")
}

impl List<'_, '_, '_> {
    /// A schedule: click it to change it, switch it off for a while, or delete it.
    fn plan(&mut self, title: &str, sub: &str, on: bool, edit: Act, switch: Act, delete: Act) {
        let Some(r) = self.card(title, sub, 44.0 + 44.0) else { return };
        let controls = 42.0 + 44.0 + ROW_PAD;
        self.ui.spot(rect(r.x, r.y, r.w - controls, r.h), &format!("{title}, {sub}"), ROW_RADIUS, edit);
        let bin = rect(r.right() - ROW_PAD - 42.0 - 40.0, r.cy() - 16.0, 32.0, 32.0);
        self.ui.icon_button(bin, g::DELETE, t("Delete"), delete).detail = title.into();
        self.ui.toggle(rect(r.right() - ROW_PAD - 50.0, r.y, ROW_PAD + 50.0, r.h), ROW_PAD, ROW_RADIUS, on, title, switch);
    }
}

pub fn rows(l: &mut List) {
    let st = l.ui.st;
    let (cfg, v) = (&st.cfg, &st.climate);
    l.section("SmartThings");
    let tie = v.tie;
    if tie != Tie::Off {
        let name = v.ac.as_ref().map_or("SmartThings", |a| if a.name.is_empty() { t("Air conditioner") } else { a.name.as_str() });
        l.button(name, says(tie), t("Disconnect"), Act::Ac(AcAct::Forget));
    }
    if v.units.len() > 1 {
        for (i, u) in v.units.iter().enumerate() {
            let on = u.id == cfg.climate.unit || i == 0 && !v.units.iter().any(|u| u.id == cfg.climate.unit);
            let id = u.id.clone();
            l.switch(&u.name, "", on, Act::Set(Rc::new(move |c| c.climate.unit.clone_from(&id))));
        }
    }
    if !matches!(tie, Tie::Good | Tie::Waiting | Tie::Bad(Trouble::Away | Trouble::Limit)) {
        l.section(t("With a key for one day"));
        l.button(t("Get a key"), "account.smartthings.com/tokens", t("Open"), Act::Url("https://account.smartthings.com/tokens".into()));
        l.field(t("Key"), t("Paste it and press Enter"), Field::Ac(AcField::Key), "");
        l.section(t("With an app of your own"));
        l.note(t("It signs in once and renews itself. SmartThings asks for its paid Developer Plan to create one."));
        l.button(t("Return address"), RETURN, t("Copy"), Act::Copy(RETURN.into()));
        l.field("Client ID", "", Field::Ac(AcField::Client), "");
        l.field("Client secret", t("Paste it and press Enter"), Field::Ac(AcField::Secret), "");
    }
    if let Some(ac) = v.ac.as_ref().filter(|a| a.plan_room > 0 && tie == Tie::Good) {
        schedules(l, st, ac);
    }
    l.section(t("Bar"));
    let on = cfg.bar.zone(Island::Ac).is_some();
    l.switch(t("Show this island"), "", on, Act::Set(Rc::new(move |c| c.bar.put(Island::Ac, if on { None } else { Some(Zone::Middle) }))));
    l.note(t("Keys are kept encrypted on this PC and are only sent to SmartThings."));
}

/// The schedules the air conditioner keeps, and the one being written.
fn schedules(l: &mut List, st: &State, ac: &Ac) {
    l.section(t("Schedules"));
    let offset = climate::offset(st);
    for p in &ac.plans {
        let (title, sub) = plan_words(st, p, offset);
        let (edit, del) = (climate::plan(PlanAct::Edit(p.id.clone())), climate::act(Change::Delete(p.id.clone())));
        l.plan(&title, &sub, p.enabled, edit, climate::act(Change::Enable(p.id.clone(), !p.enabled)), del);
    }
    let draft = |f: fn(&mut Draft)| climate::plan(PlanAct::Draft(Rc::new(f)));
    let Some(d) = &st.climate.draft else {
        if ac.plans.len() < ac.plan_room {
            l.button(t("New schedule"), "", t("New"), climate::plan(PlanAct::New));
        }
        l.note(t("Kept by the air conditioner: it runs with the computer off and shows in the SmartThings app."));
        return;
    };
    l.section(if d.id.is_some() { t("Change schedule") } else { t("New schedule") });
    l.choose(
        t("Action"),
        "",
        &[
            (t("Turn on").to_string(), d.on && !d.off, draft(|d| (d.on, d.off) = (true, false))),
            (t("Turn off").to_string(), d.off && !d.on, draft(|d| (d.on, d.off) = (false, true))),
            (t("Both").to_string(), d.on && d.off, draft(|d| (d.on, d.off) = (true, true))),
        ],
    );
    if d.on {
        l.field(t("Turns on at"), "", Field::Ac(AcField::OnAt), "07:30");
    }
    if d.off {
        l.field(t("Turns off at"), "", Field::Ac(AcField::OffAt), "08:00");
    }
    let days: Vec<_> = (0..7)
        .map(|i| {
            let act = climate::plan(PlanAct::Draft(Rc::new(move |d: &mut Draft| d.days[i] ^= true)));
            (smooth_core::i18n::weekday_short(i).trim_end_matches('.').to_string(), d.days[i], act)
        })
        .collect();
    l.choose(t("Days"), t("None: only once"), &days);
    if d.on {
        let pick = |all: &[String], now: &str, set: fn(&mut Draft, String)| -> Vec<(String, bool, Act)> {
            let set = Rc::new(set);
            all.iter()
                .filter(|m| !m.ends_with("Clean"))
                .take(6)
                .map(|m| {
                    let (m2, set) = (m.clone(), set.clone());
                    (word(m), m == now, climate::plan(PlanAct::Draft(Rc::new(move |d: &mut Draft| set(d, m2.clone())))))
                })
                .collect()
        };
        if ac.modes.len() > 1 {
            l.choose(t("Mode"), "", &pick(&ac.modes, &d.mode, |d, m| d.mode = m));
        }
        let (min, max, step) = (ac.min, ac.max, ac.step);
        let by = move |k: f32| climate::plan(PlanAct::Draft(Rc::new(move |d: &mut Draft| d.target = (d.target + k * step).clamp(min, max))));
        l.choose(t("Temperature"), &degrees(d.target), &[("–".into(), false, by(-1.0)), ("+".into(), false, by(1.0))]);
        if ac.fans.len() > 1 {
            l.choose(t("Fan speed"), "", &pick(&ac.fans, &d.fan, |d, f| d.fan = f));
        }
    }
    l.button(if d.id.is_some() { t("Change schedule") } else { t("New schedule") }, "", t("Save"), climate::plan(PlanAct::Save));
    l.button(t("Cancel"), "", t("Cancel"), climate::plan(PlanAct::Cancel));
}
