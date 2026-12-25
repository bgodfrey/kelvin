use std::panic::{catch_unwind, AssertUnwindSafe};

use super::clipper as shipped;
use super::clipper_oracle as oracle;
use super::kernel_diff::{take_thread_guard_hits, TreeDump};

type Ring = Vec<(i64, i64)>;
type Flat = Vec<Vec<(i64, i64, i64)>>;

pub const KINDS: [&str; 13] = [
    "random_dense",
    "near_parallel",
    "grid_rects",
    "horiz_runs",
    "collinear",
    "pool_coincident",
    "touching",
    "lattice_tiny",
    "huge",
    "flat_rings",
    "big_rects",
    "big_orthogonal",
    "big_frame",
];

const BIG_KINDS: [&str; 3] = ["big_rects", "big_orthogonal", "big_frame"];

const BIG_KIND_SHARE: usize = 100;

fn cases_of_kind(kind: &str, count_per_kind: usize) -> usize {
    if BIG_KINDS.contains(&kind) { (count_per_kind / BIG_KIND_SHARE).max(1) } else { count_per_kind }
}

pub struct Rng(pub u64);

impl Rng {
    pub fn for_kind(kind: &str, seed: u64) -> Rng {
        let name_hash = kind.bytes().fold(0xCBF2_9CE4_8422_2325u64, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x0000_0100_0000_01B3));
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0xA24B_AED4_963E_E407) ^ name_hash);
        for _ in 0..16 {
            rng.next();
        }
        rng
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo + 1) as u64)) as i64
    }

    fn chance(&mut self, n: u64) -> bool {
        self.next() % n == 0
    }
}

#[derive(Clone, Debug)]
pub struct Case {
    pub kind: &'static str,
    pub subject: Vec<Ring>,
    pub clip: Vec<Ring>,
    pub open: Vec<Ring>,
    pub clip_type: usize,
    pub fill_rule: usize,
    pub preserve_collinear: bool,
    pub reverse_solution: bool,
    pub z_callback: bool,
}

#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct Out {
    tree: Option<TreeDump>,
    tree_open: Flat,
    closed: Flat,
    open: Flat,
    accepted_tree: bool,
    accepted_flat: bool,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct OffsetOut {
    flat: Flat,
    tree: Option<TreeDump>,
}

pub struct OffsetCase {
    pub rings: Vec<Ring>,
    pub delta: f64,
    pub join: usize,
    pub end: usize,
    pub arc_tolerance: f64,
    pub miter_limit: f64,
    pub simplify: bool,
}

