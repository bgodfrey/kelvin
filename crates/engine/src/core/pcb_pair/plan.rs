use std::collections::BTreeSet;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_escape::frame::Frame;
use super::super::pcb_escape::laid::{Refused, push_track, refused, through_via};
use super::super::pcb_escape::lattice::{Block, SHUT};
use super::super::pcb_escape::outline::{Bounds, Outline, point_to_segment};
use super::super::pcb_escape::walls::{Near, Walls};
use super::super::pcb_route::RouterInputs;
use super::super::pcb_escape::problem::{Rules, Wall, apart};
use super::super::pcb_route_spec::{Beside, NOWHERE, Sizes, Spec};
use super::chips::Exits;
use super::classes::Classes;
use super::ends::Points;
use super::gate::Link;
use super::lengths::needs;
use super::pace::Pace;
use super::rules::breaking;
use super::grid::Grid;
use super::style::Style;
use super::trace::Duo;
use super::weave::Weaver;
use super::world::{Mode, World};

const FINEST: i32 = 50_000;
const COARSEST: i32 = 100_000;
const PASSES: usize = 4;
const REPAIRS: usize = 6;
const FARTHER: i32 = 50_000;
const WIDEST_HALF: i32 = 1_000_000;
const CELLS_ACROSS: i32 = 3;
const MOST_BYTES: usize = 3_000_000_000;

pub(in crate::core) struct Joined {
    pub(in crate::core) nets: [i32; 2],
    pub(super) between: [V2; 2],
    pub(in crate::core) laid: Result<Laid, &'static str>,
}

pub(in crate::core) struct Laid {
    pub(in crate::core) copper: Vec<BoardTrack>,
    pub(super) lengths: [f64; 2],
    pub(super) coupled: f64,
    pub(super) loose: Vec<[V2; 2]>,
    pub(super) vias: usize,
}

pub(super) fn couples(board: &Board, spec: &Spec) -> Vec<[i32; 2]> {
    let nets = 1..board.nets.len() as i32;
    nets.filter_map(|net| spec.net(net)?.partner.filter(|&partner| partner > net).map(|partner| [net, partner])).collect()
}

fn copper(duo: &Duo, style: &Style, layers: &[PcbLayerId], nets: [i32; 2]) -> Vec<BoardTrack> {
    let mut found = Vec::new();
    for (strand, net) in duo.strands.iter().zip(nets) {
        for (layer, line) in &strand.lines {
            line.windows(2).for_each(|pair| push_track(&mut found, pair[0], pair[1], layers[*layer], style.widths[*layer], net));
        }
        found.extend(strand.vias().map(|at| BoardTrack::Via(through_via(at, net, &style.rules))));
    }
    found
}

pub(super) fn sizes_of(spec: &mut Spec, design: &BoardDesignSettings, layers: &[PcbLayerId], [net, partner]: [i32; 2], places: [V2; 2], (class, aparts): (usize, Vec<i32>)) -> Style {
    let mut widest = |layer: PcbLayerId, size: fn(&Sizes) -> i32| [places[0], places[1], NOWHERE].into_iter().map(|at| size(&spec.sizes(net, layer, at))).max().unwrap_or_default();
    let widths: Vec<i32> = layers.iter().map(|&layer| widest(layer, |sizes| sizes.width)).collect();
    let gaps = layers.iter().map(|&layer| widest(layer, |sizes| sizes.pair_gap.unwrap_or(sizes.clearance))).collect();
    let drill = widest(layers[0], |sizes| sizes.via_drill);
    let via = widest(layers[0], |sizes| sizes.via_diameter);
    let clearance = clearance_near(spec, layers, net, Near { net: partner, at: NOWHERE, beside: Beside::Via, layers: u64::MAX });
    let rules = Rules { width: widths[0], clearance, via, drill, hole_gap: design.hole_to_hole_min, hole_clearance: design.hole_clearance };
    Style { widths, gaps, clearance, rules, class, aparts }
}

pub(super) fn clearance_near(spec: &mut Spec, layers: &[PcbLayerId], net: i32, near: Near) -> i32 {
    let on = layers.iter().enumerate().filter(|(index, _)| near.layers == 0 || near.layers >> index & 1 == 1);
    on.map(|(_, &layer)| spec.clearance_to(net, layer, near.at, (near.net, near.beside))).max().unwrap_or_default()
}

