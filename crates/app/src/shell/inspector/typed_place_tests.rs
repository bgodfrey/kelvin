use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use kelvin_engine::core::Call;
use kelvin_engine::core::pcb_point_drag::Dragged;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::track::{BoardTrack, Track};
use kelvin_engine::properties::Value;
use kelvin_engine::router::pns_kicad_iface::PreviewShape;
use kelvin_engine::sch::screen::SchItem;
use kelvin_render::{Emphasis, Scene};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, TextEdit, Tx, col};
use serde_json::json;

use super::{WIDTH, view};
use crate::shell::{BOARD, LayerId, SHEET, State};

const STEP: i32 = 20_000_000;
const NET_NAME_SLACK: i32 = 100_000;

fn poll(s: &mut State) {
    crate::shell::poll(s, 1.0, &mut Tx::default());
}

fn select(s: &mut State, id: Kiid) {
    s.set_selection(HashSet::from([id]));
    poll(s);
}

fn type_in(s: &mut State, text: &str) {
    s.ui.inspect.field = TextEdit::new(text);
    s.ui.inspect.field.focused = true;
    poll(s);
}

fn open(s: &mut State, name: &str) {
    s.begin_edit(name, &mut Tx::default());
    assert_eq!(s.ui.inspect.row.as_deref(), Some(name), "the row opens for editing");
}

fn millimetres(nm: i32) -> String {
    format!("{}mm", f64::from(nm) / 1e6)
}

fn history(s: &State) -> (u64, usize) {
    let engine = s.engine.as_ref().unwrap();
    (engine.revision(), engine.undo_depth())
}

fn pcb(s: &State) -> &Board {
    s.engine.as_ref().unwrap().design().pcb()
}

fn drawn(s: &mut State) -> (Vec<u64>, usize, usize) {
    let scene = &mut s.canvases[BOARD].scene;
    scene.settle();
    s.pcb.as_mut().unwrap().drawn_digest(scene)
}

fn box_of(s: &State, id: Kiid) -> (V2, V2) {
    s.pcb.as_ref().unwrap().bounds(&s.canvases[BOARD].scene, &HashSet::from([id])).unwrap()
}

fn hidden(s: &State, id: Kiid) -> bool {
    let pcb = s.pcb.as_ref().unwrap();
    pcb.painted(&id).iter().flat_map(|&item| pcb.handles(item)).all(|&handle| s.canvases[BOARD].scene.emphasis(handle) == Emphasis::Hidden)
}

fn track(s: &State, id: Kiid) -> Track {
    pcb(s).tracks.iter().find_map(|track| match track {
        BoardTrack::Track(track) if track.uuid == id => Some(track.clone()),
        _ => None,
    }).unwrap()
}

pub(super) fn a_typed_track_end_redraws_the_track_until_escape_or_enter() {
    let mut s = crate::test_ref::pic_board();
    let id = pcb(&s).tracks.iter().find_map(|track| match track {
        BoardTrack::Track(track) if track.mid.is_none() => Some(track.uuid),
        _ => None,
    }).unwrap();
    select(&mut s, id);
    let (base, before, was) = (drawn(&mut s), history(&s), track(&s, id));
    open(&mut s, "End Y");
    poll(&mut s);
    assert!(s.ui.inspect_place.tracks().is_empty() && !hidden(&s, id), "an untouched value leaves the picture alone");
    for to in [was.end.y + STEP, was.end.y + 2 * STEP] {
        type_in(&mut s, &millimetres(to));
        let [shown] = s.ui.inspect_place.tracks() else { panic!("one track is previewed at {to}") };
        assert_eq!(shown.shape, PreviewShape::Chain { points: vec![was.start, V2::new(was.end.x, to)], width: was.width });
        assert_eq!(shown.layer, was.layer);
        assert!(hidden(&s, id), "the old track is not drawn under the new one");
        assert_eq!((history(&s), track(&s, id).end), (before, was.end), "typing changes no design data");
    }
    type_in(&mut s, "not a number");
    assert!(s.ui.inspect_place.tracks().is_empty() && !hidden(&s, id), "a value that cannot be read shows the track where it is");
    type_in(&mut s, &millimetres(was.end.y + STEP));
    assert!(hidden(&s, id));
    s.cancel_edit(&mut Tx::default());
    poll(&mut s);
    assert!(s.ui.inspect_place.tracks().is_empty() && !hidden(&s, id), "Escape shows the track where it was");
    assert_eq!((drawn(&mut s), history(&s)), (base, before));
    open(&mut s, "End Y");
    type_in(&mut s, &millimetres(was.end.y + STEP));
    assert!(s.commit_edit(&mut Tx::default()));
    poll(&mut s);
    assert_eq!((track(&s, id).end, history(&s).1), (V2::new(was.end.x, was.end.y + STEP), before.1 + 1));
    assert!(s.ui.inspect_place.tracks().is_empty() && !hidden(&s, id), "the committed track is drawn by the board");
}

