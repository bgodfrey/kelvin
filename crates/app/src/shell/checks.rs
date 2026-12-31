use crate::shell::feedback::Kind;
mod after_edit;
mod fit;
pub(in crate::shell) mod edit;
pub(crate) mod inspect;
pub(in crate::shell) mod datasheets;
pub(in crate::shell) mod datasheets_scene;
mod detail;
mod host;
pub(in crate::shell) mod library;
mod list;
mod measure;
mod panel;
pub(super) mod price_cliffs;
mod run;
pub(in crate::shell) mod signals;
pub(in crate::shell) mod old_files;

pub use edit::{CheckPick, pick};
pub use host::Found;
pub use measure::measurement_tag;
pub use panel::{PANEL_MIN_W, PANEL_W, overlay, right_panel};
pub use run::{Checker, Checks, Row, Section, erc_scene_finish, seed_erc_error};
use inspect::Block;

use rune::{Color, Cursor, Drag, El, Key, Phase, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::keymap::Action;
use super::model::Severity;
use super::State;
use crate::theme::{Colors, kit, motion, radius, space, step, text as ty};

pub fn row_key(id: u32) -> String {
    format!("violation{id}")
}

pub fn severity_mark(severity: Severity, c: &Colors) -> El {
    match severity {
        Severity::Error => el().size(8.0, 8.0).radius(radius::FULL).fill(c.error),
        Severity::Warning => el().size(7.0, 7.0).radius(radius::MARK).fill(c.warning).rotate(std::f32::consts::FRAC_PI_4),
        Severity::Exclusion => el().size(8.0, 8.0).radius(radius::FULL).border(1.25, c.ink_muted),
    }
}

pub(super) fn panel_kit(c: &Colors) -> Kit {
    let mut k = kit(c);
    k.ty.ui = ty::LABEL;
    k.ty.ui_medium = ty::LABEL_STRONG;
    k.ty.ui_compact = ty::LABEL;
    k
}

pub(crate) fn follow(s: &mut State, target: &str) {
    match target {
        "CUSTOM_RULES" => s.run(Action::DrcRuleEditor),
        "DRC" => s.run(Action::RunDrc),
        _ if target.starts_with("OPEN:") || target.starts_with("OLDFILES:") => super::old_files::follow(s, target),
        "" => {}
        _ => s.say(Kind::Info, "Footprint libraries", "The library tables are the files fp-lib-table of the project and of the user settings. Open the library tables in the project manager to edit them."),
    }
}

pub(crate) fn report_block(block: &Block, k: &Kit, c: &Colors) -> El {
    match block {
        Block::Heading(title) => text(title.clone()).font(ty::LABEL_STRONG).color(c.ink).wrap(),
        Block::Item(item) => row().gap(6.0).pl(4.0).child(el().size(4.0, 4.0).mt(6.0).radius(radius::FULL).fill(c.ink_muted)).child(text(item.replace('_', "_\u{200b}")).font(ty::LABEL).color(c.ink_muted).wrap().shrink()),
        Block::Text(line) => text(line.clone()).font(ty::LABEL).color(c.ink).wrap_anywhere(),
        Block::Link { before, label, target } => {
            if let Some((name, state)) = label.split_once('|') {
                return super::old_files::project_row(c, name, state, target);
            }
            let target = target.clone();
            let link = Button::new(label.clone()).variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(move |s: &mut State| follow(s, &target)).build(k);
            col().child(text(before.clone()).font(ty::LABEL).color(c.ink).wrap()).child(row().child(link))
        }
        Block::Gap => el().h(4.0),
    }
}

fn report_chip(key: String, label: &str, on: bool, c: &Colors, pick: impl Fn(&mut State) + 'static) -> El {
    row().key(key)
        .h(24.0)
        .px(8.0)
        .items_center()
        .radius(radius::TIP)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("tab")
        .checked(on)
        .label(label.to_owned())
        .focusable(true)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            pick(s);
        })
        .child(text(label.to_owned()).font(ty::LABEL).color(if on { c.ink } else { c.ink_muted }))
}

