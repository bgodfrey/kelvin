use kelvin_app::canvas::guides::Slant;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::footprint::Footprint;
use rune::Mods;

use super::*;
use crate::shell::keymap::Action;
use crate::shell::open;

pub(in crate::shell::tools) fn pic(name: &str) -> State {
    let source = crate::test_ref::reference("kicad/demos/pic_programmer");
    let copy = crate::test_ref::scratch(&format!("craft-{name}"));
    for entry in std::fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_file() {
            std::fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
        }
    }
    let mut s = State::blank();
    s.install(open::open(&copy.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    s.canvases[BOARD].set_viewport([1440.0, 900.0]);
    scene(&mut s, [95.0, 115.0], 18.0);
    s
}

fn part(s: &State, reference: &str) -> Footprint {
    Footprint::clone(s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|f| f.reference() == reference).unwrap())
}

fn carry(s: &mut State, reference: &str) -> V2 {
    let fp = part(s, reference);
    s.set_selection([fp.uuid].into_iter().collect());
    s.ui.pointer = Some(screen(s, fp.pos));
    s.run(Action::Move);
    fp.pos
}

fn drag_to(s: &mut State, at: V2, mods: Mods) {
    let point = screen(s, at);
    s.ui.pointer = Some(point);
    crate::shell::tools::edit::moved(s, point, mods);
}

#[test]
fn a_swept_part_never_gains_a_courtyard_clash_from_the_magnet() {
    let mut s = pic("courtyard");
    let moving = part(&s, "R6").uuid;
    let from = carry(&mut s, "R6");
    let smart = prepare(&s, &[moving], None).expect("targets for R6");
    let clashes = |s: &State, by: V2| !s.engine.as_ref().unwrap().courtyard_conflicts(&[moving], by, false).unwrap().is_empty();
    let grid_step = 254_000;
    let on_grid = |v: i32| (v + from.x.signum() * grid_step / 2) / grid_step * grid_step;
    let mut pulled = 0;
    for dy in (-3_000_000..3_000_000).step_by(190_000) {
        for dx in (-2_000_000..2_000_000).step_by(130_000) {
            let raw = V2::new(dx, dy);
            let grid = V2::new(on_grid(dx), on_grid(dy));
            let guided = solve(&s, &smart, raw, grid, [true; 2], false);
            if guided.by == grid {
                continue;
            }
            pulled += 1;
            assert!(!clashes(&s, guided.by) || clashes(&s, grid), "the magnet moved R6 from {grid:?} to {:?} and into another courtyard", guided.by);
        }
    }
    assert!(pulled > 20, "the sweep met guides: {pulled}");
}

fn alt() -> Mods {
    Mods { alt: true, ..Mods::default() }
}

fn click_with_alt(s: &mut State, at: V2) {
    let point = screen(s, at);
    let drag = rune::Drag::at_point(rune::Phase::Up, point[0], point[1], 0.0, 0.0, 1);
    crate::shell::tools::edit::primary(s, &drag, alt());
}

fn on_a_diagonal(point: V2, through: V2) -> bool {
    let (dx, dy) = (i64::from(point.x - through.x), i64::from(point.y - through.y));
    (dx.abs() - dy.abs()).abs() <= 2
}

#[test]
fn holding_alt_puts_the_carried_part_on_a_45_degree_line_of_a_neighbour_and_plain_moves_show_none() {
    let mut s = pic("slant");
    let neighbour = part(&s, "R1").pos;
    let from = carry(&mut s, "R6");
    let aim = V2::new(neighbour.x + 5_000_000, neighbour.y + 4_950_000);
    drag_to(&mut s, aim, alt());
    let (guided, _) = crate::shell::tools::edit::guided(&s).expect("a move");
    let pivot = from + crate::shell::tools::edit::shown(&s);
    let rays: Vec<_> = guided.slanted.rays.iter().flatten().collect();
    assert!(!rays.is_empty() && rays.iter().all(|ray| ray.kind == Slant::Diagonal), "{rays:?}");
    assert!(rays.iter().all(|ray| on_a_diagonal(pivot, ray.through)), "{pivot:?} is on every shown line: {rays:?}");
    crate::shell::tools::edit::cancel(&mut s);
    carry(&mut s, "R6");
    drag_to(&mut s, aim, Mods::default());
    let (plain, _) = crate::shell::tools::edit::guided(&s).expect("a move");
    assert_eq!(plain.slanted, Slanted::default(), "without Alt no 45 degree guide exists");
}

#[test]
fn alt_click_pins_two_parts_and_the_carried_part_lands_on_their_midpoint() {
    let mut s = pic("pins");
    let (first, second) = (part(&s, "R1").pos, part(&s, "R2").pos);
    let from = carry(&mut s, "R6");
    drag_to(&mut s, from, alt());
    click_with_alt(&mut s, first);
    click_with_alt(&mut s, second);
    let (_, pins) = crate::shell::tools::edit::guided(&s).expect("the click pinned and did not place");
    assert!(pins[0].is_some() && pins[1].is_some() && pins[0] != pins[1], "{pins:?}");
    let [Some(a), Some(b)] = pins else { unreachable!() };
    let middle = V2::new(((i64::from(a.x) + i64::from(b.x)) / 2) as i32, ((i64::from(a.y) + i64::from(b.y)) / 2) as i32);
    drag_to(&mut s, V2::new(middle.x + 120_000, middle.y - 90_000), alt());
    let (guided, _) = crate::shell::tools::edit::guided(&s).expect("a move");
    assert_eq!(guided.slanted.middle, Some(middle));
    assert_eq!(from + crate::shell::tools::edit::shown(&s), middle, "the pivot of R6 is on the midpoint of the two pins");
    click_with_alt(&mut s, first);
    let (_, pins) = crate::shell::tools::edit::guided(&s).expect("a move");
    assert_eq!(pins.iter().flatten().count(), 1, "a second Alt click on a pinned part releases it");
}