struct Planned {
    links: Vec<Link>,
    style_of: Vec<usize>,
    worlds: Vec<World>,
}

fn fit_contacts(link: &Link, style: &mut Style, spec: &mut Spec, layers: &[PcbLayerId]) -> Option<()> {
    if link.ends[0].layers & link.ends[1].layers == 0 || link.ends.iter().any(|end| end.half_pad.contains(&None)) {
        return None;
    }
    for (index, &layer) in layers.iter().enumerate() {
        let (mut width, mut gap) = (0, 0);
        for end in &link.ends {
            if apart(end.at[0], end.at[1]) >= f64::from(style.widths[index]) {
                return None;
            }
            for (&net, at) in link.nets.iter().zip(end.at) {
                let (w, g) = spec.ordinary_pair(net, layer, at)?;
                width = width.max(w);
                gap = gap.max(g);
            }
        }
        style.widths[index] = width;
        style.gaps[index] = gap;
        if style.half(index) > WIDEST_HALF {
            return None;
        }
    }
    style.rules.width = style.widths[0];
    Some(())
}

fn read(board: &Board, spec: &mut Spec, design: &BoardDesignSettings, layers: &[PcbLayerId], couples: &[[i32; 2]], exits: &Exits, mode: Mode) -> Planned {
    let dense = mode != Mode::Standard;
    let points = Points::of(board, &couples.iter().flatten().copied().collect(), layers, exits);
    let mut styles: Vec<(Style, i32)> = Vec::new();
    let (mut links, mut style_of) = (Vec::new(), Vec::new());
    let classes = Classes::of(spec, layers, couples);
    let mut finest = COARSEST;
    for link in couples.iter().flat_map(|&nets| points.links(nets, mode)) {
        let class = classes.row(spec, link.nets[0]);
        let mut style = sizes_of(spec, design, layers, link.nets, [link.ends[0].at[0], link.ends[1].at[0]], class);
        if (0..layers.len()).any(|layer| style.half(layer) > WIDEST_HALF) {
            if fit_contacts(&link, &mut style, spec, layers).is_none() {
                continue;
            }
        } else {
            finest = finest.min((style.pitch(0) / CELLS_ACROSS).max(FINEST));
        }
        if dense && !link.nets.iter().any(|&net| spec.pair_dimensions(net)) {
            for (index, &layer) in layers.iter().enumerate() {
                let mut minimum = style.clearance;
                for end in &link.ends {
                    for (net, at) in link.nets.into_iter().zip(end.at) {
                        minimum = minimum.max(spec.sizes(net, layer, at).pair_gap_min);
                    }
                }
                style.gaps[index] = style.gaps[index].min(minimum);
            }
        }
        style_of.push(styles.iter().position(|(known, _)| *known == style).unwrap_or(styles.len()));
        if style_of.last() == Some(&styles.len()) {
            styles.push((style, link.nets[0]));
        }
        links.push(link);
    }
    let area = Bounds::whole(board);
    let fits = |step: i32| Grid::over(area, step).cells() * (layers.len() * 3 + 6) * styles.len() <= MOST_BYTES;
    let grid = [finest, COARSEST].into_iter().find(|&step| fits(step)).map(|step| Grid::over(area, step));
    let mut worlds = Vec::new();
    for (style, net) in styles {
        let Some(grid) = grid else { break };
        let gap = |near: Near| clearance_near(spec, layers, net, near);
        let walls = Walls::new(board, design, Frame::whole_board(), area, layers, style.rules).collect(|_, _| false, gap);
        worlds.push(World::new(grid, style, walls, couples, mode));
    }
    Planned { links, style_of, worlds }
}

fn owned_by_link(laid: &[Vec<BoardTrack>]) -> Vec<(usize, &BoardTrack)> {
    laid.iter().enumerate().flat_map(|(link, copper)| copper.iter().map(move |item| (link, item))).collect()
}

