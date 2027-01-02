use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::length_delay::length_delay_calculation::{LengthDelayCalculation, LengthDelayDomainOpt, LengthDelayLayerOpt, PathOptimisations};
use crate::pcb::length_delay::length_delay_calculation_item::{ItemType, LengthDelayCalculationItem, MergeStatus};
use crate::pcb::length_delay::tuning_profile_parameters_user_defined::TuningProfileGeometryContext;
use crate::pcb::length_delay::tuning_profiles::read_tuning_profiles;
use crate::pcb::net_settings::NetSettings;
use crate::project::project_file::{NetClass, ProjectFile};
use crate::router::pns_kicad_iface::{length_board, length_calculation_item, timing_items};

use copper::{Copper, Piece};
use links::{Link, find, receives};

mod copper;
pub(crate) mod links;
mod skew;

pub use skew::{Compare, Judged, Verdict};

pub const PER_PS: i64 = 1_000_000;
const KEY: &str = "kelvin.timing";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Through {
    pub part: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads: Option<[String; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_ps: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub name: String,
    pub drivers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub receivers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub through: Vec<Through>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default)]
    pub compare: Compare,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_skew_ps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_ps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ps: Option<f64>,
}

impl Group {
    fn validate(&self) -> Result<(), String> {
        if self.drivers.is_empty() {
            return Err("Choose at least one driver.".into());
        }
        for pads in [&self.drivers, &self.receivers] {
            if pads.iter().collect::<BTreeSet<_>>().len() != pads.len() {
                return Err("List each driver and receiver pad only once.".into());
            }
        }
        let limits = [self.max_skew_ps, self.min_ps, self.max_ps];
        if limits.into_iter().chain(self.through.iter().map(|part| part.delay_ps)).flatten().any(|ps| !(0.0..=1e6).contains(&ps)) {
            return Err("A limit or a part's delay must be between 0 and 1,000,000 ps.".into());
        }
        if self.min_ps.zip(self.max_ps).is_some_and(|(least, most)| least > most) {
            return Err("The earliest arrival is later than the latest.".into());
        }
        Ok(())
    }
}

pub fn read_groups(project: Option<&ProjectFile>) -> Result<Vec<Group>, String> {
    let Some(saved) = project.and_then(|file| file.get(KEY)) else { return Ok(Vec::new()) };
    let groups: Vec<Group> = serde_json::from_value(saved.clone()).map_err(|error| format!("the project's saved timing groups cannot be read: {error}"))?;
    let mut names = BTreeSet::new();
    for group in &groups {
        if group.name.trim().is_empty() || !names.insert(group.name.trim()) {
            return Err("Saved timing groups need unique, nonempty names.".into());
        }
        group.validate()?;
    }
    Ok(groups)
}