macro_rules! kernel {
    ($run:ident, $offset:ident, $m:ident, $dump:path) => {
        fn $run(c: &Case) -> Out {
            use $m as k;
            let convert = |paths: &[Ring]| -> k::Paths64 {
                paths.iter().enumerate().map(|(i, p)| p.iter().enumerate().map(|(j, &(x, y))| k::Point64::new_z(x, y, (i * 1000 + j + 1) as i64)).collect()).collect()
            };
            let flat = |paths: &k::Paths64| -> Flat { paths.iter().map(|p| p.iter().map(|q| (q.x, q.y, q.z)).collect()).collect() };
            let clip_types = [k::ClipType::Union, k::ClipType::Difference, k::ClipType::Intersection, k::ClipType::Xor];
            let fill_rules = [k::FillRule::NonZero, k::FillRule::EvenOdd, k::FillRule::Positive, k::FillRule::Negative];
            let setup = |clipper: &mut k::Clipper64<'_>| {
                clipper.set_preserve_collinear(c.preserve_collinear);
                clipper.set_reverse_solution(c.reverse_solution);
                if c.z_callback {
                    clipper.set_z_callback(Some(Box::new(|b1, t1, b2, t2, pt| {
                        pt.z = b1.z.wrapping_mul(3) ^ t1.z.wrapping_mul(5) ^ b2.z.wrapping_mul(7) ^ t2.z.wrapping_mul(11) ^ 0x55;
                    })));
                }
                clipper.add_subject(&convert(&c.subject));
                if !c.open.is_empty() {
                    clipper.add_open_subject(&convert(&c.open));
                }
                if !c.clip.is_empty() {
                    clipper.add_clip(&convert(&c.clip));
                }
            };
            let mut out = Out::default();
            if c.open.is_empty() {
                let mut tree = k::PolyTree64::new();
                let mut open = k::Paths64::new();
                let mut clipper = k::Clipper64::new();
                setup(&mut clipper);
                out.accepted_tree = clipper.execute_tree(clip_types[c.clip_type], fill_rules[c.fill_rule], &mut tree, &mut open);
                out.tree = Some($dump(&tree));
                out.tree_open = flat(&open);
            }
            let (mut closed, mut open) = (k::Paths64::new(), k::Paths64::new());
            let mut clipper = k::Clipper64::new();
            setup(&mut clipper);
            out.accepted_flat = clipper.execute(clip_types[c.clip_type], fill_rules[c.fill_rule], &mut closed, &mut open);
            out.closed = flat(&closed);
            out.open = flat(&open);
            out
        }

        fn $offset(c: &OffsetCase) -> OffsetOut {
            use $m as k;
            let join_types = [k::JoinType::Square, k::JoinType::Bevel, k::JoinType::Round, k::JoinType::Miter];
            let end_types = [k::EndType::Polygon, k::EndType::Joined, k::EndType::Butt, k::EndType::Square, k::EndType::Round];
            let paths: k::Paths64 = c.rings.iter().enumerate().map(|(i, p)| p.iter().enumerate().map(|(j, &(x, y))| k::Point64::new_z(x, y, (i * 1000 + j + 1) as i64)).collect()).collect();
            let mut offset = k::ClipperOffset::default();
            offset.set_arc_tolerance(c.arc_tolerance);
            offset.set_miter_limit(c.miter_limit);
            offset.add_paths(&paths, join_types[c.join], end_types[c.end]);
            let mut tree = k::PolyTree64::new();
            if c.simplify {
                let mut result = k::Paths64::new();
                offset.execute(c.delta, &mut result);
                let mut clipper = k::Clipper64::new();
                clipper.set_preserve_collinear(false);
                clipper.set_reverse_solution(false);
                clipper.add_subject(&result);
                clipper.execute_tree(k::ClipType::Union, k::FillRule::Positive, &mut tree, &mut k::Paths64::new());
                OffsetOut { flat: result.iter().map(|p| p.iter().map(|q| (q.x, q.y, q.z)).collect()).collect(), tree: Some($dump(&tree)) }
            } else {
                offset.execute_tree(c.delta, &mut tree);
                OffsetOut { flat: Vec::new(), tree: Some($dump(&tree)) }
            }
        }
    };
}

kernel!(run_shipped, offset_shipped, shipped, super::kernel_diff::dump_shipped);
kernel!(run_oracle, offset_oracle, oracle, super::kernel_diff::dump_oracle);

enum Ran<T> {
    Done(T),
    Panicked,
    ReferenceWouldOverflow,
}

fn run_shipped_guarded<T>(f: impl FnOnce() -> T) -> Ran<T> {
    catch_unwind(AssertUnwindSafe(f)).map_or(Ran::Panicked, Ran::Done)
}

fn run_reference_guarded<T>(f: impl FnOnce() -> T) -> Ran<T> {
    super::clipper_oracle::reset_reference_recursion();
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => Ran::Done(value),
        Err(payload) if payload.is::<super::clipper_oracle::ReferenceWouldOverflow>() => Ran::ReferenceWouldOverflow,
        Err(_) => Ran::Panicked,
    }
}

fn compare<T: PartialEq>(report: &mut FuzzReport, shipped: Ran<T>, guard_hits: u64, reference: Ran<T>, describe: impl FnOnce() -> String) {
    report.cases += 1;
    match (shipped, reference) {
        (Ran::Done(a), Ran::Done(b)) if guard_hits == 0 && a == b => {}
        (Ran::Panicked, Ran::Panicked) => report.both_panicked += 1,
        (Ran::Done(_), Ran::ReferenceWouldOverflow) if guard_hits > 0 => report.reference_would_overflow += 1,
        _ => report.different.push(describe()),
    }
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64, cw: bool) -> Ring {
    if cw { vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)] } else { vec![(x0, y0), (x0, y1), (x1, y1), (x1, y0)] }
}

