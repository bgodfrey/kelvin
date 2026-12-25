use std::cell::Cell;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counter {
    WorldBuilds,
    BoardClones,
    NodeBranches,
    BranchItemsCopied,
    CollisionPairs,
    ShoveIterations,
    RulesBuilds,
    TuningItemsBuilt,
    NsBoardClone,
    NsRulesBuild,
    NsIfaceNew,
    NsWorldSync,
    NsRulesExpr,
    NsRulesEngine,
    NsResolver,
    NsLength,
    NsSyncPads,
    NsSyncTracks,
    NsSyncOther,
    NsRulesSettings,
    NsRulesDummies,
    NsRulesClasses,
    Timeouts,
    PairsInWalkaround,
    PairsInShove,
    PairsInOptimizer,
    NsWalkaround,
    NsShove,
    NsOptimizer,
    PlaceRuleChecks,
}

const NAMES: [(&str, Counter); 30] = [
    ("world_builds", Counter::WorldBuilds),
    ("board_clones", Counter::BoardClones),
    ("node_branches", Counter::NodeBranches),
    ("branch_items_copied", Counter::BranchItemsCopied),
    ("collision_pairs", Counter::CollisionPairs),
    ("shove_iterations", Counter::ShoveIterations),
    ("rules_builds", Counter::RulesBuilds),
    ("tuning_items_built", Counter::TuningItemsBuilt),
    ("ns_board_clone", Counter::NsBoardClone),
    ("ns_rules_build", Counter::NsRulesBuild),
    ("ns_iface_new", Counter::NsIfaceNew),
    ("ns_world_sync", Counter::NsWorldSync),
    ("ns_rules_expr", Counter::NsRulesExpr),
    ("ns_rules_engine", Counter::NsRulesEngine),
    ("ns_resolver", Counter::NsResolver),
    ("ns_length", Counter::NsLength),
    ("ns_sync_pads", Counter::NsSyncPads),
    ("ns_sync_tracks", Counter::NsSyncTracks),
    ("ns_sync_other", Counter::NsSyncOther),
    ("ns_rules_settings", Counter::NsRulesSettings),
    ("ns_rules_dummies", Counter::NsRulesDummies),
    ("ns_rules_classes", Counter::NsRulesClasses),
    ("timeouts", Counter::Timeouts),
    ("pairs_in_walkaround", Counter::PairsInWalkaround),
    ("pairs_in_shove", Counter::PairsInShove),
    ("pairs_in_optimizer", Counter::PairsInOptimizer),
    ("ns_walkaround", Counter::NsWalkaround),
    ("ns_shove", Counter::NsShove),
    ("ns_optimizer", Counter::NsOptimizer),
    ("place_rule_checks", Counter::PlaceRuleChecks),
];

thread_local! {
    static COUNTS: [Cell<u64>; 30] = const { [const { Cell::new(0) }; 30] };
}

pub fn bump(counter: Counter) {
    add(counter, 1);
}

pub fn add(counter: Counter, n: u64) {
    COUNTS.with(|counts| {
        let cell = &counts[counter as usize];
        cell.set(cell.get() + n);
    });
}

pub fn get(counter: Counter) -> u64 {
    COUNTS.with(|counts| counts[counter as usize].get())
}

pub fn reset() {
    COUNTS.with(|counts| counts.iter().for_each(|cell| cell.set(0)));
}

pub fn snapshot() -> Vec<(&'static str, u64)> {
    NAMES.iter().map(|(name, counter)| (*name, get(*counter))).collect()
}

pub struct Span(Counter, Instant);

pub fn span(counter: Counter) -> Span {
    Span(counter, Instant::now())
}

impl Drop for Span {
    fn drop(&mut self) {
        add(self.0, self.1.elapsed().as_nanos() as u64);
    }
}

pub struct Phase {
    pairs: Counter,
    start: u64,
    _time: Span,
}

pub fn phase(pairs: Counter, time: Counter) -> Phase {
    Phase { pairs, start: get(Counter::CollisionPairs), _time: span(time) }
}

impl Drop for Phase {
    fn drop(&mut self) {
        add(self.pairs, get(Counter::CollisionPairs) - self.start);
    }
}