pub(super) fn each_key_typed_into_a_position_shows_in_the_frame_that_takes_it() {
    fn panel(s: &State, _: &mut Cx<State>) -> El {
        col().size(WIDTH, 900.0).children(s.doc.selection.as_ref().map(|selection| view(s, selection)))
    }
    let mut s = crate::test_ref::pic_board();
    let wakes = Arc::new(AtomicUsize::new(0));
    let counted = wakes.clone();
    s.waker = Some(Arc::new(move || { counted.fetch_add(1, Relaxed); }));
    let id = pcb(&s).tracks.iter().find_map(|track| match track {
        BoardTrack::Track(track) if track.mid.is_none() => Some(track.uuid),
        _ => None,
    }).unwrap();
    select(&mut s, id);
    let mut rt = Runtime::new(s, panel, (WIDTH, 900.0), Env::new(true, 1.0));
    rt.poll = Some(crate::shell::poll);
    rt.frame(1.0 / 60.0);
    rt.update(|s, tx| s.begin_edit("End Y", tx));
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    let end = |rt: &Runtime<State>| rt.state.ui.inspect_place.tracks().first().map(|shown| match &shown.shape {
        PreviewShape::Chain { points, .. } => points[1].y,
        other => panic!("{other:?}"),
    });
    let press = |rt: &mut Runtime<State>, key: Key| {
        rt.key(KeyEvent { key, mods: Mods::default() });
        rt.frame(1.0 / 60.0);
    };
    for (key, text, to) in [("1", "1", 1_000_000), ("2", "12", 12_000_000), ("1", "121", 121_000_000), (".", "121.", 121_000_000), ("5", "121.5", 121_500_000)] {
        press(&mut rt, Key::Text(key.into()));
        assert_eq!((rt.state.ui.inspect.field.text.as_str(), end(&rt)), (text, Some(to)), "typing {key}");
    }
    press(&mut rt, Key::Backspace);
    press(&mut rt, Key::Backspace);
    assert_eq!((rt.state.ui.inspect.field.text.as_str(), end(&rt)), ("121", Some(121_000_000)), "Backspace");
    press(&mut rt, Key::Up);
    let stepped = super::value::parse(kelvin_engine::properties::find_for(&rt.state.picked(&[id])[0].cx(), &rt.state.picked(&[id])[0].item, "End Y").unwrap().prop, &rt.state.ui.inspect.field.text, rt.state.doc_kind()).unwrap();
    assert!(stepped != Value::Int(121_000_000) && end(&rt).map(Value::Int) == Some(stepped), "the Up key");
    let shown = end(&rt);
    rt.state.emphasize();
    assert_eq!(end(&rt), shown, "the pointer over another item leaves the preview up");
    let before = wakes.load(Relaxed);
    rt.state.flip_board();
    assert!(end(&rt) == shown || wakes.load(Relaxed) > before, "a preview taken down asks for the frame that puts it back");
    press(&mut rt, Key::Escape);
    assert!(end(&rt).is_none() && !hidden(&rt.state, id), "Escape");
}

