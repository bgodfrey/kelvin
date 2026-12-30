use crate::shell::feedback::Kind;
use kelvin_engine::pcb::layer_direction::TrackDirections;
use kelvin_engine::pcb::route_costs::{MOST_ACROSS_PERCENT, MOST_VIA_MM, RouteCosts};
use kelvin_engine::project::project_file::ProjectFile;
use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::TextInput;
use serde_json::json;

use crate::shell::State;
use crate::shell::layers_panel::choice;
use crate::shell::parts::field_row;
use crate::theme::{kit, space, text as ty};

pub(super) const FIELD_KEY: &str = "autoroute-cost-";
const FIELD_W: f32 = 76.0;
const PRESETS: [f64; 3] = [2.0, 1.0, 0.4];

#[derive(Default)]
pub(super) struct Drafts {
    via: TextEdit,
    across: TextEdit,
    shown: Option<(RouteCosts, bool)>,
}

fn project(s: &State) -> Option<&ProjectFile> {
    Some(&s.engine.as_ref()?.project.as_ref()?.file)
}

fn current(s: &State) -> RouteCosts {
    project(s).map_or(s.tools.autoroute.options.costs, |file| RouteCosts::read(Some(file)))
}

fn directed(s: &State) -> bool {
    !TrackDirections::read(project(s)).is_empty()
}

fn set(s: &mut State, costs: RouteCosts) {
    if costs != current(s) {
        if project(s).is_some() {
            s.run_command("board_layers.set_route_costs", json!({ "via_mm": costs.via_mm, "across_percent": costs.across_percent }));
        } else {
            s.tools.autoroute.options.costs = costs;
        }
    }
    show(s);
}

fn extra(percent: u32) -> String {
    if percent == 0 { "0".to_string() } else { format!("+{percent}") }
}

fn show(s: &mut State) {
    let (costs, directed) = (current(s), directed(s));
    s.tools.autoroute.costs = Drafts {
        via: TextEdit::new(costs.via_mm(directed).to_string()),
        across: TextEdit::new(extra(costs.across_percent())),
        shown: Some((costs, directed)),
    };
}

pub(super) fn follow(s: &mut State) {
    if s.tools.autoroute.costs.shown != Some((current(s), directed(s))) {
        show(s);
    }
}

fn typed(edit: &TextEdit, most: f64) -> Result<Option<f64>, ()> {
    let words = edit.text.trim().replace(',', ".");
    if words.is_empty() {
        return Ok(None);
    }
    words.parse().ok().filter(|number| (0.0..=most).contains(number)).map(Some).ok_or(())
}

fn typed_across(edit: &TextEdit) -> Result<Option<u32>, ()> {
    Ok(typed(edit, f64::from(MOST_ACROSS_PERCENT))?.map(|percent| percent.round() as u32))
}

pub(super) fn keep(s: &mut State) -> bool {
    let drafts = &s.tools.autoroute.costs;
    match (typed(&drafts.via, MOST_VIA_MM), typed_across(&drafts.across)) {
        (Ok(via_mm), Ok(across_percent)) => {
            let via_mm = via_mm.filter(|&mm| mm != RouteCosts::usual_via_mm(directed(s)));
            let across_percent = across_percent.filter(|&percent| percent != RouteCosts::default().across_percent());
            set(s, RouteCosts { via_mm, across_percent });
            true
        }
        (via, _) => {
            let (title, most) = if via.is_err() { ("Via cost not changed", format!("Give 0 to {MOST_VIA_MM} mm.")) } else { ("Off-direction extra not changed", format!("Give 0 to {MOST_ACROSS_PERCENT} %.")) };
            s.say(Kind::Refusal { near: None }, title, most);
            false
        }
    }
}

fn pick(s: &mut State, index: usize) {
    let usual = RouteCosts::usual_via_mm(directed(s));
    let via_mm = (PRESETS[index] != 1.0).then_some(usual * PRESETS[index]);
    set(s, RouteCosts { via_mm, ..current(s) });
}

fn field(s: &State, name: &'static str, label: &'static str, help: &'static str, unit: &'static str, usual: String, wrong: bool, enabled: bool, edit: fn(&mut State) -> &mut TextEdit, shown: &TextEdit) -> El {
    let c = &s.theme.c;
    let input = TextInput::new(shown)
        .width(Some(FIELD_W))
        .height(space::FIELD_H)
        .label(format!("{label} in {unit}"))
        .placeholder(usual)
        .text_style(ty::FIGURE)
        .trailing(text(unit).font(ty::LABEL).color(c.ink_muted))
        .invalid(wrong)
        .disabled(!enabled)
        .on_edit(edit)
        .on_submit(|s: &mut State, _: &mut Tx| {
            keep(s);
        })
        .build(&kit(c))
        .key(format!("{FIELD_KEY}{name}"));
    field_row(text(label).font(ty::LABEL).color(if enabled { c.ink } else { c.ink_muted }).help(help), input, false).justify_between().min_h(space::ROW_H).px(8.0)
}

pub(super) fn section(s: &State) -> El {
    let drafts = &s.tools.autoroute.costs;
    let directed = directed(s);
    let usual = RouteCosts::usual_via_mm(directed);
    let via = current(s).via_mm(directed);
    let chosen = PRESETS.iter().position(|share| (usual * share - via).abs() < 1e-6).unwrap_or(PRESETS.len());
    let labels = [("Fewer vias", "Accept longer tracks to save a via"), ("Balanced", "The usual via cost"), ("Shorter", "Accept more vias for shorter tracks")];
    let via_help = if directed {
        "The length of track that one via is worth. Empty for the usual 10 mm. Differential pairs use at least 30 mm. Press Enter to keep it."
    } else {
        "The length of track that one via is worth. Empty for the usual 30 mm. Press Enter to keep it."
    };
    let across_help = "The extra cost of travel across a layer's track direction. At +50 % a millimetre costs 1.5, at +100 % it costs 2, and at 0 the direction has no effect. Suggested completions always use +100 %. Press Enter to keep it.";
    col().key("autoroute-costs")
        .child(row().pb(4.0).child(choice(s, "autoroute-favour", &labels, chosen, pick)))
        .child(field(s, "via", "Via cost", via_help, "mm", usual.to_string(), typed(&drafts.via, MOST_VIA_MM).is_err(), true, |s| &mut s.tools.autoroute.costs.via, &drafts.via))
        .child(field(s, "across", "Off-direction extra", across_help, "%", extra(RouteCosts::default().across_percent()), typed_across(&drafts.across).is_err(), directed, |s| &mut s.tools.autoroute.costs.across, &drafts.across))
        .children((!directed).then(|| col().w_full().px(8.0).pb(4.0).child(text("Set a track direction in the Layers panel first.").font(ty::LABEL).color(s.theme.c.ink_muted).wrap().w_full())))
}
