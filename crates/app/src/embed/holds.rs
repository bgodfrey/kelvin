// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) currentHolds of pcbnew/api/api_handler_pcb.cpp and
// eeschema/api/api_handler_sch.cpp, OpenModal of common/backplane_coedit.cpp, and showCollision of common/api/api_handler_editor.cpp.

use kelvin_api::coedit::{Beside, Holds};
use kelvin_api::kiapi::backplane::coedit::CollisionChoice;
use kelvin_api::server::ApiServer;
use kelvin_engine::geom::V2;
use rune::{El, Shape, canvas, col, el, row, text};

use super::on_side;
use crate::shell::api_host::project_key;
use crate::shell::chrome::{Weight, button, surface};
use crate::shell::feedback::Kind;
use crate::shell::ghost_diff::arrow;
use crate::shell::tools::draw_marks::dashed;
use crate::shell::tools::{Active, gesture_active, screen};
use crate::shell::{State, View, dialog_open};
use crate::theme::{srgb, text as ty};

const REWRITES_THE_DOCUMENT: [&str; 22] = [
    "Annotate Schematic",
    "Assign Netclass",
    "Change Footprints",
    "Change Symbols",
    "Cleanup Graphics",
    "Cleanup Tracks and Vias",
    "Delete Items",
    "Edit Text and Graphic Properties",
    "Generate Multichannel Rule Areas",
    "Geographical Reannotation",
    "Import Netlist",
    "Recover auto-saved files",
    "Recover unsaved changes",
    "Remove Unused Pads",
    "Set Teardrops",
    "Set Track and Via Properties",
    "Swap Layers",
    "Tuning Pattern Properties",
    "Update Footprints from Library",
    "Update PCB from Schematic",
    "Update Schematic from PCB",
    "Update Symbols from Library",
];

fn dialog(s: &State) -> Option<(String, bool)> {
    if s.setup.is_some() {
        return Some((if s.ui.view == View::Board { "Board Setup" } else { "Schematic Setup" }.to_owned(), true));
    }
    if s.fields_table.is_some() {
        return Some(("Symbol Fields Table".to_owned(), true));
    }
    if let Some(dialog) = s.palette.form.as_ref().and_then(|form| form.dialog).filter(|dialog| !dialog.modeless) {
        return Some((dialog.title.to_owned(), REWRITES_THE_DOCUMENT.contains(&dialog.title)));
    }
    if let Some(form) = s.palette.form.as_ref().filter(|form| form.dialog.is_none()) {
        return Some((form.title.to_owned(), false));
    }
    if let Some(title) = s.confirm.asking() {
        return Some((title.to_owned(), REWRITES_THE_DOCUMENT.contains(&title)));
    }
    dialog_open(s).then(|| ("Properties".to_owned(), false))
}

pub fn holds(s: &State) -> Option<[Holds; 2]> {
    if !super::on() {
        return None;
    }
    let mut both = [Holds::default(), Holds::default()];
    let dialog = dialog(s);
    if let Some((title, structural)) = &dialog {
        for holds in &mut both {
            *holds = Holds { dialog: Some(title.clone()), exclusive: *structural, reason: title.clone(), defer_deletes: !structural, ..Holds::default() };
        }
        if *structural {
            return Some(both);
        }
    }
    let editor = match s.ui.view {
        View::Board => &mut both[0],
        View::Schematic => &mut both[1],
        _ => return Some(both),
    };
    let working = gesture_active(s);
    editor.defer_deletes |= working;
    editor.all_copper = working && matches!(s.tools.active, Some(Active::Route(_) | Active::Meander(_)));
    if working || dialog.is_some() {
        editor.items = s.selected.iter().copied().collect();
    }
    Some(both)
}

fn with_server<T>(s: &mut State, act: impl FnOnce(&mut ApiServer, &mut kelvin_engine::core::Engine) -> T) -> Option<T> {
    let engine = s.engine.as_mut()?;
    let server = s.api.as_mut()?.servers.get_mut(&project_key(engine))?;
    Some(act(server, engine))
}