fn visual_diff(report: &inspect::Inspection, c: &Colors) -> Option<(El, El)> {
    use inspect::Shown;
    let visual = report.visual.as_ref()?;
    let canvas = el()
        .key("checks-visual")
        .w(inspect::VISUAL_W)
        .h(inspect::VISUAL_H)
        .radius(radius::ROW)
        .fill(c.well)
        .clip_rounded(radius::ROW)
        .children(visual.drawn.then(|| rune::effect(kelvin_app::canvas::CANVAS_MARK + super::PREVIEW as u32).w_full().h_full()));
    let caption = visual.caption();
    let caption_line = row()
        .key("checks-visual-caption")
        .child(text(&caption).font(ty::LABEL).color(c.ink_muted).shrink().truncate().help_when_truncated(caption));
    let caption_line = match &visual.subject {
        inspect::VisualSubject::Footprint { .. } => col()
            .gap(2.0)
            .child(row().gap(space::BUTTON_GAP).items_center()
                .child(row().gap(space::BUTTON_GAP).items_center().child(el().size(space::ROW_PAD, space::ROW_PAD).radius(radius::FULL).fill(c.error)).child(text("Board").font(ty::LABEL).color(c.ink)))
                .child(row().gap(space::BUTTON_GAP).items_center().child(el().size(space::ROW_PAD, space::ROW_PAD).radius(radius::FULL).fill(c.accent)).child(text("Library").font(ty::LABEL).color(c.ink))))
            .child(caption_line),
        inspect::VisualSubject::Symbol { .. } => caption_line,
    };
    let chips = [(Shown::Schematic, visual.first_label()), (Shown::Both, "Both"), (Shown::Library, "Library")].map(|(shown, label)| {
        report_chip(format!("checks-visual-{label}"), label, visual.is_shown(shown), c, move |s: &mut State| s.set_visual_shown(shown))
    });
    let slider = (matches!(visual.subject, inspect::VisualSubject::Footprint { .. }) && visual.is_shown(Shown::Both)).then(|| blend_slider(visual.blend, c));
    Some((canvas, col().gap(6.0).child(caption_line).children(slider).child(row().gap(2.0).role("tablist").label("Show").children(chips))))
}

fn blend_slider(blend: u8, c: &Colors) -> El {
    const TRACK_H: f32 = 4.0;
    const KNOB: f32 = 10.0;
    const STEP: u8 = 5;
    let track = row()
        .key("checks-visual-blend")
        .items_center()
        .grow(1.0)
        .h(space::ROW_H)
        .cursor(Cursor::Grab)
        .role("slider")
        .label(format!("Blend board into library: {blend}%"))
        .help(format!("Blend the board footprint into the library footprint: {blend}%"))
        .focusable(true)
        .preserve_focus_on_press(true)
        .on_key(move |s: &mut State, event: &rune::KeyEvent, _| {
            if event.mods.cmd || event.mods.ctrl || event.mods.alt {
                return false;
            }
            let next = match event.key {
                Key::Left => blend.saturating_sub(STEP),
                Key::Right => blend.saturating_add(STEP).min(100),
                _ => return false,
            };
            s.set_visual_blend(next);
            true
        })
        .on_drag(|s: &mut State, d: &mut Drag, _| {
            if d.phase == Phase::Up && d.cancelled() {
                return;
            }
            s.set_visual_blend(((d.x / d.w).clamp(0.0, 1.0) * 100.0).round() as u8);
        })
        .child(el().grow(f32::from(blend)).h(TRACK_H).radius(radius::MARK).fill(c.ink_muted))
        .child(el().size(KNOB, KNOB).radius(KNOB / 2.0).fill(c.ink))
        .child(el().grow(f32::from(100 - blend)).h(TRACK_H).radius(radius::MARK).fill(c.ink.alpha(0.1)));
    row()
        .gap(crate::theme::step::S1H)
        .items_center()
        .child(track)
        .child(text(format!("{blend}%")).key("checks-visual-blend-value").font(ty::FIGURE).color(c.ink))
}