fn split(rng: &mut Rng, polys: Vec<Ring>) -> (Vec<Ring>, Vec<Ring>) {
    let (mut subject, mut clip) = (vec![], vec![]);
    for poly in polys {
        if rng.chance(2) { subject.push(poly) } else { clip.push(poly) }
    }
    if subject.is_empty()
        && let Some(poly) = clip.pop()
    {
        subject.push(poly);
    }
    (subject, clip)
}

fn gen_random(rng: &mut Rng, scale: i64, n: usize, v: usize) -> Vec<Ring> {
    (0..n).map(|_| (0..v).map(|_| (rng.range(-scale, scale), rng.range(-scale, scale))).collect()).collect()
}

fn gen_near_parallel(rng: &mut Rng) -> Vec<Ring> {
    let mut out = vec![];
    for _ in 0..rng.range(2, 6) {
        let x0 = rng.range(0, 20);
        let x1 = rng.range(99_980, 100_020);
        let w = rng.range(1_000, 60_000);
        let y1 = rng.range(50_000, 100_000);
        out.push(vec![(x0, y1), (x1, 0), (x1 + w, 0), (x0 + w, y1)]);
    }
    out.extend(gen_random(rng, 100_000, 3, 5));
    out
}

fn gen_grid_rects(rng: &mut Rng) -> Vec<Ring> {
    let u = [1, 7, 1000, 123_457][rng.range(0, 3) as usize];
    (0..rng.range(4, 14))
        .map(|_| {
            let x0 = rng.range(0, 6);
            let y0 = rng.range(0, 6);
            let x1 = x0 + rng.range(1, 4);
            let y1 = y0 + rng.range(1, 4);
            rect(x0 * u, y0 * u, x1 * u, y1 * u, rng.chance(3))
        })
        .collect()
}

fn gen_horiz_runs(rng: &mut Rng) -> Vec<Ring> {
    let u = rng.range(1, 50);
    (0..rng.range(3, 8))
        .map(|_| {
            let mut x = rng.range(0, 5);
            let mut y = rng.range(0, 5);
            let mut p = vec![(x * u, y * u)];
            for _ in 0..rng.range(3, 8) {
                x += rng.range(-4, 4);
                p.push((x * u, y * u));
                y += rng.range(-3, 3);
                p.push((x * u, y * u));
                if rng.chance(5) {
                    p.push((rng.range(0, 8) * u, y * u));
                }
            }
            p
        })
        .collect()
}

fn gen_collinear(rng: &mut Rng) -> Vec<Ring> {
    let lines: Vec<((i64, i64), (i64, i64))> = (0..3).map(|_| ((rng.range(-5, 5), rng.range(-5, 5)), (rng.range(-3, 3), rng.range(-3, 3)))).collect();
    let u = [1, 10, 100_003][rng.range(0, 2) as usize];
    (0..rng.range(3, 9))
        .map(|_| {
            let (b, d) = lines[rng.range(0, 2) as usize];
            let mut p: Ring = (0..rng.range(2, 4))
                .map(|_| {
                    let t = rng.range(-4, 4);
                    ((b.0 + t * d.0) * u, (b.1 + t * d.1) * u)
                })
                .collect();
            for _ in 0..rng.range(1, 2) {
                p.push((rng.range(-8, 8) * u, rng.range(-8, 8) * u));
            }
            p
        })
        .collect()
}

fn gen_pool(rng: &mut Rng) -> Vec<Ring> {
    let k = rng.range(4, 10) as usize;
    let sc = [3, 50, 1_000_000][rng.range(0, 2) as usize];
    let pool: Ring = (0..k).map(|_| (rng.range(-sc, sc), rng.range(-sc, sc))).collect();
    (0..rng.range(3, 10)).map(|_| (0..rng.range(3, 7)).map(|_| pool[rng.range(0, k as i64 - 1) as usize]).collect()).collect()
}

fn gen_lattice_tiny(rng: &mut Rng) -> Vec<Ring> {
    let r = [2, 3, 4, 6][rng.range(0, 3) as usize];
    (0..rng.range(6, 14)).map(|_| (0..rng.range(3, 5)).map(|_| (rng.range(-r, r), rng.range(-r, r))).collect()).collect()
}