fn wall_at(bad: &Refused, style: &Style, layers: &[PcbLayerId]) -> Wall {
    let (mask, from) = match &bad.item {
        BoardTrack::Track(track) => (layers.iter().position(|&layer| layer == track.layer).map_or(0, |layer| 1 << layer), point_to_segment(bad.at, track.start, track.end) as i32 - track.width / 2),
        BoardTrack::Via(via) => (0, apart(bad.at, via.pos) as i32 - style.rules.via / 2),
    };
    let block = Block { outline: Outline::Disc { at: bad.at, radius: 0 }, net: SHUT, gap: from.max(style.clearance) + FARTHER };
    Wall { layers: mask, vias: mask == 0, block }
}

pub(in crate::core) fn plan(board: &Board, inputs: &RouterInputs, wanted: Option<&BTreeSet<i32>>, layers: &[PcbLayerId], dense: bool, (job, share): (&Job, u32)) -> Result<Vec<Joined>, CommandError> {
    let pace = Pace::new(job, share);
    let every: BTreeSet<i32> = (1..board.nets.len() as i32).collect();
    let mut spec = Spec::read(board, inputs.board_file(), inputs.project_file(), inputs.rules(), &every, Some(job));
    let design = BoardDesignSettings::load(inputs.project_file(), board);
    let mut couples = couples(board, &spec);
    let mode = if !dense {
        Mode::Standard
    } else if couples.iter().flatten().any(|&net| spec.net(net).is_some_and(|n| !n.length.is_empty())) {
        Mode::Matched
    } else {
        Mode::Close
    };
    couples.retain(|nets| wanted.is_none_or(|wanted| nets.iter().any(|net| wanted.contains(net))));
    let reserved = if mode == Mode::Close {
        super::landing::reserve(board, inputs, &mut spec, &design, layers, &couples, job)?
    } else {
        Vec::new()
    };
    let mut board = board.clone();
    board.tracks.extend(reserved.iter().flat_map(|r| r.laid.iter().flat_map(|l| l.copper.iter().cloned())));
    couples.retain(|nets| !reserved.iter().any(|j| j.nets == *nets));
    let exits = Exits::plan(&board, inputs, &couples, &mut spec, mode, (job, &pace))?;
    board.tracks.extend(exits.copper.values().flatten().cloned());
    let Planned { links, style_of, mut worlds } = read(&board, &mut spec, &design, layers, &couples, &exits, mode);
    if worlds.is_empty() {
        return Ok(reserved.into_iter().chain(links.iter().map(|link| Joined { nets: link.nets, between: [link.ends[0].at[0], link.ends[1].at[0]], laid: Err("the board is too large for the search of pairs") })).collect());
    }
    let shapes: Vec<Style> = worlds.iter().map(|world| world.style.clone()).collect();
    let mut weaver = Weaver::new(&mut worlds, &links, style_of.clone(), &pace);
    weaver.weave();
    if job.cancelled() {
        return Err(CommandError::Refused("the pairs were stopped: nothing changed".to_string()));
    }
    let drawn = |link: usize, duo: &Duo| copper(duo, &shapes[style_of[link]], layers, links[link].nets);
    let drawn_all = |weaver: &Weaver| -> Vec<Vec<BoardTrack>> { (0..links.len()).map(|link| weaver.duo(link).map_or_else(Vec::new, |duo| drawn(link, duo))).collect() };
    let refused_of = |laid: &[Vec<BoardTrack>]| -> Result<BTreeSet<usize>, CommandError> { Ok(refused(&board, inputs, &owned_by_link(laid), job)?.into_iter().map(|bad| bad.owner).collect()) };
    for _ in 0..REPAIRS {
        let laid = drawn_all(&weaver);
        let bad = refused(&board, inputs, &owned_by_link(&laid), job)?;
        if bad.is_empty() || pace.is_over() {
            break;
        }
        let walls: Vec<Wall> = bad.iter().map(|bad| wall_at(bad, &shapes[style_of[bad.owner]], layers)).collect();
        weaver.repair(&bad.iter().map(|bad| bad.owner).collect(), &walls);
    }
    for _ in 0..PASSES {
        let needs = needs(&board, &drawn_all(&weaver), inputs, &spec, &links);
        let mut wrong: Vec<usize> = (0..links.len()).filter(|&link| needs[link].missing != 0.0).collect();
        wrong.sort_by(|&a, &b| needs[b].missing.total_cmp(&needs[a].missing).then(a.cmp(&b)));
        needs.iter().enumerate().filter_map(|(link, need)| Some((link, need.skew?))).for_each(|(link, skew)| weaver.count(link, skew));
        weaver.free();
        for link in wrong.into_iter().take_while(|_| !pace.is_over()) {
            if needs[link].missing > 0.0 { weaver.stretch(link, needs[link].missing) } else { weaver.shorten(link) }
        }
    }
    let checked: Vec<Option<Duo>> = (0..links.len()).map(|link| weaver.duo(link).cloned()).collect();
    weaver.even(&spec);
    for bad in refused_of(&drawn_all(&weaver))? {
        weaver.put_back(bad, checked[bad].clone());
    }
    if mode == Mode::Matched {
        use super::super::pcb_escape::whole::Whole;
        use super::super::pcb_route_limits::CopperIds;
        let check = Whole::of(&board, inputs, job)?;
        for _ in 0..2 {
            if pace.is_over() {
                break;
            }
            let mut planned = drawn_all(&weaver);
            let mut ids = CopperIds::new(&board, []);
            for (i, items) in planned.iter_mut().enumerate() {
                if links[i].nets.iter().any(|&n| spec.net(n).is_some_and(|r| !r.length.is_empty() || r.counted))
                    || weaver.duo(i).is_some_and(|d| d.loose.contains(&true))
                {
                    items.clear();
                }
                items.iter_mut().for_each(|i| ids.assign(i));
            }
            let bad = check.harmful(&owned_by_link(&planned))?;
            let mut nudge = Vec::new();
            let mut replan = BTreeSet::new();
            for i in bad {
                let shape = &shapes[style_of[i]];
                for item in &planned[i] {
                    if let BoardTrack::Via(v) = item {
                        let block = Block { outline: Outline::Disc { at: v.pos, radius: 0 }, net: SHUT, gap: shape.clearance };
                        nudge.push(Wall { layers: 0, vias: true, block });
                        replan.insert(i);
                    }
                }
            }
            if replan.is_empty() {
                break;
            }
            weaver.repair(&replan, &nudge);
        }
    }
    let needs = needs(&board, &drawn_all(&weaver), inputs, &spec, &links);
    let broken: BTreeSet<[i32; 2]> = links.iter().zip(&needs).filter(|(_, need)| need.broken).map(|(link, _)| link.nets).collect();
    let stopped = pace.is_over();
    let laid = |link: usize| {
        let duo = weaver.duo(link).ok_or(if stopped { "the time ended before a way was found" } else { "no way was found" })?;
        if broken.contains(&links[link].nets) {
            return Err("no way was found that meets the length rule of its nets");
        }
        let copper = drawn(link, duo);
        let leads = weaver.leads(link);
        let lengths = [0, 1].map(|side| duo.strands[side].length() + leads[side]);
        let loose = (0..2).filter(|&end| duo.loose[end]).map(|end| links[link].ends[end].at).collect();
        Ok(Laid { loose, copper, lengths, coupled: duo.coupled, vias: duo.strands[0].vias().count() })
    };
    let mut found: Vec<Result<Laid, &'static str>> = (0..links.len()).map(laid).collect();
    let kept_of = |found: &[Result<Laid, &'static str>]| -> Vec<Vec<BoardTrack>> { found.iter().map(|laid| laid.as_ref().map_or_else(|_| Vec::new(), |laid| laid.copper.clone())).collect() };
    for link in refused_of(&kept_of(&found))? {
        found[link] = Err("the copper would break a rule of the board");
    }
    if mode == Mode::Matched {
        let before = kept_of(&found);
        super::slide::ease(&board, inputs, &mut found, before, refused_of, job)?;
    }
    for link in breaking(&board, inputs, &design, (&spec, &links), &kept_of(&found), job) {
        found[link] = Err("no way was found that meets the pair rules of its nets");
    }
    let mut copper = exits.copper;
    for (link, laid) in links.iter().zip(&mut found) {
        if let Ok(laid) = laid {
            for end in &link.ends {
                laid.copper.extend(link.nets.into_iter().zip(end.at).filter_map(|key| copper.remove(&key)).flatten());
            }
        }
    }
    Ok(reserved.into_iter().chain(links.iter().zip(found).map(|(link, laid)| Joined { nets: link.nets, between: [link.ends[0].at[0], link.ends[1].at[0]], laid })).collect())
}
