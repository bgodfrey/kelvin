use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use super::clipper as shipped;
use super::clipper_oracle as oracle;
use super::shape_line_chain::ClipperZValue;

pub type ZFn<'a> = &'a dyn Fn(&mut Vec<ClipperZValue>, &shipped::Point64, &shipped::Point64, &shipped::Point64, &shipped::Point64, &mut shipped::Point64);

pub type NeutralPaths = Vec<Vec<(i64, i64, i64)>>;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TreeDump {
    pub points: Vec<(i64, i64, i64)>,
    pub children: Vec<TreeDump>,
}

#[derive(Debug, Clone, Copy)]
pub struct BooleanCase {
    pub clip_type: u8,
    pub fill_rule: u8,
    pub preserve_collinear: bool,
    pub reverse_solution: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct OffsetCase {
    pub delta: f64,
    pub arc_tolerance: f64,
    pub miter_limit: f64,
    pub simplify: bool,
}

pub const CLIP_TYPES: [&str; 4] = ["union", "difference", "intersection", "xor"];

static BOOLEAN_CALLS: AtomicU64 = AtomicU64::new(0);
static OFFSET_CALLS: AtomicU64 = AtomicU64::new(0);
static MISMATCHES: AtomicU64 = AtomicU64::new(0);
static GUARD_HITS: AtomicU64 = AtomicU64::new(0);
static REFERENCE_WOULD_OVERFLOW: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static THREAD_GUARD_HITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn note_split_owner_guard_hit() {
    GUARD_HITS.fetch_add(1, Ordering::Relaxed);
    THREAD_GUARD_HITS.with(|cell| cell.set(cell.get() + 1));
}

pub fn take_thread_guard_hits() -> u64 {
    THREAD_GUARD_HITS.with(|cell| cell.replace(0))
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Verdict {
    Equal,
    Different,
    ReferenceWouldOverflow,
}

pub fn catch_reference_overflow<T>(run: impl FnOnce() -> T) -> Result<T, oracle::ReferenceWouldOverflow> {
    oracle::reset_reference_recursion();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(value) => Ok(value),
        Err(payload) if payload.is::<oracle::ReferenceWouldOverflow>() => Err(oracle::ReferenceWouldOverflow),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

pub fn judge<T>(reference: Result<T, oracle::ReferenceWouldOverflow>, shipped_guard_hits: u64, same: impl FnOnce(&T) -> bool) -> Verdict {
    match reference {
        Ok(value) if shipped_guard_hits == 0 && same(&value) => Verdict::Equal,
        Ok(_) => Verdict::Different,
        Err(_) if shipped_guard_hits > 0 => Verdict::ReferenceWouldOverflow,
        Err(_) => Verdict::Different,
    }
}
static FIRST_MISMATCHES: Mutex<Vec<String>> = Mutex::new(Vec::new());
const KEPT_MISMATCHES: usize = 32;

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub boolean_calls: u64,
    pub offset_calls: u64,
    pub mismatches: u64,
    pub split_owner_guard_hits: u64,
    pub reference_would_overflow: u64,
    pub first_mismatches: Vec<String>,
}

static FORCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn turn_on() {
    FORCED.store(true, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    static FROM_ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    FORCED.load(Ordering::Relaxed) || *FROM_ENV.get_or_init(|| std::env::var_os("KELVIN_KERNEL_DIFF").is_some_and(|value| value == "1"))
}

pub fn report() -> Report {
    Report {
        boolean_calls: BOOLEAN_CALLS.load(Ordering::Relaxed),
        offset_calls: OFFSET_CALLS.load(Ordering::Relaxed),
        mismatches: MISMATCHES.load(Ordering::Relaxed),
        split_owner_guard_hits: GUARD_HITS.load(Ordering::Relaxed),
        reference_would_overflow: REFERENCE_WOULD_OVERFLOW.load(Ordering::Relaxed),
        first_mismatches: FIRST_MISMATCHES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone(),
    }
}

pub fn reset() {
    BOOLEAN_CALLS.store(0, Ordering::Relaxed);
    OFFSET_CALLS.store(0, Ordering::Relaxed);
    MISMATCHES.store(0, Ordering::Relaxed);
    GUARD_HITS.store(0, Ordering::Relaxed);
    REFERENCE_WOULD_OVERFLOW.store(0, Ordering::Relaxed);
    FIRST_MISMATCHES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
}

fn record_mismatch(text: String) {
    MISMATCHES.fetch_add(1, Ordering::Relaxed);
    let mut kept = FIRST_MISMATCHES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if kept.len() < KEPT_MISMATCHES {
        kept.push(text);
    }
}

pub fn format_boolean_case(case: &BooleanCase, subject: &NeutralPaths, clip: &NeutralPaths) -> String {
    let rings = |paths: &NeutralPaths| paths.iter().map(|ring| ring.iter().map(|p| format!("{},{}", p.0, p.1)).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(";");
    format!("{},{},{},{}|{}|{}", case.clip_type, case.fill_rule, case.preserve_collinear as u8, case.reverse_solution as u8, rings(subject), rings(clip))
}

macro_rules! dump_tree {
    ($name:ident, $m:ident) => {
        pub fn $name(tree: &$m::PolyTree64) -> TreeDump {
            fn node(tree: &$m::PolyTree64, index: usize) -> TreeDump {
                TreeDump {
                    points: if index == $m::PolyTree64::ROOT { Vec::new() } else { tree.polygon(index).iter().map(|p| (p.x, p.y, p.z)).collect() },
                    children: tree.childs(index).iter().map(|&child| node(tree, child)).collect(),
                }
            }
            node(tree, $m::PolyTree64::ROOT)
        }
    };
}

dump_tree!(dump_shipped, shipped);
dump_tree!(dump_oracle, oracle);

pub fn neutral_from_shipped(paths: &shipped::Paths64) -> NeutralPaths {
    paths.iter().map(|path| path.iter().map(|p| (p.x, p.y, p.z)).collect()).collect()
}

fn oracle_paths(paths: &NeutralPaths) -> oracle::Paths64 {
    paths.iter().map(|path| path.iter().map(|&(x, y, z)| oracle::Point64::new_z(x, y, z)).collect()).collect()
}

fn oracle_clip_type(index: u8) -> oracle::ClipType {
    [oracle::ClipType::Union, oracle::ClipType::Difference, oracle::ClipType::Intersection, oracle::ClipType::Xor][index as usize]
}

fn oracle_fill_rule(index: u8) -> oracle::FillRule {
    [oracle::FillRule::NonZero, oracle::FillRule::EvenOdd, oracle::FillRule::Positive, oracle::FillRule::Negative][index as usize]
}

pub struct OracleRun {
    pub accepted: bool,
    pub tree: TreeDump,
    pub z_values: Vec<ClipperZValue>,
}

pub fn run_oracle_boolean(case: &BooleanCase, subject: &NeutralPaths, clip: &NeutralPaths, z: Option<(Vec<ClipperZValue>, ZFn<'_>)>) -> Result<OracleRun, oracle::ReferenceWouldOverflow> {
    catch_reference_overflow(|| run_oracle_boolean_unbounded(case, subject, clip, z))
}

fn run_oracle_boolean_unbounded(case: &BooleanCase, subject: &NeutralPaths, clip: &NeutralPaths, z: Option<(Vec<ClipperZValue>, ZFn<'_>)>) -> OracleRun {
    let subject = oracle_paths(subject);
    let clip = oracle_paths(clip);
    let (mut z_values, z_fn) = match z {
        Some((values, f)) => (values, Some(f)),
        None => (Vec::new(), None),
    };
    let mut tree = oracle::PolyTree64::new();
    let accepted = {
        let mut clipper = oracle::Clipper64::new();
        clipper.set_preserve_collinear(case.preserve_collinear);
        clipper.set_reverse_solution(case.reverse_solution);
        clipper.add_subject(&subject);
        clipper.add_clip(&clip);
        if let Some(z_fn) = z_fn {
            let z_values = &mut z_values;
            clipper.set_z_callback(Some(Box::new(move |e1bot, e1top, e2bot, e2top, pt| {
                let to_shipped = |p: &oracle::Point64| shipped::Point64 { x: p.x, y: p.y, z: p.z };
                let mut out = to_shipped(pt);
                z_fn(z_values, &to_shipped(e1bot), &to_shipped(e1top), &to_shipped(e2bot), &to_shipped(e2top), &mut out);
                pt.z = out.z;
            })));
        }
        clipper.execute_tree(oracle_clip_type(case.clip_type), oracle_fill_rule(case.fill_rule), &mut tree, &mut oracle::Paths64::new())
    };
    OracleRun { accepted, tree: dump_oracle(&tree), z_values }
}

pub struct ShippedBoolean<'a> {
    pub tree: &'a shipped::PolyTree64,
    pub accepted: bool,
    pub guard_hits: u64,
    pub z_after: Option<&'a [ClipperZValue]>,
}

pub fn boolean_verdict(case: &BooleanCase, subject: &NeutralPaths, clip: &NeutralPaths, z_before: Option<(&[ClipperZValue], ZFn<'_>)>, out: &ShippedBoolean<'_>) -> Verdict {
    let reference = run_oracle_boolean(case, subject, clip, z_before.map(|(values, f)| (values.to_vec(), f)));
    let tree = dump_shipped(out.tree);
    judge(reference, out.guard_hits, |run| run.accepted == out.accepted && run.tree == tree && out.z_after.is_none_or(|after| after == run.z_values.as_slice()))
}

pub fn check_boolean(case: &BooleanCase, subject: &shipped::Paths64, clip: &shipped::Paths64, z_before: Option<(&[ClipperZValue], ZFn<'_>)>, z_after: Option<&[ClipperZValue]>, tree: &shipped::PolyTree64, accepted: bool) {
    BOOLEAN_CALLS.fetch_add(1, Ordering::Relaxed);
    let guard_hits = take_thread_guard_hits();
    let (subject, clip) = (neutral_from_shipped(subject), neutral_from_shipped(clip));
    match boolean_verdict(case, &subject, &clip, z_before, &ShippedBoolean { tree, accepted, guard_hits, z_after }) {
        Verdict::Equal => {}
        Verdict::ReferenceWouldOverflow => {
            REFERENCE_WOULD_OVERFLOW.fetch_add(1, Ordering::Relaxed);
        }
        Verdict::Different => record_mismatch(format!("boolean {}", format_boolean_case(case, &subject, &clip))),
    }
}

pub fn run_oracle_offset(inputs: &[(NeutralPaths, u8, u8)], case: &OffsetCase) -> Result<TreeDump, oracle::ReferenceWouldOverflow> {
    catch_reference_overflow(|| run_oracle_offset_unbounded(inputs, case))
}

fn run_oracle_offset_unbounded(inputs: &[(NeutralPaths, u8, u8)], case: &OffsetCase) -> TreeDump {
    let join_types = [oracle::JoinType::Square, oracle::JoinType::Bevel, oracle::JoinType::Round, oracle::JoinType::Miter];
    let end_types = [oracle::EndType::Polygon, oracle::EndType::Joined, oracle::EndType::Butt, oracle::EndType::Square, oracle::EndType::Round];
    let mut offset = oracle::ClipperOffset::default();
    for (paths, join, end) in inputs {
        offset.add_paths(&oracle_paths(paths), join_types[*join as usize], end_types[*end as usize]);
    }
    offset.set_arc_tolerance(case.arc_tolerance);
    offset.set_miter_limit(case.miter_limit);
    let mut tree = oracle::PolyTree64::new();
    if case.simplify {
        let mut paths = oracle::Paths64::new();
        offset.execute(case.delta, &mut paths);
        let mut clipper = oracle::Clipper64::new();
        clipper.set_preserve_collinear(false);
        clipper.set_reverse_solution(false);
        clipper.add_subject(&paths);
        clipper.execute_tree(oracle::ClipType::Union, oracle::FillRule::Positive, &mut tree, &mut oracle::Paths64::new());
    } else {
        offset.execute_tree(case.delta, &mut tree);
    }
    dump_oracle(&tree)
}

pub fn join_index(join: shipped::JoinType) -> u8 {
    match join {
        shipped::JoinType::Square => 0,
        shipped::JoinType::Bevel => 1,
        shipped::JoinType::Round => 2,
        shipped::JoinType::Miter => 3,
    }
}

pub fn end_index(end: shipped::EndType) -> u8 {
    match end {
        shipped::EndType::Polygon => 0,
        shipped::EndType::Joined => 1,
        shipped::EndType::Butt => 2,
        shipped::EndType::Square => 3,
        shipped::EndType::Round => 4,
    }
}

pub fn check_offset(inputs: &[(NeutralPaths, u8, u8)], case: &OffsetCase, tree: &shipped::PolyTree64) {
    OFFSET_CALLS.fetch_add(1, Ordering::Relaxed);
    let guard_hits = take_thread_guard_hits();
    let dumped = dump_shipped(tree);
    let verdict = judge(run_oracle_offset(inputs, case), guard_hits, |reference| *reference == dumped);
    if verdict == Verdict::ReferenceWouldOverflow {
        REFERENCE_WOULD_OVERFLOW.fetch_add(1, Ordering::Relaxed);
    }
    if verdict == Verdict::Different {
        let rings = inputs
            .iter()
            .map(|(paths, join, end)| format!("{join},{end}:{}", format_boolean_case(&BooleanCase { clip_type: 0, fill_rule: 0, preserve_collinear: false, reverse_solution: false }, paths, &Vec::new())))
            .collect::<Vec<_>>()
            .join(" ## ");
        record_mismatch(format!("offset delta {} arc {} miter {} simplify {} :: {rings}", case.delta, case.arc_tolerance, case.miter_limit, case.simplify));
    }
}
