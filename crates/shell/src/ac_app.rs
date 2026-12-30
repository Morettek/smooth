//! Air conditioner module: what the program does for it. The program hands over to these from a few marked lines.
use super::{App, Tick};
use crate::climate::{self, AcAct, AcField, AcTick, Answer, Ask, PlanAct, Tie, Trouble};
use crate::state::*;
use crate::views::topic;
use smooth_core::ac::t as tr;
use smooth_core::ac::{Change, Draft};
use smooth_core::config::{Config, Island, Zone};
use smooth_core::edit::TextBox;
use smooth_platform::util;

impl App {
    /// Once, when the program starts.
    pub fn ac_start(&mut self) {
        if climate::connected() {
            self.st.climate.tie = Tie::Waiting;
        }
        let _ = self.to.ac.send(Ask::Unit(self.st.cfg.climate.unit.clone()));
        self.after(Tick::Ac(AcTick::Look), 0);
    }
    fn ac_open(&self) -> bool {
        self.panel() == Some(&What::Widget(Island::Ac))
    }
    fn ac_shown(&self) -> bool {
        self.st.cfg.bar.zone(Island::Ac).is_some()
    }
    pub fn ac_tick(&mut self, t: AcTick) {
        match t {
            AcTick::Look => {
                let open = self.ac_open();
                // A key that is over does not get better by asking.
                let hopeless = matches!(self.st.climate.tie, Tie::Off | Tie::SigningIn | Tie::Bad(Trouble::Key | Trouble::Refused | Trouble::SignIn));
                if !hopeless && (open || self.ac_shown()) {
                    if self.visible && self.ac.changes.is_empty() {
                        let _ = self.to.ac.send(Ask::Read(self.ac.turn));
                    }
                    // An account may ask 100 000 times a month.
                    self.later(Tick::Ac(AcTick::Look), if open { 10_000 } else { 120_000 });
                }
            }
            AcTick::Send => {
                let all = std::mem::take(&mut self.ac.changes);
                if !all.is_empty() {
                    let _ = self.to.ac.send(Ask::Do(self.ac.turn, all));
                }
            }
        }
    }
    /// After the computer slept.
    pub fn ac_resumed(&mut self) {
        self.later(Tick::Ac(AcTick::Look), 8000);
    }
    /// Its panel was opened.
    pub fn ac_opened(&mut self) {
        self.after(Tick::Ac(AcTick::Look), 0);
    }
    pub fn ac_heard(&mut self, a: Answer) {
        let v = &mut self.st.climate;
        // Not after it was disconnected, and not what was true before the last click.
        if v.tie == Tie::Off || a.turn < self.ac.turn || a.turn == u64::MAX && !self.ac.changes.is_empty() {
            return;
        }
        let was = v.tie;
        v.tie = match a.what {
            Ok((ac, units)) => {
                (v.ac, v.units) = (Some(ac), units);
                Tie::Good
            }
            Err(e) => Tie::Bad(e),
        };
        if v.tie != was {
            self.after(Tick::Ac(AcTick::Look), 10_000);
        }
        self.dirty |= topic::AC;
    }
    /// The settings changed.
    pub fn ac_config(&mut self, was: &Config, now: &Config) {
        if was.climate != now.climate {
            let _ = self.to.ac.send(Ask::Unit(now.climate.unit.clone()));
            self.ac.changes.clear();
            self.ac.turn += 1;
            self.st.climate.ac = None;
            self.after(Tick::Ac(AcTick::Look), 0);
        }
        if was.bar.zone(Island::Ac).is_none() && now.bar.zone(Island::Ac).is_some() {
            self.after(Tick::Ac(AcTick::Look), 0);
        }
    }
    pub fn ac_act(&mut self, a: AcAct) {
        match a {
            AcAct::Do(c) => {
                let Some(ac) = &mut self.st.climate.ac else { return };
                smooth_core::ac::queue(&mut self.ac.changes, ac.needs(c.clone()));
                ac.apply(&c);
                self.ac.turn += 1;
                self.dirty |= topic::AC;
                // Several clicks on the temperature are one change.
                self.later(Tick::Ac(AcTick::Send), 600);
            }
            AcAct::Plan(p) => {
                self.ac_plan(p);
                self.dirty |= topic::AC | topic::EDIT;
            }
            AcAct::Forget => {
                let _ = self.to.ac.send(Ask::Forget);
                self.ac.changes.clear();
                self.ac.turn += 1;
                self.st.climate = Default::default();
                self.cancel(Tick::Ac(AcTick::Send));
                self.cancel(Tick::Ac(AcTick::Look));
                self.dirty |= topic::AC;
            }
        }
    }
    /// Enter in one of its fields.
    pub fn ac_submit(&mut self, f: AcField) {
        let text = self.st.draft(Field::Ac(f)).trim().to_string();
        let clear = |a: &mut App, f: AcField| {
            a.st.drafts.insert(Field::Ac(f), TextBox::default());
            a.dirty |= topic::EDIT;
        };
        match f {
            AcField::Key if !text.is_empty() => {
                clear(self, f);
                self.ac_connect(Ask::Key(text), Tie::Waiting);
            }
            AcField::Key => {}
            AcField::Client | AcField::Secret => {
                let (client, secret) = (self.st.draft(Field::Ac(AcField::Client)).trim().to_string(), self.st.draft(Field::Ac(AcField::Secret)).trim().to_string());
                if !client.is_empty() && !secret.is_empty() {
                    clear(self, AcField::Client);
                    clear(self, AcField::Secret);
                    self.ac_connect(Ask::SignIn { client, secret }, Tie::SigningIn);
                }
            }
            AcField::OnAt | AcField::OffAt => self.ac_plan(PlanAct::Save),
        }
    }
    fn ac_plan(&mut self, p: PlanAct) {
        let offset = climate::offset(&self.st);
        let Some(ac) = &self.st.climate.ac else { return };
        match p {
            PlanAct::New => self.st.climate.draft = Some(Draft::new(ac)),
            PlanAct::Edit(id) => self.st.climate.draft = ac.plans.iter().find(|p| p.id == id).map(|p| Draft::of(p, ac, offset)),
            PlanAct::Draft(f) => {
                if let Some(d) = &mut self.st.climate.draft {
                    f(d);
                }
                return;
            }
            PlanAct::Cancel => self.st.climate.draft = None,
            PlanAct::Save => {
                let Some(mut d) = self.st.climate.draft.clone() else { return };
                for (f, on, at) in [(AcField::OnAt, d.on, &mut d.on_at), (AcField::OffAt, d.off, &mut d.off_at)] {
                    let text = self.st.draft(Field::Ac(f)).trim().to_string();
                    if !on {
                        continue;
                    }
                    match hhmm(&text) {
                        Some(m) => *at = m,
                        None => return self.say(tr("The time is not valid"), &text),
                    }
                }
                let steps = d.steps(util::now(), offset);
                let change = match d.id {
                    Some(id) => Change::Edit(id, steps),
                    None => Change::Add(steps),
                };
                self.st.climate.draft = None;
                let at = self.keyboard();
                self.act(climate::act(change), at);
            }
        }
        // The times are written in fields, so they start with what the draft holds.
        let times = self.st.climate.draft.as_ref().map(|d| [(AcField::OnAt, d.on_at), (AcField::OffAt, d.off_at)]);
        for (f, m) in times.into_iter().flatten() {
            self.st.drafts.insert(Field::Ac(f), TextBox::new(&format!("{:02}:{:02}", m / 60, m % 60)));
        }
        if self.st.climate.draft.is_none() {
            self.st.drafts.retain(|f, _| !matches!(f, Field::Ac(AcField::OnAt | AcField::OffAt)));
        }
    }
    fn ac_connect(&mut self, ask: Ask, tie: Tie) {
        self.set_field(None);
        self.st.climate.tie = tie;
        self.dirty |= topic::AC;
        let _ = self.to.ac.send(ask);
        self.set(|c| {
            if c.bar.zone(Island::Ac).is_none() {
                c.bar.put(Island::Ac, Some(Zone::Middle));
            }
        });
    }
    /// Keys are not kept in fields once the panel is closed.
    pub fn ac_forget_secrets(&mut self) {
        self.st.drafts.retain(|f, _| !climate::secret(*f));
    }
}

/// `7:30`, `07:30`, `0730` or `7`: minutes after midnight.
fn hhmm(s: &str) -> Option<i64> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let (h, m): (i64, i64) = match (s.split_once([':', 'h', '.']), digits.len()) {
        (Some((h, m)), _) => (h.trim().parse().ok()?, if m.trim().is_empty() { 0 } else { m.trim().parse().ok()? }),
        (None, 1 | 2) => (digits.parse().ok()?, 0),
        (None, 3 | 4) => (digits[..digits.len() - 2].parse().ok()?, digits[digits.len() - 2..].parse().ok()?),
        _ => return None,
    };
    (h < 24 && m < 60).then_some(h * 60 + m)
}

#[cfg(test)]
mod times {
    #[test]
    fn times_are_read_the_way_people_write_them() {
        for (s, m) in [("7:30", 450), ("07:30", 450), ("0730", 450), ("7", 420), ("22h", 1320), ("22h15", 1335), ("23.5", 1385)] {
            assert_eq!(super::hhmm(s), Some(m), "{s}");
        }
        for s in ["", "25:00", "7:60", "abc", "12345"] {
            assert_eq!(super::hhmm(s), None, "{s}");
        }
    }
}
