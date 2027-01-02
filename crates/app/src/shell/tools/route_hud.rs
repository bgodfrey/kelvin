use std::cell::{Cell, RefCell};

use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item_bbox::pad_bbox;
use kelvin_engine::pcb::impedance::{track_impedance, LineModel, NoImpedance, TrackImpedance};
use kelvin_engine::router::pns_kicad_iface::{PreviewItem, PreviewShape};
use kelvin_engine::router::pns_via::ViaType;
use kelvin_engine::router::router_tool::{RouteMeter, RouteNet};
use rune::{El, LineCap, Shape, canvas, col, el, row, text};

use super::super::State;
use super::super::chrome::{Cut, surface};
use super::super::model::{LayerId, compact_length};
use super::box_grid::BoxGrid;
use super::{board, editor, measure, screen, world};
use crate::theme::{motion, radius, step, text as ty};

mod place;

use place::{Around, Spot, place};

const WIDTH: f32 = 204.0;
const PAD_Y: f32 = 7.0;
const GAP: f32 = 2.0;
const ROW: f32 = 16.0;
const VIOLATION: i32 = -100;
const SMALLEST_CLEARANCE: f64 = 1.0;
const LOOK_BACK: f32 = 60.0;
const PADS_WITHIN: f32 = 480.0;
const MATCHED_NM: i64 = 500;
const SAME_LENGTH_NM: i64 = 1_000;
const FLOATING: &[&str] = &["layers", "board-tools", "inspector", "history", "proposal", "toasts", "console-panel", "find-bar", "search-pane", "net-inspector", "design-blocks", "vertex-pane", "autoplace-progress", "agent-bar", "assembly", "plugin", "status-modes", "sync", "bom"];

#[derive(Default)]
pub struct Hud {
    meter: Option<RouteMeter>,
    impedance: Option<Result<TrackImpedance, NoImpedance>>,
    spot: Cell<Option<Spot>>,
    docked: Cell<bool>,
    pads: RefCell<NearPads>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Neighbourhood {
    board: usize,
    revision: u64,
    flipped: bool,
    size: i64,
    cell: (i64, i64),
}

#[derive(Default)]
struct NearPads {
    around: Option<Neighbourhood>,
    pads: Vec<(usize, (V2, V2), i32)>,
    indexed: Option<(usize, u64)>,
    index: BoxGrid,
    #[cfg(test)]
    looked_at: usize,
}

fn corners(b: Box2I) -> ([i64; 2], [i64; 2]) {
    let (a, c) = (V2::new(b.left(), b.top()), V2::new(b.right(), b.bottom()));
    ([i64::from(a.x.min(c.x)), i64::from(a.y.min(c.y))], [i64::from(a.x.max(c.x)), i64::from(a.y.max(c.y))])
}

fn reach(board: &Board, footprint: &Footprint) -> Option<([i64; 2], [i64; 2])> {
    footprint.pads.iter().map(|pad| corners(pad_bbox(pad, board.design.max_error))).reduce(|(lo, hi), (a, b)| ([lo[0].min(a[0]), lo[1].min(a[1])], [hi[0].max(b[0]), hi[1].max(b[1])]))
}

impl NearPads {
    fn refresh(&mut self, board: &Board, around: Neighbourhood) {
        if self.around == Some(around) {
            return;
        }
        let (lo, hi) = ((around.cell.0 - 1) * around.size, (around.cell.0 + 2) * around.size);
        let (top, bottom) = ((around.cell.1 - 1) * around.size, (around.cell.1 + 2) * around.size);
        let side = |p: V2| if around.flipped { V2::new(-p.x, p.y) } else { p };
        self.pads.clear();
        if self.indexed != Some((around.board, around.revision)) {
            self.index = BoxGrid::of(board.footprints.iter().map(|footprint| reach(board, footprint)));
            self.indexed = Some((around.board, around.revision));
        }
        let across = if around.flipped { [-hi, -lo] } else { [lo, hi] };
        for f in self.index.near([across[0], top], [across[1], bottom]).into_iter().map(|f| f as usize) {
            for pad in &board.footprints[f].pads {
                #[cfg(test)]
                {
                    self.looked_at += 1;
                }
                let b = pad_bbox(pad, board.design.max_error);
                let (a, c) = (side(V2::new(b.left(), b.top())), side(V2::new(b.right(), b.bottom())));
                let (from, to) = (V2::new(a.x.min(c.x), a.y.min(c.y)), V2::new(a.x.max(c.x), a.y.max(c.y)));
                if i64::from(from.x) < hi && i64::from(to.x) >= lo && i64::from(from.y) < bottom && i64::from(to.y) >= top {
                    self.pads.push((f, (from, to), pad.net));
                }
            }
        }
        self.around = Some(around);
    }
}

impl Hud {
    pub fn shown(&self) -> bool {
        self.meter.is_some()
    }