fn gen_touch(rng: &mut Rng) -> Vec<Ring> {
    let u = rng.range(1, 1000);
    let mut out = vec![];
    for _ in 0..rng.range(2, 6) {
        let x = rng.range(0, 4);
        let y = rng.range(0, 4);
        let s = rng.range(1, 3);
        out.push(rect(x * u, y * u, (x + s) * u, (y + s) * u, rng.chance(2)));
        match rng.range(0, 3) {
            0 => out.push(rect((x + s) * u, (y + s) * u, (x + 2 * s) * u, (y + 2 * s) * u, rng.chance(2))),
            1 => out.push(vec![(x * u, y * u), ((x + s) * u, y * u), ((x + s) * u / 2 + x * u / 2, (y + s) * u)]),
            2 => out.push(vec![((x + s) * u / 2, y * u), ((x + s) * u, (y + s) * u / 2), ((x + s) * u / 2, (y + s) * u), (x * u, (y + s) * u / 2)]),
            _ => out.push(rect((x * u) + u / 3, y * u, (x + s) * u - u / 3, (y + s) * u, rng.chance(2))),
        }
    }
    out
}

fn gen_huge(rng: &mut Rng, kind: usize) -> Vec<Ring> {
    let lim: i64 = [1_000_000_000_000, 1 << 45, 1 << 53, 1 << 59, 1 << 61, 4_000_000_000_000_000_000][kind % 6];
    match kind / 6 {
        0 => {
            let (a, b) = (rng.range(3, 8) as usize, rng.range(3, 7) as usize);
            gen_random(rng, lim, a, b)
        }
        1 => {
            let off = (if rng.chance(2) { lim } else { -lim }, if rng.chance(2) { lim } else { -lim });
            gen_near_parallel(rng)
                .into_iter()
                .chain(gen_grid_rects(rng))
                .map(|r| r.into_iter().map(|(x, y)| (x.saturating_add(off.0 - off.0.signum() * 200_000), y.saturating_add(off.1 - off.1.signum() * 200_000))).collect())
                .collect()
        }
        _ => {
            let a = lim;
            let mut out = vec![rect(-a, -a, a, a, true)];
            out.extend(gen_random(rng, a, 3, 5));
            out.push(vec![(-a, -a / 3), (a, a / 3), (a, a / 3 + 1_000), (-a, -a / 3 + 1_000)]);
            out
        }
    }
}

fn gen_flat_rings(rng: &mut Rng) -> Vec<Ring> {
    let u = [1, 3, 1000][rng.range(0, 2) as usize];
    let y = rng.range(0, 3) * u;
    let mut out: Vec<Ring> = (0..rng.range(1, 4))
        .map(|_| {
            let mut x = rng.range(0, 6);
            (0..rng.range(3, 9))
                .map(|_| {
                    x = (x + rng.range(-2, 2)).clamp(0, 8);
                    (x * u, y)
                })
                .collect()
        })
        .collect();
    for _ in 0..rng.range(1, 4) {
        let x0 = rng.range(0, 6) * u;
        let x1 = x0 + rng.range(1, 4) * u;
        let (y0, y1) = if rng.chance(2) { (y - rng.range(1, 3) * u, y) } else { (y, y + rng.range(1, 3) * u) };
        out.push(rect(x0, y0, x1, y1, rng.chance(2)));
    }
    out
}

fn gen_big_rects(rng: &mut Rng) -> Vec<Ring> {
    let u = [1, 7, 1000][rng.range(0, 2) as usize];
    let g = rng.range(20, 120);
    (0..rng.range(300, 1500))
        .map(|_| {
            let x0 = rng.range(0, g);
            let y0 = rng.range(0, g);
            rect(x0 * u, y0 * u, (x0 + rng.range(1, 6)) * u, (y0 + rng.range(1, 6)) * u, rng.chance(3))
        })
        .collect()
}

fn gen_big_orthogonal(rng: &mut Rng) -> Vec<Ring> {
    let u = [1, 7, 1000][rng.range(0, 2) as usize];
    let g = rng.range(15, 60);
    (0..rng.range(100, 500))
        .map(|_| {
            let (mut x, mut y) = (rng.range(0, g), rng.range(0, g));
            let mut ring = vec![(x * u, y * u)];
            for _ in 0..rng.range(4, 40) {
                if rng.chance(2) { x = (x + rng.range(-6, 6)).clamp(0, g) } else { y = (y + rng.range(-6, 6)).clamp(0, g) }
                ring.push((x * u, y * u));
            }
            ring
        })
        .collect()
}