pub(super) fn a_typed_position_moves_the_drawn_item_to_where_enter_puts_it() {
    let mut s = crate::test_ref::pic_board();
    let (footprint, pad) = pcb(&s).footprints.iter().find(|footprint| footprint.pads.len() > 1).map(|footprint| (footprint.uuid, (footprint.pads[1].uuid, footprint.pads[1].pos))).unwrap();
    let at = pcb(&s).footprints.iter().find(|other| other.uuid == footprint).unwrap().pos;
    let via = pcb(&s).tracks.iter().find_map(|track| match track {
        BoardTrack::Via(via) => Some((via.uuid, via.pos)),
        BoardTrack::Track(_) => None,
    });
    let text = pcb(&s).drawings.iter().find_map(|drawing| match drawing {
        kelvin_engine::pcb::item::Drawing::Text(text) => Some((text.uuid, text.base.pos)),
        _ => None,
    });
    let mut cases = vec![(footprint, footprint, at), (pad.0, footprint, pad.1)];
    cases.extend(via.into_iter().chain(text).map(|(id, at)| (id, id, at)));
    for flipped in [false, true] {
        if flipped {
            s.flip_board();
            assert!(s.shown_appearance().flipped);
        }
        for &(id, moved, at) in &cases {
            select(&mut s, id);
            let (base, before, was) = (drawn(&mut s), history(&s), box_of(&s, moved));
            open(&mut s, "Position X");
            type_in(&mut s, &millimetres(at.x + 2 * STEP));
            type_in(&mut s, &millimetres(at.x + STEP));
            let shown = box_of(&s, moved);
            assert_ne!(shown, was, "{id} moves while its position is typed");
            assert_eq!(history(&s), before);
            s.cancel_edit(&mut Tx::default());
            poll(&mut s);
            assert_eq!((box_of(&s, moved), drawn(&mut s)), (was, base), "Escape puts {id} back");
            open(&mut s, "Position X");
            type_in(&mut s, &millimetres(at.x + STEP));
            assert!(s.commit_edit(&mut Tx::default()));
            poll(&mut s);
            let put = box_of(&s, moved);
            let gaps = [put.0.x - shown.0.x, put.0.y - shown.0.y, put.1.x - shown.1.x, put.1.y - shown.1.y];
            assert!(gaps.iter().all(|gap| gap.abs() < NET_NAME_SLACK), "Enter puts {id} where the preview showed it: {put:?}, {shown:?}");
            s.history(false);
            poll(&mut s);
        }
    }
}

pub(super) fn a_typed_shape_point_draws_the_shape_that_enter_writes() {
    let mut s = crate::test_ref::pic_board();
    for (command, args, rows) in [
        ("board.add_line", json!({ "start": [60_000_000, 60_000_000], "end": [70_000_000, 61_000_000] }), ["Start X", "End Y"]),
        ("board.add_rectangle", json!({ "start": [60_000_000, 60_000_000], "end": [70_000_000, 66_000_000] }), ["Start X", "End Y"]),
        ("board.add_circle", json!({ "center": [60_000_000, 60_000_000], "point": [63_000_000, 60_000_000] }), ["Center X", "Center Y"]),
    ] {
        let mut args = args;
        args["layer"] = json!("F.SilkS");
        s.engine_apply(Call { command: command.into(), args }).unwrap();
        let id = s.last_added[0];
        for row in rows {
            select(&mut s, id);
            let (base, before) = (drawn(&mut s), history(&s));
            open(&mut s, row);
            if row.starts_with("Center") {
                type_in(&mut s, "-2147mm");
                assert!(s.ui.inspect_place.shapes().is_empty());
                assert_eq!(drawn(&mut s), base);
                assert_eq!(history(&s), before);
            }
            type_in(&mut s, "75mm");
            let [shown] = s.ui.inspect_place.shapes() else { panic!("{command} {row}: one shape is previewed") };
            let shown = format!("{shown:?}");
            assert!(hidden(&s, id) && history(&s) == before, "{command} {row}");
            s.cancel_edit(&mut Tx::default());
            poll(&mut s);
            assert!(s.ui.inspect_place.shapes().is_empty() && drawn(&mut s) == base, "{command} {row}: Escape");
            open(&mut s, row);
            type_in(&mut s, "75mm");
            assert!(s.commit_edit(&mut Tx::default()));
            poll(&mut s);
            assert_eq!(shown, format!("{:?}", Dragged::grab(s.engine.as_ref().unwrap().design(), id).unwrap()), "{command} {row}: Enter");
        }
    }
}

