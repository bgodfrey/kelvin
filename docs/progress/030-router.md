# 030-router: a router that finishes boards

Brief: `~/kelvin-build/briefs/030-router.md`. Branch `030-router` from 79337c35e3. Seat `seat-router`. Evidence: `~/kelvin-build/030/router/`.

## How the numbers are measured

- `~/kelvin-build/030/router/build-bench.sh <tag> <rows>` builds `xtask` on `seat-router` in the dev profile with `opt-level=2` and no debug info (debug assertions stay on; `--release` and `perf` are forbidden on the seats), copies the exe to `C:/kelvin-build/030-router/<tag>/` and runs the rows detached.
- `get.sh <remote dir> <local tag> <rows>` copies the records back and prints causes (`causes.py`). `exp.sh` reruns a built exe with other `--args`. `t.sh <filters>` runs engine tests with the same flags.
- These builds are about twice as slow as December's optimised builds, so times are not comparable with `release-R-2`, and `onair` hits the 900 s row limit. Its completion is not comparable either.
- The `build-bench.sh` ssh call lasts as long as the bench. A tool timeout under 1 h kills it, the remote process keeps running.

## Baseline, main at 79337c35e3 (2026-12-21)

| Board | Completion | KiCad open | New DRC | Seconds | Open connections by cause |
| --- | --- | --- | --- | --- | --- |
| sonde | 1.000 | 0 | 0 | 8 | none |
| pic | 0.988 | 1 | 0 | 29 | 1 pour split |
| stickhub | 0.742 | 33 | 0 | 446 | 14 pour split, 15 no room (10 by pads), 2 other, 3 never tried (end in a zone) |
| mixer | 0.884 | 20 | 0 | 253 | 11 thermal relief rule, 9 pour split |
| onair | 0.203 | 252 | 0 | 900 (timeout) | 182 never tried (time), 32 pour split, 20 other, 18 end in a zone |

Freerouting (December, `release-R-2`): sonde 0.979, pic 0.988, stickhub 1.000, mixer 0.994, onair 0.988 without pours.

With `retry: true`: mixer 0.890 (912 s), stickhub 0.820 (1646 s). Retry is not worth making the default as it is.

## What costs the most, and what attacks it

