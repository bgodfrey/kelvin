// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_teardrops.cpp.

use kelvin_engine::core::setup::TEARDROP_TARGETS;
use kelvin_engine::libeval::units::EdaUnits;
use rune::{El, TextEdit, col, text};
use rune_kit::{Checkbox, Kit};
use serde_json::{Map, Value, json};

use super::fields::{INPUT_W, Length, Number, unit_input, labelled, number, required, units_label};
use super::{Body, Fault, body_mut};
use crate::shell::State;
use crate::theme::{step, text as ty};

const LENGTH_PERCENT: (f64, f64) = (20.0, 100.0);
const WIDTH_PERCENT: (f64, f64) = (60.0, 100.0);
const FILTER_PERCENT: (f64, f64) = (0.0, 100.0);

const T_JUNCTION_LABEL: &str = "Add teardrops at T-junctions across the board";

const TARGETS: [(&str, &str, &str); 3] = [
    ("Default Properties for Round Shapes", "d", "Allow teardrop to span two track segments"),
    ("Default Properties for Rectangular Shapes", "w", "Allow teardrop to span track segments"),
    ("Properties for Track-to-Track Teardrops", "w", "Allow teardrop to span track segments"),
];

pub struct Target {
    best_length: Number,
    max_length: Length,
    best_width: Number,
    max_width: Length,
    prefer_zone_connection: Option<bool>,
    filter: Number,
    allow_two_tracks: bool,
    curved_edges: bool,
}

pub struct Draft {
    pub targets: Vec<Target>,
    t_junction: bool,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Teardrops(d) => d,
        _ => unreachable!("the current page is Teardrops"),
    }
}

