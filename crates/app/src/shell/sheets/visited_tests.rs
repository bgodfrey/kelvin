use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

use kelvin_engine::kiid::Kiid;

use super::super::super::{SHEET, State, View, layout_tests, open};

type Drawn = (Vec<u64>, Vec<(Kiid, Vec<kelvin_render::Handle>)>, Vec<(Kiid, String)>, kelvin_engine::geom::V2, f64);

fn drawn(s: &State) -> Drawn {
    let sheets = s.sheets.as_ref().unwrap();
    let scene = &s.canvases[SHEET].scene;
    assert!(sheets.owns(scene), "the layers of the sheet belong to the shown scene");
    (
        scene.digest_drawn(),
        sheets.items.iter().map(|item| (item.uuid, item.handles.clone())).collect(),
        sheets.subs.iter().map(|sub| (sub.id, sub.label.clone())).collect(),
        sheets.page_size,
        sheets.zoom,
    )
}

fn projects() -> [&'static str; 4] {
    [
        crate::test_ref::demo("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pro"),
        crate::test_ref::demo("vme-wren/vme-wren.kicad_pro"),
        crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"),
        crate::test_ref::demo("complex_hierarchy/complex_hierarchy.kicad_pro"),
    ]
}

#[test]
#[ignore = "release: cache-identity check loops every corpus project in a runtime; real logic but far too costly per edit"]
fn a_revisited_sheet_is_the_sheet_that_a_build_gives_and_an_edit_or_a_rebuild_forgets_it() {
    for project in projects() {
        if !Path::new(project).is_file() {
            continue;
        }
        let mut rt = layout_tests::runtime(1440.0, 900.0);
        rt.update(|s: &mut State, _| {
            s.install(open::open(Path::new(project), s.look(), None).unwrap());
            s.manager.shown = false;
            s.set_view(View::Schematic);
        });
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let count = rt.state.sheets.as_ref().unwrap().entries.len();
        let order: Vec<usize> = (1..count).chain([0]).collect();
        let pass = |rt: &mut rune::Runtime<State>, forget: bool| -> (Vec<Drawn>, Vec<f64>) {
            order
                .iter()
                .map(|&index| {
                    if forget {
                        rt.state.sheets.as_mut().unwrap().forget_visits();
                    }
                    let started = Instant::now();
                    rt.state.go_to_sheet(index);
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    rt.frame(1.0 / 60.0);
                    (drawn(&rt.state), ms)
                })
                .unzip()
        };
        pass(&mut rt, true);
        let (built, build_ms) = pass(&mut rt, true);
        for pair in order.windows(2) {
            for index in [pair[0], pair[1], pair[0], pair[1]] {
                rt.state.go_to_sheet(index);
            }
            rt.frame(1.0 / 60.0);
        }
        let hits_before = rt.state.sheets.as_ref().unwrap().revisits();
        let mut revisit_ms = Vec::new();
        for (at, pair) in order.windows(2).enumerate() {
            rt.state.go_to_sheet(pair[0]);
            rt.state.go_to_sheet(pair[1]);
            rt.frame(1.0 / 60.0);
            let started = Instant::now();
            rt.state.go_to_sheet(pair[0]);
            revisit_ms.push(started.elapsed().as_secs_f64() * 1000.0);
            rt.frame(1.0 / 60.0);
            assert_eq!(drawn(&rt.state), built[at], "{project} sheet {}", pair[0]);
        }
        let hits = rt.state.sheets.as_ref().unwrap().revisits() - hits_before;
        let median = |mut values: Vec<f64>| {
            values.sort_by(f64::total_cmp);
            (values.get(values.len() / 2).copied().unwrap_or(0.0), values.last().copied().unwrap_or(0.0))
        };
        let (_b, _r) = (median(build_ms), median(revisit_ms));
        if count < 2 {
            continue;
        }
        assert!(hits >= count - 1, "{project}: {hits} hits of {count} sheets");

        let shown = rt.state.sheets.as_ref().unwrap().current;
        let other = (shown + 1) % count;
        rt.state.go_to_sheet(other);
        let first = rt.state.sheets.as_ref().unwrap().items.first().map(|item| item.uuid);
        let Some(first) = first else { continue };
        rt.state.go_to_sheet(shown);
        rt.state.go_to_sheet(other);
        let before = drawn(&rt.state);
        rt.state.set_selection(HashSet::from([first]));
        rt.state.run(super::super::super::keymap::Action::Delete);
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
        }
        rt.state.go_to_sheet(shown);
        rt.state.go_to_sheet(other);
        rt.frame(1.0 / 60.0);
        let after = drawn(&rt.state);
        rt.state.sheets.as_mut().unwrap().forget_visits();
        rt.state.go_to_sheet(shown);
        rt.state.go_to_sheet(other);
        rt.frame(1.0 / 60.0);
        assert_eq!(after, drawn(&rt.state), "{project}: the sheet after an edit is the built one");
        assert_ne!(before.1, after.1, "{project}: the delete changed the sheet");
    }
}
