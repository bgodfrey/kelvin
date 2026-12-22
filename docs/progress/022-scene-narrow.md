# 022-scene-narrow

Lane brief: the agent Scene's narrowed update keeps a stale connection-width finding (found by the 022-drc-formal lane). Branch `022-scene-narrow` from `main` at 1ad9300d97. Seat `seat-router`.

## Cause

`connection_width` lists every copper item of any net within the minimum width of a narrow spot (`crates/engine/src/pcb/drc/connection_width.rs:158-190`: `contributing` takes `copper_items.objects_at` and the copper zones with fill, of any net; `item1`, `item2` pick the rule; the finding lists all of them). The polygon that produces the spot belongs to one net, but the list can start with an item of another net (`at.sort()` orders by item id).

The Scene's narrowed update examined only the nets of the edited items (`nets` of `changes`, `crates/engine/src/ax/scene.rs:341`) and carried a base finding of `ConnectionWidth` or `StarvedThermal` when the net of its first item was not among them (`unaffected`, `crates/engine/src/ax/narrow.rs:87` on `main`, reading `found.uuids.first()`). An edit of a net 2 track that a net 1 finding lists second re-examines net 2 only, so the net 1 finding was carried with its old item list: a deleted track stayed in it, a track moved away stayed in it, and a track moved beside the neck was missing from it. The scene then differed from a full run.

`mentions_copper_rules` (`crates/engine/src/ax/scene.rs:540`) turns the nets narrowing off on boards whose custom rules mention `connection_width`, `spoke`, `thermal` or `zone_connection`, so only a board whose only connection width is the board setup minimum (the default) was exposed.

Second reading of the first item: `crates/engine/src/ax/scene.rs:395` on `main` primed only the first uuid of each base finding for the net lookup.

## Fix (the rule of `Plan::of` in 022-incremental-drc, `pcb/drc/incremental/merge.rs`)

`crates/engine/src/ax/narrow.rs`, `examined_nets` (called from `narrowed`):

1. The examined nets start as the nets of the edited items (old and new, as before).
2. They gain the nets of every item whose box comes within `EXACT_REACH + 2 x` the minimum connection width of an edit box (`nets_near`: tracks and vias, board zones, board shapes, pads, footprint zones and shapes; rule areas excluded). A net 1 neck gets a new item in its list only when the edited item comes within the minimum width of the spot; the spot lies within the minimum width of a net 1 item, so that item lies within twice the minimum width of the edited item, and the 1 mm of `EXACT_REACH` covers the provider's epsilon. With the board setup minimum alone, the largest connection width is `design.min_conn` (the only `ConnectionWidth` constraint, `pcb/drc/engine.rs:197`); `scene.rs:361` passes `2 * min_conn` as `net_reach`. With a minimum of 0 nothing is added (no `ConnectionWidth` finding can exist; `connection_width.rs` skips `min_width - epsilon <= 0`).
3. They are closed over the base findings that they replace: every net of every item of a `ConnectionWidth` or `StarvedThermal` base finding is added while any item of that finding has a net in the set or no known net (deleted item); repeated until stable (`replaced`, `narrow.rs:101`).

`Narrowed::carries` (`narrow.rs:85-89`) now carries a copper finding only when `!replaced(nets of every item)`, the same function that the closure uses, so a finding is carried exactly when the narrowed run does not re-derive it. The nets of all items of the base copper findings are primed in `examined_nets` (`Sought::prime`); the priming of first uuids in `scene.rs` and `Narrowed::needs_nets` are gone.

Not a deviation from KiCad: the Scene is Kelvin's own surface and its contract is "equal to a full run"; no saved file or output number changes.

## Audit of the carry rules that read the first item

