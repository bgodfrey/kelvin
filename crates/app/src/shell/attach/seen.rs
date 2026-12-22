use kelvin_ax::ax::{Reply, Syntax};
use kelvin_engine::ax::toon;
use serde_json::{Map, Value, json};

use super::{State, View};

const SELECTION_SHOWN: usize = 20;

impl State {
    fn seen_by_the_person(&self) -> Map<String, Value> {
        let mut seen = Map::new();
        seen.insert("app".into(), self.app_facts());
        seen.insert("shown".into(), json!(self.ui.view.name()));
        match self.ui.view {
            View::Board => {
                seen.insert("side".into(), json!(if self.appearance.flipped { "back" } else { "front" }));
            }
            View::Schematic => {
                if let Some(sheet) = self.sheets.as_ref().and_then(|sheets| sheets.entries.get(sheets.current)) {
                    seen.insert("sheet".into(), json!(sheet.page));
                }
            }
            _ => {}
        }
        let mut selection = self.selected_references();
        if !selection.is_empty() {
            if selection.len() > SELECTION_SHOWN {
                seen.insert("selection_more".into(), json!(selection.len() - SELECTION_SHOWN));
                selection.truncate(SELECTION_SHOWN);
            }
            seen.insert("selection".into(), json!(selection));
        }
        seen
    }

    pub(super) fn digest_seen(&mut self, args: Value) -> Result<Reply, String> {
        let structured = args["format"] == "json";
        let seen = self.seen_by_the_person();
        kelvin_ax::ax::call(self.engine.as_mut(), &mut self.agents.views, &[], "summary", args, Syntax::Mcp).map(|mut digest| {
            if structured {
                let mut body: Map<String, Value> = serde_json::from_str(&digest.text).expect("a json digest is an object");
                body.extend(seen);
                digest.text = Value::Object(body).to_string();
            } else {
                digest.text = format!("{}\n{}", digest.text, toon::to_string(&Value::Object(seen)));
            }
            digest
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::shell::attach::tests::{ask, pic_programmer};
    use crate::shell::{State, View, open};

    fn digest(s: &mut State, args: Value) -> String {
        ask(s, "summary", args).recv().unwrap().unwrap()["text"].as_str().unwrap().to_owned()
    }

    fn parsed(s: &mut State) -> Value {
        serde_json::from_str(&digest(s, json!({ "format": "json" }))).unwrap()
    }

    #[test]
    fn contract_the_attached_digest_says_what_the_person_has_selected_and_sees() {
        let project = pic_programmer("seen");
        let mut s = State::blank();
        s.install(open::open(&project, s.look(), None).unwrap());
        s.agents.sessions.push((1, "Probe".into(), 0.0));
        let footprints: Vec<_> = s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|f| (f.reference().to_owned(), f.uuid)).collect();
        s.ui.view = View::Board;
        s.set_selection(footprints.iter().filter(|(reference, _)| reference == "R1" || reference == "R2").map(|(_, id)| *id).collect());
        let seen = parsed(&mut s);
        let mut selected: Vec<&str> = seen["selection"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect();
        selected.sort_unstable();
        assert_eq!(selected, ["R1", "R2"]);
        assert_eq!((&seen["shown"], &seen["side"]), (&json!("board"), &json!("front")));
        let text = digest(&mut s, json!({ "syntax": "do" }));
        assert!(text.contains("parts: 63") && text.contains("shown: board") && text.contains("R1"), "{text}");
        assert!(!digest(&mut s, json!({ "of": "U1" })).contains("shown:"));
        s.appearance.flipped = true;
        assert_eq!(parsed(&mut s)["side"], "back");
        s.set_selection(footprints.iter().map(|(_, id)| *id).collect());
        let all = parsed(&mut s);
        assert_eq!(all["selection"].as_array().unwrap().len(), 20);
        assert!(all["selection_more"].as_u64().unwrap() > 0, "{all}");
        s.set_selection(Default::default());
        s.ui.view = View::Schematic;
        let sheet = parsed(&mut s);
        assert_eq!((&sheet["shown"], &sheet["sheet"]), (&json!("schematic"), &json!("1")));
        assert!(sheet.get("selection").is_none() && sheet.get("side").is_none(), "{sheet}");
        std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
    }
}