    pub fn docked(&self) -> bool {
        self.docked.get()
    }

    pub fn meter(&self) -> Option<&RouteMeter> {
        self.meter.as_ref()
    }

    pub fn refresh(&mut self, s: &mut State) {
        self.meter = s.engine.as_mut().and_then(|engine| engine.route_meter());
        let Some(meter) = &self.meter else {
            self.spot.set(None);
            self.docked.set(false);
            self.impedance = None;
            return;
        };
        let board = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref());
        self.impedance = board.map(|(_, board)| track_impedance(board, meter.layer, meter.width, meter.pair_gap, meter.head_end));
    }
}

fn heading(points: &[[f32; 2]]) -> [f32; 2] {
    let Some(&end) = points.last() else { return [0.0, 0.0] };
    let mut walked = 0.0;
    let mut previous = end;
    for &point in points.iter().rev().skip(1) {
        let step = (previous[0] - point[0]).hypot(previous[1] - point[1]);
        if step > 0.0 && walked + step >= LOOK_BACK {
            let t = (LOOK_BACK - walked) / step;
            return [end[0] - (previous[0] + (point[0] - previous[0]) * t), end[1] - (previous[1] + (point[1] - previous[1]) * t)];
        }
        walked += step;
        previous = point;
    }
    [end[0] - previous[0], end[1] - previous[1]]
}

fn on_screen(s: &State, p: V2) -> [f32; 2] {
    screen(s, editor(s).mirror(s, p))
}