pub(super) fn a_typed_sheet_position_moves_the_drawn_item_and_escape_puts_it_back() {
    let mut s = crate::test_ref::pic_schematic();
    let items = |s: &State| s.sheets.as_ref().unwrap().screen(s.engine.as_ref().unwrap().design().schematic()).items.clone();
    let symbol = items(&s).iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if !symbol.prefix.starts_with('#') => Some(symbol.uuid),
        _ => None,
    }).unwrap();
    let wire = items(&s).iter().find_map(|item| match item {
        SchItem::Line(line) if line.start.y == line.end.y => Some(line.uuid),
        _ => None,
    }).unwrap();
    let looks = |s: &State| {
        let scene = &s.canvases[SHEET].scene;
        s.sheets.as_ref().unwrap().items.iter().flat_map(|item| item.handles.iter().map(|&handle| scene.emphasis(handle))).collect::<Vec<_>>()
    };
    let visible = |s: &State, (lo, hi): (V2, V2)| {
        let scene = &s.canvases[SHEET].scene;
        let at = V2::new((lo.x + hi.x) / 2, (lo.y + hi.y) / 2);
        scene.hit_test(at, (hi.x - lo.x).max(hi.y - lo.y) / 2).into_iter().any(|(handle, _)| !matches!(scene.emphasis(handle), Emphasis::Hidden) && scene.bounds(handle).is_some_and(|(a, b)| a.x >= lo.x && b.x <= hi.x && a.y >= lo.y && b.y <= hi.y))
    };
    for (id, row, far) in [(symbol, "Position Y", "900mm"), (wire, "End Y", "900mm")] {
        select(&mut s, id);
        let (before, was, look) = (history(&s), items(&s), looks(&s));
        let (lo, hi) = s.sheets.as_ref().unwrap().bounds(&s.canvases[SHEET].scene, &HashSet::from([id])).unwrap();
        let target = (V2::new(lo.x - 500_000, 8_000_000), V2::new(hi.x + 500_000, 10_000_000));
        let target = if row == "End Y" { (V2::new(target.0.x, lo.y - 500_000), target.1) } else { target };
        let old = (V2::new(lo.x - 10, lo.y - 10), V2::new(hi.x + 10, hi.y + 10));
        let reaches = |s: &State| {
            let scene = &s.canvases[SHEET].scene;
            scene.hit_test(V2::new((lo.x + hi.x) / 2, 9_000_000), hi.x - lo.x + 500_000).into_iter().any(|(handle, _)| scene.emphasis(handle) != Emphasis::Hidden)
        };
        assert!(visible(&s, old) && !reaches(&s), "{row}: {target:?} is empty before the edit");
        open(&mut s, row);
        type_in(&mut s, "800mm");
        type_in(&mut s, far);
        assert!(reaches(&s), "{row}: the item is drawn where the value puts it");
        assert!(history(&s) == before && items(&s) == was, "{row}: typing changes no design data");
        s.cancel_edit(&mut Tx::default());
        poll(&mut s);
        assert!(!reaches(&s) && visible(&s, old), "{row}: Escape draws the item where it was");
        assert!(looks(&s) == look && history(&s) == before, "{row}: Escape leaves no trace");
        open(&mut s, row);
        s.canvases[SHEET].scene = Scene::new([0.0; 3]);
        type_in(&mut s, far);
        assert!(reaches(&s), "{row}: the preview on a sheet painted anew");
        s.cancel_edit(&mut Tx::default());
        poll(&mut s);
        assert!(!reaches(&s) && visible(&s, old), "{row}: Escape on a sheet painted anew");
        open(&mut s, row);
        type_in(&mut s, far);
        assert!(s.commit_edit(&mut Tx::default()));
        poll(&mut s);
        assert!(reaches(&s) && history(&s).1 == before.1 + 1, "{row}: Enter");
    }
}