fn gen_big_frame(rng: &mut Rng) -> Vec<Ring> {
    let u = [1, 7, 1000][rng.range(0, 2) as usize];
    let g = rng.range(30, 90);
    let mut out = vec![vec![(0, 0), (0, (g + 2) * u), ((g + 2) * u, (g + 2) * u), ((g + 2) * u, 0)]];
    for _ in 0..rng.range(200, 900) {
        let x0 = rng.range(0, g);
        let y0 = rng.range(0, g);
        out.push(rect(x0 * u, y0 * u, (x0 + rng.range(1, 3)) * u, (y0 + rng.range(1, 3)) * u, rng.chance(2)));
    }
    out
}

pub fn make_case(kind: &'static str, rng: &mut Rng, idx: usize) -> Case {
    let polys = match kind {
        "random_dense" => gen_random(rng, [15, 100, 100_000, 10_000_000][idx % 4], 8 + idx % 6, 3 + idx % 6),
        "near_parallel" => gen_near_parallel(rng),
        "grid_rects" => gen_grid_rects(rng),
        "horiz_runs" => gen_horiz_runs(rng),
        "collinear" => gen_collinear(rng),
        "pool_coincident" => gen_pool(rng),
        "touching" => gen_touch(rng),
        "lattice_tiny" => gen_lattice_tiny(rng),
        "huge" => gen_huge(rng, idx % 18),
        "flat_rings" => gen_flat_rings(rng),
        "big_rects" => gen_big_rects(rng),
        "big_orthogonal" => gen_big_orthogonal(rng),
        "big_frame" => gen_big_frame(rng),
        _ => unreachable!("the kinds are listed in KINDS"),
    };
    let (subject, clip) = split(rng, polys);
    let open = if idx % 5 == 4 && kind != "huge" && !BIG_KINDS.contains(&kind) { gen_random(rng, 20, 2, 3) } else { vec![] };
    Case { kind, subject, clip, open, clip_type: idx % 4, fill_rule: (idx / 4) % 4, preserve_collinear: rng.chance(2), reverse_solution: rng.chance(7), z_callback: rng.chance(3) }
}

pub fn make_offset_case(rng: &mut Rng, idx: usize) -> OffsetCase {
    let scale = [20, 1000, 100_000, 5_000_000][idx % 4];
    let rings = match idx % 3 {
        0 => gen_random(rng, scale, 4, 6),
        1 => gen_grid_rects(rng),
        _ => gen_near_parallel(rng),
    };
    let delta = [rng.range(-3000, 3000) as f64, rng.range(-300, 300) as f64, rng.range(-60_000, 60_000) as f64, (rng.range(-149, 149) * 1000) as f64][idx % 4];
    OffsetCase { rings, delta, join: idx % 4, end: (idx / 4) % 5, arc_tolerance: [0.0, 5.0, 100.0][idx % 3], miter_limit: [2.0, 5.0][idx % 2], simplify: idx % 2 == 0 }
}

