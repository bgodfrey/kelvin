use std::path::Path;

use std::collections::HashMap;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::expr::item::{ItemId, all_items};
use kelvin_engine::pcb::track::BoardTrack;

use super::{State, View, open};

const BOARDS: [(&str, &str, usize, u64); 3] = [
    ("pic_programmer", "pic_programmer/pic_programmer.kicad_pro", 2947, 0xf80f_0849_32fd_317d),
    ("video", "video/video.kicad_pro", 5253, 0x278b_acda_e5ad_6075),
    ("jetson", "jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pro", 6292, 0x3779_4a31_9e25_07c5),
];

fn without_outline_fonts(board: &Path) {
    static ONE_WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE_WRITER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let text = std::fs::read_to_string(board).unwrap();
    if !text.contains("(face \"") {
        return;
    }
    let plain: String = text.split("(face \"").enumerate().map(|(n, part)| if n == 0 { part } else { part.split_once("\")").unwrap().1 }).collect();
    std::fs::write(board, plain).unwrap();
}

fn opened(project: &str) -> State {
    opened_from("pick-pin", project)
}

fn opened_from(owner: &str, project: &str) -> State {
    let copy = Path::new(crate::test_ref::demo_for(owner, project));
    without_outline_fonts(&copy.with_extension("kicad_pcb"));
    let mut s = State::blank();
    s.install(open::open(copy, s.look(), None).unwrap());
    s.set_view(View::Board);
    while s.connecting.is_some() {
        s.take_connected();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    s
}

fn probe_points(s: &State, cap: usize) -> Vec<V2> {
    let pcb = s.pcb.as_ref().unwrap();
    let board = pcb.board();
    let boxes: Vec<(V2, V2)> = (0..board.footprints.len()).filter_map(|f| pcb.footprint_box(f, true)).collect();
    let lo = V2::new(boxes.iter().map(|b| b.0.x).min().unwrap(), boxes.iter().map(|b| b.0.y).min().unwrap());
    let hi = V2::new(boxes.iter().map(|b| b.1.x).max().unwrap(), boxes.iter().map(|b| b.1.y).max().unwrap());
    let grid = (0..40).flat_map(|i| (0..28).map(move |j| V2::new(lo.x + (hi.x - lo.x) / 39 * i, lo.y + (hi.y - lo.y) / 27 * j)));
    let centers = boxes.iter().map(|&(a, b)| V2::new((a.x + b.x) / 2, (a.y + b.y) / 2));
    let pads: Vec<V2> = board.footprints.iter().flat_map(|fp| fp.pads.iter().map(|pad| pad.pos)).collect();
    let tracks: Vec<V2> = board.tracks.iter().filter_map(|t| if let BoardTrack::Track(t) = t { Some(V2::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2)) } else { None }).collect();
    let stride = |all: &[V2], keep: usize| all.iter().copied().step_by((all.len() / keep.max(1)).max(1)).collect::<Vec<_>>();
    grid.chain(centers).chain(stride(&pads, cap / 2)).chain(stride(&tracks, cap / 3)).collect()
}

fn picks_at(s: &State, points: &[V2]) -> Vec<String> {
    let listed = |c: &[super::tools::select::Candidate]| c.iter().map(|c| format!("{} {}", c.id, c.label)).collect::<Vec<_>>();
    points
        .iter()
        .flat_map(|&at| [1000.0, 100_000.0].map(|accuracy| (at, accuracy)))
        .map(|(at, accuracy)| {
            let picked = super::tools::board::point(s, at, accuracy, super::tools::Modifiers::default());
            format!("{at:?} {accuracy}: {:?} / {:?}", listed(&picked.kept), listed(&picked.more))
        })
        .collect()
}

