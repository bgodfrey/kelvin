# 023-drc-rest: incremental recheck of the last five design checks

Branch `023-drc-rest`, `main` at 6d2bf38883 merged in. PC seats `seat-eng3` and `seat-router`. Evidence `~/kelvin-build/023/drc-rest/`.

## What is in the branch

- `solder_mask` reuses the last check: per item, whether its test met nothing, which pairs it marked and which zones it hit (`solder_mask/memo.rs`). It still emits every finding.
- A fix for a wrong result that `main` has too: with zone refill off, the after-edit check named other tracks in a missing connection than a full check (6 of 150 edits on `video`). A reused ratsnest now rebuilds every net a fresh build would order differently (`rebuild_ratsnest_as_built`). Test `pins_a_bug_the_order_of_tied_clusters_follows_edits_of_another_net`.
- `silk_clearance`, `footprint_checks`, `library_parity` run whole. A reuse for each was built, was exact, and was removed: in a release build none made an update 10 % or 50 ms faster (commits 9942b258de, 3377b85c4f, 15411ea77e, reverted in 5885766565).
- `sliver_checker` runs as before (narrowed by layer). A component-wise union is not exact: Clipper clamps an intersection to the scanbeam, which every vertex of the layer sets.

## Measurement (release build, 12 edits per kind, variants taking turns edit by edit)

"main" is the same binary with every new reuse and the fix switched off (`measure-harness.patch`, not committed). Logs `rel-jetson.log`, `rel-others.log`.

- Solder mask reuse on jetson: a silkscreen move 0.83 s without it, 0.65 s with it; the provider 0.27 to 0.31 s without, 0.13 s with. A track move does not change: `sliver_checker` (0.37 s) sets the time of the test phase. No effect on `video` and `pic_programmer`.
- `vme-wren`: every edit is a full check (`RulesReadPlaces`), so no reuse runs there.
- The ratsnest fix is inside the noise (jetson -2 to +3 %, others at most 2 %).
- A jetson track update of 1.09 s: tests 0.39, zone refill 0.18, load 0.18, net propagation 0.11, carried connectivity 0.10.

## Checks

On the code before the last merge of `main` (dcc0f82a7b): corpus differential 0 mismatches and 0 misordered in all three settings (default, every track error, refill off), sweep 0 mismatches in three settings, `drc-compare` boards 301 equal, 0 different (6 without oracle), TLA protocol model 7 of 7. Memory held: jetson 36.4 MB (34.1 on `main`), `pic_programmer` 1.21 MB (1.15).

After the merge (b8009fead4): `cargo check --workspace --all-targets` finishes; scenarios 42 passed; `cargo te pcb::drc::` 84 passed, 46 ignored; `cargo te connectivity` 36 passed, 7 ignored; the breaks `mask-zone-change-ignored`, `mask-changed-record-kept` and `pairs-one-key` are caught. The differential and the sweep were not repeated on the merged tree.

The `main` video run with `KELVIN_REFILL=0` (a9275caa52, `main-video-norefill.log`) and the branch run without the fix (`branch-video-norefill.log`) show the same 6 mismatches, at edits 114, 115, 116, 124, 125 and 145: the fault is `main`'s.

`cargo xtask test-bar`: `crates/engine` 3682 tests, 3680 allowed. The orchestrator raises the line at the merge.

## The two breaks that looked uncaught

`far-net-not-refilled` and `courtyard-rules-local` each had a scenario (`pins_a_bug_an_island_...`, `pins_a_bug_a_rule_about_the_courtyard_...`) that is not `#[ignore]`, and the `mutations` and `scenarios` tiers passed `--ignored`, so neither ever ran there. Both tiers now pass `--include-ignored` (44 scenarios). With each break its scenario fails; the control passes 44 of 44.

## Final run on the merged tree (kelvin-lane-2, Linux, e67427021c)

Corpus differential: 0 mismatches in all three settings, test ok in each. Sweep on four boards: 0 mismatches in settings 0, 1 and 2 (614, 596, 705 edits). Scenarios 44, `incremental_tests` 3 (1 ignored), merge tests 2. The eight breaks listed as uncaught that were rerun against the two added scenarios still survive them. Logs `box-diff.log`, `box-breaks.log`.