pub fn format_case(case: &Case) -> String {
    let rings = |paths: &[Ring]| paths.iter().map(|ring| ring.iter().map(|p| format!("{},{}", p.0, p.1)).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(";");
    format!(
        "{}:{},{},{},{},{},{}|{}|{}|{}",
        case.kind,
        case.clip_type,
        case.fill_rule,
        case.preserve_collinear as u8,
        case.reverse_solution as u8,
        case.z_callback as u8,
        case.open.len(),
        rings(&case.subject),
        rings(&case.clip),
        rings(&case.open)
    )
}

#[derive(Debug, Default, Clone)]
pub struct FuzzReport {
    pub cases: u64,
    pub both_panicked: u64,
    pub reference_would_overflow: u64,
    pub stripe_builds: u64,
    pub ael_block_splits: u64,
    pub different: Vec<String>,
}

impl FuzzReport {
    pub fn merge(&mut self, other: FuzzReport) {
        self.cases += other.cases;
        self.both_panicked += other.both_panicked;
        self.reference_would_overflow += other.reference_would_overflow;
        self.stripe_builds += other.stripe_builds;
        self.ael_block_splits += other.ael_block_splits;
        self.different.extend(other.different);
    }
}

pub fn fuzz_kind(kind: &'static str, seed: u64, count: usize) -> FuzzReport {
    let mut rng = Rng::for_kind(kind, seed);
    let mut report = FuzzReport::default();
    for idx in 0..cases_of_kind(kind, count) {
        let case = make_case(kind, &mut rng, idx);
        take_thread_guard_hits();
        let ran_shipped = run_shipped_guarded(|| run_shipped(&case));
        let guard_hits = take_thread_guard_hits();
        report.stripe_builds += shipped::take_stripe_builds_on_this_thread();
        report.ael_block_splits += shipped::take_ael_block_splits_on_this_thread();
        compare(&mut report, ran_shipped, guard_hits, run_reference_guarded(|| run_oracle(&case)), || format_case(&case));
    }
    report
}

pub fn fuzz_offsets(seed: u64, count: usize) -> FuzzReport {
    let mut rng = Rng(0x00C0_FFEE ^ seed);
    let mut report = FuzzReport::default();
    for idx in 0..count {
        let case = make_offset_case(&mut rng, idx);
        take_thread_guard_hits();
        let ran_shipped = run_shipped_guarded(|| offset_shipped(&case));
        let guard_hits = take_thread_guard_hits();
        report.stripe_builds += shipped::take_stripe_builds_on_this_thread();
        report.ael_block_splits += shipped::take_ael_block_splits_on_this_thread();
        compare(&mut report, ran_shipped, guard_hits, run_reference_guarded(|| offset_oracle(&case)), || {
            format!("offset {:?} delta {} join {} end {} arc {} miter {} simplify {}", case.rings, case.delta, case.join, case.end, case.arc_tolerance, case.miter_limit, case.simplify)
        });
    }
    report
}

pub fn fuzz_all(seed: u64, count_per_kind: usize, lowered_stripe_thresholds: bool) -> FuzzReport {
    let mut total = FuzzReport::default();
    let spawn = |work: Box<dyn FnOnce() -> FuzzReport + Send>| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || {
                super::clipper::lower_stripe_thresholds_on_this_thread(lowered_stripe_thresholds);
                work()
            })
            .expect("the fuzz thread starts")
    };
    let workers: Vec<_> = KINDS
        .iter()
        .map(|&kind| spawn(Box::new(move || fuzz_kind(kind, seed, count_per_kind))))
        .chain(std::iter::once(spawn(Box::new(move || fuzz_offsets(seed, count_per_kind.min(3000))))))
        .collect();
    for worker in workers {
        total.merge(worker.join().expect("the fuzz thread returns"));
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agree_on_every_generator(lowered: bool) {
        let from_env = |name: &str, default: u64| std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default);
        let (per_kind, seeds) = (from_env("KELVIN_KERNEL_FUZZ_CASES", 400) as usize, from_env("KELVIN_KERNEL_FUZZ_SEEDS", 1));
        let mut total = FuzzReport::default();
        for seed in 1..=seeds {
            total.merge(fuzz_all(seed, per_kind, lowered));
        }
        assert!(total.different.is_empty(), "{} of {} cases differ, first: {:?}", total.different.len(), total.cases, total.different.first());
        assert!(total.cases >= (per_kind * (KINDS.len() - BIG_KINDS.len())) as u64 * seeds);
    }

    #[test]
    #[ignore = "release: two kernels agree on a fixed seed of every generator"]
    fn the_two_kernels_agree_on_a_fixed_seed_of_every_generator() {
        agree_on_every_generator(false);
    }

    #[test]
    #[ignore = "release: two kernels agree with stripe thresholds lowered"]
    fn the_two_kernels_agree_on_a_fixed_seed_of_every_generator_with_the_stripe_thresholds_lowered() {
        agree_on_every_generator(true);
    }

    #[test]
    #[ignore = "release: big generators build the stripe index at shipped thresholds"]
    fn the_big_generators_build_the_stripe_index_at_the_shipped_thresholds() {
        for kind in BIG_KINDS {
            let report = std::thread::Builder::new().stack_size(256 << 20).spawn(move || fuzz_kind(kind, 1, BIG_KIND_SHARE * 3)).expect("the thread starts").join().expect("the fuzz returns");
            assert!(report.different.is_empty(), "{kind}: {:?}", report.different.first());
            assert!(report.stripe_builds > 0, "{kind} never built the stripe index");
            assert!(report.ael_block_splits > 0, "{kind} never split a block of the active edge list");
        }
    }

}
