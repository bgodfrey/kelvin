# 022-incremental-drc

Lane brief: `~/kelvin-build/briefs/022-incremental-drc.md` (replaces row 10 `022-speculative-checks`). Branch `022-incremental-drc` from `main` at e2f7c9b3b4. PC seat `seat-app5`. Evidence: `~/kelvin-build/022/incremental-drc/`.

## Findings before code

- The Checks panel runs `DrcInput::run` (core/checks.rs) after `DrcInput::refill_zones` when "Refill zones" is on (the default). That pair is the reference the incremental path must equal.
- The agent tool surface already has an incremental DRC: `ax/scene.rs` (`Scene`, `ScopedDrc`, `Narrowing`, `examine_items`, `examine_near`) with a random-edit walk test (`ax/tests/narrow.rs`). It is not the Checks result: it skips 18 codes (`REGION_SKIPS`: unconnected, isolated copper, creepage, parity, length, skew, slivers ...), reports every error (no error limits), forces `report_all_track_errors = true` and mm units, and returns `Found`, not `Violation`.
- KiCad 10 refills zones on edit only with `m_AutoRefillZones` (default false; board_commit.cpp:231). Kelvin has no such setting. Decision: the check after an edit refills on a scratch copy only; the document's fills never change without the user's refill (the explicit Run of Checks keeps its merge, as before).
- The full run's board marker uses a random board uuid per run (`BoardState.board_uuid`); the incremental state keeps one uuid across updates so marker keys stay stable.

## Design (engine first)

`crates/engine/src/pcb/drc/incremental/`: a `Checked` base (live board, checked board, provider-tagged violations without error limits, settings key) and `update`:

1. Board-wide change (settings, nets, layers, outline, rule areas, rules that read places, cross-referenced text, duplicate uuids, a key change) → full run.
2. Zones: refill only the zones whose area meets the edit, spread to zones a changed fill reaches (fixpoint); unchanged zones keep the checked fills.
3. DRC on the whole new board with the engine narrowed to the dirty boxes (changed items before and after, refilled zones, inflated by the largest clearance any rule asks); providers that honour narrowing are merged (old violations outside the dirty region kept, fresh ones inside taken); every other provider runs whole and replaces its old results.
4. Error limits: see "Limits" under Done (the first idea, an unlimited update, was dropped: jetson's full run caps library parity).

## Probe (debug build, seat-app5, 2026-12-20)

`probe_full_check_timing` (removed after): pic_programmer refill 0.65 s + DRC 0.21 s; jetson refill 17.44 s + DRC 7.49 s (providers 6.0 s in parallel, connectivity 0.5 to 0.9 s). Jetson's full run already caps `lib_footprint_mismatch` (199): limits need per-code handling.

## Done

- Engine: `crates/engine/src/pcb/drc/incremental/` (`mod.rs` orchestration, `diff.rs` board diff and `same_frame` moved from `ax/scene.rs`, `fills.rs` carry and partial refill, `merge.rs` provider scopes, plan, merge, limits). Hook: `DrcInput::check_after_edit` (core/checks.rs).
- Provider scopes: Nets (connection_width, zone_connections: nets of changed items, old and new; both read the engine's net hook), Near (copper_clearance, edge_clearance, disallow: affected = item changed, or item of an old violation of these providers, or position in the dirty boxes; every old Near finding is re-examined, around its position inflated by the reach (its items' boxes made a zone or the board outline widen the check to the whole board on jetson), so Near findings always come fresh), Whole (every other provider, rerun with real limits). The item and track providers (annular_width, hole_size, via_diameter, track_width, track_segment_length, text_dims, text_mirroring, connectivity) run whole: on jetson they take 0.28 s together in sequence (debug), and narrowing them put re-examined findings out of KiCad's order (32 of 140 sampled updates).
- Order: the merged list equals the full run's order. Whole and Near findings are all fresh, and a narrowed run keeps the full run's order with gaps; a provider that would mix kept and fresh findings (only Nets can) falls back to a full run. The differential test compares the order (break-checked: reversing the provider sort gives MISORDERED on every update).
- Limits: the update runs with KiCad's limits. A code that only Whole providers emit is exact even when capped (jetson's library parity). A code that a narrowed provider emits must stay under its limit after the merge, and must not have been capped in the base, else the update falls back to a full run.
- Refill: the full refill propagates nets over the live board's own (stale) fills before it fills (`update_teardrops` → `ConnectivityData::build`), and sets conditional flashing from those nets. The update does the same on the live copy, then carries the checked fills of unchanged zones, recomputes flashing, and diffs against the checked board: only zones on a copper layer of a copper difference (copper drawings, tracks, vias, zones, footprints whose copper parts differ, including nets and flashing that propagation changed) whose box meets the difference inflated by the reach are refilled, with a connectivity that keeps the propagated nets (`fill_board_zones_subset_keeping_nets`); spreads to zones a changed fill reaches (joint refill of the union, to a fixpoint). Falls back to a full run where teardrops can form (teardrop zones, a pad or via with teardrops on, track or T-junction teardrops on in the design settings).
- Refill limit: a refill that needs more than four zones falls back to a full run. The fill memo ages every entry by pass, so partial refills of many planes missed it and took 11 to 27 s on jetson where a full run took 8 to 18 s.
- Fast path: an edit that changed no track, footprint, zone or copper drawing cannot change propagation, flashing or fills; the update takes those from the checked board and skips the preparation (1.7 s on jetson).
- Bug found by the differential test (run 5, 21 mismatches on 3 boards): a new via inside a ground plane took GND in the update (propagated over the previous check's fills) and stayed netless in the full run (propagated over the live board's stale fills). Fixed by the propagation above; the same seed then gave 0 mismatches.
- App: `crates/app/src/shell/checks/after_edit.rs` (`poll_after_edit` in `poll_shell`): starts after a finished edit when Checks is open, a design check ran before, no edit in progress (`engine.drafting()` or `tools::gesture_active`: a drag, a route, a drawing), no explicit run or fill, parity off; runs on the low-priority background pool with a cancel handle; a drag or draft that starts while it runs cancels it (the base is kept, the check runs again after the drag); the explicit Run cancels it too. The explicit Run without parity goes through `check_after_edit(None, ..)` and seeds the base; the fills it merges rebase the base (`checked_fills_merged`).
- Deviation entry: `docs/deviations.md`, "The design checks update after each finished edit while Checks is open" (named for the orchestrator).

## Gate numbers (head 7c13165d3e, seat-app5, debug build)

- Merge gates on 7c13165d3e: `cargo check --workspace --all-targets` exit 0; `cargo xtask comments` 0, `dead-pub` 0, `dup-fn` 0, `swallow` 0, `test-bar` 0; `theme-check` 0 (on 1a583a3800, the last app change). `021-size-check.py`: 0 over.
- Targeted tests: `cargo te -- pcb::drc:: ax:: core::checks zone_fill threads` 288 passed, 0 failed, 44 ignored (23cf730879; later commits change only the refill limit and test logging); `cargo test -p kelvin-app --bin kelvin-app checks::` 30 passed (1a583a3800).
- Differential test, full scale, default settings (refill on, first error per track), seed 0x2545f4914f6cdd1d; every edit compared marker for marker and in order with the Checks panel's full run (refill of every zone, then DRC):

| Board | Edits | Mismatches | Updated | Fell back to a full run |
| --- | --- | --- | --- | --- |
| pic_programmer | 300 | 0 | 258 | keepout 11, edge line 11, constraint 8, severity 8, undo 4 |
| StickHub | 200 | 0 | 142 | keepout 9, add via 6, edge line 6, track layer 6, delete via 2, move footprint 4, move via 5, constraint 5, severity 7, turn footprint 2, undo 6 |
| video | 150 | 0 | 128 | keepout 4, edge line 6, constraint 4, severity 4, undo 4 |
| zone_filler | 150 | 0 | 114 | keepout 8, edge line 5, move a field 7, move footprint 10, turn footprint 3, undo 3 |
| intersectingzones | 150 | 0 | 118 | constraint 13, severity 13, undo 6 |
| notched_zones | 150 | 0 | 101 | keepout 5, add via 8, edge line 4, track layer 7, track net 1, delete via 3, move footprint 9, move via 3, turn footprint 4, undo 5 |
| solder_mask_bridge_test | 150 | 0 | 126 | keepout 6, edge line 4, constraint 5, severity 6, undo 3 |
| multinetclasses_drc | 150 | 0 | 131 | keepout 5, edge line 3, constraint 4, severity 5, undo 2 |
| jetson-agx-thor-baseboard | 20 | 0 | 14 | add via 1, edge line 1, move footprint 1, severity 1, turn footprint 1, undo 1 |
| Total | 1,420 | 0 | 1,132 | 288 |