| Rule | Where (this branch) | Verdict |
| --- | --- | --- |
| `ConnectionWidth`, `StarvedThermal` carried by the net of the first item | `narrow.rs:88` (was `narrow.rs:87` on `main`) | wrong: fixed. A `ConnectionWidth` item list holds items of several nets (`connection_width.rs:158-190`). |
| Priming of the first uuid of each base finding for `net_of` | `scene.rs:395` on `main` | removed; `examined_nets` primes every uuid of the copper findings. |
| `DanglingTrack`, `DanglingVia` carried when the first item is not in the examined tracks | `narrow.rs:87` | sound: the finding has one item, `[item]` (`connectivity.rs:44`), and the provider examines by that track (`connectivity.rs:28`). |
| `TrackOnPostMachinedLayer`, `TrackNotCenteredOnVia` carried when the first item is not in the examined tracks | `narrow.rs:87` | sound: items are `[track, other]` (`connectivity.rs:92`, `:127`), the first is the iterated track and the provider examines by it (`connectivity.rs:67`, `:107`); an edit of `other` (a via or pad that touches the track) puts the track in the examined set through the edit box inflated by `EXACT_REACH` and `joints_meeting` (`narrow.rs`, `narrowed`). |
| `InvalidOutline` skipped when no base finding names the board | `narrow.rs:139` | reads every uuid (`found.uuids.contains`, empty list counts as naming it): not first-only. |
| `skipped` codes (`COPPER_CODES` when the edit touches no copper; silk and mask codes when the edit reaches no silk or mask item) | `narrow.rs:89` (`self.skipped.iter().any(is)`) | read no item list: decided by geometry of the edit, not by a first item. |
| `affects`, `lost`, `is_maintained` for the local region | `scene.rs` (`affects`) | read every uuid (`found.uuids.iter().any`). |

No other `uuids.first()` or `uuids[0]` read exists under `crates/engine/src/ax` (grep, non-test code).

## Tests

All in `crates/engine/src/ax/tests/narrow/formal.rs` (module wired in `ax/tests/narrow.rs`). Board: corpus `qa/data/pcbnew/connection_width_rules` copied to the scratch folder without its `.kicad_dru`, `min_connection` 0.2 mm, plus tracks inserted into the file. Tests 1 to 3 are the three scenarios of `022-drc-formal` (`bd37c6c997`) with the `#[ignore = "bug: ..."]` attributes removed; tests 4 and 5 are new, because the break-checks showed that the three scenarios pass when either the nearby-nets rule or the closure works, so neither the closure nor the any-item carry rule had a test that failed without it.

1. `a_narrow_connection_finding_loses_a_deleted_track_of_another_net_in_the_scene`: net 2 track beside the net 1 neck, listed second; deleted.
2. `a_narrow_connection_finding_loses_a_track_of_another_net_that_moves_away_in_the_scene`: the same track moved 5 mm away.
3. `a_narrow_connection_finding_gains_a_track_of_another_net_that_moves_beside_it_in_the_scene`: the net 2 track 3 mm away moves beside the neck; the carried finding lacked it.
4. `a_narrow_connection_finding_that_lists_a_track_of_an_edited_net_is_derived_again_when_the_edit_is_far_from_it_in_the_scene`: the net 1 neck lists the net 2 track beside it; a different net 2 track 3.3 mm away moves. The neck finding is replaced (a net of its items is edited) and its own net 1 is far from the edit, so only the closure re-derives it. Passes on `main` (the first item rule carried the finding, rightly); it pins the closure of the fix.
5. `a_narrow_connection_finding_that_lists_another_nets_track_first_is_derived_once_when_its_own_net_is_edited_far_from_it_in_the_scene`: the net 2 track is inserted before the neck tracks, so the finding of net 1 lists it first (items sort by track index). A far net 1 track (y 84) moves. On `main` the first item (net 2) is not edited, so the finding was carried, and net 1 was examined again and produced it a second time: a duplicate. A second way the same defect shows.

Precondition asserts in each test: the base finding must list the track (second for 1, 2, 4; first for 5; not at all for 3), or the test proves nothing.

### Seen failing before the fix