pub(super) fn inspection(s: &State, k: &Kit, c: &Colors) -> Option<El> {
    let report = s.checks.inspection.as_ref()?;
    let page = report.shown()?;
    let back = Button::new("Back")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .help("Back to the findings")
        .on_press(|s: &mut State| s.checks.inspection = None)
        .build(k)
        .key("checks-inspection-close");
    let pages = (report.pages.len() > 1).then(|| {
        row().flex_wrap().gap(2.0).role("tablist").children(report.pages.iter().enumerate().map(|(i, page)| {
            report_chip(format!("checks-inspection-page-{i}"), &page.title, i == report.page, c, move |s: &mut State| {
                if let Some(report) = s.checks.inspection.as_mut() {
                    report.page = i;
                    report.layer = 0;
                }
            })
        }))
    });
    let layers = (!page.layers.is_empty()).then(|| {
        row().flex_wrap().gap(2.0).role("tablist").label("Layer").children(page.layers.iter().enumerate().map(|(i, (name, _))| {
            report_chip(format!("checks-inspection-layer-{i}"), name, i == report.layer, c, move |s: &mut State| {
                if let Some(report) = s.checks.inspection.as_mut() {
                    report.layer = i;
                }
            })
        }))
    });
    let answer = report.answer();
    let answer = (!answer.is_empty()).then(|| col().key("checks-inspection-answer").gap(2.0).children(answer.into_iter().map(|line| text(line).font(ty::LABEL_STRONG).color(c.ink).wrap())));
    let visual = (page.title == "Visual").then(|| visual_diff(report, c)).flatten();
    let trace = visual.is_none().then(|| col().key("checks-inspection-trace").gap(2.0).children(page.shown(report.layer).iter().map(|block| report_block(block, k, c))));
    let verdict = report
        .visual
        .as_ref()
        .and_then(|_| report.compare_verdict())
        .map(|line| text(line).key("checks-inspection-verdict").font(ty::BODY_STRONG).color(c.ink).wrap());
    let (canvas, controls) = visual.map_or((None, None), |(canvas, controls)| (Some(canvas), Some(controls)));
    let details = col()
        .key("checks-inspection")
        .gap(step::S3)
        .on_key(|s: &mut State, ev: &rune::KeyEvent, _| {
            let back = ev.key == Key::Escape && s.checks.inspection.is_some();
            if back {
                s.checks.inspection = None;
            }
            back
        })
        .child(row().gap(step::S2).items_center().child(back).child(text(&report.title).font(ty::BODY_STRONG).color(c.ink).wrap().shrink().min_w(0.0)))
        .children(verdict)
        .children(canvas.map(|canvas| row().justify_center().child(canvas)))
        .children(pages)
        .children(layers)
        .children(answer)
        .children(controls)
        .children(trace);
    Some(details.transition(motion::fade(motion::FAST, motion::FAST_EXIT)))
}

pub fn scene(s: &mut State, name: &str) {
    match name {
        "not-run" => {
            s.show_checker(Checker::Design);
            s.ui.checks_open = true;
        }
        "sheet" => {
            s.set_view(super::View::Schematic);
            s.run(Action::RunErc);
        }
        "filtered" => {
            remove_power_flags(s);
            s.run(Action::RunErc);
            s.toggle_severity(kelvin_engine::jobs::RPT_SEVERITY_ERROR);
            s.toggle_severity(kelvin_engine::jobs::RPT_SEVERITY_WARNING);
        }
        "parity" => {
            s.set_view(super::View::Board);
            s.checks.test_footprints = true;
            s.run(Action::RunDrc);
            s.show_page(Section::Parity);
        }
        "ignored" => {
            s.run(Action::RunErc);
            s.show_page(Section::Ignored);
        }
        "detail" | "comment" | "excluded" | "menu" => marked(s, name),
        "power-flag-menu" => power_flag(s, false),
        "power-flag-added" => power_flag(s, true),
        name if name.starts_with("inspect-") => inspected(s, name),
        "drc-path" => {
            if let Ok(opened) = super::open::open(std::path::Path::new(hole_clearance_board_path()), s.look(), None) {
                s.install(opened);
            }
            s.set_view(super::View::Board);
            s.run(Action::RunDrc);
            s.wait_for_check();
            let paths = |s: &State, apart: bool| s.checks.drc.as_ref().and_then(|f| f.markers.markers.iter().position(|m| m.drawn() && m.path.is_some_and(|(a, b)| (a != b) == apart)));
            if let Some(index) = paths(s, true).or_else(|| paths(s, false)) {
                let Some(id) = s.checks.id_at(Checker::Design, index) else { return };
                s.travel_to_violation(id);
                let at = s.doc.violations.iter().find(|v| v.id == id).map(|v| v.at);
                if let Some(at) = at {
                    let reach = kelvin_engine::geom::V2::new(PATH_REACH_NM, PATH_REACH_NM);
                    s.probe_to(at - reach, at + reach, false);
                }
            }
        }
        "refill" => {
            s.set_view(super::View::Board);
            s.checks.refill_zones = true;
            s.run(Action::RunDrc);
            s.wait_for_check();
            s.checks.more_open = true;
        }
        "drc" => {
            s.set_view(super::View::Board);
            break_traces(s);
            s.run(Action::RunDrc);
            s.wait_for_check();
            s.ui.selected_violation = s.doc.violations.first().map(|v| v.id);
        }
        "stale" => {
            s.set_view(super::View::Board);
            s.run(Action::RunDrc);
            s.wait_for_check();
            s.run_command("zone.unfill", serde_json::json!({}));
        }
        "problem" => {
            s.set_view(super::View::Board);
            s.run(Action::RunDrc);
            s.wait_for_check();
            s.checks.problem = Some(run::Problem {
                checker: Checker::Design,
                text: "DRC incomplete: the custom rules file could not be read (line 12: expected a layer name). The other tests ran.".to_owned(),
                rules: true,
            });
        }
        "drc-selected" => {
            s.set_view(super::View::Board);
            break_traces(s);
            s.run(Action::RunDrc);
            s.wait_for_check();
            let footprint = s.engine.as_ref().and_then(|engine| engine.design().pcb().footprints.first().map(|fp| fp.uuid));
            if let Some(id) = footprint {
                s.set_selection(std::iter::once(id).collect());
            }
        }
        _ => {}
    }
    if let Some(finished) = &mut s.checks.drc {
        finished.seconds = 0.0;
    }
    if let Some(finished) = &mut s.checks.erc {
        finished.seconds = 0.0;
    }
}

