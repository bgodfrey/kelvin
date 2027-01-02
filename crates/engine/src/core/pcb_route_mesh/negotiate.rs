use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Mutex;

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::pcb::layer_direction::Tolls;
use crate::geom::V2;
use super::judge::{Scar, Verdict};
use super::halo::{Crowd, Reach, covers, halo};
use super::lattice::Lattice;
use super::nets::{Net, Path};
use super::pours::{MARKS, Pours, Toll};
use super::search::{Bounds, Errand, Scratch, Terrain};
use super::style::{Gaps, Grade, Style};
use super::walls::{SHUT, Walls};
use super::web::{Joints, Part, Web};
use super::super::job::Job;

const LAST_PRESSURE: u32 = 30_000;
const GRUDGE: u32 = 60;
const GRUDGE_SHARE: u32 = 15;
const NEAR_WINDOW: i32 = 60;
const ROUNDS: usize = 60;
const STALE: usize = 8;
const SOFT_TURN: u32 = 60;
pub(super) const BATCH: usize = 8;
const APART: i32 = 12;
const LOOKAHEAD: usize = 64;
const VIA_KEEPS: u32 = 95;
const VIA_FALLS: u32 = 60;

struct NetVias {
    few: Vec<(i32, i32)>,
    buckets: FxHashMap<(i64, i64), Vec<(i32, i32)>>,
    radius: i64,
    shift: u32,
}

impl NetVias {
    fn new(drill: i32, gap: i32, pitch: i32) -> Self {
        let radius = (i64::from(drill + gap) / i64::from(pitch) + 1).abs();
        Self { few: Vec::new(), buckets: FxHashMap::default(), radius, shift: radius.max(1).ilog2() + 3 }
    }

    fn add(&mut self, via: (i32, i32)) {
        if self.buckets.is_empty() {
            if self.few.len() < 16 {
                self.few.push(via);
                return;
            }
            for point in std::mem::take(&mut self.few) {
                self.index(point);
            }
        }
        self.index(via);
    }

    fn index(&mut self, (x, y): (i32, i32)) {
        let reach = self.radius - 1;
        let span = |v: i32| ((i64::from(v) - reach) >> self.shift)..=((i64::from(v) + reach) >> self.shift);
        for bx in span(x) {
            for by in span(y) {
                self.buckets.entry((bx, by)).or_default().push((x, y));
            }
        }
    }

    fn clear(&self, points: &[(i32, i32)], x: i32, y: i32) -> bool {
        points.iter().all(|&(vx, vy)| i64::from(x - vx).pow(2) + i64::from(y - vy).pow(2) >= self.radius.pow(2))
    }

    fn nearby_clear(&self, x: i32, y: i32) -> bool {
        let key = (i64::from(x) >> self.shift, i64::from(y) >> self.shift);
        self.buckets.get(&key).is_none_or(|points| self.clear(points, x, y))
    }
}

pub(super) struct Joined {
    index: usize,
    pub(super) paths: Vec<Path>,
    lost: Vec<usize>,
}

pub(super) struct Mesh<'a> {
    pub(super) lattice: &'a Lattice,
    pub(super) styles: Vec<Style>,
    pub(super) walls: Vec<Walls>,
    pub(super) crowds: Vec<Crowd>,
    seen_as: Vec<[usize; 2]>,
    pub(super) reaches: Vec<Vec<Reach>>,
    pub(super) history: Vec<u16>,
    pub(super) calm: Vec<u16>,
    pub(super) returns: Vec<u16>,
    pours: Option<Pours>,
    pub(super) layer_cost: Vec<u32>,
    pub(super) tolls: Vec<Tolls>,
    pub(super) pair_tolls: Vec<Tolls>,
    pub(super) via_scales: [[u64; 2]; 2],
    pub(super) nets: Vec<Net>,
    pub(super) scratch: Vec<Mutex<Scratch>>,
    pub(super) via_cost: u32,
    first_via_cost: u32,
    pub(super) hole_to_hole: i32,
    pub(super) clashes_per_blocked: Option<usize>,
    pub(super) lone: u32,
    pub(super) soft_turn: u32,
    pub(super) unreachable: BTreeSet<(usize, usize)>,
    pub(super) job: &'a Job,
    workers: rayon::ThreadPool,
}

pub(super) fn owner(net: &Net) -> u16 {
    u16::try_from(net.code).unwrap_or(SHUT)
}

