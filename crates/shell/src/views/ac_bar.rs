//! Air conditioner module: its island on the bar.
use super::*;
use crate::climate::{self, Tie, MINUS};
use crate::views::widgets::ac_widgets as words;
use smooth_core::ac::t as tr;
use smooth_core::ac::Change;

pub fn name() -> &'static str {
    tr("Air conditioner")
}
/// What readers of the screen hear.
pub fn detail(st: &State) -> String {
    words::line(st)
}
/// The temperature it aims for, or the room's while it rests. While it runs, the temperature changes right here.
pub fn island(f: &mut Flow, st: &State) {
    let c = f.c;
    let v = &st.climate;
    let a = v.ac.as_ref().filter(|_| matches!(v.tie, Tie::Good | Tie::Waiting));
    let on = a.is_some_and(|a| a.on);
    let Some(a) = a else {
        f.icon(words::glyph(None), 15.0, c.dim);
        f.gap(7.0);
        return f.text("–", 13.0, 600, if matches!(v.tie, Tie::Bad(_)) { c.warn } else { c.dim });
    };
    let shown = if a.on { a.target.or(a.room) } else { a.room.or(a.target) };
    // A bar at the side of the screen has room for the temperature only.
    if f.down {
        f.icon(words::glyph(Some(a)), 15.0, if on { c.accent } else { c.dim });
        if let Some(t) = shown {
            f.text(&words::degrees(t), 12.5, 600, c.text);
        }
        return;
    }
    f.icon(words::glyph(Some(a)), 15.0, if on { c.accent } else { c.dim });
    f.gap(7.0);
    let step = |f: &mut Flow, glyph: char, label: &'static str, to: Option<f32>| {
        f.add(24.0, |ui, r| {
            let b = r.center(22.0, 22.0);
            ui.p.fill(b, 11.0, c.track);
            ui.p.icon(glyph, b, 10.0, if to.is_some() { c.text } else { c.faint });
            if let Some(t) = to {
                ui.spot(b, label, 11.0, climate::act(Change::Target(t)));
            }
        });
    };
    let adjust = a.on && a.target.is_some();
    if adjust {
        step(f, MINUS, tr("Cooler"), a.next(-1.0));
        f.gap(5.0);
    }
    if let Some(t) = shown {
        f.sized(&words::degrees(t), "28°", 13.0, 600, c.text);
        f.gap(if adjust { 5.0 } else { 7.0 });
    }
    if adjust {
        step(f, g::ADD, tr("Warmer"), a.next(1.0));
        f.gap(8.0);
    }
    if a.on {
        f.text(&words::word(&a.mode), 12.5, 400, c.text);
        if !a.swings.is_empty() {
            f.gap(9.0);
            f.icon(g::REFRESH, 11.0, if a.swings() { c.accent } else { c.faint });
            f.gap(4.0);
            f.text(if a.swings() { tr("Swinging") } else { tr("Still") }, 12.5, 400, c.dim);
        }
    } else {
        f.text(tr("Off"), 12.5, 400, c.dim);
    }
}