fn around(s: &State, hud: &Hud, meter: &RouteMeter, cursor: V2, items: &[PreviewItem]) -> Around {
    let scale = super::canvas(s).points_per_nm as f32;
    let mut around = Around { cursor: on_screen(s, cursor), viewport: super::canvas(s).viewport().map(|v| v as f32), reserved_bottom: crate::shell::frame::ABOVE_PALETTE, ..Around::default() };
    for item in items {
        match &item.shape {
            PreviewShape::Chain { points, width } => {
                let points: Vec<[f32; 2]> = points.iter().map(|&p| on_screen(s, p)).collect();
                if item.head {
                    around.heading = heading(&points);
                }
                around.track.push((points, *width as f32 * scale / 2.0));
            }
            PreviewShape::Via { center, diameter, .. } => {
                let (at, half) = (on_screen(s, *center), *diameter as f32 * scale / 2.0);
                around.vias.push([at[0] - half, at[1] - half, at[0] + half, at[1] + half]);
            }
            PreviewShape::Solid { .. } => {}
        }
    }
    let [left, top] = crate::shell::frame::canvas_origin(s, super::editor(s).canvas());
    around.panels = FLOATING.iter().filter_map(|key| rune::memo::layout(key)).filter(|r| r[2] > 0.0 && r[3] > 0.0).map(|[x, y, w, h]| [x - left, y - top, x - left + w, y - top + h]).collect();
    let Some(host) = board::host(s) else { return around };
    let [x, y] = around.cursor;
    let (lo, hi) = super::canvas(s).world_bounds([x - PADS_WITHIN, y - PADS_WITHIN, x + PADS_WITHIN, y + PADS_WITHIN].map(f64::from));
    let (lo, hi) = (V2::new(lo[0].round() as i32, lo[1].round() as i32), V2::new(hi[0].round() as i32, hi[1].round() as i32));
    let near = |(from, to): (V2, V2)| from.x <= hi.x && to.x >= lo.x && from.y <= hi.y && to.y >= lo.y;
    let size = (f64::from(PADS_WITHIN) / super::canvas(s).points_per_nm).ceil().max(1.0) as i64;
    let middle = world(s, [x, y]);
    let neighbourhood = Neighbourhood {
        board: std::ptr::from_ref(host.board) as usize,
        revision: s.engine.as_ref().map_or(0, |engine| engine.revision()),
        flipped: editor(s).mirror(s, V2::new(1, 0)).x < 0,
        size,
        cell: (i64::from(middle.x).div_euclid(size), i64::from(middle.y).div_euclid(size)),
    };
    let mut pads = hud.pads.borrow_mut();
    pads.refresh(host.board, neighbourhood);
    let view = super::canvas(s);
    for &(_, bounds, net) in pads.pads.iter().filter(|&&(f, bounds, _)| near(bounds) && board::footprint_shown(&host, f)) {
        let rect = super::view_angle::unmirrored_bounds(view, bounds.0, bounds.1);
        let routed = meter.nets.iter().any(|routed| routed.code > 0 && routed.code == net);
        if routed { around.targets.push(rect) } else { around.pads.push(rect) }
    }
    around
}

pub fn halos(s: &State, hud: &Hud) -> Vec<El> {
    let Some(meter) = &hud.meter else { return Vec::new() };
    if meter.near.is_empty() {
        return Vec::new();
    }
    let c = &s.theme.c;
    let mut ring = Shape::new();
    let readable = f64::from(meter.clearance) * super::canvas(s).points_per_nm >= SMALLEST_CLEARANCE;
    for near in meter.near.iter().filter(|near| readable || near.gap < VIOLATION) {
        let closeness = 1.0 - (near.gap.max(0) as f32 / meter.near_reach.max(1) as f32).min(1.0);
        let (color, sharp, width) = if near.gap < VIOLATION {
            (c.error, 0.95, 1.5)
        } else {
            (c.accent, 0.18 + 0.6 * closeness, 1.0)
        };
        for outline in &near.keep_out {
            let points: Vec<[f32; 2]> = outline.iter().map(|&p| screen(s, editor(s).mirror(s, p))).collect();
            ring = ring.stroke_with(points, true, width, LineCap::Round, color.alpha(sharp));
        }
    }
    vec![canvas(ring).key("route-halo-ring").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once())]
}

pub struct ViaLines {
    pub target: LayerId,
    pub title: String,
    pub size: String,
}

pub struct Lines {
    pub via: Option<ViaLines>,
    pub layer: String,
    pub length: String,
    pub width: String,
    pub gap: Option<String>,
    pub impedance: Option<String>,
    pub head_delay: Option<String>,
    pub clearance: String,
    pub model: String,
    pub pad_exits: &'static str,
    pub total: Option<String>,
    pub pair: Option<PairLines>,
    pub ribbon: Option<String>,
}

pub struct PairLines {
    pub nets: [String; 2],
    pub skew: String,
}

fn short(net: &RouteNet) -> &str {
    net.name.rsplit('/').next().filter(|name| !name.is_empty()).unwrap_or(&net.name)
}