pub(super) fn a_board_edit_while_a_position_is_typed_keeps_the_preview_and_escape_still_restores_the_item() {
    for in_background in [false, true] {
        let mut s = crate::shell::board_rebuild_tests::board(in_background);
        let (id, at, other) = (pcb(&s).footprints[0].uuid, pcb(&s).footprints[0].pos, pcb(&s).footprints[1].uuid);
        select(&mut s, id);
        let was = box_of(&s, id);
        open(&mut s, "Position X");
        type_in(&mut s, &millimetres(at.x + STEP));
        let shown = box_of(&s, id);
        assert_ne!(shown, was);
        for _ in 0..2 {
            s.engine_apply(Call { command: "board_item.rotate".into(), args: json!({ "ids": [other.to_string()] }) }).unwrap();
            poll(&mut s);
            s.finish_board_rebuild();
            poll(&mut s);
            assert_eq!(box_of(&s, id), shown, "the preview stands on the rebuilt board");
        }
        s.cancel_edit(&mut Tx::default());
        poll(&mut s);
        assert_eq!(box_of(&s, id), was, "Escape restores the item on the rebuilt board");
    }
}

pub(super) fn a_look_change_while_a_position_is_typed_draws_what_the_same_change_before_typing_draws() {
    let changes: [(&str, fn(&mut State)); 6] = [
        ("hide a layer", |s| {
            s.doc.layers.iter_mut().find(|row| row.id == LayerId::F_SILKS).unwrap().visible ^= true;
            s.show_layers();
        }),
        ("hide references", |s| {
            s.appearance.set_visible(kelvin_engine::settings::layer_ids::LAYER_FP_REFERENCES, false);
            s.show_appearance();
        }),
        ("outline graphics", |s| {
            s.ui.pcbnew.pcb_display_graphics_fill ^= true;
            s.apply_board_display();
        }),
        ("color nets", State::cycle_net_color_mode),
        ("flip", State::flip_board),
        ("select again", |s| {
            let selected = s.selected.clone();
            s.set_selection(HashSet::new());
            s.set_selection(HashSet::clone(&selected));
        }),
    ];
    for in_background in [false, true] {
        let [mut typed_first, mut changed_first] = [(); 2].map(|()| crate::shell::board_rebuild_tests::board(in_background));
        let footprint = &pcb(&typed_first).footprints[0];
        let line = pcb(&typed_first).tracks.iter().find_map(|track| match track {
            BoardTrack::Track(track) if track.mid.is_none() => Some((track.uuid, track.end.y)),
            _ => None,
        }).unwrap();
        for (id, row, at) in [(footprint.uuid, "Position X", footprint.pos.x), (line.0, "End Y", line.1)] {
            for (name, change) in changes {
                for escape_at_once in [false, true] {
                    let what = format!("{name}, {row}, background {in_background}, escape at once {escape_at_once}");
                    for s in [&mut typed_first, &mut changed_first] {
                        select(s, id);
                    }
                    open(&mut typed_first, row);
                    type_in(&mut typed_first, &millimetres(at + STEP));
                    change(&mut typed_first);
                    change(&mut changed_first);
                    changed_first.finish_board_rebuild();
                    poll(&mut changed_first);
                    if !escape_at_once {
                        typed_first.finish_board_rebuild();
                        poll(&mut typed_first);
                    }
                    if !escape_at_once && typed_first.ui.inspect.row.is_some() {
                        open(&mut changed_first, row);
                        type_in(&mut changed_first, &millimetres(at + STEP));
                        assert!(drawn(&mut typed_first) == drawn(&mut changed_first), "{what}: the preview");
                        changed_first.cancel_edit(&mut Tx::default());
                        poll(&mut changed_first);
                    }
                    typed_first.cancel_edit(&mut Tx::default());
                    poll(&mut typed_first);
                    typed_first.finish_board_rebuild();
                    poll(&mut typed_first);
                    assert!(drawn(&mut typed_first) == drawn(&mut changed_first), "{what}: after Escape");
                }
            }
        }
    }
}

