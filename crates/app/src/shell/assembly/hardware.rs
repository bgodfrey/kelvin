use super::view::button;
use super::*;
use crate::theme::space;
use rune::{El, col};

const SCREWS: [(f64, f64, f64); 6] = [(5., 9.5, 3.7), (4., 8., 3.1), (3., 5.6, 2.4), (2.5, 5., 2.1), (2., 4., 1.6), (1.6, 3.2, 1.3)];
const SCREW_LENGTH: f64 = 6.;

fn add(s: &mut State, role: Role, name: String, shape: Option<Shape>) {
    change(s, move |p| {
        let start = Pose { at: [0.; 3], turn: [0.; 3] };
        put(p, role, name, shape, vec![start], vec![]);
    });
}

fn put(p: &mut Product, role: Role, name: String, shape: Option<Shape>, places: Vec<Pose>, holes: Vec<PartRef>) {
    let a = &mut p.loaded.assembly;
    let id = unique(a, &format!("{role:?}").to_lowercase());
    p.selected = a.boards.len() + a.things.iter().map(|t| t.places.len()).sum::<usize>();
    a.things.push(Thing { id, name, role, shape, places, quantity: None, holes, grips: vec![], supply: None });
    p.mode = Mode::Place;
}

fn drill(fp: &kelvin_engine::pcb::footprint::Footprint) -> f64 {
    mounting_hole(fp).map_or(0, |pad| pad.padstack.drill.size.x) as f64 / 1e6
}

fn screw_for(drill: f64) -> Option<usize> {
    SCREWS.iter().position(|(thread, ..)| *thread <= drill - 0.1 + 1e-9)
}

pub(super) fn free(p: &Product, b: &BoardLink) -> Vec<PartRef> {
    let Some(board) = p.loaded.boards.get(&b.id) else { return vec![] };
    board
        .board
        .footprints
        .iter()
        .filter(|fp| screw_for(drill(fp)).is_some())
        .map(|fp| PartRef { board: b.id.clone(), reference: fp.reference().to_owned() })
        .filter(|part| !p.loaded.assembly.things.iter().any(|t| t.holes.contains(part)))
        .collect()
}

fn screw(size: usize) -> (String, Shape) {
    let (thread, head, head_height) = SCREWS[size];
    (format!("M{thread} × {SCREW_LENGTH} mm screw"), Shape::Screw { thread, length: SCREW_LENGTH, head, head_height })
}

pub(super) fn fit(s: &mut State, holes: Vec<PartRef>) {
    change(s, move |p| {
        for size in 0..SCREWS.len() {
            let (mut places, mut taken) = (vec![], vec![]);
            for hole in &holes {
                let Some((link, _, fp)) = p.loaded.part(hole) else { continue };
                let Some(pad) = mounting_hole(fp) else { continue };
                if screw_for(drill(fp)) == Some(size) {
                    places.push(Pose { at: link.world(pad.pos, 0.), turn: link.pose.turn });
                    taken.push(hole.clone());
                }
            }
            if !taken.is_empty() {
                let (name, shape) = screw(size);
                put(p, Role::Screw, name, Some(shape), places, taken);
            }
        }
    });
}

fn step(_s: &mut State, tx: &mut Tx, role: Role) {
    let options = FileDialogOptions { title: "Choose a STEP file".into(), ..Default::default() }.filter("STEP", &["step", "stp"]);
    tx.open_file(options, move |s: &mut State, result, _| {
        let Ok(Some(path)) = result else { return };
        let Some(p) = s.product.as_mut() else { return };
        let Some(file) = relative(&p.loaded.dir, &path) else {
            p.error = "Choose a STEP file on the assembly drive.".into();
            return;
        };
        add(s, role, path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), Some(Shape::Step { file }));
    });
}

fn import_case(s: &mut State) {
    change(s, |p| {
        let mut files = Vec::new();
        let mut pose = Pose { at: [0.; 3], turn: [0.; 3] };
        if kelvin_ax::enclosure::saved(&p.loaded.dir).is_some_and(|case| !case.board["assembly_origin"].is_null()) {
            files = kelvin_ax::enclosure::models(&p.loaded.dir);
        }
        let boards = &p.loaded.assembly.boards;
        for link in boards.get(p.selected).into_iter().chain(boards) {
            if files.is_empty()
                && let Some(board) = p.loaded.boards.get(&link.id)
                && let Some(folder) = board.file.parent()
            {
                files = kelvin_ax::enclosure::models(folder);
                pose = link.case_pose(f64::from(board.board.design.board_thickness) / 1e6);
            }
        }
        if files.is_empty() {
            p.error = "No saved case here. Add a case from STEP.".into();
            return;
        }
        let a = &mut p.loaded.assembly;
        let first = a.boards.len() + a.things.iter().map(|t| t.places.len()).sum::<usize>();
        let count = a.things.len();
        for path in files {
            let Some(file) = relative(&p.loaded.dir, &path) else { continue };
            let shape = Some(Shape::Step { file });
            if a.things.iter().any(|t| t.shape == shape) {
                continue;
            }
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let id = unique(a, &format!("case-{name}"));
            a.things.push(Thing { id, name, role: Role::Case, shape, places: vec![pose], quantity: None, holes: vec![], grips: vec![], supply: None });
        }
        if a.things.len() == count {
            p.error = "The case pieces are already in this assembly.".into();
            return;
        }
        p.error.clear();
        p.selected = first;
        p.mode = Mode::Place;
    });
}

pub(super) fn menu(s: &State, p: &Product) -> El {
    let header = |label| crate::shell::parts::section_heading(&s.theme.c, label).px(space::ROW_PAD).py(space::ROW_PAD);
    let mut menu = col().w_full().px(space::ROW_PAD).py(space::ROW_PAD).child(header("Fasteners"));
    for b in &p.loaded.assembly.boards {
        let holes = free(p, b);
        let count = holes.len();
        if count == 0 {
            continue;
        }
        let label = if count == 1 { format!("Screw in {}", holes[0]) } else { format!("Screws in the {count} free holes of {}", b.id) };
        menu = menu.child(button(s, label, move |s, _| fit(s, holes.clone())).key(format!("asm-fill-{}", b.id)));
    }
    for size in [2, 3] {
        let (name, shape) = screw(size);
        menu = menu.child(button(s, name.clone(), move |s, _| add(s, Role::Screw, name.clone(), Some(shape.clone()))).key(format!("asm-add-screw-{size}")));
    }
    for (name, role, shape) in [
        ("6 mm standoff", Role::Standoff, Some(Shape::Tube { outer: 5., inner: 2.7, length: 6. })),
        ("M2.5 insert", Role::Insert, Some(Shape::Tube { outer: 4., inner: 2.5, length: 4. })),
        ("Cable", Role::Cable, None),
        ("Battery, 40 × 30 × 6 mm", Role::Battery, Some(Shape::Block { size: [40., 30., 6.] })),
        ("Label", Role::Label, None),
    ] {
        if role == Role::Cable {
            menu = menu.child(header("Other parts"));
        }
        menu = menu.child(button(s, name, move |s, _| add(s, role, name.into(), shape.clone())).key(format!("asm-add-{role:?}")));
    }
    menu.child(button(s, "Add STEP file", |s, tx| step(s, tx, Role::Other)))
        .child(header("Case"))
        .child(button(s, "Import saved case", |s, _| import_case(s)))
        .child(button(s, "Add case from STEP", |s, tx| step(s, tx, Role::Case)))
}