1. **Copper pours** (56 of the 104 refused connections, plus 11 thermal relief refusals). The router lays a track, the refill shows a zone cut in two, and the track is thrown away. Fix: keep the track and route the broken zone back together (done, step 1). Then: thermal relief refusals need the track to keep off the starved pad instead of being refused outright (`fill_breaches` gives `Remedy::Refuse`, so no other path is ever tried).
2. **No rip-up worth the name** (stickhub's "no room" class). Rip-up only takes two single connections within 1 mm of a proven neck. Fix: a search that may cross copper this run laid at a price, rips what it crosses and routes it again, with a history cost (S7b).
3. **Time on large boards** (onair's 182 never tried). Fix: find where the time goes (refills, bisections) before adding strategies; running many strategies at once would not help a run that cannot finish one.
4. **Connections ending in a zone are never tried** (3 on stickhub, 18 on onair).

## Done

- Step 1 (db3e5b0631): `pcb_route_auto/stitch.rs`, a last pass over connections refused as `PlaneSplit`. It lays the connection again, routes the zone's broken halves as connections of its net, and keeps the result only if the full check passes. mixer 0.884 to 0.919, pic 0.988 to 1.000, stickhub 0.742 to 0.789, no new DRC. Test `a_zone_that_a_route_splits_is_joined_again_through_the_other_side` fails with the pass off.
- Step 2 and 3 (8fc71ede70): a retry after a starved thermal pad keeps the track off that pad (`Remedy::KeepOff`), and `pcb_route_auto/reroute.rs` rips single routes in the way of a blocked connection and lays them again. mixer 0.919 to 0.936, stickhub 0.789 to 0.852, pic 1.000, no new DRC. Measured side by side under the same machine load with `--timeout 3600` (`evidence: router/ab/`): mixer 193 s to 330 s, stickhub 444 s to 471 s. A 900 s run while other lanes compiled timed out on stickhub (0.711), so times on this PC depend on load.
- Router tests after step 3: 320 passed, 0 failed, 24 ignored.

## Handed over on 2026-12-22

The orchestrator moved the rest to a new lane (it needs a different search, not more repair passes).

### Why the zone rejoin gives up on mixer (the 8 pour splits)

Logged with `eprintln!` in `stitch.rs` (removed again; `C:/kelvin-build/030-router/dbg/mixer.log` has the last run).

- The severed net is GND. Its unconnected edges are mostly zone to zone, both ends zone 1.
- `ends()` returns `None` for them: zone 1 is on F.Cu and B.Cu, so the edge position lies in two islands (one per layer) and `island_contact` refuses the ambiguity. Typical pair: the main island (14 connected items: track 632, pads of footprints 0, 2, 3) and an orphan island with exactly one pad (footprints 54, 56, 60, 76, 79, 83, 112). So the edge list handed to `lay` is empty ("severed nets [2] edges []").
- The one non-empty case (pad footprint 2 pad 1 at 180.46, 110.06 to zone at 173.35, 110.13) found no path.

### Tried and dropped

- Falling back to a track end when an island has no pad or via: mixer unchanged (0.936, 11 open).
- Picking the island with the fewest items as source and the one with the most as target, contact by nearest pad or via (`~/kelvin-build/030/router/dropped-between-islands.patch`): mixer unchanged (0.936, 11 open, same kinds, `s4-mixer.jsonl`). I did not log whether the new connections were laid, found no path, or were refused by the check. Not tested, so not committed.
- Stitching inside the breach loop instead of as a last pass: three existing tests failed, it preempted better remedies.
- `retry: true` as default: mixer 0.890 in 912 s, stickhub 0.820 in 1646 s.
- Running the recovery passes with `vias: false`: the reroute pass then routed connections three existing tests expect to be refused, so both passes are gated on `plan.vias`.
- Connections that end in a zone and were never tried (3 on stickhub, 18 on onair): no work done.

### Open connections

None traced by hand on the board. What the records say (`router/ab/s2-*.jsonl`, `--timeout 3600`):

- mixer, 11: 8 GND pour splits (vbias 3, IC2B/IC2A/IC3A/IC4A/IC5A outputs 5; all but IC2B "no path within 12 mm of the connection", IC2B is 450 um too narrow at 140.68, 92.40) and 3 thermal relief refusals (vbias, +12V, /CH1/OUT).
- stickhub, 18 failed: 9 GND pour splits (+5V 2, +3.3V 2, /D+, /U4D+, /XO, U1-VBUS_SENSE, D17-1), 7 channels too narrow (by U1-REXT twice, pads U1.22, U1.7, J2.2, R9.2, track /U3D+), 1 via too large (D20-1, by /LC), 1 soldermask bridge refusal (J1-Pin_1). 3 more are zone-to-zone and skipped.

### Time on onair

Not investigated. All that is known is the baseline: 900 s timeout, 182 connections never tried. The mixer records split time as 218 s search, 77 s check (`time.seconds_search`, `seconds_check`).

### mixer 0.884 now against 0.948 in December

I do not know. My builds are dev profile with `opt-level=2` and debug assertions, about twice as slow, but the baseline mixer run finished in 253 s of 900, so the row limit does not explain it. I did not compare the refusal lists or bisect.

### Other

- Times on this PC depend on load from other lanes (stickhub timed out at 900 s once, 471 s with a longer limit).
- `build-bench.sh` now runs the rows attached (a detached start died without running anything). The ssh call can hang after the rows finish.
- Missing: a test for `Remedy::KeepOff`; sonde and onair after steps 1 to 3; a core-count determinism check of the new passes; the end-of-task `cargo xtask` checks.

## Second part (Opus, from 2026-12-22): design page

Brief: `~/kelvin-build/briefs/030-router-2.md`. Measured in the release profile from here on (`~/kelvin-build/030/router/rb.sh <tag>` builds, `exp.sh` runs rows with `--timeout 1800`).

### What the records say (head d18d889a22, `ab/s2-*.jsonl`)

- mixer lays 1,103 tracks for 173 connections: 24 "routing again" passes. Every breach found by the check (a refill plus the rule check) truncates the log at the culprit and lays everything after it again. A cut pour is located by bisection over log prefixes, one refill per step.
- stickhub: 989 found, 894 laid for 125 connections, 189 ladder rounds, 1,943 no-path searches.
- Both boards are 2-layer with a GND pour on both sides. Of the 29 connections still open, 17 are pour splits (mixer 8, stickhub 9). The first lane's debug log shows what a split is: a B.Cu (or F.Cu) region of GND whose only member is one pad; at the edge point that region overlaps the main GND region on the other layer. One GND via there joins it again.
- The other 12: 3 starved thermals (mixer), 7 channels too narrow and 1 via too large (stickhub: 4 by pads, 4 by copper laid this run), 1 soldermask bridge.

### Design

1. **Pours are rejoined, not walls** (`pcb_route_auto/rejoin.rs`). When the check finds a cut pour, it stops before the bisection and hands the refilled board to `rejoin::stitch`: clusters of the net from `ConnectivityData::ratsnest_clusters`, main = most pads, every other cluster with a pad gets one stitching via where one of its fill islands and a main island on another layer overlap with room for the via (centre and an 8-point ring inside both fills, `ViaBan`, `allows_via`, `via_free`). The vias go into the log as one entry with no connection; the loop's normal check then judges them. Only what the vias cannot join goes to the old bisection and truncation. A rejoin entry that the check blames is removed and the old path runs.
2. **Crossing at a price** (the field search). Cells blocked only by copper this run laid get a cost instead of a wall: the field rasters soft copper (uuid in the log's new items) apart from hard copper, a step into a soft-only cell costs `RIP + history(cell)`. After a path is found, the soft items it crosses name their log entries; those are ripped (one world rebuild), the path is laid, the ripped connections go back to the queue, history rises at the crossing (PathFinder's history term). Each connection may be ripped a bounded number of times; the best state (most connected) is kept.
3. **One refill per pass instead of one per breach**: with 1, the common breach stops being a truncation; with 2, a blocked connection stops being a failure. What is left for the full check is rare and is rolled back entry by entry.

Reused: the field search and its tile store, `Worlds` (rebuild), `try_connection`, `breaches`/`limit`/`refuse` for what rejoin cannot fix, `ViaBan`, `CopperIds`. New: `rejoin.rs`, a soft raster in `pcb_route_field`, a queue with history in `lay`.

### What one iteration costs

- Rejoin: one `ConnectivityData::build` of the refilled board, one router world build, about 25,000 point-in-fill tests per orphan (indexed triangles), then one more full check. Against today: a bisection is log2(entries) refills, and the truncated tail is laid again.
- Crossing: one field search (mixer median 0.44 ms per lay in the dev build; the search time is dominated by retries, not by single searches), one world rebuild per rip, the ripped connections searched again.

### The experiment that could kill the plan

Pillar 1 carries 17 of the 29 open connections. If stitching vias cannot be placed for most cut islands (no overlap with room for a via, or the check then refuses them), pours must be avoided in the search instead and the plan changes. Run: `rejoin` on mixer and stickhub against the same commit without it, both release builds. Kill if fewer than half of the pour splits close or if a new KiCad DRC error appears.

Pillar 2 is judged next on stickhub: of its 8 blocked connections, how many route on the board without this run's copper (the reroute pass's `alone` search already does that search; I log its answer).

### Results (release builds on seat-router, `~/kelvin-build/030/router/<exe>-<run>/`)

| exe | commit | mixer | stickhub |
|---|---|---|---|
| r0 | d18d889a22 | 0.936, 11 open (8 split, 3 thermal), drc_new 0, 326 s, 1,103 laid | 0.852, 19 open (9 split, 7 channel), drc_new 0, 463 s, 894 laid |
| r1 rejoin by via | 5dba800dbd | **0.983**, 3 open (thermals), drc_new 0, 169 s, 695 laid | 0.828, 22 open, drc_new 0 |
| r2 + negotiation | a18c676930 minus track rejoin | 0.983, drc_new 0, 134 s | 0.875, 16 open (7 split), drc_new 0, 1,434 laid |

- Kill experiment: passed. On mixer all 8 pour splits closed with a via each. The plan stays.
- Stickhub: most cut-off GND pieces have no spot where a via fits inside both fills (REJOIN tallies: `no_site` 10 of 12 in one pass). A partial rejoin is not enough, because the next check falls back to the bisection. Then the pieces get a track from the nearest pad or via of the piece to the nearest one of the main part (r3, a18c676930). The r3 tallies so far: about a third join, and most of the rest find no path.
- Negotiation won 1 and lost 1 on stickhub and did nothing on mixer. Stickhub's blocked channels still fell from 10 to 1 between r1 and r2, so most of that change is the rejoin entries taking a different course, not the negotiation.
- Thermals: KiCad does not count spokes into an island that has only one connection (`single_connection_outlines`, message "spokes connected to isolated island"). r4 (85320f0b26) places a via that ties such an island to a pour island of the same net on the other layer that has more than one connection.
- Mixer at 0.884 on main against 0.948 in December: the 11 connections of the gap are the 11 starved-thermal refusals. These came in with a19574c2bf (2026-12-12, "reject new via and thermal faults after refill"), after the December comparison tree 6062c23fd. The drc_new of December was 2, not 11. Not proven by a run of the December tree.

### State at the pause (2026-12-22, orchestrator's order)

| exe | commit | mixer | stickhub |
|---|---|---|---|
| r3 track rejoin | a18c676930 | 0.983 | 0.891, 14 open (7 split, 3 mask bridge, 2 via too large, 1 channel), drc_new 0, 784 s |
| r4 thermal stitch | 85320f0b26 | 0.983 (thermal path never ran) | 0.891, identical to r3 (two runs give the same record) |
| r5 per-kind memory | fb84ada5e4 | **0.988**, 2 open (thermals), drc_new 0, 86 s, 461 laid | 0.891 |
| r6 stubs | 30bf6545bd | 0.988, 82 s | 0.891, 720 s (stubs never succeed) |

Latest completion: mixer 0.988 (target 0.98 met), stickhub 0.891 (target 0.98 not met). drc_new 0 on every run.

Done and committed: rejoin of cut pours by via, track and stub (`pcb_route_auto/rejoin.rs`); thermal stitch for "spokes connected to isolated island"; negotiation of crossings (`negotiate.rs`; on stickhub it won 1 and lost 1, on mixer 0 and 0); per-kind memory of the mended log length (`BaseFills::mended`).

What the r7 diagnostics showed on stickhub: the main GND cluster has islands only on B.Cu. The F.Cu GND pour breaks into many pieces. Their pads sit at connectors (J1.4, J2.MP: no via in a connector courtyard by `ViaBan`) and at LEDs (D9, D13). B.Cu pieces are walled in by tracks, so a straight stub never gets free. The B.Cu GND pour also shares its area with the +5V and +1V8 pours, which have priority. The designer used 87 vias; Kelvin places 41.

Half done (WIP commit): the track rejoin tries the 3 nearest pad or via pairs of a piece and the main part, first in walkaround mode, then in shove mode. Debug lines `STUB failed ...`, `REJOIN ...`, `THERMALS ...` and `MAKEROOM ...` (reroute.rs) are still in the code; remove them before the end.

Exact next step: build r8 from the WIP commit with `~/kelvin-build/030/router/rb.sh r8` (the build was stopped at the pause, so no r8 exe exists), then run it with `KR_TIMEOUT=1800 ~/kelvin-build/030/router/exp.sh r8 pairs '{}' stickhub mixer` (in a background shell, never with `&`), then run `fetch.sh r8 pairs stickhub mixer` and `cmp.py r6-stub/stickhub.jsonl r8-pairs/stickhub.jsonl`. The REJOIN tallies in the log show `shoved`, `joined` and `no_path`. If stickhub stays under 0.98: the remaining causes are 7 pour splits that rejoin cannot mend (F.Cu pieces with no room for a via), 3 solder-mask-bridge refusals (U1.11, U1.1, J1.1: not a clearance miss, the margins are 0.02 to 0.075 mm) and 2 via-too-large. Then the end checks of 022-common, and REPORT (2).