fn hole_clearance_board_path() -> &'static str {
    crate::test_ref::corpus("kicad/qa/data/pcbnew/issue24355/issue24355.kicad_pro")
}
const PATH_REACH_NM: i32 = 400_000;

fn rival_tracks(s: &State) -> Option<(kelvin_engine::kiid::Kiid, kelvin_engine::kiid::Kiid)> {
    use kelvin_engine::pcb::track::BoardTrack;
    let engine = s.engine.as_ref()?;
    let tracks: Vec<_> = engine.design().pcb().tracks.iter().filter_map(|t| if let BoardTrack::Track(t) = t { Some((t.uuid, t.net, t.layer)) } else { None }).collect();
    tracks.iter().find_map(|(a, net, layer)| tracks.iter().find(|(_, other, same)| other != net && same == layer).map(|(b, _, _)| (*a, *b)))
}

fn inspected(s: &mut State, name: &str) {
    if name == "inspect-symbol" {
        s.set_view(super::View::Schematic);
        let first = s.doc.components.iter().find_map(|c| c.symbols.first().map(|r| r.id));
        std::sync::Arc::make_mut(&mut s.selected).extend(first);
        s.diff_selected_symbol();
        return;
    }
    s.set_view(super::View::Board);
    match name {
        "inspect-violation" => {
            if let Ok(opened) = super::open::open(std::path::Path::new(hole_clearance_board_path()), s.look(), None) {
                s.install(opened);
            }
            s.run(Action::RunDrc);
            s.wait_for_check();
            let found = s.doc.violations.iter().map(|v| v.id).find(|id| {
                s.checks.subject(*id).and_then(|subject| inspect::kind_of(Checker::Design, subject.code)).is_some_and(|kind| kind.ends_with("Resolution"))
            });
            if let Some(id) = found {
                s.ui.selected_violation = Some(id);
                s.inspect_violation(id);
            }
        }
        "inspect-clearance" => {
            let rivals = rival_tracks(s);
            std::sync::Arc::make_mut(&mut s.selected).extend(rivals.into_iter().flat_map(|(a, b)| [a, b]));
            s.inspect_clearance();
        }
        "inspect-constraints" => {
            let rival = rival_tracks(s);
            std::sync::Arc::make_mut(&mut s.selected).extend(rival.map(|(a, _)| a));
            s.inspect_constraints();
        }
        "inspect-diff" => {
            let footprint = s.engine.as_ref().and_then(|engine| engine.design().pcb().footprints.first().map(|fp| fp.uuid));
            std::sync::Arc::make_mut(&mut s.selected).extend(footprint);
            s.diff_selected_footprint();
        }
        _ => s.inspect_clearance(),
    }
}

pub(super) fn break_traces(s: &mut State) {
    use kelvin_engine::pcb::track::BoardTrack;
    let Some(engine) = &s.engine else { return };
    let mut nets = std::collections::HashSet::new();
    let ids: Vec<_> = engine.design().pcb().tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(t) if nets.insert(t.net) => Some(t.uuid.to_string()),
        _ => None,
    }).take(4).collect();
    if !ids.is_empty() {
        s.run_command("item.delete", serde_json::json!({ "ids": ids }));
        s.ui.toasts.clear();
    }
}

