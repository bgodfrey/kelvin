# VME-WREN, two loose vias in bed-full-v

Keep the two 1.760 mm top tracks on SansDAC BCLK B2. Remove only the two unused pad exits before publishing the mesh result. Both warnings belong to this one pair.

## What survived

On kelvin-c-1 under `~/finish`, the full run is `runs/bed-full-v/vme`. Use `bed-src.tgz` for the instrumented source. The prepared checkout at 869e8f5c9d lacks the supplied c511f11f19 object. The separate `logs/bed-v` diagnostic agrees with the full log on the proposal count, partial nets, cut list and retained count. It supplies the section numbering and early rule reports.

| Side | Top track UUID prefix | Via UUID prefix | Pad centre to via centre, mm |
| --- | --- | --- | --- |
| N | 3132553a | fd52012b | (153.127820, 227.474395) to (153.527820, 227.874395) |
| P | b7ef7850 | e21b4899 | (153.127820, 226.674395) to (153.527820, 227.074395) |

Each 0.4 mm through via touches just its 0.115 mm top track. The proposed L10 tracks started at the two via centres. The saved board has none of those 9 N and 41 P L10 segments. Removing the vias alone exposes two track ends. Removing both exits costs two drills and 1.131371 mm of track in total. The other two top tracks at x = 182.175 and 181.175 run from y = 223.500 to 225.260. Each joins two pads. Neither touches an exit.

## How the exits reached the checkpoint

Paths below start at `crates/engine/src/core`.

1. `pcb_pair/chips.rs::take` pools escape copper by net. In `pcb_pair/plan.rs:256–261`, the first successful link consumes the entire net's exits with `copper.remove(net)`. Section 16 owns both remote exits even though section 17 uses them. With both present, `pcb_route_mesh/couples.rs:43–55` sees two layers at each via. The pair has zero open edges on both sides.
2. The diagnostic flags 17 for a 5.2659 mm gap under both rules and 6.4358 mm uncoupled against 5 mm. The full run rejects 17 at 378.498 s. `pcb_route_mesh/hunt.rs:86–97` removes rejected indices and clears warm paths for their nets. Section 16 survives with both exits. The next attempt uses 22 sections without repeating the original screen.
3. Kelvin's connectivity predicate returns the via position for contacts on only one layer (`pcb/connectivity/mod.rs:746–761`). Both project severities are warning. `pcb/drc/connectivity.rs:25–56` reports them and mesh `judge.rs::poured` requests DanglingVia in POURED. Baseline subtraction keys on item IDs. But `blame` at 316–319 skips exactly these pair-owned ends when may_wait and mesh.is_open are true. Both nets appear in the final stuck list. This is a source trace. The log does not print the skipped violations, so it cannot prove the provider emitted each at runtime.
4. `pcb_route_mesh.rs::inspect` uses that same permissive poured verdict in salvage. `Judge::checked` checks splits and errors via `pcb_route_guard.rs:161`, then credits joined connections without removing uncredited copper. Offers at 678.297 and 924.750 s both have 22 sections. `pcb_route_auto/checkpoint.rs::offer` publishes without settle. Its finish shortcut accepts an unchanged clean log. In `pcb_route_auto.rs`, the read-back loop runs only while !from_mesh. A late cleanup there alone misses saved checkpoints.

## Where sections disappear

- Net planning has 58 labels. `pcb_pair/plan.rs:226–240` marks a whole net pair broken for any failed length. DDR CK links 22 and 23 each show −168551 nm missing. Link 24 shows zero and goes with them. Retest 24 against the complete clock paths before claiming it is usable.
- The complete screen takes 55 to 43. It removes GTH BCLK B1 (3), USB D (2), SFP1 RX (2), SansDAC BCLK B1 (2), WR CLK AUX, HELPER and SFP (1 each). Five sections have two non-loose ends on the first four pairs. HELPER also has two non-loose ends but P is open. Endpoint flags alone do not prove joins.
- Whole names seven owners among 43. SFP0 RX and TX, DQS0 and DQS3, PCIE REFCLK, BCLK B2 DBG and WR CLK MAIN. The complete filter at `couples.rs:65–71` removes eight, including both MAIN sections. The log cannot distinguish which MAIN owner Whole named. Its nearest-owner removal and bounded put-back in `pcb_escape/whole.rs` do not prove each removal necessary.
- The 35 remaining sections lose 13 in the full mesh. The early report predicts 0 IC121, 4 IC122, 5–6 DATA0, 12 DQS2, 17 SansDAC B2, 19 PER AC, 20 TRAFO1, 21–22 DATA1, 28 BUNCHCLK1 and 29 TURNCLK1. Only 11 DQS1 is additional in the full run. The full log gives no rule for 11. DATA0 slot 7, DATA1 slot 23 and SansDAC slot 16 survive. Dropping every sibling to fix loose ends would discard these too.

## Change to try

Keep the escape keyed by pad and endpoint through `Exits::take`. At materialization, include each escape once if any surviving link uses that endpoint. Recompute after Hunt removes indices and after recursive salvage changes the kept list. An all-layer endpoint mask alone cannot establish ownership. A route that leaves on the pad layer may still use the short track without needing its via.

Keep deferral during search. In `Desk::finish` before `Judge::checked`, peel only newly added pair items on the actual poured candidate. Use `test_track_endpoint_dangling_without` with a deleted set to revisit the incident track after deleting a via. Never touch original or locked items. Refill the changed board, compare its pad groups against the candidate before pruning, rerun placed and poured checks without deferral and rebuild the offered log from exactly those survivors. If a join would split, reject the cleanup. Simply switching may_wait off sends the entire owner to `verdict.couples` and risks the two good tracks. Separately, trial the non-offending MAIN sibling after Whole and the short closed branches after partial screening with the same refill and join checks.

## Independent replay

On c-1 I copied the judged project, removed exactly the four top-level items above by UUID and ran KiCad with a fresh refill. The 60 s attempt timed out. The 210 s run finished. Scratch used 70 MB.

```sh
~/kelvin-build/box-sh kelvin-c-1 --peek 'cd ~/finish/vme-loose && taskset -c 14-15 timeout 210 "$KICAD_CLI" pcb drc --refill-zones --format json -o clean.json judged.kicad_pcb'
```

Compare `~/finish/runs/bed-full-v/vme/judged/judged.drc.json` with `~/finish/vme-loose/clean.json`. The multiset of (type, severity, sorted item UUIDs) lost exactly the two via warnings and gained nothing. Errors stayed at 12 and warnings fell from 255 to 253. Both reports have 199 unconnected items across 127 nets with identical counts on every net. Twelve endpoint UUID pairs changed. On SansDAC the former stub ends are now IC14 U3 and U4, each still one gap from the remote pad group. The two deleted branches each ended at one pad, so neither carried a pad-to-pad connection. The DRC counts alone cannot certify the full board's pad partition after refill. Run the engine's split check before accepting a production edit.

To inspect the same evidence inside a CPU-limited peek shell in `~/finish`, use these commands.

```sh
grep -E '^(label|reqloss|duo|partial|cut|prepared|ahead|safe) ' logs/bed-v
grep '^pseg .*SansDAC_BCLK_B2_' logs/bed-v
grep -E '^(pre |preflight|cut |look |offer |block )' runs/bed-full-v/vme/router/log.txt
grep -B5 'net ".*SansDAC_BCLK_B2_' runs/bed-full-v/vme/router/routed.kicad_pcb
tar -xOf bed-src.tgz crates/engine/src/core/pcb_route_mesh/judge.rs | sed -n '180,225p;310,326p'
```