Commit `2c7c2a9c3a` (tests 1 to 3 only, `main` code), `cargo te narrow::formal` on seat-router: 3 failed, 0 passed.
With `main`'s `narrow.rs` and `scene.rs` and all five tests (log in the scratchpad `breaks2.log`): 1, 2, 3, 5 fail; 4 passes.

### Break-checks (one changed line in `crates/engine/src/ax/narrow.rs`, `cargo te narrow::formal`)

| Break | Line changed | Tests that fail |
| --- | --- | --- |
| A: no closure | `filter(\|nets_of\| replaced(nets_of, &nets))` becomes `filter(\|_\| false)` in `examined_nets` | 4 only |
| B: no nearby nets | `if net_reach > 0 {` becomes `if net_reach < 0 {` | 3 only |
| C: first item only | `listed.iter().any(` becomes `listed.iter().take(1).any(` in `replaced` | 5 only |
| D: edited nets only (the old examination) | `return nets;` after `let mut nets = edited;` | 1, 2, 3, 4 (5 passes: the carry rule is still any-item, so the finding is replaced and derived once) |

Each break was restored (`git checkout HEAD -- narrow.rs` on the seat) before the next; the seat checkout is a snapshot, the Mac worktree was not touched.

## Filters run (seat-router, debug)

- `cargo te ax::` on the fix (before tests 4 and 5): 193 passed, 0 failed, 36 ignored (release walks), 83.6 s.
- `cargo te narrow::`: 22 passed, 0 failed, 11 ignored (release walks).
- The release walks of `narrow.rs` run with `-- --ignored` in debug (`a_chain_of_edits_gives_the_scene_that_a_full_run_gives`, `..._with_every_check_reporting_...`, `..._on_a_board_with_custom_rules_...`, `a_walk_with_a_firing_rule_for_every_restricted_provider_...`, `a_track_angle_rule_walk_...`, `a_walk_over_every_kind_of_restricted_item_...`): 6 passed, 0 failed, 881.7 s. The scene equals a full run at each step of every walk.
- `cargo te narrow::formal` with tests 4 and 5 on the fix: 5 passed.

## Gate numbers (seat-router, on commit 91aa00d5a1 and later, which differs from the fix commit only in tests and this file)

- `cargo check --workspace --all-targets`: exit 0 (Finished in 21 s, warm cache).
- `cargo xtask comments`: 0 forbidden in 0 files. `dead-pub`: 0 problems. `dup-fn`: 0 problems. `swallow`: 0 problems. `test-bar`: 0 problems.
- `python3 ~/kelvin-build/021-size-check.py` on the Mac: `size-check: 0 over`. `narrow.rs` is 241 lines, `scene.rs` 806.
- No `agent-text` or `theme-check` run: no agent-facing text and no UI touched.

## Remaining

Nothing for this lane. Notes for the orchestrator:

- This fix and `022-incremental-drc`'s `Plan::of` are independent code (the Scene's `narrow.rs` against the DRC engine's incremental module); they apply the same rule. Merging both causes no conflict in source files (this branch touches `ax/narrow.rs`, `ax/scene.rs` and the test modules `ax/tests/narrow.rs`, `ax/tests/narrow/formal.rs`). `022-drc-formal` has its own `ax/tests/narrow/formal.rs` with the same three tests marked `#[ignore]`: when both branches merge, take this lane's file (it has the attributes removed and two more tests) and keep `mod formal;` once in `ax/tests/narrow.rs`.
- The nearby-nets radius reads `design.min_conn`, valid because `mentions_copper_rules` already turns the nets narrowing off for any custom rule that names `connection_width`; if that guard is ever relaxed, the radius must come from the checker's largest `ConnectionWidth` constraint (as `incremental/mod.rs` does with `query_distinct_constraints`).
- Unverified: nothing is marked unverified; the walks ran in debug on `pic_programmer` and the demo boards named above, not the whole corpus.