pub fn write_groups(project: &mut ProjectFile, groups: &[Group]) {
    if groups.is_empty() {
        project.remove(KEY);
    } else {
        project.set(KEY, serde_json::to_value(groups).expect("timing groups are plain data"));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LegKind {
    Package,
    Track,
    Via,
    Hole,
    Part,
}

#[derive(Clone, Debug)]
pub struct Leg {
    pub kind: LegKind,
    pub name: String,
    pub length: i64,
    pub delay: i64,
}

#[derive(Clone, Debug, Default)]
struct Path {
    nets: Vec<i32>,
    legs: Vec<Leg>,
    missing: Vec<String>,
    assumed: Vec<String>,
    items: Vec<Kiid>,
}

impl Path {
    fn then(&self, next: Path) -> Path {
        let mut whole = self.clone();
        whole.nets.extend(next.nets);
        whole.legs.extend(next.legs);
        whole.items.extend(next.items);
        for (held, new) in [(&mut whole.missing, next.missing), (&mut whole.assumed, next.assumed)] {
            new.into_iter().for_each(|words| if !held.contains(&words) { held.push(words) });
        }
        whole
    }
}

pub struct Arrival {
    pub driver: String,
    pub receiver: String,
    pub part: String,
    pub nets: Vec<String>,
    pub legs: Vec<Leg>,
    pub missing: Vec<String>,
    pub assumed: Vec<String>,
    pub items: Vec<Kiid>,
}

impl Arrival {
    pub fn counted(&self) -> i64 {
        self.legs.iter().map(|leg| leg.delay).sum()
    }

    pub fn delay(&self) -> Option<i64> {
        self.missing.is_empty().then(|| self.counted())
    }
}

pub struct Candidate {
    pub part: String,
    pub value: String,
    pub pads: [String; 2],
    pub nets: [String; 2],
}

pub struct Report {
    pub arrivals: Vec<Arrival>,
    pub judged: Vec<Judged>,
    pub candidates: Vec<Candidate>,
    pub notes: Vec<String>,
}

pub struct Timing<'a> {
    board: &'a Board,
    connectivity: &'a ConnectivityData,
    settings: BoardDesignSettings,
    net_settings: NetSettings,
    calculation: LengthDelayCalculation,
    copper: RefCell<BTreeMap<i32, Rc<Copper>>>,
    found: links::Found,
}

struct Reached {
    net: i32,
    entry: Vec<ItemRef>,
    path: Path,
}

fn say(words: &[String]) -> String {
    words.join(", ")
}

impl<'a> Timing<'a> {
    pub fn new(board: &'a Board, connectivity: &'a ConnectivityData, project: Option<&ProjectFile>) -> Timing<'a> {
        let settings = BoardDesignSettings::load(project, board);
        let mut calculation = LengthDelayCalculation::new(length_board(board, &settings));
        calculation.synchronize_tuning_profile_properties(&project.map(read_tuning_profiles).unwrap_or_default());
        Timing { board, connectivity, net_settings: NetSettings::load(project, &board.legacy), settings, calculation, copper: RefCell::default(), found: find(board) }
    }

    fn class_of(&self, net: i32) -> NetClass {
        let class = self.net_settings.effective_net_class(self.board.net_name(net));
        NetClass { name: class.name(), tuning_profile: class.has_tuning_profile().then(|| class.tuning_profile.clone()), ..NetClass::default() }
    }

    fn copper_of(&self, net: i32) -> Rc<Copper> {
        self.copper.borrow_mut().entry(net).or_insert_with(|| Rc::new(Copper::of_net(self.board, self.connectivity, net, |a, b| self.calculation.stackup_height(a, b)))).clone()
    }

    fn pad_name(&self, pad: ItemRef) -> String {
        let ItemRef::Pad { footprint, pad } = pad else { return String::new() };
        let footprint = &self.board.footprints[footprint as usize];
        format!("{}.{}", footprint.reference(), footprint.pads[pad as usize].number)
    }

    fn pads(&self, name: &str) -> Result<Vec<ItemRef>, String> {
        let (reference, number) = name.rsplit_once('.').ok_or_else(|| format!("\"{name}\" is not a pad. Write the part and the pad, such as U1.5"))?;
        let mut parts = (0u32..).zip(&self.board.footprints).filter(|(_, footprint)| footprint.reference() == reference);
        let (index, footprint) = parts.next().ok_or_else(|| format!("The board has no part {reference}"))?;
        if parts.next().is_some() {
            return Err(format!("The board has more than one {reference}"));
        }
        let pads: Vec<ItemRef> = (0u32..).zip(&footprint.pads).filter(|(_, pad)| pad.number == number && pad.net > 0).map(|(pad, _)| ItemRef::Pad { footprint: index, pad }).collect();
        match pads.first() {
            None => Err(format!("{reference} has no pad {number} on a net")),
            Some(&first) if pads.iter().any(|&pad| self.board.item_net(pad) != self.board.item_net(first)) => Err(format!("The pads {name} are on different nets")),
            Some(_) => Ok(pads),
        }
    }

    fn hop(&self, net: i32, from: &[ItemRef], to: &[ItemRef]) -> Path {
        let copper = self.copper_of(net);
        let mut path = Path { nets: vec![net], ..Path::default() };
        let Some(route) = copper.route(self.board, from, to) else {
            let joined = self.connectivity.connected_items_clean(self.board, from[0], false, false).iter().any(|item| to.contains(item));
            let between = format!("from {} to {} on {}", self.pad_name(from[0]), self.pad_name(to[0]), self.board.net_name(net));
            path.missing.push(if joined { format!("The way {between} runs through a filled area or a drawn shape, which has no single length") } else { format!("The copper {between} is not finished") });
            return path;
        };
        if route.other_way {
            path.missing.push(format!("The copper of {} splits and joins again between {} and {}, so there is more than one way", self.board.net_name(net), self.pad_name(from[0]), self.pad_name(to[0])));
        }
        let pieces = copper.pieces(self.board, &route);
        if self.poured_beside(net, &pieces) {
            path.missing.push(format!("A filled area of {} also joins this way, so it has no single length", self.board.net_name(net)));
        }
        self.measure(net, &pieces, &mut path);
        path
    }

    fn poured_beside(&self, net: i32, pieces: &[Piece]) -> bool {
        let filled = (0u32..).zip(&self.board.zones).filter(|(_, zone)| zone.net == net && zone.is_filled && !zone.is_teardrop_area());
        filled.map(|(index, _)| ItemRef::Zone(index)).any(|zone| {
            let (tracks, pads) = (self.connectivity.connected_tracks(zone), self.connectivity.connected_pads(zone));
            pieces.iter().filter(|piece| tracks.contains(&piece.item) || pads.contains(&piece.item)).count() > 1
        })
    }

    fn measure(&self, net: i32, pieces: &[Piece], path: &mut Path) {
        let class = self.class_of(net);
        let records = timing_items(self.board, self.settings.max_error, &pieces.iter().map(|piece| piece.item).collect::<Vec<_>>());
        let mut items: Vec<LengthDelayCalculationItem> = pieces
            .iter()
            .map(|piece| {
                let mut item = length_calculation_item(self.board, &records, self.connectivity, piece.item, Some(&class));
                if let Some([from, to]) = piece.span {
                    item.line = item.line.split3(from, to).1;
                }
                item
            })
            .collect();
        let optimisations = PathOptimisations { optimise_vias: true, merge_tracks: true, optimise_traces_in_pads: true, infer_via_in_pad: false };
        self.calculation.calculate_length_details(&mut items, optimisations, None, None, LengthDelayLayerOpt::NoLayerDetail, LengthDelayDomainOpt::NoDelayDetail);
        for (item, piece) in items.iter_mut().zip(pieces).filter(|(item, _)| item.type_() == ItemType::Via) {
            item.set_layers(piece.layers[0], piece.layers[1]);
        }
        let context = TuningProfileGeometryContext { net_class: Some(&class), ..TuningProfileGeometryContext::default() };
        let delays = self.calculation.tuning_profile_parameters.get_propagation_delays(&self.calculation.board, &items, &context);
        let mut tracks: BTreeMap<PcbLayerId, (i64, i64)> = BTreeMap::new();
        for ((item, piece), delay) in items.iter().zip(pieces).zip(delays) {
            let [first, last] = piece.layers;
            let layers = || format!("{} to {}", self.board.layer_name(first), self.board.layer_name(last));
            match (item.type_(), self.board.item(piece.item)) {
                (ItemType::Line, Item::Track(track)) => {
                    path.items.push(track.uuid);
                    if item.get_merge_status() != MergeStatus::MergedRetired {
                        let held = tracks.entry(item.get_start_layer()).or_default();
                        *held = (held.0 + item.line.length(), held.1 + delay);
                    }
                }
                (ItemType::Via, Item::Via(via)) => {
                    path.items.push(via.uuid);
                    if first != last {
                        let height = i64::from(self.calculation.stackup_height(first, last));
                        path.legs.push(Leg { kind: LegKind::Via, name: layers(), length: height, delay: if height > 0 { delay } else { 0 } });
                        self.barrel_inputs(&class, height, delay, path);
                    }
                }
                (ItemType::Pad, Item::Pad(pad)) => {
                    let name = self.pad_name(piece.item);
                    if pad.pad_to_die_delay != 0 {
                        path.legs.push(Leg { kind: LegKind::Package, name, length: i64::from(pad.pad_to_die_length), delay: i64::from(pad.pad_to_die_delay) });
                    } else if pad.pad_to_die_length != 0 {
                        path.missing.push(format!("{name} has a package length and no package delay"));
                    } else if matches!(piece.item, ItemRef::Pad { footprint, .. } if receives(&self.board.footprints[footprint as usize])) {
                        path.assumed.push(format!("{name} has no package delay, so it counts as 0 ps"));
                    }
                    if first != last {
                        let height = i64::from(self.calculation.stackup_height(first, last));
                        let delay = self.calculation.tuning_profile_parameters.get_via_propagation_delay(&self.calculation.board, first, last, F_CU, B_CU, &context);
                        path.legs.push(Leg { kind: LegKind::Hole, name: layers(), length: height, delay });
                        self.barrel_inputs(&class, height, delay, path);
                    }
                }
                _ => {}
            }
        }
        for (layer, (length, delay)) in tracks {
            path.legs.push(Leg { kind: LegKind::Track, name: self.board.layer_name(layer), length, delay });
            self.track_inputs(&class, layer, path);
        }
    }

    fn profile_problem(&self, class: &NetClass) -> Option<String> {
        let name = class.tuning_profile.as_deref().filter(|name| !name.is_empty());
        let Some(name) = name else { return Some(format!("The net class {} has no tuning profile", class.name)) };
        match self.calculation.tuning_profile_parameters.get_tuning_profile(name) {
            None => Some(format!("The project has no tuning profile {name}, which the net class {} uses", class.name)),
            Some(profile) => (!profile.enable_time_domain_tuning).then(|| format!("The tuning profile {name} has time domain tuning turned off")),
        }
    }

    fn need(path: &mut Path, words: String) {
        if !path.missing.contains(&words) {
            path.missing.push(words);
        }
    }

    fn track_inputs(&self, class: &NetClass, layer: PcbLayerId, path: &mut Path) {
        if let Some(problem) = self.profile_problem(class) {
            return Self::need(path, problem);
        }
        let context = TuningProfileGeometryContext { net_class: Some(class), layer, ..TuningProfileGeometryContext::default() };
        if !self.calculation.can_calculate_length_for_delay(&context) {
            Self::need(path, format!("The tuning profile {} has no delay for {}", class.tuning_profile.as_deref().unwrap_or_default(), self.board.layer_name(layer)));
        }
    }

    fn barrel_inputs(&self, class: &NetClass, height: i64, delay: i64, path: &mut Path) {
        if let Some(problem) = self.profile_problem(class) {
            Self::need(path, problem);
        } else if height == 0 {
            Self::need(path, "Board Setup leaves the stackup height out of track lengths, so a via counts as 0 ps".to_owned());
        } else if delay == 0 {
            Self::need(path, format!("The tuning profile {} has no via delay", class.tuning_profile.as_deref().unwrap_or_default()));
        }
    }

    fn cross(&self, link: &Link, ends: [&(String, i32); 2], given: Option<f64>) -> Path {
        let footprint = &self.board.footprints[link.footprint];
        let reference = footprint.reference();
        let centre = |end: &(String, i32)| footprint.pads.iter().find(|pad| pad.number == end.0).map(|pad| pad.pos).unwrap_or_default();
        let span = i64::from((centre(ends[1]) - centre(ends[0])).euclidean_norm());
        let mut path = Path::default();
        let delay = if let Some(ps) = given {
            (ps * PER_PS as f64).round() as i64
        } else {
            let class = self.class_of(ends[0].1);
            let context = TuningProfileGeometryContext { net_class: Some(&class), layer: footprint.layer, ..TuningProfileGeometryContext::default() };
            let line = crate::geom::shape_line_chain::ShapeLineChain::from_points(&[centre(ends[0]), centre(ends[1])], false);
            self.track_inputs(&class, footprint.layer, &mut path);
            path.assumed.push(format!("{reference} counts as a track between its pads on {}. Give its own delay for an exact time", self.board.layer_name(footprint.layer)));
            self.calculation.calculate_propagation_delay_for_shape_line_chain(&line, &context)
        };
        path.legs.push(Leg { kind: LegKind::Part, name: reference.to_owned(), length: span, delay });
        path
    }

    fn confirmed(&self, through: &[Through], notes: &mut Vec<String>) -> Vec<(Link, Option<f64>)> {
        let mut links: Vec<(Link, Option<f64>)> = Vec::new();
        for asked in through {
            let named = |link: &&Link| self.board.footprints[link.footprint].reference() == asked.part;
            let fits = |link: &&Link| asked.pads.as_ref().is_none_or(|pads| link.ends.iter().all(|(number, _)| pads.contains(number)));
            let known = self.found.possible.iter().chain(&self.found.declared).filter(named).filter(fits).cloned();
            let mut found: Vec<Link> = known.collect();
            if let (true, Some(pads)) = (found.is_empty(), &asked.pads)
                && let Some((footprint, part)) = self.board.footprints.iter().enumerate().find(|(_, part)| part.reference() == asked.part)
            {
                let end = |number: &String| part.pads.iter().find(|pad| &pad.number == number && pad.net > 0).map(|pad| (number.clone(), pad.net));
                found.extend(end(&pads[0]).zip(end(&pads[1])).filter(|(a, b)| a.1 != b.1).map(|(a, b)| Link { footprint, ends: [a, b] }));
            }
            if found.is_empty() {
                notes.push(format!("{} does not join two signal nets. Name its two pads if it does", asked.part));
            }
            links.extend(found.into_iter().map(|link| (link, asked.delay_ps)));
        }
        let extra: Vec<_> = self.found.declared.iter().filter(|link| !links.iter().any(|(held, _)| held.footprint == link.footprint && held.ends == link.ends)).map(|link| (link.clone(), None)).collect();
        links.extend(extra);
        links
    }

    fn pads_at(&self, link: &Link, end: &(String, i32)) -> Vec<ItemRef> {
        let pads = &self.board.footprints[link.footprint].pads;
        (0u32..).zip(pads).filter(|(_, pad)| pad.number == end.0 && pad.net == end.1).map(|(pad, _)| ItemRef::Pad { footprint: link.footprint as u32, pad }).collect()
    }

    fn walk(&self, driver: &str, links: &[(Link, Option<f64>)]) -> Result<Vec<Reached>, String> {
        let entry = self.pads(driver)?;
        let mut reached = vec![Reached { net: self.board.item_net(entry[0]), entry, path: Path::default() }];
        let mut used = BTreeSet::new();
        let mut at = 0;
        while at < reached.len() {
            let net = reached[at].net;
            for (index, (link, given)) in links.iter().enumerate() {
                let Some(ends) = link.other(net).filter(|_| !used.contains(&index)) else { continue };
                used.insert(index);
                if let Some(held) = reached.iter_mut().find(|held| held.net == ends[1].1) {
                    let words = format!("{} is a second way to {}", self.board.footprints[link.footprint].reference(), self.board.net_name(ends[1].1));
                    Self::need(&mut held.path, words);
                    continue;
                }
                let to = self.pads_at(link, ends[0]);
                let path = reached[at].path.then(self.hop(net, &reached[at].entry, &to)).then(self.cross(link, ends, *given));
                reached.push(Reached { net: ends[1].1, entry: self.pads_at(link, ends[1]), path });
            }
            at += 1;
        }
        Ok(reached)
    }

    fn receivers_on(&self, reached: &Reached, links: &[(Link, Option<f64>)]) -> Vec<Vec<ItemRef>> {
        let mut found: BTreeMap<(usize, &str, usize, &str), Vec<ItemRef>> = BTreeMap::new();
        for (index, footprint) in (0u32..).zip(&self.board.footprints) {
            if !receives(footprint) || links.iter().any(|(link, _)| link.footprint == index as usize) {
                continue;
            }
            for (pad, item) in (0u32..).zip(&footprint.pads).filter(|(_, pad)| pad.net == reached.net) {
                let pad = ItemRef::Pad { footprint: index, pad };
                if !reached.entry.contains(&pad) {
                    found.entry((footprint.reference().len(), footprint.reference(), item.number.len(), item.number.as_str())).or_default().push(pad);
                }
            }
        }
        found.into_values().collect()
    }

    pub fn report(&self, group: &Group) -> Result<Report, String> {
        group.validate()?;
        let mut notes = Vec::new();
        let links = self.confirmed(&group.through, &mut notes);
        let asked = group.receivers.iter().map(|name| Ok((name, self.pads(name)?))).collect::<Result<Vec<_>, String>>()?;
        let mut heard = BTreeSet::new();
        let mut arrivals = Vec::new();
        let mut candidates: Vec<&Link> = Vec::new();
        let mut drivers: Vec<&String> = group.drivers.iter().collect();
        drivers.extend(group.reference.iter().filter(|name| !group.drivers.contains(name)));
        for driver in drivers {
            for reached in self.walk(driver, &links)? {
                candidates.extend(self.found.possible.iter().filter(|link| link.other(reached.net).is_some() && !links.iter().any(|(held, _)| held.footprint == link.footprint && held.ends == link.ends)));
                let receivers = if asked.is_empty() {
                    self.receivers_on(&reached, &links)
                } else {
                    asked.iter().map(|(_, pads)| pads).filter(|pads| self.board.item_net(pads[0]) == reached.net && !reached.entry.contains(&pads[0])).cloned().collect()
                };
                for pads in receivers {
                    let path = reached.path.then(self.hop(reached.net, &reached.entry, &pads));
                    let receiver = self.pad_name(pads[0]);
                    heard.insert(receiver.clone());
                    let Path { nets, legs, missing, assumed, items } = path;
                    let part = receiver.rsplit_once('.').map(|(part, _)| part.to_owned()).unwrap_or_default();
                    let nets = nets.into_iter().map(|net| self.board.net_name(net).to_owned()).collect();
                    arrivals.push(Arrival { driver: driver.clone(), receiver, part, nets, legs, missing, assumed, items });
                }
            }
        }
        let lost: Vec<String> = group.receivers.iter().filter(|name| !heard.contains(*name)).cloned().collect();
        candidates.sort_by_key(|link| (link.footprint, link.ends.clone()));
        candidates.dedup_by_key(|link| (link.footprint, link.ends.clone()));
        let candidates: Vec<Candidate> = candidates
            .into_iter()
            .map(|link| {
                let footprint = &self.board.footprints[link.footprint];
                Candidate { part: footprint.reference().to_owned(), value: footprint.value().to_owned(), pads: link.ends.clone().map(|(number, _)| number), nets: link.ends.clone().map(|(_, net)| self.board.net_name(net).to_owned()) }
            })
            .collect();
        if !lost.is_empty() {
            let parts: Vec<String> = candidates.iter().map(|candidate| candidate.part.clone()).collect();
            let hint = if parts.is_empty() { String::new() } else { format!(". Confirm the parts on the way: {}", say(&parts)) };
            notes.push(format!("No driver reaches {}{hint}", say(&lost)));
        }
        let judged = skew::judge(group, &arrivals);
        Ok(Report { arrivals, judged, candidates, notes })
    }
}