pub(super) fn remove_power_flags(s: &mut State) {
    use kelvin_engine::sch::screen::SchItem;
    let Some(schematic) = s.schematic() else { return };
    let flags: Vec<_> = schematic.screens.iter().flat_map(|loaded| loaded.screen.items.iter()).filter_map(|item| match item {
        SchItem::Symbol(symbol) if symbol.lib_id.item_name == "PWR_FLAG" => Some(symbol.uuid.to_string()),
        _ => None,
    }).collect();
    if !flags.is_empty() {
        s.run_command("item.delete", serde_json::json!({ "ids": flags }));
        s.ui.toasts.clear();
    }
}

fn power_flag(s: &mut State, added: bool) {
    use kelvin_engine::sch::erc::item::ErcCode;
    s.set_view(super::View::Schematic);
    remove_power_flags(s);
    s.run(Action::RunErc);
    s.wait_for_check();
    let Some(index) = s.checks.erc.as_ref().and_then(|found| found.markers.markers.iter().position(|marker| marker.code == ErcCode::PowerpinNotDriven)) else { return };
    let Some(id) = s.checks.id_at(Checker::Electrical, index) else { return };
    s.travel_to_violation(id);
    if let Some(found) = &s.checks.erc {
        let at = found.markers.markers[index].position;
        s.canvases[super::SHEET].jump_to(([f64::from(at.x), f64::from(at.y)], 0.002));
    }
    if added {
        edit::pick_now(s, CheckPick::AddPowerFlag(id));
    } else {
        edit::marker_menu(s, id, [1136.0, 199.0, 1424.0, 199.0 + space::ROW_H]);
    }
}

pub(super) fn flag_direction(s: &mut State, dx: i32, dy: i32) {
    use kelvin_engine::core::Call;
    s.set_view(super::View::Schematic);
    let Some(document) = super::palette::form::sheet_of(s).0 else { return };
    let center = 38_100_000;
    let at = [center + dx * 3_810_000, center + dy * 3_810_000];
    let angle = if dx == 0 { 0 } else { 90 };
    let calls = [
        Call { command: "symbol.place".into(), args: serde_json::json!({ "document": document, "lib_id": "Device:R", "at": [center, center], "angle": angle, "annotate": true }) },
        Call { command: "symbol.add_power_flag".into(), args: serde_json::json!({ "document": document, "at": at }) },
    ];
    for call in calls {
        s.engine_call(call);
    }
    s.canvases[super::SHEET].jump_to(([f64::from(center) / 100.0; 2], 0.0024));
}

pub(super) fn silk_scene(s: &mut State, apply: bool) {
    use kelvin_engine::core::Call;
    use kelvin_engine::pcb::layer::F_SILKS;
    use kelvin_engine::pcb::text::FieldId;

    s.set_view(super::View::Board);
    let Some(board) = s.board() else { return };
    let Some(fp) = board.footprints.iter().find(|fp| {
        let text = &fp.field(FieldId::Reference).text;
        fp.pads.len() == 2 && text.base.visible && !text.locked && text.layer == F_SILKS
    }) else {
        return s.say(Kind::Refusal { near: None }, "No two-pad part", "Open a board with front silkscreen reference labels.");
    };
    let center = fp.pos;
    let reference = fp.reference().to_owned();
    let id = fp.field(FieldId::Reference).text.uuid.to_string();
    let pad = fp.pads[0].pos;
    let calls = [("Position X", pad.x), ("Position Y", pad.y)].map(|(property, value)| Call {
        command: "item.set".into(), args: serde_json::json!({ "id": id, "property": property, "value": value }),
    });
    for call in calls {
        s.engine_call(call);
    }
    if apply {
        let call = Call { command: "board.tidy_silkscreen".into(), args: serde_json::json!({ "refs": [reference], "apply": true }) };
        s.engine_call(call);
    }
    let canvas = &mut s.canvases[super::BOARD];
    canvas.jump_to(([f64::from(center.x), f64::from(center.y)], canvas.viewport()[0].max(1.0) / 30_000_000.0));
}

fn marked(s: &mut State, name: &str) {
    remove_power_flags(s);
    s.run(Action::RunErc);
    s.wait_for_check();
    let Some(id) = s.doc.violations.first().map(|v| v.id) else { return };
    s.ui.selected_violation = Some(id);
    match name {
        "comment" => edit::pick_now(s, CheckPick::Comment(id)),
        "excluded" => {
            s.toggle_severity(kelvin_engine::jobs::RPT_SEVERITY_EXCLUSION);
            edit::exclude(s, id, "Checked by hand on the bench");
        }
        "menu" => edit::marker_menu(s, id, [1136.0, 199.0, 1424.0, 199.0 + space::ROW_H]),
        _ => {}
    }
}