impl<'a> Mesh<'a> {
    pub(super) fn new(lattice: &'a Lattice, styles: Vec<Style>, walls: Vec<Walls>, nets: Vec<Net>, layer_cost: Vec<u32>, [first_via_cost, via_cost]: [u32; 2], gaps: &Gaps, job: &'a Job) -> Mesh<'a> {
        let mut grades: Vec<Grade> = Vec::new();
        let seen_as = styles.iter().map(|style| [false, true].map(|thin| {
            let grade = style.grade(thin);
            grades.iter().position(|known| *known == grade).unwrap_or_else(|| {
                grades.push(grade);
                grades.len() - 1
            })
        })).collect();
        let reaches = styles.iter().map(|owner| grades.iter().map(|seen_by| Reach::between(seen_by, owner, gaps, lattice)).collect()).collect();
        let threads = std::thread::available_parallelism().map_or(1, |cores| cores.get()).min(BATCH);
        let workers = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("the search threads start");
        Mesh {
            crowds: grades.iter().map(|_| Crowd::empty(lattice)).collect(),
            seen_as,
            history: vec![0; lattice.cells()],
            calm: Vec::new(),
            returns: Vec::new(),
            pours: None,
            scratch: (0..workers.current_num_threads()).map(|_| Mutex::new(Scratch::new(lattice))).collect(),
            unreachable: BTreeSet::new(),
            hole_to_hole: gaps.hole_to_hole,
            tolls: vec![[0; 8]; lattice.layers.len()],
            pair_tolls: vec![[0; 8]; lattice.layers.len()],
            via_scales: [[1; 2]; 2],
            lattice, styles, walls, reaches, layer_cost, nets, via_cost, first_via_cost, job, workers,
            lone: 0, soft_turn: SOFT_TURN, clashes_per_blocked: None,
        }
    }

    pub(super) fn share(&mut self, pours: Pours) {
        self.crowds.extend([(); MARKS].map(|()| Crowd::empty(self.lattice)));
        self.pours = Some(pours);
    }

    pub(super) fn dues(&self, net: &Net) -> [Option<Toll<'_>>; MARKS] {
        match (&self.pours, self.crowds.as_slice()) {
            (Some(pours), [.., needed, beside, missing]) => pours.tolls([needed, beside, missing], net),
            _ => [None; MARKS],
        }
    }

    pub(super) fn lift(&mut self, index: usize) {
        for (crowd, spans) in self.crowds.iter_mut().zip(std::mem::take(&mut self.nets[index].halo)) {
            crowd.take(self.lattice, &spans);
        }
    }

    pub(super) fn place(&mut self, index: usize) {
        let net = &mut self.nets[index];
        let pieces = net.pieces(self.lattice);
        net.halo = self.reaches[net.style].iter().map(|reach| halo(self.lattice, &pieces, reach)).collect();
        if let Some(pours) = &self.pours {
            net.halo.extend(pours.marks(self.lattice, net, owner(net), &pieces));
        }
        for (crowd, spans) in self.crowds.iter_mut().zip(&net.halo) {
            crowd.add(self.lattice, spans);
        }
    }

    pub(super) fn remove(&mut self, bad: &BTreeSet<(usize, usize)>) {
        let nets: BTreeSet<usize> = bad.iter().map(|&(net, _)| net).collect();
        for index in nets {
            self.lift(index);
            let mut slot = 0;
            self.nets[index].paths.retain(|_| {
                slot += 1;
                !bad.contains(&(index, slot - 1))
            });
            self.place(index);
        }
    }

    pub(super) fn shed(&mut self, around: &BTreeSet<(usize, usize)>) {
        for index in around.iter().map(|&(net, _)| net).collect::<BTreeSet<usize>>() {
            loop {
                let net = &self.nets[index];
                let joints = Joints::of(net, self.lattice);
                let linked = joints.links(None);
                let Some(slot) = (0..net.paths.len()).rev().find(|&slot| joints.links(Some(slot)) == linked) else { break };
                self.remove(&BTreeSet::from([(index, slot)]));
            }
        }
    }

    pub(super) fn learn(&mut self, verdict: Verdict) {
        self.remove(&verdict.bad);
        verdict.scars.iter().for_each(|scar| self.scar(scar));
        for (code, layer, at) in verdict.detached {
            if let Some(net) = self.nets.iter_mut().find(|net| net.code == code) {
                net.detached.push((layer, at));
            }
        }
    }

    pub(super) fn effort(&self) -> usize {
        self.scratch.iter().map(|scratch| scratch.lock().expect("no search runs").expanded).sum()
    }

    pub(super) fn closest(&self, but: i32, layers: Range<usize>, (cx, cy): (i32, i32), reach: Option<i32>) -> Option<(usize, usize)> {
        let nets = self.nets.iter().enumerate().filter(|(_, net)| net.code != but);
        let nodes = nets.flat_map(|(index, net)| net.paths.iter().enumerate().flat_map(move |(slot, path)| path.nodes.iter().map(move |&node| (node, index, slot))));
        let away = nodes.filter_map(|(node, index, slot)| {
            let (layer, x, y) = self.lattice.split(node);
            layers.contains(&layer).then(|| ((x - cx).pow(2) + (y - cy).pow(2), index, slot))
        });
        let closest = away.min();
        if reach.is_none() && let Some((_, index, slot)) = closest {
            return Some((index, slot));
        }
        let holes = self.nets.iter().enumerate().filter(|(_, net)| net.code != but).flat_map(|(index, net)| {
            net.paths.iter().enumerate().flat_map(move |(slot, path)| {
                path.vias(self.lattice).map(move |(x, y)| ((x - cx).pow(2) + (y - cy).pow(2), index, slot))
            })
        });
        closest.into_iter().chain(holes).min().filter(|&(away, ..)| reach.is_none_or(|r| away <= r.saturating_pow(2))).map(|(_, index, slot)| (index, slot))
    }

    pub(super) fn nearby(&self, but: i32, at: V2, layers: &[bool], count: usize) -> Vec<(usize, usize)> {
        let (cx, cy) = self.lattice.nearest(at);
        let away = |path: &Path| {
            let flat = path.nodes.iter().map(|&node| self.lattice.split(node)).filter(|&(layer, ..)| layers[layer]).map(|(_, x, y)| (x, y));
            flat.chain(path.vias(self.lattice)).map(|(x, y)| (x - cx).pow(2) + (y - cy).pow(2)).min()
        };
        let others = self.nets.iter().enumerate().filter(|(_, net)| net.code != but);
        let mut near: Vec<(i32, usize, usize)> = others.flat_map(|(index, net)| net.paths.iter().enumerate().filter_map(move |(slot, path)| Some((away(path)?, index, slot)))).collect();
        near.sort_unstable();
        near.into_iter().take(count).map(|(_, index, slot)| (index, slot)).collect()
    }

    pub(super) fn passing(&self, but: i32, layers: Range<usize>, (cx, cy): (i32, i32), reach: i32) -> Vec<(usize, usize)> {
        let near = |node: u32| {
            let (layer, x, y) = self.lattice.split(node);
            layers.contains(&layer) && (x - cx).pow(2) + (y - cy).pow(2) <= reach * reach
        };
        let others = self.nets.iter().enumerate().filter(|(_, net)| net.code != but);
        others.flat_map(|(index, net)| net.paths.iter().enumerate().filter(|(_, path)| path.nodes.iter().any(|&node| near(node)) || path.vias(self.lattice).any(|(x, y)| (x - cx).pow(2) + (y - cy).pow(2) <= reach * reach)).map(move |(slot, _)| (index, slot))).collect()
    }

    fn astride(&self, net: &Net, thin: bool, ends: [u32; 2]) -> usize {
        let grade = self.seen_as[net.style][usize::from(thin)];
        let halos = self.nets.iter().filter(|other| other.code != net.code).filter_map(|other| other.halo.get(grade));
        halos.filter(|spans| ends.iter().all(|&end| covers(self.lattice, spans, end))).count()
    }

    fn clashes(&self, net: &Net, path: &Path) -> Vec<usize> {
        let [wide, thin] = self.seen_by(net.style);
        let flat = path.nodes.iter().zip(&path.thin).filter(|&(&node, &narrow)| if narrow { thin[node as usize] > 1 } else { wide[node as usize] > 1 }).map(|(&node, _)| node as usize);
        let vias = path.holes(self.lattice).map(|((x, y), hole)| (self.lattice.bore(hole, self.lattice.spot(x, y)), if hole == 1 { thin } else { wide })).filter(|&(at, crowd)| crowd[at] > 1).map(|(at, _)| at);
        let stubs = path.stubs.iter().map(|&stub| &net.stubs[stub]).flat_map(|stub| {
            let crowd = if stub.thin { thin } else { wide };
            stub.beside.iter().filter(move |&&[a, b]| crowd[a as usize].min(crowd[b as usize]) > 1 && self.astride(net, stub.thin, [a, b]) > 0).flat_map(|pair| pair.map(|node| node as usize))
        });
        flat.chain(vias).chain(stubs).collect()
    }

    pub(super) fn seen_by(&self, style: usize) -> [&[u8]; 2] {
        self.seen_as[style].map(|grade| self.crowds[grade].counts())
    }

    pub(super) fn connect(&self, index: usize, mut paths: Vec<Path>, present: u32, scratch: &mut Scratch) -> Joined {
        let net = &self.nets[index];
        let mut lost: Vec<usize> = Vec::new();
        let prices = vec![OnceCell::new(); net.stubs.len()];
        let mut web = Web::of(net, self.lattice, &paths);
        if web.parts().len() < 2 && web.open() > 0 {
            paths.clear();
            web = Web::of(net, self.lattice, &paths);
        }
        let mut vias = NetVias::new(self.styles[net.style].via.1, self.hole_to_hole, self.lattice.pitch);
        let mut indexed = 0;
        loop {
            let parts = web.parts();
            let reachable = |part: &&&Part| !lost.contains(&part.root) && !self.unreachable.contains(&(index, part.root));
            let source = parts.iter().filter(reachable).min_by_key(|part| (part.grounded, part.nodes.len(), part.root)).filter(|_| parts.len() > 1 && !self.job.cancelled());
            let Some(source) = source else {
                return Joined { index, paths, lost };
            };
            for path in &paths[indexed..] {
                for via in path.vias(self.lattice) {
                    vias.add(via);
                }
            }
            indexed = paths.len();
            match self.leg(net, &vias, source, &parts, &web.roots(), (present, &prices), scratch) {
                Some(path) => {
                    web.add(&path);
                    paths.push(path);
                }
                None => lost.push(source.root),
            }
        }
    }

    fn nearest(&self, net: &Net, from: Bounds, others: &[&Part], pooled: &dyn Fn(usize) -> bool) -> Option<Bounds> {
        let spot = |node: u32| {
            let (_, x, y) = self.lattice.split(node);
            Bounds::at(x, y)
        };
        let local = from.grown(NEAR_WINDOW).within(self.lattice);
        let pool = net.cover.iter().flat_map(|cover| cover.within(self.lattice, local, pooled));
        let mut near = pool.map(|node| (spot(node).apart(from), node)).min();
        for part in others {
            if near.is_none_or(|(away, _)| part.bounds.is_some_and(|bounds| bounds.apart(from) < away)) {
                near = near.into_iter().chain(part.open_nodes().iter().copied().chain(part.open_stubs(net).map(|stub| net.stubs[stub].node)).map(|node| (spot(node).apart(from), node))).min();
            }
        }
        near.map(|(_, node)| spot(node))
    }

    fn beside_mate(&self, net: &Net) -> FxHashSet<u32> {
        let mut nodes = FxHashSet::default();
        let Some(mate) = &net.mate else { return nodes };
        let lattice = self.lattice;
        for &node in self.nets[mate.index].paths.iter().flat_map(|path| &path.nodes) {
            let (layer, x, y) = lattice.split(node);
            let limit = mate.reach[layer];
            let radius = limit / lattice.pitch;
            for dx in -radius..=radius {
                for dy in -radius..=radius {
                    if i64::from(dx * dx + dy * dy) * i64::from(lattice.pitch).pow(2) <= i64::from(limit).pow(2) && lattice.holds(x + dx, y + dy) {
                        nodes.insert(lattice.node(layer, x + dx, y + dy));
                    }
                }
            }
        }
        nodes
    }

    fn leg(&self, net: &Net, vias: &NetVias, source: &Part, parts: &[&Part], roots: &[usize], (present, prices): (u32, &[OnceCell<u32>]), scratch: &mut Scratch) -> Option<Path> {
        let lattice = self.lattice;
        let others: Vec<&Part> = parts.iter().copied().filter(|part| part.root != source.root).collect();
        let grounded = others.iter().any(|part| part.grounded);
        let pooled = |group: usize| grounded && roots[group] != source.root && others.iter().any(|part| part.root == roots[group]);
        let hub = source.bounds?;
        let nearest = self.nearest(net, hub, &others, &pooled)?;
        let lands = |node: u32| grounded && net.cover.as_ref().and_then(|cover| cover.group(lattice, node)).is_some_and(pooled);
        let few = |x, y| vias.clear(&vias.few, x, y);
        let nearby = |x, y| vias.nearby_clear(x, y);
        let via_clear: &dyn Fn(i32, i32) -> bool = if vias.buckets.is_empty() { &few } else { &nearby };
        let beside_mate = self.beside_mate(net);
        let terrain = Terrain {
            beside_mate: (!beside_mate.is_empty()).then_some(&beside_mate),
            lattice,
            walls: &self.walls[net.style],
            crowd: self.seen_by(net.style),
            history: &self.history,
            returns: if net.returns { &self.returns } else { &[] },
            dues: self.dues(net),
            layer_cost: &self.layer_cost,
            tolls: self.tolls_of(net),
            allowed: net.allowed,
            net: owner(net),
            present,
            via_cost: self.via_price(net),
            job: self.job,
            lone: self.lone,
            soft: self.soft_turn,
        };
        let ways = |stubs: &mut dyn Iterator<Item = usize>| {
            let mut ways: FxHashMap<u32, (u32, usize)> = FxHashMap::default();
            for stub in stubs {
                let price = *prices[stub].get_or_init(|| terrain.through(&net.stubs[stub], |thin, ends| self.astride(net, thin, ends)));
                let way = (price, stub);
                ways.entry(net.stubs[stub].node).and_modify(|known| *known = way.min(*known)).or_insert(way);
            }
            ways
        };
        let out = ways(&mut source.open_stubs(net));
        let into = ways(&mut others.iter().flat_map(|part| part.open_stubs(net)));
        let mut exits: Vec<(u32, u32)> = out.iter().map(|(&node, &(cost, _))| (node, cost)).collect();
        exits.sort_unstable();
        let doors: FxHashMap<u32, u32> = into.iter().map(|(&node, &(cost, _))| (node, cost)).collect();
        let own_ground = |node: u32| source.grounded && net.cover.as_ref().and_then(|cover| cover.group(lattice, node)).is_some_and(|group| roots[group] == source.root);
        let both = hub.with(nearest);
        let whole = Bounds { low: (0, 0), high: (lattice.nx as i32 - 1, lattice.ny as i32 - 1) };
        let windows = [both.grown(NEAR_WINDOW.max(both.span() / 3)), both.grown((4 * NEAR_WINDOW).max(both.span())), whole];
        windows.into_iter().map(|window| window.within(lattice)).take_while(|_| !self.job.cancelled()).find_map(|window| {
            let held = |&node: &u32| {
                let (_, x, y) = lattice.split(node);
                window.holds(x, y)
            };
            let mut sources: Vec<(u32, u32)> = source.open_nodes().iter().copied().filter(held).map(|node| (node, 0)).collect();
            if let Some(cover) = net.cover.as_ref().filter(|_| source.grounded) {
                sources.extend(cover.within(lattice, window, |group| roots[group] == source.root).into_iter().map(|node| (node, 0)));
            }
            sources.extend(&exits);
            let goals: Vec<u32> = others.iter().flat_map(|part| part.open_nodes().iter().copied()).filter(held).collect();
            let pool = net.cover.as_ref().filter(|_| grounded).map(|cover| cover.within(lattice, window, pooled)).unwrap_or_default();
            let errand = Errand { sources: &sources, goals: &goals, doors: &doors, pool: &pool, window, lands: &lands, via_clear };
            scratch.find(&terrain, &errand)
        }).map(|nodes| {
            let (first, last) = (nodes[0], nodes[nodes.len() - 1]);
            let start = out.get(&first).filter(|_| !source.open_nodes().contains(&first) && !own_ground(first));
            let end = into.get(&last).filter(|_| !others.iter().any(|part| part.open_nodes().contains(&last)) && !lands(last));
            (start.into_iter().chain(end).map(|&(_, stub)| stub).collect::<Vec<usize>>(), nodes)
        }).filter(|(stubs, nodes)| nodes.len() > 1 || !stubs.is_empty()).map(|(stubs, nodes)| {
            let mut path = Path { stubs, thin: nodes.iter().map(|&node| terrain.narrows(node)).collect(), bores: Vec::new(), nodes };
            path.bores = path.nodes.windows(2).filter(|pair| lattice.stacked(pair[0], pair[1])).map(|pair| {
                let ((from, x, y), (to, ..)) = (lattice.split(pair[0]), lattice.split(pair[1]));
                terrain.bore(lattice.spot(x, y), from, to).map_or(0, |(_, hole)| hole)
            }).collect();
            path
        })
    }

    pub(super) fn tolls_of(&self, net: &Net) -> &[Tolls] {
        if net.paired { &self.pair_tolls } else { &self.tolls }
    }

    fn via_price(&self, net: &Net) -> u32 {
        let falling = (0..net.tries.min(VIA_FALLS)).fold(self.first_via_cost, |cost, _| cost / 100 * VIA_KEEPS);
        let [cost, usual] = self.via_scales[usize::from(net.paired)];
        (u64::from(self.via_cost.max(falling)) * cost / usual).max(1) as u32
    }

    pub(super) fn is_sore(&self, net: &Net) -> bool {
        net.paths.iter().any(|path| !self.clashes(net, path).is_empty())
    }

    fn lift_sore(&mut self, index: usize, grudge: u16) {
        let net = &self.nets[index];
        let clashes: Vec<Vec<usize>> = net.paths.iter().map(|path| self.clashes(net, path)).collect();
        for &at in clashes.iter().flatten() {
            self.history[at] = self.history[at].saturating_add(grudge);
        }
        self.lift(index);
        let mut clashes = clashes.into_iter();
        self.nets[index].paths.retain(|_| clashes.next().is_some_and(|clashes| clashes.is_empty()));
    }

    pub(super) fn batch(&self, queue: &mut Vec<usize>, spread: bool, sore: bool) -> Vec<usize> {
        let mut batch = Vec::new();
        let mut taken: Vec<Bounds> = Vec::new();
        let mut later = Vec::new();
        for (at, &index) in queue.iter().enumerate() {
            if batch.len() == BATCH || later.len() == LOOKAHEAD {
                later.extend_from_slice(&queue[at..]);
                break;
            }
            let net = &self.nets[index];
            if sore && !self.is_sore(net) {
                continue;
            }
            let Some(bounds) = net.bounds(self.lattice) else { continue };
            let bounds = net.paths.iter().map(|path| path.bounds(self.lattice)).fold(bounds, Bounds::with).grown(APART);
            if net.mate.as_ref().is_some_and(|mate| batch.contains(&mate.index)) || spread && taken.iter().any(|taken| taken.meets(bounds)) {
                later.push(index);
                continue;
            }
            taken.push(bounds);
            batch.push(index);
        }
        *queue = later;
        batch
    }

    pub(super) fn each<T: Send>(&self, batch: &[usize], run: impl Fn(&Self, usize, &mut Scratch) -> T + Sync) -> Vec<T> {
        self.workers.install(|| batch.par_iter().map(|&index| {
            let mut scratch = self.scratch[rayon::current_thread_index().unwrap_or(0)].lock().expect("one search per thread");
            run(self, index, &mut scratch)
        }).collect())
    }

    fn reroute(&mut self, batch: Vec<usize>, present: u32) {
        let joined = self.each(&batch, |mesh, index, scratch| mesh.connect(index, mesh.nets[index].paths.clone(), present, scratch));
        for Joined { index, paths, lost } in joined {
            self.unreachable.extend(lost.into_iter().map(|root| (index, root)));
            self.nets[index].paths = paths;
            self.nets[index].tries += 1;
            self.place(index);
        }
    }

    fn open_in(&self, net: &Net) -> usize {
        Web::of(net, self.lattice, &net.paths).open()
    }

    pub(super) fn open(&self) -> usize {
        self.nets.iter().map(|net| self.open_in(net)).sum()
    }

    pub(super) fn is_open(&self, code: i32) -> bool {
        self.nets.iter().any(|net| net.code == code && self.open_in(net) > 0)
    }

    pub(super) fn stuck(&self) -> BTreeSet<i32> {
        self.nets.iter().filter(|net| self.open_in(net) > 0).map(|net| net.code).collect()
    }

    pub(super) fn conflicts(&self) -> usize {
        self.nets.iter().map(|net| net.paths.iter().filter(|path| !self.clashes(net, path).is_empty()).count()).sum()
    }

    fn broken(&self, order: &[usize]) -> Vec<usize> {
        order.iter().copied().filter(|&index| self.open_in(&self.nets[index]) > 0).collect()
    }

    pub(super) fn negotiate(&mut self, order: &[usize], first: bool, mut present: u32, between: &mut dyn FnMut(&mut Self, Option<usize>)) -> usize {
        let mut best: Option<(usize, usize, Vec<Vec<Path>>)> = None;
        let mut steady = (usize::MAX / 10, 0);
        for round in 0..ROUNDS {
            let grudge = u16::try_from(GRUDGE + present * GRUDGE_SHARE / 100).unwrap_or(u16::MAX);
            let mut queue = if round == 0 && !first { self.broken(order) } else { order.to_vec() };
            while !queue.is_empty() && !self.job.cancelled() {
                let batch = self.batch(&mut queue, round > 0 || !first, round > 0);
                batch.iter().for_each(|&index| self.lift_sore(index, grudge));
                self.reroute(batch, present);
                between(self, queue.is_empty().then_some(round));
            }
            let left = self.conflicts();
            if best.as_ref().is_none_or(|(count, ..)| left < *count) {
                best = Some((left, round, self.nets.iter().map(|net| net.paths.clone()).collect()));
            }
            if 10 * left < 9 * steady.0 {
                steady = (left, round);
            }
            if self.nets.len() > super::LARGE && !self.unreachable.is_empty() && round >= 2 && self.clashes_per_blocked.is_some_and(|limit| left <= limit * self.unreachable.len()) {
                break;
            }
            if left == 0 || self.job.cancelled() || best.as_ref().is_some_and(|&(_, at, _)| round > at + STALE) || self.clashes_per_blocked.is_some() && round > steady.1 + STALE {
                break;
            }
            present = (present * 3 / 2).min(LAST_PRESSURE);
        }
        let Some((left, _, paths)) = best else { return 0 };
        if left != self.conflicts() {
            for (index, paths) in paths.into_iter().enumerate() {
                self.lift(index);
                self.nets[index].paths = paths;
                self.place(index);
            }
        }
        left
    }

    pub(super) fn prune(&mut self) -> usize {
        let mut sore: Vec<(usize, usize, usize)> = Vec::new();
        for (index, net) in self.nets.iter().enumerate() {
            let clashes = net.paths.iter().map(|path| self.clashes(net, path).len()).enumerate();
            sore.extend(clashes.filter(|&(_, count)| count > 0).map(|(slot, count)| (count, index, slot)));
        }
        sore.sort_unstable_by_key(|&(count, index, slot)| (std::cmp::Reverse(count), index, slot));
        let mut gone: BTreeSet<(usize, usize)> = BTreeSet::new();
        for (_, index, slot) in sore {
            if self.clashes(&self.nets[index], &self.nets[index].paths[slot]).is_empty() {
                continue;
            }
            gone.insert((index, slot));
            self.show(index, &gone);
        }
        self.remove(&gone);
        gone.len()
    }

    fn show(&mut self, index: usize, gone: &BTreeSet<(usize, usize)>) {
        self.lift(index);
        let all = self.nets[index].paths.clone();
        let mut slot = 0;
        self.nets[index].paths.retain(|_| {
            slot += 1;
            !gone.contains(&(index, slot - 1))
        });
        self.place(index);
        self.nets[index].paths = all;
    }

    pub(super) fn adopt(&mut self, nets: Vec<Net>) {
        (0..self.nets.len()).for_each(|index| self.lift(index));
        self.nets = nets;
        (0..self.nets.len()).for_each(|index| self.place(index));
    }

    pub(super) fn scar(&mut self, Scar { layers, at: (x, y), reach, depth }: &Scar) {
        for layer in layers.clone() {
            for dy in -reach..=*reach {
                for dx in -reach..=*reach {
                    if dx * dx + dy * dy <= reach * reach && self.lattice.holds(x + dx, y + dy) {
                        let at = layer * self.lattice.flat + self.lattice.spot(x + dx, y + dy);
                        self.history[at] = self.history[at].saturating_add(*depth);
                        self.calm[at] = self.calm[at].saturating_add(*depth);
                    }
                }
            }
        }
    }
}