pub fn lines(s: &State, hud: &Hud) -> Option<Lines> {
    let meter = hud.meter.as_ref()?;
    let board = s.board()?;
    let units = measure::units(s);
    let length = |nm: i64| measure::dimension_label("", nm as f64, units, true);
    let size = |nm: i32| compact_length(i64::from(nm), s.doc.cursor.units);
    let (impedance, model) = match &hud.impedance {
        Some(Ok(z)) => {
            let kind = if meter.pair_gap.is_some() { " diff" } else { "" };
            let name = match z.model {
                LineModel::Microstrip => "Microstrip over",
                LineModel::BuriedMicrostrip => "Buried microstrip over",
                LineModel::Stripline => "Stripline between",
            };
            let planes: Vec<String> = z.references.iter().map(|&layer| board.layer_name(layer).to_string()).collect();
            let assumed = if !z.stackup_from_board { ", default stackup" } else if z.planes_assumed { ", plane assumed" } else { "" };
            (Some(format!("\u{2248} {:.0} \u{3a9}{kind}", z.ohms)), format!("{name} {}{assumed}", planes.join(" and ")))
        }
        Some(Err(NoImpedance::NoPlaneHere)) => (None, "No plane under the head".to_owned()),
        Some(Err(NoImpedance::LayerOutsideStackup)) | None => (None, "No reference layer for impedance".to_owned()),
    };
    let (total, pair) = match meter.nets.as_slice() {
        [p, n] if meter.pair_gap.is_some() => {
            let words = match meter.skew {
                None => "Skew unavailable".to_owned(),
                Some(skew) if skew.abs() < MATCHED_NM => "P and N matched".to_owned(),
                Some(skew) => format!("{} longer by {}", short(if skew > 0 { p } else { n }), length(skew.abs())),
            };
            (None, Some(PairLines { nets: [format!("P {}", length(p.length)), format!("N {}", length(n.length))], skew: words }))
        }
        nets => (nets.first().filter(|net| (net.length - meter.length).abs() > SAME_LENGTH_NM).map(|net| format!("Whole net {}", length(net.length))), None),
    };
    let ribbon = (meter.nets.len() > 1 && meter.pair_gap.is_none()).then(|| {
        let lengths = || meter.nets.iter().map(|net| net.length);
        let (shortest, longest) = (lengths().min().unwrap_or(0), lengths().max().unwrap_or(0));
        if longest == 0 {
            return format!("{} traces", meter.nets.len());
        }
        format!("{} traces, {}", meter.nets.len(), measure::short_range(shortest as f64, longest as f64, units))
    });
    let pad_exits = if meter.pad_entry { "Straight pad exits" } else { "Free pad exits" };
    let via = meter.via.as_ref().map(|via| {
        let kind = match via.kind {
            ViaType::Blind => "Blind via",
            ViaType::Buried => "Buried via",
            ViaType::Microvia => "Microvia",
            ViaType::Through | ViaType::NotDefined => "Via",
        };
        let layer = board.layer_name(via.target);
        let diameter = size(via.diameter);
        let drill = size(via.drill);
        ViaLines {
            target: LayerId(via.target.0 as u8),
            title: format!("{kind} to {layer}"),
            size: format!("Ø{diameter} · {drill} drill"),
        }
    });
    let head_delay = hud.impedance.as_ref().and_then(|value| value.as_ref().ok()).and_then(|z| {
        let ps = z.delay_ps_per_cm * meter.head_length as f64 / 10_000_000.0;
        (ps.is_finite() && ps > 0.0).then(|| if ps < 1.0 { "<1 ps".to_owned() } else { format!("\u{2248} {} ps", ps.round()) })
    });
    Some(Lines { via, head_delay, clearance: size(meter.clearance), layer: board.layer_name(meter.layer).to_string(), length: length(meter.length), width: size(meter.width), gap: meter.pair_gap.map(size), impedance, model, pad_exits, total, pair, ribbon })
}

fn highlighted(s: &State) -> Vec<El> {
    let Some(pcb) = &s.pcb else { return Vec::new() };
    s.net.into_iter().chain(s.also_nets.iter().copied()).take(2).filter_map(|net| {
        let name = pcb.board().net_name(net);
        if name.is_empty() {
            return None;
        }
        let mark = pcb.highlight_layer(net).map(|layer| el().size(8.0, 8.0).radius(radius::MARK).fill(s.layer_color(LayerId(layer.0 as u8)).alpha(1.0)).a11y_hidden());
        Some(row().h(ROW).gap(crate::theme::step::S1H).items_center().min_w(0.0).children(mark)
            .child(text(name.to_owned()).font(ty::LABEL_STRONG).color(s.theme.c.ink).truncate().help_when_truncated(name.to_owned())))
    }).collect()
}

