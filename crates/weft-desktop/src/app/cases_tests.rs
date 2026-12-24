//! The cases both apps do alike, one file for the two: where the person is,
//! what an act does while it works, and what is open over the page.

use std::path::PathBuf;

use serde_json::{Value, json};
use weft_core::words::word;
use weft_proto::{Call, Event, WeaveVerb};

use super::tests::{Wire, pumped, turn_of, wired_app};
use super::*;
use crate::action::{SheetAct, WindowAct};
use crate::team::TeamView;

const CASES: &str = include_str!("../../../weft-proto/tests/fixtures/apps/cases.json");

fn root() -> PathBuf {
    PathBuf::from("/work/weft")
}

fn team(name: &str) -> TeamView {
    TeamView::read(&json!({"weave": name, "running": true, "team": {"does": "Answers"},
        "agents": [], "staged": [], "cards": [], "items": {}, "making": null}))
}

struct Case {
    app: WeftDesktopApp,
    wire: Option<Wire>,
    /// What Weft was asked of a team, each with its call's id.
    asked: Vec<(u64, String, String)>,
}

impl Case {
    fn hear(&mut self) {
        for (id, call) in self.wire.as_mut().unwrap().calls() {
            let Call::Weave { verb, .. } = call else { continue };
            let (verb, name) = match verb {
                WeaveVerb::Run { name, .. } => ("run", name),
                WeaveVerb::Delete { name, .. } => ("delete", name),
                WeaveVerb::Make { name, .. } => ("make", name.unwrap_or_default()),
                other => panic!("{other:?}"),
            };
            self.asked.push((id, verb.into(), name));
        }
    }

    fn asked_as(&mut self, verb: &str) -> u64 {
        self.hear();
        self.asked.iter().rfind(|(_, v, _)| v == verb).expect("asked").0
    }

    fn layer(&self, name: &str) -> Option<Element> {
        self.app.render().find_layer(name).cloned()
    }

    /// Whether the button of `act` takes a press.
    fn takes(&self, act: &str) -> bool {
        let layer = match act {
            "run" => "btn Run now",
            _ => "btn Delete",
        };
        self.layer(layer).is_some_and(|b| b.action.is_some())
    }

    fn at(&self, place: &str) -> bool {
        match (place.split_once(' '), self.app.places.page()) {
            (Some(("team", name)), Some(ActiveSheet::Team { weave, .. })) => weave == name,
            (None, Some(ActiveSheet::Settings { .. })) => place == "settings",
            (None, None) => place == "agent" && self.app.front() == Some((root(), 10)),
            _ => false,
        }
    }

    fn drop_and_return(&mut self, known: bool) {
        self.hear();
        self.wire.take().unwrap().hang_up();
        pumped(&mut self.app, |a| !a.store.clients[0].is_connected());
        let mut back = ProjectClient::disconnected(root(), "p");
        let mut wire = Wire::on(&mut back);
        back.weaves = std::mem::take(&mut self.app.store.clients[0].weaves);
        self.app.integrate_connected_client(back);
        let calls = wire.calls();
        assert!(!calls.iter().any(|(_, c)| c.changes()), "nothing is sent again: {calls:?}");
        let became = calls.iter().find(|(_, c)| matches!(c, Call::Became { .. }));
        let id = became.expect("asked after").0;
        match known {
            true => wire.answer(id, json!({"run": true})),
            false => wire.refuse_as(id, "unknown_act_id", "no such act"),
        }
        pumped(&mut self.app, |a| a.acts.working().next().is_none());
        self.wire = Some(wire);
    }

    fn step(&mut self, step: &str, of: &[Value]) {
        let name = of.first().and_then(Value::as_str).unwrap_or_default();
        match step {
            "team" => {
                self.app.dispatch(TeamAct::Show { project: root(), weave: name.into() });
            }
            "new team" => self.app.dispatch(TeamAct::New(root())),
            "settings" => self.app.dispatch(WindowAct::OpenSettings),
            "back" => self.app.dispatch(SheetAct::Back),
            "escape" => assert!(self.app.key("escape"), "something was open"),
            "menu" => self.app.dispatch(match name {
                "window" => WindowAct::ToggleMenu,
                _ => WindowAct::ToggleNotices,
            }),
            "press" => match name {
                "run" => self.app.dispatch(TeamAct::RunNow),
                "delete" => self.app.dispatch(TeamAct::Delete),
                "make" => self.app.dispatch(TeamAct::Make),
                "proceed" => self.app.dispatch(BarAct::Proceed),
                other => panic!("{other}"),
            },
            "answer" => {
                let id = self.asked_as(name);
                let wire = self.wire.as_mut().unwrap();
                if name == "make" {
                    wire.event(turn_of(10, "claude", None));
                    wire.answer(id, json!({"pane": 10, "change": null}));
                } else {
                    let (_, _, team) = self.asked.last().unwrap();
                    wire.event(Event::Weave { state: json!({"weave": team, "gone": true}) });
                    wire.answer(id, json!({}));
                }
                pumped(&mut self.app, |a| a.acts.working().next().is_none());
            }
            "refuse" => {
                let id = self.asked_as(name);
                let code = of[1].as_str().unwrap();
                self.wire.as_mut().unwrap().refuse_as(id, code, code);
                pumped(&mut self.app, |a| a.acts.working().next().is_none());
            }
            "drop" => self.drop_and_return(name == "done"),
            "at" => assert!(self.at(name), "{name}: {:?}", self.app.places),
            "not at" => assert!(!self.at(name), "{name}: {:?}", self.app.places),
            "works" => assert!(!self.takes(name), "{name} works"),
            "rests" => assert!(self.takes(name), "{name} rests"),
            "says" => {
                let said = self.layer("refused").or(self.layer("not known"));
                let said = said.map(|l| l.all_text());
                match name {
                    "" => assert_eq!(said, None),
                    key => {
                        assert!(said.as_ref().is_some_and(|s| s.contains(word(key))), "{said:?}")
                    }
                }
            }
            "sent" => {
                self.hear();
                let sent = self.asked.iter().map(|(_, verb, team)| format!("{verb} {team}"));
                assert_eq!(json!(sent.collect::<Vec<_>>()), json!(of));
            }
            "dialog" => assert_eq!(json!(!self.app.bar_is_free()), of[0]),
            "open" => assert_eq!(
                self.app.dialogs.menu,
                match name {
                    "window" => Some(Menu::Window),
                    "notices" => Some(Menu::Notices),
                    _ => None,
                }
            ),
            other => panic!("no such step: {other}"),
        }
    }
}

#[test]
fn both_apps_do_the_same_with_places_acts_menus_and_dialogs() {
    let file: Value = serde_json::from_str(CASES).unwrap();
    for case in file["cases"].as_array().unwrap() {
        let (_tmp, mut app, wire) = wired_app();
        app.store.clients[0].weaves = vec![team("alpha"), team("beta")];
        let mut c = Case { app, wire: Some(wire), asked: Vec::new() };
        c.hear();
        for (n, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let step = step.as_array().unwrap();
            println!("{} · {n} {step:?}", case["name"]);
            c.step(step[0].as_str().unwrap(), &step[1..]);
        }
    }
}