pub(super) fn apply_waiting(s: &mut State) -> bool {
    let holds = holds(s);
    let applied = with_server(s, |server, engine| {
        server.set_holds(holds);
        server.has_waiting() && server.process_deferred_with(engine)
    });
    let applied = applied.unwrap_or(false);
    let unseen = with_server(s, |server, _| server.take_unseen()).unwrap_or(false);
    if unseen {
        show_both(s);
    }
    if applied {
        s.show_layers();
        s.rebuild_sheet();
    }
    applied || unseen
}

fn choose(s: &mut State, choice: CollisionChoice) {
    if let Some(Err(why)) = with_server(s, |server, engine| server.resolve_collision_with(engine, choice)) {
        s.say(Kind::Refusal { near: None }, "Take agent's", why);
    }
    s.show_layers();
    s.rebuild_sheet();
}

fn server(s: &State) -> Option<&ApiServer> {
    s.api.as_ref().filter(|_| super::on())?.servers.get(&project_key(s.engine.as_ref()?))
}

fn both_boxes(s: &State, beside: &Beside) -> [(V2, V2); 2] {
    let (lo, hi) = (beside.mine.origin(), beside.mine.end());
    let shown = |by: V2| {
        let (a, b) = (on_side(s, View::Board, lo + by), on_side(s, View::Board, hi + by));
        (V2::new(a.x.min(b.x), a.y), V2::new(a.x.max(b.x), b.y))
    };
    [shown(V2::new(0, 0)), shown(beside.shift)]
}

fn show_both(s: &mut State) {
    let boxes = server(s).and_then(ApiServer::shown_beside).map(|beside| both_boxes(s, beside));
    if let Some([mine, theirs]) = boxes {
        let (lo, hi) = crate::shell::sheets::join(mine, theirs);
        s.frame_for_the_host(View::Board, lo, hi);
    }
}

pub fn both_versions(s: &State) -> Option<El> {
    let beside = server(s).filter(|_| s.ui.view == View::Board)?.shown_beside()?;
    let boxes = both_boxes(s, beside);
    let corners = |(lo, hi): (V2, V2)| [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].map(|at| screen(s, at));
    let [mine, theirs] = boxes.map(corners);
    let middle = |points: &[[f32; 2]; 4]| [(points[0][0] + points[2][0]) / 2.0, (points[0][1] + points[2][1]) / 2.0];
    let color = srgb([0.61, 0.45, 1.0]);
    let shape = dashed(Shape::new(), &mine, true, 1.5, s.theme.c.ink_muted);
    let shape = arrow(dashed(shape, &theirs, true, 2.0, color), middle(&mine), middle(&theirs), 2.0, color);
    let label = text(beside.label.clone()).font(ty::LABEL_STRONG).color(color).pin(Some(theirs[0][0].min(theirs[1][0])), Some(theirs[0][1].min(theirs[2][1]) - 20.0), None, None);
    Some(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(canvas(shape).key("both-versions").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))).child(label))
}

pub fn collision_bar(s: &State) -> Option<El> {
    let question = server(s)?.collision()?;
    let answer = |key: &'static str, label: &str, choice: CollisionChoice| button(&s.theme.kit, key, label, Weight::Secondary).on_press(move |s: &mut State| choose(s, choice));
    let bar = row()
        .key("agent-collision")
        .gap(8.0)
        .px(12.0)
        .py(6.0)
        .items_center()
        .child(text(question).font(ty::LABEL_STRONG).color(s.theme.c.ink).role("status"))
        .child(answer("collision-keep", "Keep yours", CollisionChoice::CcKeepMine))
        .child(answer("collision-take", "Take agent's", CollisionChoice::CcTakeAgents))
        .child(answer("collision-both", "See both", CollisionChoice::CcSeeBoth));
    Some(col().pin(Some(0.0), Some(56.0), Some(0.0), None).items_center().child(surface(&s.theme.c).child(bar)))
}