pub(super) fn legend(s: &State) -> Option<El> {
    if s.tour.is_some() {
        return None;
    }
    let rows = highlighted(s);
    if rows.is_empty() {
        return None;
    }
    let size = [WIDTH, 2.0 * PAD_Y + ROW * rows.len() as f32];
    let [x, y] = s.ui.pointer.or(s.ui.pointer_held).map_or([12.0, 12.0], |point| super::hint::place(s, point, size, super::canvas(s).viewport()));
    Some(surface(&s.theme.c).key("net-highlight").pin(Some(x), Some(y), None, None).w(WIDTH).px(crate::theme::step::S2H).py(PAD_Y)
        .transition(motion::at_once()).instant_changes().child(col().children(rows)))
}

const TOUR_CARD: [f32; 2] = [136.0, 24.0];
const TOUR_CARD_RISE: f32 = 24.0;
const TOUR_CARD_BEFORE: f32 = 12.0;

fn tour_card(s: &State, hud: &Hud, lines: Lines) -> Option<El> {
    let [start, finish] = s.tour_pads()?;
    let board = board::host(s)?.board;
    let (from, to) = (on_screen(s, start), on_screen(s, finish));
    let front = board.footprints.iter().find(|footprint| footprint.reference() == "D1").and_then(|footprint| reach(board, footprint)).map_or(to[0], |(lo, _)| on_screen(s, V2::new(lo[0] as i32, lo[1] as i32))[0]);
    let head = hud.meter.as_ref().map_or(to, |meter| on_screen(s, meter.head_end));
    let middle = (from[0] + head[0]) / 2.0 - TOUR_CARD[0] / 2.0;
    let left = middle.min(front - TOUR_CARD_BEFORE - TOUR_CARD[0]).max(from[0] - 4.0);
    let c = &s.theme.c;
    let words = format!("{} \u{b7} {}", lines.layer, lines.length);
    Some(surface(c).key("route-hud").pin(Some(left), Some(from[1] - TOUR_CARD_RISE - TOUR_CARD[1]), None, None).size(TOUR_CARD[0], TOUR_CARD[1]).px(step::S2).items_center()
        .transition(motion::at_once()).instant_changes().child(text(words).font(ty::LABEL_STRONG.features("'tnum' 1")).color(c.ink)))
}

fn ghost_words(s: &State, ghost: &[PreviewItem]) -> String {
    let side = |pair: &[V2]| (f64::from(pair[1].x) - f64::from(pair[0].x)).hypot(f64::from(pair[1].y) - f64::from(pair[0].y));
    let chain = |item: &PreviewItem| if let PreviewShape::Chain { points, .. } = &item.shape { points.windows(2).map(side).sum() } else { 0.0 };
    let length = measure::dimension_label("", ghost.iter().map(chain).sum(), measure::units(s), true);
    match ghost.iter().filter(|item| matches!(item.shape, PreviewShape::Via { .. })).count() {
        0 => length,
        1 => format!("{length}, 1 via"),
        vias => format!("{length}, {vias} vias"),
    }
}