- Other settings (on 1a583a3800, 30 % scale, 8 boards): every track error reported, 420 edits, 0 mismatches (StickHub fell back on 22 of 60); refill off, 420 edits, 0 mismatches (video fell back on 26 of 45). The fallback reasons in those two settings were not broken down.
- Why the fallbacks: (`diff::changes` refuses these by design) a keepout is a rule area and an edge line changes the outline; a constraint or severity change is a settings change; an undo falls back when it reverses one of those or changes the order of kept items; on zone_filler, footprint, field and turn edits touch footprints that hold a rule area or a drawing on an outline layer; vias, layer changes and footprint moves on StickHub, notched_zones and jetson reach more than four zones (the refill limit).
- Break-checks: the set comparison failed with 21 mismatches on 3 boards before the net propagation fix (commit 31ef851705, the run-5 log); the order comparison fails on every update with the provider sort reversed in `Plan::merge`; the app test fails at its drag assert without the cancel, at its drag assert without the gesture guard, at its draft assert without the draft guard, and at "the finished edit starts a check" when the stamp test is always false.
- Memory of the base (`held_bytes`: checked fills that differ from the live board plus the noted findings): jetson 4.65 MB at most over 20 edits; video 1.09 MB; others under 0.4 MB.
## Timing, round 1 (debug build, seat-app5, a loaded shared PC: indicative, not a benchmark)

jetson-agx-thor-baseboard, same seed, same 20 edits, each edit checked once: time from the finished edit to the Checks result, incremental check (`KELVIN_EDIT_TIMING=incremental`) against the panel's full run (`=full`: refill of every zone with the fill memo warm, then DRC):

| Edit | Incremental | Path | Full run |
| --- | --- | --- | --- |
| add a copper line | 7.39 s | updated, 0 zones | 8.25 s |
| add a track | 8.22 s | updated, 1 zone | 8.54 s |
| move a track | 7.66 s | updated, 1 zone | 8.88 s |
| add a user line | 6.43 s | updated, no copper | 8.36 s |
| add a silk line | 6.06 s | updated, no copper | 8.42 s |
| add a user line | 6.02 s | updated, no copper | 8.18 s |
| widen a track | 8.84 s | updated, 1 zone | 9.36 s |
| move a zone corner | 8.08 s | updated, 2 zones | 8.27 s |
| move a footprint | 9.90 s | full (7 zones) | 8.35 s |
| turn a footprint | 10.35 s | full (9 zones) | 8.66 s |
| add a via | 18.42 s | full (15 zones) | 18.17 s |