impl Draft {
    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = vec!["Best length (L)", "Maximum length (L)", "Best width (W)", "Maximum width (W)", "Prefer zone connection", "Track width limit", "Curved edges"];
        labels.extend(TARGETS.iter().flat_map(|entry| [entry.0, entry.2]));
        labels.push(T_JUNCTION_LABEL);
        labels
    }

    pub fn load(value: &Value, units: EdaUnits) -> Draft {
        let targets = TEARDROP_TARGETS
            .iter()
            .map(|(name, _)| {
                let v = &value[*name];
                let ratio = |key: &str| v[key].as_f64().unwrap_or(0.0) * 100.0;
                Target {
                    best_length: Number::new(ratio("length_ratio"), LENGTH_PERCENT),
                    max_length: Length::new(v["max_length"].as_i64(), units),
                    best_width: Number::new(ratio("width_ratio"), WIDTH_PERCENT),
                    max_width: Length::new(v["max_width"].as_i64(), units),
                    prefer_zone_connection: v["prefer_zone_connection"].as_bool(),
                    filter: Number::new(ratio("width_to_size_filter_ratio"), FILTER_PERCENT),
                    allow_two_tracks: v["allow_two_tracks"].as_bool().unwrap_or(true),
                    curved_edges: v["curved_edges"].as_bool().unwrap_or(false),
                }
            })
            .collect();
        Draft { targets, t_junction: value["t_junction"]["enabled"].as_bool().unwrap_or(false) }
    }

    pub fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        let mut out = Map::new();
        for ((name, _), target) in TEARDROP_TARGETS.iter().zip(&self.targets) {
            let field = |key: &str| format!("{name}.{key}");
            let mut entry = json!({
                "max_length": required(&target.max_length, units, &field("max_length"))?,
                "max_width": required(&target.max_width, units, &field("max_width"))?,
                "length_ratio": number(&target.best_length, &field("length_ratio"))? / 100.0,
                "width_ratio": number(&target.best_width, &field("width_ratio"))? / 100.0,
                "width_to_size_filter_ratio": number(&target.filter, &field("width_to_size_filter_ratio"))? / 100.0,
                "curved_edges": target.curved_edges,
                "allow_two_tracks": target.allow_two_tracks,
            });
            if let Some(prefer) = target.prefer_zone_connection {
                entry["prefer_zone_connection"] = json!(prefer);
            }
            out.insert((*name).to_owned(), entry);
        }
        out.insert("t_junction".to_owned(), json!({ "enabled": self.t_junction }));
        Ok(Value::Object(out))
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits) -> El {
        let c = &s.theme.c;
        let unit = units_label(units);
        let sections = self.targets.iter().zip(TARGETS).enumerate().map(|(i, (target, (heading, hint, two_tracks)))| {
            let percent = format!("({hint})");
            let number = |key: &'static str, edit: &TextEdit, suffix: &'static str, pick: fn(&mut Target) -> &mut TextEdit| {
                let field = format!("{}.{key}", TEARDROP_TARGETS[i].0);
                let invalid = fault.is_some_and(|f| f.field == field);
                unit_input(k, edit, field, invalid, INPUT_W, suffix, move |s: &mut State| pick(&mut draft(s).targets[i]))
            };
            let check = |label: &'static str, on: bool, flip: fn(&mut Target)| {
                Checkbox::new(on).label(label).on_toggle(move |s: &mut State| flip(&mut draft(s).targets[i])).build(k)
            };
            col()
                .gap(step::S2)
                .child(text(heading).font(ty::MICRO).color(c.ink_muted))
                .child(labelled(c, "Best length (L):", number("length_ratio", &target.best_length.edit, "%", |t| &mut t.best_length.edit), Some(percent.as_str())))
                .child(labelled(c, "Maximum length (L):", number("max_length", &target.max_length.edit, unit, |t| &mut t.max_length.edit), None))
                .child(labelled(c, "Best width (W):", number("width_ratio", &target.best_width.edit, "%", |t| &mut t.best_width.edit), Some(percent.as_str())))
                .child(labelled(c, "Maximum width (W):", number("max_width", &target.max_width.edit, unit, |t| &mut t.max_width.edit), None))
                .children(target.prefer_zone_connection.map(|on| {
                    check("Prefer zone connection", on, |t| t.prefer_zone_connection = t.prefer_zone_connection.map(|on| !on))
                }))
                .child(labelled(c, "Track width limit:", number("width_to_size_filter_ratio", &target.filter.edit, "%", |t| &mut t.filter.edit), Some(percent.as_str())))
                .child(check(two_tracks, target.allow_two_tracks, |t| t.allow_two_tracks = !t.allow_two_tracks))
                .child(check("Curved edges", target.curved_edges, |t| t.curved_edges = !t.curved_edges))
        });
        let t_junction = Checkbox::new(self.t_junction)
            .label(T_JUNCTION_LABEL)
            .description("KiCad 10 removes these teardrops when it refills zones.")
            .on_toggle(|s: &mut State| {
                let draft = draft(s);
                draft.t_junction = !draft.t_junction;
            })
            .build(k)
            .key("setup-t-junctions");
        col().gap(step::S6).child(t_junction).children(sections)
    }
}

pub(super) fn scene_error(s: &mut State) {
    s.open_setup(super::Kind::Board);
    let page = super::dialog(s).page_index("Teardrops");
    super::dialog(s).current = page;
    draft(s).targets[0].max_length.edit = TextEdit::new("abc");
    s.apply_setup();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_teardrop_length_stops_ok_and_writes_nothing() {
        let (directory, mut s) = crate::shell::plot_board_tests::board_copy("setup-teardrops-bad-length");
        let file = directory.join("pic_programmer.kicad_pro");
        let before = std::fs::read(&file).unwrap();
        s.open_setup(crate::setup::Kind::Board);
        let page = crate::setup::dialog(&mut s).page_index("Teardrops");
        crate::setup::dialog(&mut s).current = page;
        draft(&mut s).targets[0].max_length.edit = TextEdit::new("abc");
        s.apply_setup();
        assert!(s.setup.is_some(), "OK leaves the dialog open");
        let fault = crate::setup::dialog(&mut s).fault.as_ref().expect("a fault on the page");
        assert_eq!((fault.field.as_str(), fault.message.as_str()), ("round.max_length", "The text is not a length."));
        assert_eq!(std::fs::read(&file).unwrap(), before, "the project file is unchanged");
        let _ = std::fs::remove_dir_all(&directory);
    }
}