pub fn card(s: &State, hud: &Hud, blocked: Option<&str>, cursor: V2, items: &[PreviewItem], ghost: &[PreviewItem]) -> Option<El> {
    let lines = lines(s, hud)?;
    if s.tour.is_some() {
        hud.spot.set(None);
        hud.docked.set(false);
        return tour_card(s, hud, lines);
    }
    let meter = hud.meter.as_ref()?;
    let c = &s.theme.c;
    let figure = |words: String, color| el().child(text(words).font(ty::FIGURE).color(color));
    let strong = |words: String| el().child(text(words).font(ty::LABEL_STRONG.features("'tnum' 1")).color(c.ink));
    let between = |left: El, right: El| row().h(ROW).items_center().justify_between().gap(8.0).child(left).child(right);
    let layer_label = |id, name| {
        let swatch = el().w(8.0).h(8.0).radius(radius::MARK).fill(s.layer_color(id)).a11y_hidden();
        row().items_center().gap(6.0).min_w(0.0).child(swatch).child(Cut::Middle.text(name).font(ty::LABEL_STRONG).color(c.ink))
    };
    let layer = layer_label(LayerId(meter.layer.0 as u8), lines.layer);
    let ohms = lines.impedance.unwrap_or_default();
    let size = match lines.gap {
        Some(gap) => format!("{} wide, {gap} gap", lines.width),
        None => format!("{} wide", lines.width),
    };
    let size = el().min_w(0.0).child(Cut::Tail.text(size).font(ty::FIGURE).color(c.ink_muted));
    let one_line = |words: String, font, color| row().items_center().min_w(0.0).child(Cut::Middle.text(words).font(font).color(color));
    let named = if lines.ribbon.is_some() { Vec::new() } else { highlighted(s) };
    let mut rows: Vec<(f32, El)> = named.into_iter().map(|name| (ROW, name)).collect();
    if let Some(via) = lines.via {
        rows.push((ROW, layer_label(via.target, via.title)));
        rows.push((ROW, one_line(via.size, ty::FIGURE, c.ink_muted)));
    }
    match lines.pair {
        Some(pair) => {
            let [p, n] = pair.nets;
            rows.push((ROW, between(layer, figure(ohms, c.ink))));
            rows.push((ROW, between(figure(p, c.ink), figure(n, c.ink))));
            rows.push((ROW, one_line(pair.skew, ty::LABEL_STRONG.features("'tnum' 1"), c.ink)));
            rows.push((ROW, between(size, el())));
        }
        None if lines.ribbon.is_some() => {
            rows.push((ROW, between(layer, figure(ohms, c.ink))));
            rows.push((ROW, one_line(lines.ribbon.unwrap_or_default(), ty::LABEL_STRONG.features("'tnum' 1"), c.ink)));
            rows.push((ROW, between(size, el())));
        }
        None => {
            rows.push((ROW, between(layer, strong(lines.length))));
            rows.push((ROW, between(size, figure(ohms, c.ink))));
        }
    }
    if let Some(delay) = lines.head_delay {
        rows.push((ROW, between(one_line("Preview delay".into(), ty::LABEL, c.ink_muted), figure(delay, c.ink))));
    }
    let finish = s.keymap.caps(crate::shell::keymap::Action::RouteAttemptFinish).join(" ");
    if !ghost.is_empty() && !finish.is_empty() {
        rows.push((ROW, between(strong(format!("{finish} finishes it")), figure(ghost_words(s, ghost), c.ink_muted))));
    }
    if let Some(blocked) = blocked {
        rows.insert(0, (ROW, one_line(blocked.to_owned(), ty::LABEL_STRONG, c.warning)));
    }
    let height = 2.0 * PAD_Y + rows.iter().map(|(h, _)| h).sum::<f32>() + GAP * rows.len().saturating_sub(1) as f32;
    let Some((spot, at)) = place(&around(s, hud, meter, cursor, items), [WIDTH, height], hud.spot.get()) else {
        hud.spot.set(None);
        hud.docked.set(true);
        return None;
    };
    hud.spot.set(Some(spot));
    hud.docked.set(false);
    let body = col().gap(GAP).children(rows.into_iter().map(|(h, content)| content.h(h)));
    let placed = surface(c).key("route-hud").pin(Some(at[0]), Some(at[1]), None, None).size(WIDTH, height).px(10.0).py(PAD_Y);
    Some(placed.transition(motion::at_once()).instant_changes().child(body))
}

