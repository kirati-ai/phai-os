//! เปิดปิดเครื่อง: the page is the form power.phf, designed in Phai Studio, written as plain HTML by
//! phai_surface::html (phai-os's request 4); this file says what its buttons do.
//! The form itself is in power_ui.rs, which Phai Studio writes from power.phf.
//!
//! Two steps: the first page offers both buttons; pressing one asks once more ("แน่ใจไหม"), the
//! action carried in a hidden field `do`; only that second page shows ทำเลย. What a request may
//! press is the step's form: a crafted POST with `button=sure` and no `do` presses nothing.
//! `do=...&sure=yes` (the page before it was a form) is still read the same.

use crate::power_ui::{self, PowerEvents, FORM};
use crate::Power;
use phai_surface::{html, Control, Live};

/// What a POST asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// The page again, at the first step (None) or asking about one (Some).
    Page(Option<Power>),
    /// Do it now.
    Do(Power),
}

fn word(p: Power) -> (&'static str, &'static str) {
    match p {
        Power::Restart => ("เริ่มเครื่องใหม่", "restart"),
        Power::ShutDown => ("ปิดเครื่อง", "shutdown"),
    }
}

fn named(v: &str) -> Option<Power> {
    match v {
        "restart" => Some(Power::Restart),
        "shutdown" => Some(Power::ShutDown),
        _ => None,
    }
}

/// The form as it is at a step: asking about `ask`, or not.
fn live(ask: Option<Power>) -> Live {
    let mut live = FORM.live();
    if let Some(p) = ask {
        for id in ["restart", "shutdown"] {
            live.hidden.insert(id.into());
        }
        for id in ["ask", "sure", "cancel"] {
            live.hidden.remove(id);
        }
        live.set_text("title", word(p).0);
        live.set_text("sure", format!("{}เลย", word(p).0));
    }
    live
}

/// The page's body at a step, with phaid's own icons.
pub fn body(ask: Option<Power>) -> String {
    let fields: Vec<(&str, &str)> = ask.map(|p| vec![("do", word(p).1)]).unwrap_or_default();
    html::page_with_icons(&FORM, &live(ask), "/phai/power", &fields, |n| crate::icons::icon(n, 20))
}

/// What the buttons do, as the screen's clicks would.
struct Step {
    ask: Option<Power>,
    then: Asked,
}

impl PowerEvents for Step {
    fn restart(&mut self, _sender: &Control) {
        self.then = Asked::Page(Some(Power::Restart));
    }
    fn shutdown(&mut self, _sender: &Control) {
        self.then = Asked::Page(Some(Power::ShutDown));
    }
    fn sure(&mut self, _sender: &Control) {
        if let Some(p) = self.ask {
            self.then = Asked::Do(p);
        }
    }
    fn cancel(&mut self, _sender: &Control) {
        self.then = Asked::Page(None);
    }
}

/// A POST of the page read: the step it was at (`do`), then the button pressed on that step's form.
pub fn asked(form: &[(String, String)], raw: &str) -> Asked {
    let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let ask = field("do").and_then(named);
    if field("button").is_none() {
        // the page before it was a form
        return match ask {
            Some(p) if field("sure") == Some("yes") => Asked::Do(p),
            p => Asked::Page(p),
        };
    }
    let mut step = Step { ask, then: Asked::Page(ask) };
    let mut live = live(ask);
    if let Some(c) = html::post(&FORM, &mut live, raw) {
        power_ui::clicked(&mut step, c);
    }
    step.then
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(body: &str) -> Asked {
        asked(&phai_surface::html::fields(body), body)
    }

    #[test]
    fn the_form_s_buttons_ask_once_more_then_do() {
        let first = body(None);
        assert!(first.contains("value=\"restart\"") && first.contains("value=\"shutdown\""));
        assert!(!first.contains("แน่ใจไหม") && !first.contains("value=\"sure\""));
        assert!(first.contains("<svg"), "phaid's own icons");
        assert!(!first.contains("<script"));
        assert_eq!(ask("button=shutdown"), Asked::Page(Some(Power::ShutDown)));
        let second = body(Some(Power::ShutDown));
        assert!(second.contains("แน่ใจไหม") && second.contains("ปิดเครื่องเลย"));
        assert!(second.contains("name=\"do\" value=\"shutdown\""));
        assert!(!second.contains("value=\"restart\""), "the first step's buttons are gone");
        assert_eq!(ask("do=shutdown&button=sure"), Asked::Do(Power::ShutDown));
        assert_eq!(ask("do=restart&button=cancel"), Asked::Page(None));
        // a crafted request presses only what its step shows
        assert_eq!(ask("button=sure"), Asked::Page(None));
        assert_eq!(ask("do=restart&button=shutdown"), Asked::Page(Some(Power::Restart)));
        assert_eq!(ask("do=nothing&button=sure"), Asked::Page(None));
        // the page before
        assert_eq!(ask("do=restart&sure=yes"), Asked::Do(Power::Restart));
        assert_eq!(ask("do=restart"), Asked::Page(Some(Power::Restart)));
    }
}