fn digest(lines: &[String]) -> u64 {
    lines.iter().flat_map(|line| line.bytes().chain(std::iter::once(b'\n'))).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn pins(name: &str, project: &str, cap: usize) -> (usize, u64) {
    let mut s = opened(project);
    let points = probe_points(&s, cap);
    let started = std::time::Instant::now();
    let cold = picks_at(&s, &points);
    let cold_ms = started.elapsed().as_secs_f64() * 1000.0;
    if let Some(dir) = std::env::var_os("KELVIN_PICK_DUMP") {
        std::fs::write(Path::new(&dir).join(format!("{name}-picks.txt")), cold.join("\n")).unwrap();
    }
    s.pcb.as_mut().unwrap().complete_pick_data();
    let started = std::time::Instant::now();
    let filled = picks_at(&s, &points);
    let filled_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(cold, filled, "{name}: a click picks as a complete pick fill does");
    let hits = filled.iter().filter(|line| !line.contains(": [] / []")).count();
    eprintln!("pick pin {name}: points {} lines {} hits {hits} digest {:#018x} cold {cold_ms:.0} ms filled {filled_ms:.0} ms", points.len(), filled.len(), digest(&filled));
    assert!(hits > filled.len() / 20, "{name}: the probe points reach items");
    (hits, digest(&filled))
}

#[test]
fn a_click_on_a_small_board_picks_the_same_with_a_cold_and_with_a_filled_pick_table() {
    pins("pic_programmer", BOARDS[0].1, 150);
}


fn owners_as_v02_listed_them(board: &Board) -> HashMap<Kiid, usize> {
    let mut owners = HashMap::new();
    for (f, fp) in board.footprints.iter().enumerate() {
        let n = |i: usize| i as u32;
        let parts = std::iter::once(ItemId::Footprint(n(f)))
            .chain((0..fp.pads.len()).map(|pad| ItemId::Pad { footprint: n(f), pad: n(pad) }))
            .chain((0..fp.drawings.len()).map(|drawing| ItemId::FpDrawing { footprint: n(f), drawing: n(drawing) }))
            .chain((0..fp.zones.len()).map(|zone| ItemId::FpZone { footprint: n(f), zone: n(zone) }))
            .chain((0..fp.points.len()).map(|point| ItemId::FpPoint { footprint: n(f), point: n(point) }))
            .chain((0..fp.fields.len()).map(|field| ItemId::Field { footprint: n(f), field: n(field) }));
        for item in parts {
            owners.entry(item.uuid(board)).or_insert(f);
        }
    }
    owners
}

fn same_owner_as_v02(s: &State) -> (usize, usize) {
    let pcb = s.pcb.as_ref().unwrap();
    let board = pcb.board();
    let owners = owners_as_v02_listed_them(board);
    let ids: Vec<Kiid> = all_items(board).into_iter().map(|item| item.uuid(board)).collect();
    for id in &ids {
        assert_eq!(super::tools::board::single_footprint_of(pcb, board, &[*id]), owners.get(id).copied(), "{id}");
    }
    let by_owner = |f: usize| ids.iter().filter(|id| owners.get(*id) == Some(&f)).copied().take(3).collect::<Vec<_>>();
    let first = by_owner(0);
    assert_eq!(super::tools::board::single_footprint_of(pcb, board, &first), owners.get(&first[0]).copied());
    let mixed = [first[0], by_owner(1)[0]];
    assert_eq!(super::tools::board::single_footprint_of(pcb, board, &mixed), None);
    (ids.len(), ids.iter().filter(|id| all_items(board).into_iter().filter(|item| item.uuid(board) == **id).count() > 1).count())
}

#[test]
fn the_footprint_of_a_selection_is_the_one_that_v02_found_also_where_an_id_is_shared() {
    let (ids, _) = same_owner_as_v02(&opened(BOARDS[0].1));
    assert!(ids > 1000);

    let project = crate::test_ref::demo_for("pick-share", BOARDS[0].1);
    let file = Path::new(project).with_extension("kicad_pcb");
    let text = std::fs::read_to_string(&file).unwrap();
    let uuid_after = |from: usize| {
        let at = from + text[from..].find("(uuid \"").unwrap() + 7;
        (at, text[at..at + 36].to_owned())
    };
    let pad = text.find("(pad \"").unwrap();
    let (_, pad_uuid) = uuid_after(pad);
    let segment = text.find("(segment").unwrap();
    let (at, _) = uuid_after(segment);
    let shared = format!("{}{}{}", &text[..at], pad_uuid, &text[at + 36..]);
    std::fs::write(&file, shared).unwrap();
    let s = opened_from("pick-share", BOARDS[0].1);
    let (_, shared_ids) = same_owner_as_v02(&s);
    assert!(shared_ids >= 1, "the board holds an id of a track and of a pad");
}