pub(super) fn a_typed_position_that_cannot_be_shown_leaves_the_picture_alone() {
    let mut s = crate::test_ref::pic_board();
    let (footprint, text) = pcb(&s).footprints.iter().find_map(|footprint| footprint.drawings.iter().find_map(|drawing| match drawing {
        kelvin_engine::pcb::item::Drawing::Text(text) => Some((footprint.uuid, text.uuid)),
        _ => None,
    })).unwrap();
    let pad = pcb(&s).footprints.iter().find(|other| other.uuid == footprint).unwrap().pads[0].uuid;
    for (ids, text) in [(vec![footprint, text], "90mm"), (vec![footprint, pad], "90mm"), (vec![pad, text], "90mm"), (vec![footprint], "2147mm"), (vec![footprint], "-2147mm")] {
        s.set_selection(ids.into_iter().collect());
        poll(&mut s);
        let base = drawn(&mut s);
        open(&mut s, "Position X");
        type_in(&mut s, text);
        assert!(drawn(&mut s) == base, "{text}: nothing moves");
        s.cancel_edit(&mut Tx::default());
        poll(&mut s);
        assert!(drawn(&mut s) == base, "{text}: Escape");
    }
}

pub(super) fn a_typed_pad_position_moves_the_pad_in_the_footprint_editor() {
    let mut s = crate::shell::test_support::opened(crate::test_ref::pic_project());
    crate::shell::scene_table::open_footprint(&mut s, "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm");
    let pads = |s: &State| s.footprint_editor.board.as_ref().unwrap().footprints[0].pads.iter().map(|pad| (pad.uuid, pad.pos)).collect::<Vec<_>>();
    let pad_box = |s: &State, id: Kiid| s.footprint_editor.pcb.as_ref().unwrap().bounds(&s.canvases[crate::shell::FOOTPRINT].scene, &HashSet::from([id])).unwrap();
    let [(id, at), (other, _), ..] = pads(&s)[..] else { panic!("the footprint has pads") };
    select(&mut s, id);
    let (was, beside) = (pad_box(&s, id), pad_box(&s, other));
    open(&mut s, "Position X");
    type_in(&mut s, &millimetres(at.x + STEP));
    let shown = pad_box(&s, id);
    assert_eq!((shown.0.x, shown.1.x), (was.0.x + STEP, was.1.x + STEP));
    assert_eq!(pad_box(&s, other), beside, "the other pads stay");
    let changes: [(&str, fn(&mut State)); 4] = [
        ("hide a layer", |s| {
            s.footprint_editor.layers.iter_mut().find(|row| row.id == LayerId::F_CU).unwrap().visible ^= true;
            s.redraw_layers();
        }),
        ("hide pads", |s| {
            let shown = s.footprint_editor.appearance.visible(kelvin_engine::settings::layer_ids::LAYER_PADS);
            s.footprint_editor.appearance.set_visible(kelvin_engine::settings::layer_ids::LAYER_PADS, !shown);
            s.show_shown_appearance();
        }),
        ("outline pads", |s| {
            s.ui.footprint_editor.pcb_display_pad_fill ^= true;
            s.apply_board_display();
        }),
        ("flip", State::flip_shown),
    ];
    for (name, change) in changes {
        for _ in 0..2 {
            change(&mut s);
            poll(&mut s);
        }
        assert_eq!(pad_box(&s, id), shown, "{name}: the preview stands");
    }
    s.cancel_edit(&mut Tx::default());
    poll(&mut s);
    assert_eq!(pad_box(&s, id), was);
    open(&mut s, "Position X");
    type_in(&mut s, &millimetres(at.x + STEP));
    assert!(s.commit_edit(&mut Tx::default()));
    poll(&mut s);
    assert_eq!(pad_box(&s, id), shown);
}