- A typical single-item edit on jetson: 6.0 to 6.4 s for an edit without copper (25 % under the full run), 7.4 to 8.8 s for a track edit (3 to 14 % under). Edits that would refill more than four zones fall back and cost up to 1.7 s more than a full run (the update's preparation runs before the fallback).
- pic_programmer (300 edits each): median 0.254 s incremental against 0.251 s full. Edits away from the ground plane take 0.18 to 0.21 s against about 0.25 s; edits that refill the plane take 0.7 to 0.8 s, as the full run does (the plane fill itself is 0.55 s in both paths).
- Where the update's time goes on jetson (phase trace): preparation 1.5 to 2.6 s for a copper edit (net propagation, flashing, diff; 0.02 s on the no-copper fast path), load 0.5 to 1.2 s (DRC board and connectivity), DRC 4.2 to 5 s wall. The DRC floor is set by providers that run whole or have whole phases, in parallel: copper_clearance's copper tree (1.1 s) and zones-to-zones phase (1.8 s), sliver_checker (3 to 4 s), diff_pair_coupling (about 3 s in parallel), solder_mask, misc, silk_clearance.
- Drag (jetson, debug, 240 `moved` calls per sample, the generator in `~/kelvin-build/022/incremental-drc/drag_frames_generator.rs`): with a check started just before the drag, which the drag cancels: p50 17.9 and 17.4 ms against 17.5 and 17.1 ms in a later drag with no check; p95 20.0 and 19.5 against 19.2 and 18.8 ms; one 45 ms frame in each first drag, not attributed (first-drag setup or the cancelled check's tail). Before the cancel existed, a check running through the drag gave p50 23.9 against 22.2 ms and max 56 against 27 ms.

## Round 2 (orchestrator's message of 2026-12-21; stopped by the change of plan: Neon's speed plan comes next)

### Done in round 2

- Run caches shared across runs: `Checked` holds the `Arc<RunCaches>` (zone trees, zone segments, narrow spots, text shapes; `pcb/drc/cache.rs`), validated by the `Arc` identity of each fill and evicted after every run. Zone triangulations of the checked board are carried, so unchanged fills keep their identity and `DrcBoard::new` does not triangulate them again.
- sliver_checker narrowed by layer (`DrcEngine::examine_layers`, `find_slivers(board, examined)`), and copper_clearance's zones-to-zones phase narrowed to pairs with a changed zone (`DrcEngine::examine_zones`); zone segments are built lazily per job.
- Exact order for the narrowed findings: `merge::Plan::order` sorts sliver findings by `(provider, layer)` and zone-pair findings by `(provider, layer, rank a, rank b)`, the order of KiCad's loops (`DRC_TEST_PROVIDER_SLIVER_CHECKER::Run` walks the copper layers in order; `testZonesToZones` walks layers, then zone pairs in board order then footprint zones). The merge refuses only when one provider would mix kept and fresh findings that have no order key; `nets_whole` reruns the Nets providers whole when the base holds Nets findings that the update would keep, so that never happens.
- Preparation: one duplicate-uuid scan per update (`diff::duplicated_uuids`, a sorted `u128` list; the base's set is carried) replaces `shares_a_uuid` in every diff (150 ms each); `ConnectivityData::build_before_ratsnest` for the propagation (the ratsnest never writes nets); flashing writes a pad or via only when its overrides change (`zone_fill/flashing.rs`), so footprint `Arc`s stay shared, and the reevaluation uses the fill memo (0.7 s to 0.06 to 0.17 s on jetson).
- Fill memo: a partial refill ends with `Pass::Partial` (`zone_fill/memo.rs`, `geom/memo.rs::end_partial_pass`): it evicts to the budget and does not age the entries of zones it did not touch.
- Fallback decided before any work: `incremental::decide` (`pcb/drc/incremental/mod.rs`) returns `Fallback::{RulesReadPlaces, CrossReferences, CappedBefore, BoardWide, ReachGrows, Teardrops, ManyZones}` from the live boards alone, before the clone, propagation, refill or DRC. `ManyZones` counts the zones that the live diff reaches (`fills::zones_to_refill`) against `fills::MOST_REFILLED` (4); when the refill's spread later grows past four, the refill takes every zone once (no repeated fixpoint passes), so it costs one full refill at most. `ReachGrows` compares the board inputs of `reach()` (zone clearance, thermal gap, minimum width and spoke width, pad and footprint clearance overrides, a barcode's presence: `reach_inputs`); rules, netclasses and design settings are in the key or in `same_frame`. Three fallbacks stay after work because only the work can show them: `FillUnsettled` (the refill reports a rules error or does not converge), `Limits` (a narrowed code reaches its error limit in the merged list), and `ReachGrows` once more after the checks as a backstop (it cannot trigger when `reach_inputs` did not grow). `Taken::Full(Fallback)` names the reason; the differential test tallies fallbacks by edit kind and reason.
- Small pure functions for the formal model: dirty region `merge::dirty_region` (changed boxes inflated by `EXACT_REACH`), radius `mod.rs::reach` with `cache.rs::max_clearances`, nets touched `merge::touched` (items, boxes and nets of the diff plus renets of the base and the run), near region `merge::near_region`, zone selection `fills::zones_to_refill` and `fills::reached`, layers `merge::copper_layers`, zone ranks `merge::zone_order`, fallback decision `mod.rs::decide`, merge and sort `merge::Plan::merge` and `Plan::order`, scope `merge::scope`.
- Backstop: no output reads an updated result. `Checks::updated_after_edit` is set when an after-edit update reaches the panel (`after_edit.rs::collect_after_edit`) and cleared by a full run or a failed run (`run.rs::finish_check`). While it is set, Save of the DRC report runs a full check (`DrcInput::full_report`: refill on a copy when the panel refills, then the report of `DrcInput::report`) instead of writing the shown markers (KiCad's behaviour, kept when the panel shows a full run); the notice before a fab output (`job_run::drc_notice`: plot, drill, positions, STEP; `plot_board.rs::risk`; the jobset's export line) asks for a full run. The `drc.report` query, the jobs, the CLI and the plugin exports never take a `Checked`: only `crates/app/src/shell/checks/{after_edit,run}.rs` call `check_after_edit`. Contract test: `shell::checks::after_edit::tests::a_result_updated_after_an_edit_never_reaches_a_saved_report_or_passes_the_check_before_a_fab_output` empties the shown markers after an update, then asserts that the fab notice asks for a full run and that the saved report equals the report saved after an explicit full run.

### Locality argument for each narrowed provider

Common preconditions, all checked in `decide` before any work: the rules read no places (`merge::rules_are_local`, `ax::region::RuleReach`), no text cross-references, no change of settings, nets, layers, outline, rule area or a footprint holding one (`diff::changes` returns `None`; `same_frame`), no duplicate uuid among the changed items, and the board inputs of the reach did not grow. Then the rules, the netclasses and every constraint are those of the base, and an item that the diff does not name is identical in both boards, its net included: the checked diff compares the propagated boards (`base.checked` against the update's board after `build_before_ratsnest`), so a net that propagation changes shows as a changed track or drawing with its old and new net, and a fill that the refill changes shows as a changed zone.

The radius `reach` (`pcb/drc/incremental/mod.rs::reach`): the largest of the board clearance (`cache.rs::max_clearance_value`: worst Clearance, PhysicalClearance, PhysicalHoleClearance, HoleClearance, EdgeClearance and HoleToHole constraints, design minimums, zone clearances, pad and footprint overrides), the physical clearance (`max_physical_clearance_value`), the worst silk, courtyard, edge and hole-to-hole constraints, the silk clearance, the mask expansion and mask-to-copper clearance, and each zone's thermal gap, minimum width and spoke width; plus `EXACT_REACH` (1 mm) for rounding and arc approximation. Every distance a narrowed provider tests is one of these constraints, so two items farther apart than `reach` cannot form a finding. The update uses `max(reach of the run, base.reach)`.

The dirty region `D` (`Plan::of`): each changed item's box before and after (`Changes::boxes`; footprints with all their children; zones by their outline box, which contains the fill), each renetted item's box, inflated by `EXACT_REACH`. The near region `N`: `D` inflated by the reach, plus the position of each base Near finding (not zone pairs) inflated by the reach.

| Provider (scope) | What a finding reads | Radius beyond which an edit cannot change it | Why the narrowing covers it |
| --- | --- | --- | --- |
| copper_clearance, items (Near) | two copper items (track, via, pad, copper shape or text, zone fill) and the clearance constraint between them; with first-error-per-track, the other findings of the same track | `reach` (the clearance constraints and the hole clearances are in `max_clearance_value`) | A finding with a changed item: that item's box is in `D` ⊂ `N`, so it is examined (`examines_near`, copper_clearance.rs:850, :922) and tested against every neighbour in the copper tree. A finding of two unchanged items existed in the base (same geometry, same rules), so its items are in `near_items` and its position box inflated by the reach meets both items' boxes; the item is examined and the finding comes fresh. Every base Near finding is replaced (`affected`), so a finding that no longer holds is not kept; fresh findings outside `affected` duplicate kept ones and are dropped. A changed fill is a changed zone: its outline box, which contains the fill, is in `D`. |
| copper_clearance, zone to zone (Near, by zone pair) | the fills of two zones on one layer and their clearance | none: a pair finding depends on the two fills only | Fills of unchanged zones are identical (carried by `Arc`); every pair with a zone of the diff (`edit.zones`: changed outline or properties, or a refilled fill that differs) is re-examined (`examines_zone`, copper_clearance.rs:696), the old findings of those pairs are replaced, and the others are kept. Order by `(layer, rank a, rank b)` restores KiCad's loop order. |
| edge_clearance (Near) | one item and the board edges (Edge.Cuts, Margin) with the edge clearance constraint; silk against the edges | `reach` (worst EdgeClearance, `copper_edge_clearance`, silk clearance) | The edges never change in an update (an outline layer in the diff is `BoardWide`). A finding reads one item; a changed item's box is in `D` ⊂ `N` (`examines_near`, edge_clearance.rs:518); an unchanged item's finding is in the base and is re-examined at its position. |
| disallow (Near) | one item and one rule area (keepout) with its disallow flags and layers | 0 beyond the item's box (containment), `EXACT_REACH` for rounding | Rule areas never change in an update (a rule area, or a footprint holding one, in the diff is `BoardWide`). A finding reads one item; same coverage as edge_clearance (disallow.rs:106). |
| connection_width (Nets) | all copper of one net on one layer (its polygon set) and the connection width constraint | the whole net | `Plan.nets` holds the old and new net of every changed item and of every renetted item (`touched`). A net not in it has no changed item and no refilled fill that differs (a differing fill is a changed zone, with its net), so its polygon is identical and its findings are kept; the nets in it are rerun (`examines_net`, connection_width.rs:204) and their old findings replaced. |
| zone_connections (Nets) | one zone's fill, the pads of its net inside it, and the thermal spoke constraint | the zone and the pads of its net | The provider examines a zone when its net is in `Plan.nets` (zone_connections.rs:211). A zone with an untouched net has no changed fill, outline or pad of its net, so its findings are identical. |
| sliver_checker (Layers) | the union of every copper item on one layer (`sliver_checker.rs::layer_poly`: tracks, vias, pads, shapes, copper text and fields, zone fills) | the whole layer | `Plan.layers` is the union of the copper layers of the diff (`copper_layers`: a track's layers, a copper drawing's layer, a zone's layers, every copper layer for a footprint whose copper differs, flashing included). A layer not in it has the same items, so its union and findings are identical and kept; the layers in it are recomputed (`find_slivers`) and their findings replaced. Order by `(provider, layer)` is KiCad's layer loop. |

Error limits: a narrowed code whose limit the base reached falls back before work (`CappedBefore`); a narrowed code that reaches its limit in the merged list falls back after the checks (`Limits`), because the full run would stop listing at the limit in its own order.

### Profile data and where the time goes on jetson

Back to back in one debug build (seat-app5, loaded shared PC), jetson-agx-thor-baseboard, the same 20 edits; the build before `decide` and before the refill-all rule (task log bprlo4xmp):

| Edit | Full run | Incremental | Path |
| --- | --- | --- | --- |
| add a copper line | 9.67 s | 2.79 s | updated, 0 zones |
| add a track | 9.05 s | 4.24 s | updated, 1 zone |
| add an edge line | 31.7 s | 21.6 s | full (board-wide) |
| move a track | 9.88 s | 3.92 s | updated, 1 zone |
| add a user line | 11.96 s | 2.33 s | updated, no copper |
| move a footprint | 12.15 s | 10.27 s | updated, 7 zones |
| add a silk line | 9.71 s | 2.40 s | updated, no copper |
| add a track | 9.26 s | 3.08 s | updated, 0 zones |
| add a via | 20.16 s | 27.82 s | updated, 15 zones |
| move a zone corner | 9.30 s | 6.32 s | updated, 2 zones |
| add a user line | 9.32 s | 3.08 s | updated, no copper |
| widen a track | 9.75 s | 5.76 s | updated, 1 zone |
| turn a footprint | 8.49 s | 12.10 s | updated, 9 zones |
| set a severity | 8.55 s | 10.43 s | full (settings) |
| add a copper line | 8.03 s | 3.60 s | updated, 0 zones |
| undo | 8.47 s | 3.76 s | updated |
| undo | 8.94 s | 10.43 s | full |
| move a field | 13.28 s | 4.05 s | updated, no copper |
| move a track | 12.46 s | 4.76 s | updated, 3 zones |
| undo | 10.58 s | 3.93 s | updated, 3 zones |

- Track, via-free copper and no-copper edits: 2.3 to 5.8 s against 8.0 to 13.3 s (24 to 60 % of the full run; median of the track edits about 40 %). The three edits slower than a full run (via 15 zones, footprint turn 9 zones, footprint move 7 zones near the full run) repeated the refill fixpoint over many planes; `decide` now sends them to a full run before any work (`ManyZones`), and a spread past four zones refills every zone once.
- The fallbacks to a full run cost the full run plus the decision (0.2 s): the board-wide ones (edge line 21.6 against 31.7 s and severity 10.4 against 8.6 s in that log) differ only by the PC's load, since they ran the full path.
- Where an update's 3.9 to 4.2 s go on a jetson track edit (phase trace, `KELVIN_DRC_TRACE=1`): decide 0.2 s (the duplicate-uuid scan 0.19 s), propagation 0.44 s, flashing 0.06 to 0.18 s, diffs 0.005 s each, the refill's connectivity that keeps nets 0.38 to 0.43 s, the fill 0.5 to 1.0 s, the DRC board's connectivity 0.49 s, the DRC tests 1.3 to 1.5 s wall. The three connectivity builds (about 1.3 s together) and the DRC tests are the floor.
- Inside the DRC tests on a track move (sequential CPU per provider, about 6.6 to 6.9 s CPU for 1.4 s wall): disallow 1.04 s (setup 0.30, item loop 0.73, rule evaluation 0.42 s in 7 calls), diff_pair_coupling 0.92, solder_mask 0.88, sliver_checker 0.86 (one layer), misc 0.85, edge_clearance 0.80 (item loop 0.79), copper_clearance 0.77 (copper tree 0.65), courtyard 0.27, silk 0.22.
- Not done (the change of plan stops new narrowing and memo work): reuse of the connectivity between the three builds, diff_pair_coupling by net pair, the item loops of disallow and edge_clearance.

### Gate numbers, round 2

Debug build, seat-app5, the tree of this commit:

- `cargo check --workspace --all-targets`: exit 0, no warning in Kelvin's crates.
- `cargo te -- pcb::drc:: ax:: core::checks zone_fill threads`: 288 passed, 0 failed, 44 ignored. `cargo test -p kelvin-app --bin kelvin-app checks::`: 31 passed (the new contract test included).
- Gates: `comments` 0, `dead-pub` 0, `dup-fn` 0, `swallow` 0, `test-bar` 0, `theme-check` 0. `file-size` 2: `crates/app/src/shell/keymap.rs` (1,441 lines) and `crates/app/src/shell/tools/mod.rs` (1,399 lines) sit below their allow-list entries ("lower the entry"); this branch does not touch either file. `021-size-check.py`: 0 over.
- Break-checks of the contract test: with the save guard removed (`Checker::Design if true`), it fails at the report comparison (the saved report lists 0 violations, the full run's report lists the deleted track's unconnected items); with the fab-notice branch removed, it fails at "an updated result asks for a full check before a fab output"; restored, it passes.
- Differential at 10 % (default settings, 147 edits on 9 boards): 0 mismatches, 0 misordered. Fallbacks by reason: BoardWide (edge line on every board; a footprint holding an outline drawing on zone_filler), NoBase (a severity, constraint or undo that changes the key), ManyZones (via, footprint move and turn on notched_zones, decided before any work). jetson: 2 edits, both updated, median 4.75 s against 9.75 s for the full run.
- Memory, `held_bytes` peak on jetson: **109.9 MB**, over the 48 MB budget of Neon's plan. Breakdown: run caches 85.8 MB (zone trees 59.3 MB, zone segments 18.4 MB, narrow spots 6.0 MB, text shapes 2.1 MB), triangulations of the checked board that the live board does not share 19.4 MB, refilled fills 4.6 MB, findings 0.06 MB. Other boards: video 18.3 MB, pic_programmer 2.2 MB, StickHub 1.8 MB, the rest under 0.4 MB. Reported to the orchestrator before any further cache work.

## Neon's speed and memory plans: combined order (memory-plan.md section 5)

Plans: `~/kelvin-build/022/incremental-drc/speed-plan.md` and `memory-plan.md`. The orchestrator's ruling: `Checked` + `RunCaches` stays at most 48 MB on jetson; nothing that carries caches across checks merges over it; follow section 5 of the memory plan. Main merged at 5226b31a6f + merge (main had the library-table fix 84475366b; the drc-compare bar is now 0 different).

### Speed commit 1 (5226b31a6f)

- connection_width tests a zone's filled area before it builds the zone's tree; matched_length returns at once without Length, Skew or ViaCount rules (after `report_progress(0, 0)`, so a cancel still stops it: the provider cancel test caught the first version); diff_pair_coupling returns at once without DiffPairGap or MaxUncoupled rules, looks up each net's pair once per run, and collects the negative net's segments once per pair.
- Run caches cleared after every check (the carry held 85.8 MB).
- Numbers (debug, seat-app5): `cargo check --workspace --all-targets` 0; differential 10 %: 147 edits, 0 mismatches. held_bytes: jetson 24.1 MB, video 5.2 MB, pic_programmer 0.47 MB.
- Triangulation split (measured): every unshared triangulation of the checked board has a source outline different from the live board's (jetson: same-content 0, different 14.9 MB; video 0 / 3.25 MB; pic_programmer 0 / 0.30 MB). `Vec<Shared<Zone>>` cannot share them; the plan's claim that commit 2 brings them to about 0 is wrong (memory-plan.md section 4 agrees).
- Back-to-back on jetson, 20 edits, same build: the 14 updated edits median 5.08 s against 8.86 s full on the same edits (0.57). Many-zone fallbacks now cost about a full run: 8.35 / 9.02 s, 9.06 / 9.39 s, 19.1 / 17.3 s (the via; the PC's load varies by 2 s between runs).
- The `Vec<Shared<Zone>>` work done before the memory plan reordered it is saved as `~/kelvin-build/022/incremental-drc/commit2-vec-shared-zone-wip.patch` (step 4 of the combined order).

### Memory step 1 (M4 + M5 + M7a)

- M4: a narrow-spot entry keys on a blake3 digest of its copper inputs (pads, tracks, fill points, max error, widths, epsilon) in place of a copy of the inputs. M5: text shapes clear after each check. M7a: held_bytes counts the `ZoneLayer` indexes. The narrow-spot test finds the spots again for each changed input (break-checked: a digest without the track fails it).
- Numbers (b0f0d5ba56, debug, seat-app5): `cargo check --workspace --all-targets` 0; engine tests of drc, checks, zone_fill and connectivity 112 passed; break-check of the narrow-spot test fails as it should; differential 10 %: 152 edits on 9 boards, 0 mismatches; drc-compare 301 equal, 0 different, 6 no oracle.
- held_bytes per part: jetson 26.8 MB (fills 4.57, findings 0.06, checked triangulations 21.73 with their `ZoneLayer` indexes, narrow spots 0.46, texts 0, segments 0); video 5.74 MB (0.95 / 0.06 / 4.73 / 0); pic_programmer 0.54 MB (0.08 / 0.02 / 0.43 / 0). The rise from 24.1 MB is the `ZoneLayer` indexes (about 6.9 MB on jetson), held before and counted now (M7a).
- Back-to-back on jetson, 20 edits: 14 updated, median 4.38 s against 7.89 s full on the same edits (0.56).

### Verification of M1, M2, M3a, M3c, M3d (one PC run on e9f26b3b18, debug, seat-app5)

- `cargo check --workspace --all-targets` 0; engine tests (drc, checks, zone_fill, connectivity, ax::scene, cache, shape_poly_set, geom tests, polygon triangulation) 280 passed.
- Break-checks, each fails as it should: M1 without the minimum-tie fallback (a probe returns a different position) and without the overlap-tie fallback (a different position at actual 0); M2 with `reach <= min` and with `a.x < ref.b.x`; M3a with one merge for a closed outline; M3c widening without the earlier triangles.
- drc-compare with the tie counter: 301 equal, 0 different, 6 no oracle. 1,127 queries on the corpus fell back to the R-tree on an order-dependent tie (most on large planes: jetson zone 0 layer 0: 202, zone 2 layer 2: 181, zone 15 layers 4 to 10: 459), and the results stayed equal to KiCad's, so the fallback is exercised. drc-formal read M1 and M2 against the code and found them exact (2026-12-21 11:07).
- Differential 10 %: 0 mismatches on all 9 boards.
- held_bytes at the end of the differential run: jetson 19.59 MB (fills 4.57, findings 0.06, checked triangulations 14.50: outlines 4.59, triangles and vertices 7.61 for 446,858 triangles and 604,845 vertices, `ZoneLayer` indexes 2.30; narrow spots 0.46, texts 0); video 4.18 MB (0.95 / 0.06 / 3.17); pic_programmer 0.40 MB. Down from 26.8 MB on jetson; the 12.7 MB target is not reached yet.
- Speed on jetson: 14 updated checks, median 2.42 s against 6.22 s for the full check (ratio 0.39; before M1 to M3d: 4.38 s against 7.89 s).
- Gates: comments 0, dup-fn 0, swallow 0, test-bar 0; dead-pub 1 (`set_triangles` became test-only) and file-size 1 (algo.rs grew to 1,128 lines, 1,109 listed), both fixed in 495d4f1576 (the triangulation cache moved to `connectivity/algo/triangulations.rs`, algo.rs now 1,026 lines and its listing lowered to that).

### Memory step 2 (M1): zone queries on the shared `ZoneLayer` index

- `drc/zone_query.rs`: `CopperZone` replaces `copper_zone_tree`. A board zone queries its `ZoneLayer` STR indexes when every copper layer passes three checks: the `ZoneLayer`'s fill is `Arc::ptr_eq` with `ExprBoard::zone_fill` (the triangulation the R-tree would index), the triangle count of all its `ZoneLayer`s equals the fill's (every outline is visited, no triangle is missing), and no `ZoneLayer` is a teardrop (`indexed_triangles` is `None` for an unindexed teardrop). Otherwise (teardrop zones, footprint zones, any mismatch) it builds the R-tree of the old code once per run, in the same insertion order. `RunCaches::zone_trees` is deleted.
- Exactness of `query_colliding_actual`. KiCad's search keeps the first visited hit with the smallest actual and stops at the first hit with actual <= 0, so its result is (a) the position of the first visited hit with actual <= 0 if there is one, else (b) the smallest actual and the position of the first visited hit that has it. The STR leaf boxes are the R-tree's entry boxes (`tri.bbox(0)`, inflated by 0) under the same inclusive overlap test, so both trees visit the same candidate set; only the order differs. The scan visits every candidate with no early exit and records: every position among hits with actual <= 0, and the smallest actual with every position that reaches it. If all hits with actual <= 0 share one position, (a) is that position whatever the order; with none, if all minimum hits share one position, (b) is that position whatever the order. In every other case the answer depends on the visit order and the query falls back to the R-tree. Neon's rule (minimum over all hits, tie on equal minimum) would be wrong if two overlapping hits had different actual values <= 0: KiCad returns the first one, not the smaller.
- `query_colliding_box` and `has_object_at` return a boolean over the same candidate set, so order cannot change them; the per-candidate test of `query_colliding_box` is one shared function (`box_query_hits`) for both paths.
- Forced-tie test `zone_queries_on_the_shared_triangle_index_equal_the_kicad_rtree_also_where_triangles_tie`: four rotated combs, 3,249 probe circles per comb at three clearances, compared with the R-tree; it asserts that more than 100 probes tie. Numbers and break-checks: pending PC run.

### Memory step 3 (M2): zone-to-zone clearance without the segment R-tree

- `RunCaches::zone_segments` is deleted; `test_zones_to_zones` builds each zone layer's sorted segments once per run (they were cleared after each check since speed commit 1, so the carry saved nothing), and a block index replaces the R-tree: blocks of 32 sorted segments, each with its largest x and its y range, and a running maximum of x over the blocks.
- Exactness. The segments keep KiCad's orientation (reversed only when a.x > b.x, a vertical segment keeps its order) and the sort key (a.x, a.y, b.x, b.y). The old code took the R-tree's candidates (segment box inclusive-overlaps the reference box grown by the clearance), sorted them by index and stopped at the first with `ref.b.x < test.a.x`; with the array sorted by a.x that is exactly the candidates with a.x <= ref.b.x, in index order. The sweep visits the index range below the first a.x > ref.b.x, block by block in index order; it skips a block only when its largest x is below the box's left, or its y range misses the box (no segment in it can overlap), and it starts at the first block whose running maximum x reaches the box's left (no earlier segment can). Inside a block it applies the R-tree's inclusive overlap test segment by segment. The distance test after it is unchanged: `floor(sqrt(d) + 0.5) < clearance`, first hit reported, scan stops.
- Property test `zone_segment_candidates_of_the_block_sweep_are_the_rtree_candidates_in_kicads_order`: 3,000 random segments on a 1 µm grid (equal coordinates occur), long ones among them, 2,000 references at 8 clearances; the sweep's candidate list equals the R-tree's sorted and cut list. Numbers and break-checks: pending PC run.

### Memory step 4a (M3a): the zone triangulation cache keeps no copy of the outlines

- `ZoneTriangulations` entries held each fill's outline points twice: once as `source` for the reuse test and once inside the `ShapePolySet`. Triangulation leaves the poly's outlines as built (`cache_triangulation_memo` writes only `triangulated_polys` and its hashes), so the reuse test now compares the new outlines with the poly's own outlines, after replaying what `fill_outlines_poly_set` does to them: `ShapeLineChain::from_points` and `set_closed(true)` each drop a last point equal to the first, so an open outline loses at most one and a closed outline at most two. Neon's M3a went through `Arc<ZoneFill>` on `Zone.fills`; this reaches the same bytes without changing the board model.
- Test `a_triangulation_is_reused_exactly_when_the_new_outlines_convert_to_its_outlines`: every outline of up to 4 points over two positions, open and closed (62 outlines, 3,844 pairs), checks that the reuse test answers yes exactly when the two outlines convert to the same points. Numbers and break-check: pending PC run.

### Memory step 4b (M3c): triangle indices in 16 bits where they fit

- `TriangulatedPolygon` stores its triangles as `[u16; 3]` (6 bytes) when every index fits, else as `Tri` (12 bytes); the switch is a function of the content (`from_parts`, `set_triangles` and `clear` pick it, `add_triangle` widens the list at the first index past 65,535 and keeps every earlier triangle). The vertices, their order, the triangle order and every index stay as they were; `triangle(i)` and `triangles()` return the same `Tri` values. Neon's `CompactTriangulation` (one flat array per fill) is not needed for this saving: the per-cell polygons already keep their own vertex lists, and a cell of the 10 mm partition grid holds at most a few thousand vertices on the corpus.
- Test `triangles_past_the_u16_index_range_keep_every_index_and_their_order`: a list that widens in the middle, a list built wide, a narrow list (6 bytes a triangle) and a negative index. The wide path is outside every corpus board, so no gate reaches it. Numbers and break-check: pending PC run.

### Memory step 4c (M3d): one triangulation for a zone's identical layers

- When a zone has the same fill on another layer (the same outlines after conversion, an up-to-date triangulation), the new entry takes that layer's `Arc<ShapePolySet>` instead of triangulating a copy. Each layer keeps its own `ZoneLayers` (a `ZoneLayer` carries its layer). Triangulation is a function of the poly, so the shared poly equals the one a fresh run would build. held_bytes counts a shared poly once. Numbers: pending PC run.

### Outside-input audit and digest (drc-formal's finding: fix the class)

Every input that a check reads from outside the `Board` and the `Source` (path, in-memory project, rules text, rules file name, wanted options), found by reading `DrcBoard::new`, `BoardSettings::load`, `prepare` and every provider:

| Input | Read at | In the digest as |
| --- | --- | --- |
| `.kicad_pro` on disk (net class assignment, project via drills), and the legacy `.pro` when it is missing | `pcb/text_vars.rs:37` (`set_project`, called by `incremental/mod.rs:184`) | bytes of both files, or a missing mark |
| `.kicad_prl` visible layers | `drc/job.rs:126` `visible_layers`, from `BoardSettings::load` `job.rs:149` | bytes |
| Drawing sheet file named by the project | `drc/job.rs:349` `board_drawing_sheet` (`drawing_sheet_file` `job.rs:344` expands it with the process environment) | bytes of the resolved file; for an embedded sheet the board's data hash |
| Footprint library rows: user settings `fp-lib-table`, project `fp-lib-table`, `kicad_common.json` variables, process environment, `KIPRJMOD` | `drc/library_parity.rs:28` `FootprintLibraries::load`, from `job.rs:150` | the resolved rows (`Debug`) |
| Library footprint files and whether the library folder exists | `drc/library_parity.rs:82` `read_footprint`, `:43` `dir.is_dir()` | for every (library, footprint) that a board footprint names: the lookup result and the file's bytes |
| Process environment (text variables, sheet path, library rows) | `drc/misc.rs:153`, `job.rs:346`, `library_parity.rs:33` | every variable, sorted |
| Fonts | `font/mod.rs:47`, `font/fontconfig.rs:61` | not needed: loaded once per process |
| Tuning profiles, design settings, net settings, severities, rules | the in-memory project and rules text | already in `Key` |

- `incremental/outside.rs` hashes all of it (blake3) at the start of each check; a base whose digest differs takes `Fallback::OutsideChanged`, a full check. This also covers the narrowed providers of today (copper, edge, disallow, connection width, zone connections, slivers), which read the net classes that `set_project` takes from disk.
- Test `a_change_on_disk_to_an_input_outside_the_board_forces_a_full_check_equal_to_the_reference`: on a scratch copy of multinetclasses_drc with a project drawing sheet and a project library table, it changes the project file, the local settings, the drawing sheet and a library footprint on disk between two checks, and for each expects `Full(OutsideChanged)` and equality with the full check. The environment cannot change safely inside a test process (`set_var` is unsafe in edition 2024), so `the_outside_digest_changes_with_any_environment_variable_and_not_with_their_order` tests the digest function with its variable list. Break-checks: pending PC run (each input removed from the digest in turn).

### Fix: Nets-scope findings that list another net's items (drc-formal's finding of 2026-12-21 11:58)

- The bug: `connection_width`'s `min_checker` lists every copper item of any net within the minimum width of a narrow spot, so a net A finding can list a net B track. An edit of any net B item replaced that finding (`Plan::replaces`: a net of the finding is in the plan's nets), but only net B was examined again, and net A's neck is found only when net A is examined. The finding was dropped. `nets_whole` did not help: it fires only when a Nets finding is kept.
- The fix, for the class. (1) `Plan::of` closes the examined nets over the findings it replaces: it adds every net of every replaced Nets-scope finding and repeats until no replaced finding names an unexamined net. (2) `Plan::examines` states what the narrowed run examines again for each scope (Whole: all; Nets: every net of the finding, or every net; Near zone pair: one of its zones; Near: the finding's position in the near region; Layers: its layer), and `merge` asserts that every finding it replaces is examined again, so no provider can drop a finding that the update does not re-derive. (3) A finding of net A also depends on items of other nets that come within the minimum width of its spot, including the first item that `eval_rules` sees, so a net B edit can create a net A finding where the base had none. The plan therefore also examines the nets of every item whose bounding box comes within `2 x` the largest connection width (the provider's `query_distinct_constraints`) of the edit's dirty region (changed items' boxes inflated by `EXACT_REACH`, 1 mm). The spot's location lies within the minimum width of net A's copper and of the edited item, so net A's items lie within twice that distance; the 1 mm margin covers the provider's epsilon. When the board has no connection width constraint the radius is 0 and nothing is added.
- Tests (run on the PC before commit, debug, seat-app5).
  - `a_narrow_connection_finding_that_lists_another_nets_track_survives_an_edit_of_that_net`: drc-formal's scenario (connection_width_rules, a net_HC track 0.26 mm beside the net_1 neck; the far net_HC track 5fd40a5e deleted, moved 0.05 mm, widened to 0.9 mm), written against this branch's helpers and not ignored. As drc-formal wrote it, the scenario does not fail on this branch without the fix: the board's net_3 neck keeps its finding, so round 2's `nets_whole` examines every net. The test therefore removes the net_3 tracks first. Break-checks: without the closure, the plan's assertion fires; without the closure and the assertion, the update lacks the ConnectionWidth finding (differs from the full check). Passes with the fix.
  - `a_track_beside_a_neck_that_changes_net_brings_the_rule_that_finds_the_neck`: the same board without the net_1 tracks, net_2's second track 5 µm further (its neck becomes 0.1454 mm like the others; at 0.1456 mm before polygonizing it is wider than the 0.148 mm search limit of the 0.16 mm rule), and a net_3 track inserted as the first track 0.26 mm beside net_2's neck. In the base the first item there is that Default class track, so the board's 0.12 mm rule applies and the neck passes (asserted). The edit sets the track's net to net_HC; the first item is now a High_current track, the `high_current_netclass` rule (0.16 mm) applies, and the full check gains a net_2 finding. Break-check: with the radius 0, the update lacks it. Passes with the fix. (A first attempt moved track 5fd40a5e beside the neck; it failed on the full run for the same width reason. drc-formal ran it at d08912d8df and reported it; it was replaced.)
  - Differential 10 % with the fix (40d5202307): 0 mismatches on all 9 boards.
- F10 (drc-formal's hardening, not a confirmed bug): `Renet` carries the copper layers of the item whose net changed (a track's or via's `layer_set` on copper, a drawing's layer), and the plan's layers include them, so `sliver_checker` (Layers scope) examines the layers where a renetted via's flashing may change. `Plan::of` asserts that every renetted item's layers are in the plan.
- Audit of the Nets-scope providers for findings whose items cross nets:
  - `crates/engine/src/pcb/drc/connection_width.rs:166-187`: `contributing` takes `copper_items.objects_at(location, layer, min_width)` and every copper zone with fill within `min_width` (line 169), of any net; `item1`/`item2` (line 178) choose the rule (line 180); the finding lists them all (line 187). Crosses nets: covered by (1) and (3).
  - `crates/engine/src/pcb/drc/zone_connections.rs:88`: a pad is tested only when `pad.net == zone_net`; the findings (lines 154 and 198) list the zone and that pad; spokes come from the zone's fill and the pad's own net (`connected_tracks`, line 166; `connected_items_without_zones`, line 175, which keeps only the same net). Does not cross nets; another net reaches it only through the zone's fill, and a refilled zone is a changed item of the checked diff (its net is examined).
  - Outside this lane: `crates/engine/src/core/checks.rs:550` (the route check's own narrowing) also calls `examine_only_nets`; the same class may apply there.

### Speed commit 2, part 1: `Board.zones: Vec<Shared<Zone>>` and the duplicate-UUID check

- `Board.zones` is `Vec<Shared<Zone>>` (was `Shared<Vec<Zone>>`), the same form as `footprints`. `fills::carry` and the diffs keep an unchanged zone by `Arc` clone and skip it by `Shared::ptr_eq`. Every call site in engine, render, app, api, plugins and xtask builds (commits 1be73b8f1a to the xtask-sites commit; squash before merge).
- Duplicate-UUID check (memory-plan M6.2). `decide` no longer sorts every id of the live board (about 376,000 on jetson). Argument: `changes` pairs items by uuid, and a kept item is equal on both sides, so its ids are the same; the count of an id differs between the base's live board and the new live board only if the id is in `edit.items`. So when no changed id is in the base's duplicate set and none occurs twice on the live board (`duplicates_any`, one pass counting only the changed ids), the live board's duplicate set equals the base's, and the base's set carries. The later `changes` calls get that set, which equals the old union. Property test `the_duplicate_check_on_changed_ids_decides_as_the_whole_board_check_and_keeps_the_duplicate_set`: 400 random id reassignments on pic_programmer (tracks, zones, pads; ids taken from the board or fresh), base boards with and without duplicates; it checks that the decision equals the whole-board check and the carried set equals the recomputed set. Numbers and break-check: pending PC run.
- `implicit_keepout_zone` is already an `ItemId` (engine.rs); the plan's string-to-uuid lookup is in `intersectsArea('<uuid>')` conditions (`search_areas`), still to be measured before changing.

- Verification of the `Vec<Shared<Zone>>` change (one PC run on its xtask-sites commit, debug, seat-app5): engine tests 284 passed; gates comments, dead-pub, dup-fn, swallow, test-bar 0, file-size 1 (`pcb_select_point.rs` shrank to 1,050 lines; listing lowered in the next commit); `cargo xtask roundtrip`: byte-identical 767, legacy format 351, rejected as expected 1, failed 0; drc-compare: 301 equal, 0 different, 6 no oracle, 1,127 tie fallbacks, and all 5,146 unindexed zone queries are teardrop zones (none from a mismatch); differential 10 %: 0 mismatches on all 9 boards; held_bytes unchanged (jetson 19.59 MB, video 4.18 MB, pic_programmer 0.40 MB).
- Outside digest break-checks (same run), each fails as it should: without the sort of the environment (order test), without the variable's value, without `.kicad_pro` (project file case), without `.kicad_prl` (local settings case), without the drawing sheet file, without the library footprint file: each gives `Updated` where `Full(OutsideChanged)` is expected.
- Timing on jetson, same run: 14 updated checks, median 2.56 s against a full-check median of 6.88 s (ratio 0.37). Phase means over the updates: decide 243 ms (the whole-board duplicate scan, replaced in the next commit), clone and prepare 16 ms, checked diff 8.8 ms, refill diff 10.8 ms, propagate 391 ms, flashing 120 ms, refill 1,088 ms, load 629 ms, tests 1,933 ms.

- The changed-id count uses a sorted list of the changed ids and a binary search instead of a hash set (13 ms against 74 ms on jetson, debug; the whole-board sort it replaced took 190 ms). Break-check: the count never records a second sighting -> the property test fails. Neon's 1.5 ms estimate was for a release build.
- Phase trace on jetson after these changes (debug, means over 14 to 21 checks): decide 48 ms (cross references 23, duplicates 13, live diff 8.5, reach inputs 1.6, rules 0.2, teardrops and zones 1.0), outside digest 1.6 ms, clone and prepare 18 ms, propagate 406 ms, flashing 114 ms, refill 1,110 ms, checked diff 7.7 ms, load 670 ms (settings and zone triangulations 125, board connectivity 488, expr board 16, rules 27), tests 2,111 ms. The connectivity builds (load 488, propagate 406, and the refill's own) are step 5's work.

### M3b (the duplicate outlines), assessed

- After M1 to M3d, jetson's 4.59 MB of "outlines" are the triangulated `ShapePolySet`'s own polygons, a converted copy of `Zone.fills[layer].outlines` (`fill_outlines_poly_set`). Both copies are needed by the present model: the zone fill by the diff, `fills::carry`, the writer and the renderer; the poly by every geometry query. KiCad keeps one: `ZONE::m_FilledPolysList` is a `std::shared_ptr<SHAPE_POLY_SET>` per layer, and the triangulation is cached in that poly. Removing the copy means porting that model: `ZoneFill.outlines` becomes the layer's `Arc<ShapePolySet>` (105 `.outlines` sites, 158 files that name `fills`). That is the honest route to the 12.7 MB target; local tricks cannot drop either copy.
- Decision (orchestrator, 2026-12-21 13:10): M3b and M3e are post-0.2.2 items. Jetson's 19.59 MB is under the 24 MB ceiling and the 48 MB budget; a 105-site change to the zone model for 4.6 MB is the wrong trade before 0.2.2. Floors: with M3b about 15 MB on jetson (fills and polys 4.6, triangles and vertices 7.6, `ZoneLayer` index 2.3, narrow spots 0.5); under 12.7 MB needs M3e (an LRU on cold triangulations, about 4.5 MB on jetson by Neon's estimate) on top.

### Step 5 (M6.1 + speed commit 3): plan and state

- Not narrowing: it carries the connectivity between checks and must give the same nets, clusters, ratsnest, unconnected edges and isolated islands as a fresh build.
- Today an update builds the connectivity up to three times on jetson: `propagate` (406 ms, `build_before_ratsnest` on the live board with stale fills, for flashing and the refill), the refill's own (`build_keeping_nets` inside `fill_board_zones_subset_keeping_nets`), and the DRC board's (`DrcBoard::new` -> `build_connectivity`, 488 ms). `ConnectivityData::build` is `algo.build` + `propagate_nets` + `rebuild_ratsnest`; trace phases `connectivity: items / propagate / ratsnest` (8805e7f124) measure the split.
- Plan: (1) `Checked` carries the DRC board's `ConnectivityData` (taken from the `DrcBoard` after the run). (2) On an update, `carry_connectivity_of_unique_items(data, &base.checked, &board)` (core/pcb_carry.rs; the AX scene already uses it) and then `propagate_nets` + `rebuild_ratsnest`, the same two steps a fresh build runs after `algo.build`; a `None` from the carry (order changed) builds fresh. The zones plan in pcb_carry compares `Shared<Zone>` by value (deep compare of fills); add `Shared::ptr_eq` first. (3) The same for the live board's propagation. (4) M6.1: count `ConnectivityData` in `held_bytes` (M7), then compact it (u32 ids, 24-byte anchors, boxed geometry, no eager capacity 8) if the carried copy pushes jetson past 24 MB.
- Proof: the differential (incremental vs full on every edit) and drc-compare, plus a property test that carried-then-finished connectivity equals a fresh build (item nets, unconnected edges, isolated islands) over random edits, break-checked.

### Step 5a: the DRC board's connectivity is kept between checks

- Split of one `ConnectivityData::build` on jetson (debug): items 228 ms, propagate 124 ms, ratsnest 85 ms (437 ms). The refill's `build_keeping_nets` takes 351 ms and the live board's `build_before_ratsnest` 393 ms.
- A carried connectivity is not always a fresh build: `a_zone_moved_by_an_edit_keeps_anchors_that_a_load_does_not_give` (core/pcb_connectivity_tests.rs:80) shows ratsnest anchors that differ after a zone edit. The full check builds fresh, so an update may reuse a connectivity only where it is provably the fresh one.
- Done: `Checked.connectivity` keeps the DRC board's `ConnectivityData` after each run (moved out of the `DrcBoard`). An update reuses it when the board going into the DRC has the base's own copper: `same_copper` (diff.rs) requires the same footprint, track and zone objects (`Arc` identity) and the same copper `Shape` drawings at the same indices, which are every input the connectivity indexes. It then propagates the nets again into the unpropagated board (`DrcBoard::keeping`): the same items and the same starting nets give the nets and ratsnest of the base's build. Otherwise it builds fresh. `held_bytes` counts the kept connectivity (`ConnectivityData::heap_bytes`, test only; the inline `ShapeCompound` geometry heap is not counted).
- Verified (debug, seat-app5): check 0, engine tests 119 + 1 passed, differential 10 % 0 mismatches on all 9 boards in all three settings (refill on, refill off, every track error). On jetson the reuse fired in 3 of 21 checks (no-copper edits with unchanged footprints; a field move changes its footprint) and took 1.3 ms instead of 435 ms.
- Memory of the kept connectivity on jetson before any shrink: 19.40 MB (item list 4.72 MB: 32,768 slots of 144 B for 30,283 items; ratsnest nets 3.73; anchors 3.15: 65,536 x 48 B for 52,316; R-tree 2.16; neighbour lists 2.03, from KiCad's `reserve(8)`; item map 1.01; clusters 1.00; item anchor lists 0.97; pad geometry 0.38; order 0.26). held_bytes 38.99 MB.
- Decision (orchestrator, 2026-12-21 14:20, option 1): keep the connectivity; shrink the kept copy's capacities and box the inline shape geometry now (about 35 MB on jetson, under the 48 MB budget). Reason: once narrowing lands an update should take tens of milliseconds, and a 435 ms rebuild would dominate it. The 24 MB figure was Neon's stretch target. Post-0.2.2, next to M3b and M3e: M6.1's u32 item and anchor ids and 24-byte anchors, about 11 MB for the kept connectivity (about 31 MB all-in).
- Track-edit carry: an update whose footprints, zones and copper shapes are the base's own but whose tracks differ carries the connectivity (`carry_connectivity_of_unique_items`), propagates the nets and rebuilds the whole ratsnest, the last two steps of a fresh build. A zone edit is excluded (the carried ratsnest can differ after a zone edit). A carry that cannot keep the build order builds fresh. pcb_carry's zone plan now compares `Shared::ptr_eq` before a value compare (a value compare of every zone's fills was the cost).
- Verified (debug, seat-app5): differential 10 % 0 mismatches on all 9 boards in all three settings; on jetson the carry fired once (53 ms instead of a 470 ms build) and the kept connectivity 4 times (5 ms); most track edits refill a zone and build fresh.
- Shrink and boxed geometry (seat-eng3): the kept copy's vectors are shrunk to fit after each run (5 to 9 ms on jetson) and a shape item's `ShapeCompound` is boxed. held_bytes on jetson: 34.03 MB (fills 4.57, findings 0.06, connectivity 14.44, checked triangulations 14.50, narrow spots 0.46); connectivity tests 21 passed.
- Refill carry: an update that refills carries the kept connectivity to the live board (`carry_connectivity_of_unique_items`) and propagates its nets there (`propagate_nets_before_ratsnest`) instead of `build_before_ratsnest`; the refill then carries that data to its own board and propagates again (`propagate_keeping_nets`) instead of `build_keeping_nets`. A carry that returns `None` builds fresh as before. Verified (debug, seat-eng3): engine tests 68 + 1 passed, differential 10 % 0 mismatches on all 9 boards (refill on). On jetson `incremental: propagate` 205 ms (was 406 to 428), `incremental: refill` 867 ms (was 1,057), carry to the refill 181 ms; `build keeping nets` no longer runs and `build before ratsnest` ran once (the first update, nothing kept yet). Updated checks on jetson took 1.4 to 4.0 s.

- Step 5 rest, not done (accepted by the orchestrator): the DRC board's connectivity after a refill (a carry after a zone change is not exact: connected-item order and the R-tree differ, and `optimize_zone_anchor`/`optimize_zone_to_zone_anchors` read that order; redoing every connection costs about 134 ms on top of a 180 ms carry against a 465 ms fresh build); `renetted` from `net_changes` (renetted and its board clone measure about 2 ms of the 565 ms load); incremental isolated islands (`finish_connectivity` 7 ms).

### Step 6: speed commit 4

- Already in 1bb78da884: a partial refill does not age the fill memo (`Pass::Partial`, `end_partial_pass`), and flashing writes only changed overrides and reuses the `PolyContainmentIndex` memo.
- 4-zone limit kept. Measured with the limit lifted (`MOST_REFILLED` 1000, seat-eng3): differential 10 % 0 mismatches on all 9 boards (notched_zones 14 of 15 updated); jetson all 20 edits 0 mismatches, but footprint move 7 zones 9.1 s, footprint turn 9 zones 19.2 s, via 15 zones 23.7 s against a median full run of 7.33 s. The spread fixpoint refills the growing set again on each pass; one full refill with a warm memo is faster. Reverted.
- Flashing on jetson (per incremental call, 79 ms): `set` 9 ms, query lists 26 ms, index lookups on memo hits about 20 ms, reach tests 30 ms. The query lists and reach tests now run in parallel (order kept by rayon's collect): queries 26 -> 3.6 ms, reaches 30 -> 2.3 ms on jetson (seat-eng3, while the milestone suite ran on seat-app5). Engine tests 52 + 1 passed; differential 10 % 0 mismatches on all 9 boards.
- Milestone at c613d153bd (seat-app5): `cargo check --workspace --all-targets` 0 errors; drc-compare 301 equal, 0 different, 6 no oracle; differential 10 % 0 mismatches on all 9 boards with refill on (seat-eng3), refill off and every track error.

### Commit 6 (narrowing): committed, each behind its own commit, merge waits for drc-formal's pass

- 072ddda103 batch 1 (`Scope::Items`, radius 0, kept by item, ordered by KiCad's geometry iteration rank; hole_size ranks pads before vias): track_width, via_diameter, hole_size, annular_width, track_segment_length, text_dims, text_mirroring.
- 6e5fb115f8 batch 2A: disallow joins Items and checks only changed items through `examine_local_items` (core/checks does not set it); edge_clearance (`Scope::Edge`) keeps a finding whose item (the last of [edge source, item]) lies outside the near region on the new board; its radius stays the reach (NPTH edge sources, castellated holes).
- 143d4d27de batch 2B: copper_clearance re-examines the dirty region inflated by reach plus the bboxes of the track and pad items of old non-pair findings (a kept finding is not exact: R-tree visit order decides the first collision and the order inside a unit). All non-pair copper findings are replaced.
- db06726712 flashing narrowing, reverted in d1bc866626: no test pins it. The refill recomputes flashing for every item, so a wrong keep never shows in the output; drc-formal killed 0 of 6 mutants. The parallel flashing of c613d153bd stays.
- ff45bc1e18 speed, not narrowing: misc skips text-variable expansion for texts that cannot hold a variable (no `$`, `%`, `{` or escaped dollar); disallow and edge_clearance drop units outside the examined set before their parallel loop; connection_width tests the examined net first.
- d451166411 batch 3A misc: Items scope. Disabled-layer, text-variable and assertion loops see only changed items. InvalidOutline is always replaced and taken (its board marker sits at the centre of the board's bbox). Drawing-sheet and tuning-profile findings (no item) are kept and never taken. Order: misc phase (outline 0, disabled 1, text items 2, sheet 3, assertions 4, tuning 5), then geometry rank.
- bb621fabc4 batch 3C courtyard_clearance: Items scope. Definitions only for changed footprints, pairs only when one footprint changed (a pad uuid is in `changed` exactly when its footprint is). Order: (0, footprint index) for definitions, (1, min, max uuid rank) for pairs.
- 0f5c92c3a9 batch 3B diff_pair_coupling (`Scope::Pairs`): the unit is the net pair (net_p, net_n) with all its keys (two keys can share a pair, and key_less is not a total order). A pair runs again when either net is examined or the near region meets the bbox union of every copper track of both nets (`diff_pair_boxes`, the same traversal in the provider and the merge). Order: (net_p, net_n), each pair whole.
- The NET_NAME proposal (a renetted pad adds its footprint's children) was dropped: pads never renet (`renetted()` covers tracks and copper shapes), and a footprint edit already adds every child.
- A parallel `copper_item_tree` build was tried and reverted: rayon inside the `OnceLock` init deadlocks with concurrent callers (tests_clearance's item-layers test hung for 120 s; it passes in 0.28 s at the committed state).
- Measured cost per update on jetson before batch 3 (providers in sequence, debug, s23): solder_mask 0.88 s, edge_clearance 0.70, connection_width 0.69, misc 0.68, sliver_checker 0.67, diff_pair_coupling 0.57, disallow 0.46, silk_clearance 0.26, courtyard_clearance 0.25, copper_clearance 0.18, every other provider 0.05 or less.

### Closing gate (head dc0dc03d31, code identical to 0f5c92c3a9; debug; seat-app5 and seat-eng3 in parallel on a shared PC, 2026-12-21 15:35-16:00)

- `cargo check -p kelvin-engine --all-targets` exit 0 on each intermediate commit: 072ddda103, 6e5fb115f8, 143d4d27de, db06726712, ff45bc1e18, d451166411, bb621fabc4. `cargo check --workspace --all-targets` exit 0 on the head.
- Engine tests `pcb::drc zone_fill`: 97 + 1 passed, 0 failed (5 ignored).
- Differential at 10 %, 147 edits on 9 boards: 0 mismatches in all three settings (default, every track error, refill off).
- drc-compare: 301 equal, 0 different, 6 no oracle, 0 errors.
- jetson update time, the same 20 edits (seed 0x2545f4914f6cdd1d). Columns: the full run at the head (refill of every zone with a warm memo, then DRC; main has no incremental DRC, so this is main's path per edit), the incremental update before commit 6 (610d5e7cb2), and at the head:

| Edit | Full run | Update at 610d5e7cb2 | Update at head | Path |
| --- | --- | --- | --- | --- |
| add a copper line | 7.23 s | 3.16 s | 2.00 s | updated, 0 zones |
| add a track | 7.09 s | 4.01 s | 3.14 s | updated, 1 zone |
| add an edge line | 17.28 s | 18.71 s | 17.70 s | full (BoardWide) |
| move a track | 6.81 s | 2.83 s | 3.27 s | updated, 1 zone |
| add a user line | 6.32 s | 1.45 s | 1.63 s | updated, no copper |
| move a footprint | 6.90 s | 6.14 s | 7.45 s | full (ManyZones) |
| add a silk line | 7.29 s | 1.40 s | 1.95 s | updated, no copper |
| add a track | 7.58 s | 2.03 s | 2.75 s | updated, 0 zones |
| add a via | 18.32 s | 15.24 s | 17.21 s | full (ManyZones) |
| move a zone corner | 8.36 s | 4.29 s | 3.86 s | updated, 2 zones |
| add a user line | 6.65 s | 1.62 s | 1.62 s | updated, no copper |
| widen a track | 7.44 s | 4.51 s | 4.27 s | updated, 1 zone |
| turn a footprint | 8.69 s | 7.67 s | 8.55 s | full (ManyZones) |
| set a severity | 7.61 s | 7.18 s | 9.02 s | full (NoBase) |
| add a copper line | 8.21 s | 2.33 s | 2.69 s | updated, 0 zones |
| undo | 9.25 s | 2.70 s | 2.49 s | updated |
| undo | 9.32 s | 7.80 s | 7.44 s | full (NoBase) |
| move a field | 8.93 s | 2.39 s | 2.41 s | updated, 568 items |
| move a track | 8.42 s | 3.06 s | 3.06 s | updated, 3 zones |
| undo | 7.10 s | 3.37 s | 3.07 s | updated, 3 zones |

- Medians of the 14 updated edits: 2.72 s at the head, 2.77 s at 610d5e7cb2, against 7.59 s for the full run (median of 20). An update costs 36 % of a full run. Commit 6 does not move the wall time beyond the noise of the loaded PC (single edits move by up to 0.7 s either way): the DRC wall of an update is set by the providers that still run whole in parallel (solder_mask 0.88 s and sliver_checker 0.67 s in sequence) and by the preparation (propagation, refill, connectivity load). Commit 6 cuts the sequential provider work, so it frees cores, but the floor is in the later list. Fallback edits cost a full run plus 0 to 1.4 s of preparation.

### Before the merge (orchestrator, 2026-12-21 evening)

- drc-formal's final pass: 39/39 scenarios at its head e5c99cd253. Mutants killed: batch 1 3/4, 2A 2/3, 2B 2/4, 3A 2/2, 3B 3/3, 3C 2/2, flashing 0/6 (the 2A and 2B survivors are equivalent or masked).
- d1bc866626 reverts the flashing narrowing. Cost on jetson, the same 20 edits on seat-eng3: the median of the 14 updated edits is 2.37 s after the revert against 2.72 s before it. Every edit kind got faster, including edits that flashing does not touch, so the PC was less loaded and the cost is below the noise. By the phase trace, the parallel flashing takes about 30 ms per refilling update, which bounds what the narrowing could save.
- 26b646cc5f merges main (no conflicts).
- dd35dcb044: file size. Connectivity's `ItemMap` moves to `connectivity/algo/item_map.rs` (algo.rs 1,053 -> 944 lines; its allow-list entry is removed). The fill's `BoardIndex` moves to `zone_fill/board_index.rs` (mod.rs 1,003 -> 970).
- 2499848efa lowers `core/sch_create.rs`'s allow-list entry from 1,094 to its 1,093 lines. Main's stale entry fails `cargo xtask file-size`.
- Gate, debug:
  - Head dd35dcb044 (seat-app5): `cargo check --workspace --all-targets` exit 0; `cargo xtask comments` 0 forbidden; differential at 10 %, 0 mismatches on all 9 boards in all three settings; drc-compare 301 equal, 0 different, 6 no oracle.
  - Head 2499848efa (seat-eng3): `cargo xtask file-size` 0 problems; `cargo te -- pcb::drc zone_fill` 97 + 1 passed, 0 failed. `size-check` 0 over.

### drc-formal's conditions, recorded for the steps that need them

- M1 (zone queries on the STR `ZoneLayer` index): teardrop zones have an empty index (`ZoneLayer::new` returns early), footprint zones have no `ZoneLayer`, a `ZoneLayer` is one outline (visit every outline of the zone layer), the triangulation must be the same (checked here by `Arc::ptr_eq` of the `ZoneLayer`'s fill with `ExprBoard::zone_fill`, else the R-tree), scan every candidate, fall back to an R-tree built in KiCad's insertion order when two candidates tie at the minimum actual with different positions, or when two overlapping (actual <= 0) candidates differ in position.
- M2 (block X-sweep): keep segment orientation (reverse only when a.x > b.x), keep the final `floor(sqrt(d) + 0.5) < c` test, keep the sort key (a.x, a.y, b.x, b.y) and the break at ref.b.x < test.a.x.
- F2 to F7 (connectivity radius, solder_mask state, silk carry, oblong NPTH as an edge, courtyard boxes, sliver vertex order) apply to step 9's narrowing; the differential is a weak signal for narrowing until drc-formal's generator and its 8 mutants land.

## Remaining (written down with the reason)

Later (the owner closed 0.2.2's scope on 2026-12-21; the orchestrator's list):
1. solder_mask narrowing and its triangle R-tree (speed-plan commit 8): the largest remaining provider on an update (0.88 s in sequence on jetson).
2. sliver_checker component decomposition (commit 7): 0.67 s.
3. silk_clearance: wire the existing `SilkCarry` (used by ax/scene and core/checks) into `Checked`.
4. footprint_checks and library_parity: narrow to changed footprints (library_parity replays per-footprint results with the error limit).
5. Approved to stay Whole: hole_to_hole, physical_clearance, track_angle, matched_length, creepage (each 0.05 s or less).
6. Commits 9 and 10 of the speed plan (full-run parallelism, `RuleMemo`), memory steps M3b, M3e and M6.1's u32 ids.
7. The 4-zone refill limit stays (lifting it was slower, see step 6).
8. The 45 ms first-drag frame is not attributed. Release-build timings on a clean machine are not measured (debug only).
