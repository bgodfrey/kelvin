# Finish the router, 0.4.0

Wren went from 621 open connections on main to 150 on the PC and MacBook. The mini left 109, with eight new width warnings. The final repair closed 15 more on a saved 150-gap board and still needs a complete run from the original input.

## Starting point

Work on `040-finish` from `0217ecba9e`, local commits only. The brief is `~/kelvin-build/briefs/040-finish-router.md`. Follow the 0.4.0 section of `git show 030-roadmap:docs/plans/2026-12-21-roadmap.md`. No release, push, tag, or merge to main.

On 25 December, kelvin-c-1 had the 21 core board inputs in `~/040/in/A-*`, selected open boards, the prepared cache, earlier runs, the Rust build cache and KiCad 10.0.8. The core boards also come from the reference copies through the arena. On kelvin-c-4, `~/arena` still has the open manifest, judge scripts, the old runs, Java 25, and Freerouting 2.6.0 (jar SHA-256 starts with `a2929fe37767`). Confirmed the sealed manifest exists without opening it. The Mac harness is gone. Rebuild Kelvin and xtask on c-1, keep binaries, logs and runs in `~/finish`, and use the repository's `router-arena` commands. No need to fetch boards or recreate the judge.

`hunt/autoroute-speed` contains three changes. It reuses the last clean polish check, shares the untouched board check between attempts, and runs the guard beside the refill analysis. Its three files have no intervening changes on this branch. Compare the copper and time on finishing boards before keeping them.

## What stayed open

Source on c-4, `~/arena/runs/fb4b44ccee-core-vme/vme/{record.json,router/said.json}`. I grouped KiCad's 621 actual open rows by signal name, class, and endpoint, with length rules first, then pairs, then nets that also name a skipped copper area. Each row appears once.

| Group | Touch IC14 | Other | Total |
| --- | ---: | ---: | ---: |
| Signals outside the next three groups | 252 | 70 | 322 |
| Length rule, never tried | 69 | 50 | 119 |
| Net also has a skipped copper area | 40 | 72 | 112 |
| One side of a signal pair | 28 | 40 | 68 |
| Total | 389 | 232 | 621 |

The 590 failed, 119 untried and 45 skipped jobs in the router report count requests, so their sum overstates the missing connections. The 112 include 39 ground, 18 P3V3 and 16 P1V8 connections. Sharing a net with a copper area does not establish what blocked a connection. The input's 3,745 is a lower bound because KiCad caps its report. The second count was 4,651. Both counts agree on 621 remaining, with zero new errors, zero broken pad groups and six new width warnings. Seven of 42 pairs closed and 2.19% of the length ran together. I inspected `result-faults.png`, `result-L5.png` and `original-L5.png` from that run. The original takes many tracks out of IC14 on layer five where Kelvin left open space.

## Plan and proof

1. Rebuild the starting commit and rerun vme, thor and three controls. Count initial exits, search work, removals and checked connections. Compare using the local hole and clearance rules under the chip with changing how the search reaches distant pads. Keep the design that closes more real connections with no new errors. Measure a bound separately from a search failure.
2. Check pairs on both dense boards. The shipped timed search skips pair planning above 2,500 connections. Compare against the same run without pairs and check 95% side by side. Keep prior copper and check results with the same judge. Compare core and open, then use sealed only for the final exam. Check core counts, elapsed time, and Freerouting on the same inputs.
3. Replay a bent path with the current ribbon tool, including a layer change. Check the saved tracks and undo. The independent jobs cover symbol-authorized pin swaps, trace fences and live stitching, and the four placement actions. Review each change and integrate locally. Require one command, one undo, a real KiCad check and an inspected app image for changes to the interface.
4. Check what shipped for bus lengths and fast signals. Check `040-router-escape-bus` on a memory bus with KiCad 11. Fix the list of 30 planted faults before starting the fast-signal implementation. Record misses and false warnings by board.

## Measurements on 25 December

Use `~/kelvin-build/box-sh kelvin-c-1 040-finish` to sync and build, then `--peek` for independent runs. The binaries in `~/finish/bin` are frozen. Set `KELVIN_ARENA=$HOME/arena` from `~/wt/kelvin` and run `~/finish/bin/judge router-arena --set core --board vme --limit 1200 --cores 4 --jobs 1 --kelvin ~/finish/bin/base --out ~/finish/runs/NAME`. The logs are in `~/finish/logs`. On c-1, `python3 ~/finish/brief.py base speed` from `~/finish` gives the comparison. The arena orders its boards itself.

| Four cores | Base wall / CPU s | Three speed changes with counters | Open / new errors / broken groups | Copper SHA-256 prefix on both |
| --- | --- | --- | --- | --- |
| pic | 6.4 / 7.5 | 5.1 / 6.8 | 0 / 0 / 0 | 1948740829 |
| stickhub | 20.5 / 32.5 | 21.6 / 33.2 | 0 / 0 / 0 | a463dbb64c |
| cm5 | 236.7 / 390.5 | 262.9 / 447.6 | 0 / 0 / 0 | 78bef153c9 |

The first two speed changes with no counters, in `bin/reuse`, reproduced all three copper hashes and all three zeros on each board. Wall and CPU seconds were 4.1 and 5.8 on pic, 16.6 and 27.4 on stickhub and 217.5 and 380.5 on cm5. These are single runs on shared boxes.

| 1,200 seconds, 4 cores | Open | New errors | Split pad groups | Pairs closed | Length together | Wall / CPU s | Copper SHA-256 prefix |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| thor base | 2 | 0 | 0 | 143 / 144 | 14.24% | 1187.8 / 1981.5 | be8172e9b6 |
| vme base | 621 | 0 | 0 | 7 / 42 | 2.19% | 1201.8 / 1493.5 | 9ed266bc5a |
| vme fixed exits | 473 | 0 | 0 | 7 / 42 | 1.32% | 1197.9 / 1785.1 | 3d51f2508e |
| vme local via rules, experiment | 358 | 0 | 0 | 7 / 42 | 2.19% | 1209.4 / 1855.2 | 7de7e89744 |
| vme local via rules, production | 358 | 0 | 0 | 7 / 42 | 2.19% | 1205.1 / 1715.7 | 7de7e89744 |
| vme board-wide spacing between new tracks, experiment | 306 | 0 | 0 | 7 / 42 | 2.19% | 1202.3 / 1755.2 | 2bd3ffadc0 |
| vme board-wide spacing between new tracks, production | 226 | 0 | 0 | 7 / 42 | 2.19% | 1207.8 / 1988.9 | c8a3698eeb |
| vme spacing with pairs checked in advance | 286 | 0 | 0 | 19 / 42 | 31.96% | 1206.5 / 1907.7 | 278441bbd8 |
| vme memory first, rejected | 231 | 2 | 0 | 16 / 42 | 25.82% | 1205.8 / 1774.5 | 5784cdddfb |
| vme local vias and pair planning | 356 | 0 | 0 | 21 / 42 | 36.51% | 1216.9 / 1711.7 | ced030bb5c |
| vme pairs checked before search | 307 | 0 | 0 | 19 / 42 | 31.96% | 1232.2 / 1754.3 | fc78903ceb |
| thor pairs checked before search | 9 | 0 | 0 | 142 / 144 | 66.08% | 1191.3 / 1825.4 | 357eebeeb7 |

The untouched vme input on c-1 has SHA-256 prefix `a3890732d14e`. The first search connects all planned pad groups before resolving 1,938 clashes. Of 354,094,436 positions explored, 273,787,228 (77%) were on just 91 long searches. The first draft's check found 35 drills outside their size rules, 12 clearance errors, one hole separation error, and 61 pair errors. Those are rejected candidates, not errors left on a saved board. Source in `~/finish/logs/where` on c-1.

The first pad of each signal dictated its hole size everywhere. Under IC14, 324 ordinary and 21 paired pins had no free positions among 47,089. A 0.6 mm hole and ring cannot clear four 0.45 mm pads spaced 0.8 mm apart. The available gap is 0.041 mm where 0.1 mm is required. The rule inside the chip and memory areas allows a 0.4 mm ring with a 0.2 mm drill. The first search with size choice by position found 622 legal grid locations in the chip area, 1,899 clashes, 346,347,865 positions explored, no wrong drill size and four clearance errors. This does not establish a limit on the final number of connections.

The other design runs `board.escape` before the mesh on the same input. It placed 1,658 segments and 565 vias, reducing opens by 227 on its own. The wrapper subtracts its time from the search limit. Compare `runs/fixed-exits` and `runs/by-area` with `runs/base`. Counters and experiment switches live only on the box, in `probe` and `probe2`. The separate timed pair experiment on c-4 is `~/finish/runs/pairs`. It planned 48 pieces on vme and 192 on thor. Do not count pieces as completed pairs.

The local rule design wins over fixed exits by 115 actual connections. In `runs/by-area` the 358 remaining are 124 ordinary signals (88 at IC14), 119 with length rules (69), 48 on names also listed for a skipped pour (12), and 67 on pairs (28). The eight new warnings are for connection width. I inspected the result-faults image, which still shows the cluster between the big chip and both memory chips. The [length bounds](040-finish-bound.md) cover 69 nets and 94 paths. There is enough straight-line distance allowance on all 94. No open connection is yet proved necessary.

Keep the legal hole sizes as part of a routing style. Read the board-wide rule apart from the first pad. Share the grid between nets that have the same local permissions. Use one query per tile where no rule boundary can reach the tile, and test individual points near a boundary. Refill and run the whole guard on every accepted board. This version is `bin/area`. It is a separate run from the measured experiment above.

On c-1, `runs/guard-pairs` tested checking proposed pairs before the search, discarding those that broke existing copper and blaming a nearby pair for a split with no known cause. The check dropped 8 of 48 pieces on vme and 5 of 192 on thor. Of the 307 missing on vme, 119 have length rules, 42 are on pairs, 40 share a name with a skipped pour and 106 are ordinary. The 19 new warnings are 17 width and two dangling vias. Thor has three new width warnings. These are experiments. The precheck alone does not explain either result.

The first separate search on the 59 unpaired memory nets under length rules found a path on every request in 19.2 seconds. It left 78 lengths short and four long. Adjusting lengths and checking the whole board took the total to 441.6 seconds. Kelvin accepted 38 nets with 62 connections. A second experiment with stricter track gaps and local obstacle checks kept 41 nets with 65 connections in 243.4 seconds. These counts come from the guard in memory. Neither is an official saved-board score.

The first complete draft in `runs/area-faults` had 386 clearance findings. Of those, 362 involved two members of the largest style using the 0.1 mm gap allowed beneath the chip. The board requires 0.125 mm elsewhere. Keeping the original grid pitch and using at least the board-wide clearance between new tracks gave zero such findings in the first whole draft in `runs/global`. The saved board has 3,268 vias against 2,966 with local via rules alone. Of the 306 gaps, 119 have length rules, 68 are on pairs and 52 are on names with skipped pours. The input count is 4,651 on the second count. The first counts at least 3,745. Both give 306 left. Repeating the memory trial without clipping geometry kept the same 41 nets and 65 connections in 498.3 seconds.

## Measurements on 26 December

The production spacing change in c-1 `bin/gap` keeps the grid pitch and uses at least the board clearance between two new tracks. It includes the short same-layer connection to filled copper and predates the fold and rail changes. In `runs/gap/vme` both counts found 226 gaps. The second counted 4,651 to start, so 95.14% were joined. No existing pad group broke and no locked copper was lost. Seven new width warnings. A time limit can stop the same search at different saved results. The 80-gap difference from the instrumented run is not an isolated gain from another code change.

| KiCad gaps on vme | Length rule | Pair | Shares a name with skipped fill | Other |
| --- | ---: | ---: | ---: | ---: |
| Production spacing | 119 | 70 | 14 | 23 |
| Spacing and checked pairs | 119 | 42 | 46 | 79 |
| Memory first, rejected | 54 | 44 | 48 | 85 |
| Production search, 1,800 s | 117 | 70 | 0 | 1 |
| Memory and pairs first, 1,800 s | 81 | 45 | 11 | 6 |
| More length choices, 1,200 s | 44 | 39 | 50 | 76 |

On c-1, run `python3 classV.py gap stride-1800 stage-1800 next-pairs` from `~/finish`. Each row uses the same priority as the 621-gap count. The last three had zero new errors, split groups or lost locked copper. Both counters agree. Timing is the arena limit, with final save and checking time reported separately by the judge.

| VME run | Gaps | Pairs closed | Together | Wall / CPU s | Copper |
| --- | ---: | ---: | ---: | ---: | --- |
| stride-1800, production at aa4c14c1b8 | 188 | 7 of 42 | 2.19% | 1808 / 3152 | 578b26f13d |
| stage-1800, experiment | 143 | 16 of 42 | 26.19% | 1814 / 3056 | ea392d2d5f |
| next-pairs, experiment | 209 | 18 of 42 | 37.61% | 1210 / 1918 | c207e5a695 |

The first run had seven new width warnings. The second had ten, two dangling tracks on GTH_BCLK_B1_N and B2_P, and four dangling vias on WR_CLK.MAIN and SFP1.TX. The last had nine width, two dangling track and two dangling via warnings. The dangling ends all come from partially connected pairs. The second run uses `bin/joint1` with STAGE, TUNE, ALT, STRICT, FAULT, PAIR, PROTECT, NEAR and EARLY set to 1 and BIAS=1000. It checks every simple length path and accepts 38 links on 32 memory signals. The third uses `bin/frontier` with the same settings plus DENSE=100000, INSET=100 and LPAIRS=1. It checks the answers reachable under KiCad's queue order, including a second path, and accepts 73 links on 47 signals. It took 146.68 s to find those lengths. Thor on the same trial closed 143 of 144 pairs and ran 72.63% together, but left eight gaps against two. Neither experiment is the shipped path.

Using the new [short folds](040-finish-tune.md) on all 59 unpaired memory signals kept 51 signals with 85 requested connections after 147.4 seconds. This measures a separate search before the other signals, in `logs/tstage`. The earlier trial in `runs/mixed` used a smaller area for tuning and then a full board check. It kept 65 length connections. The arena caught the two errors in the table. [Repeating the length checks](040-finish-length-oracle.md) showed that KiCad can choose different paths through the same copper, even with byte-identical saved boards. Any new length plan needs to account for those alternatives.

On thor, `runs/gauge` records the distance the judge uses for each pair. Changing no score, I measured the proposed copper before the full search. The original proposal covered 137 pairs and scored 69.92% together by sampling every 0.1 mm or less. Charging more on the layers where the rules spread the halves farther apart gave 141 pairs and 73.98%. This estimate gives unplanned pairs zero. Kept proposals still fall short. See `pairStats.py` and `logs/{pair-plain,tight}` on c-1.

### Recovered runs, 26 December

The c-1 source snapshot `73d368f0bb` matches the eight pending engine files after `20797398bd`. `bin/timed` built and all ten source checks passed. Run `python3 classV.py time-applied time-first rails-vme reweave-vme` from `~/finish`. Both counters agree on every result, with no new errors, broken groups or lost locked copper. The second count starts at 4,651. The first stops counting at 3,745 or more.

| VME run | Seconds allowed | Gaps | Length rule | Pair | Shares a name with skipped fill | Other | Pairs closed | Together |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| time-applied | 1,200 | 468 | 46 | 67 | 171 | 184 | 7 | 1.20% |
| time-first | 1,800 | 150 | 46 | 69 | 27 | 8 | 7 | 1.20% |
| rails-vme | 1,200 | 168 | 85 | 35 | 15 | 33 | 20 | 42.79% |
| reweave-vme | 1,800 | 165 | 46 | 41 | 42 | 36 | 19 | 39.39% |
| braid-attached | 1,200 | 137 | 46 | 46 | 29 | 16 | 15 | 32.54% |

The first two had one dangling track each and three and five width warnings respectively. The third had four dangling vias, one dangling track and six width warnings. The last had one dangling track and six width warnings. `logs/build-braid` ends in a successful build of `bin/braid` from `pairTrial.py`. The script and its switches belong only to the experiment. On c-2 both interrupted OpenRX commands returned complete results. Neither machine had a surviving build or router. A shell watcher on c-1 (PID 536534) started on 25 December at 00:21, before the branch's starting commit at 23:21 UTC. It is not this lane's process. Leave it alone.

## Narrow gaps and free contacts

On c-2, reserving free contacts for the router and allowing a turn through one of them brought Apple to 199/200. I checked the last cluster at U2 B3, B4 and C3 with `~/finish/localcut.py`. At 0.15 mm width and 0.50/0.30 mm via size, no combination of the 15, 15 and 8 candidates for those three fitted. The 1,800 combinations used eight directions, four distances and at most one free contact per exit. Allowing two free contacts joined all three and also gave one simultaneous solution for 11 nearby exits. KiCad confirmed the input and the groups of 3, 8 and 11 have just the same pre-existing U2/U5 courtyard clash. This is a limit of the sampled exits only.

On the full Apple board, `runs/bent-short` reached 200/200 in 14.91 s on two cores. No new errors, warnings, broken pad groups or lost locked copper. `runs/bent-cores` matched its copper SHA-256 prefix ffaf91f7e878 at 1, 4 and 16 cores. The prototype is `bin/bent`, using WALL=1 BORROW=1 BENT=1 STAR=1 ENDS=6. The actual board retains each net and pin type. Automatic routing keeps a separate obstacle map.

After integration at f2a45890dc, c-2 `runs/spare-repeat` repeated all 200 at one, four and sixteen cores in 16, 14 and 12.67 s. All three had 1,535 distinct track segments, copper SHA-256 prefix 127184e8da18, no duplicates, new errors or warnings, broken groups or lost locked copper. The integrated version charges for the whole length out of the pad, including fractions of a cell.

The [OpenRX trace](040-finish-slots.md) at 501d0e5e16 shows the exact turn through the 0.27 mm gap at U7.6. The full run on c-3 kept 131/136, 0 new errors, no drills in pads, against 127 before. Falera stayed at 235/235 with identical copper. After 170937577e, c-2 `runs/spare-rx` gave 131/136 in 125 s, copper 852c260fd775. All 1,083 track segments were distinct. Both branches of RXEN24 use one 0.465 mm section from (116.45, 105.8) to (115.985, 105.8) mm, then turn north and south. Check with `python3 ejectproof.py spare-repeat spare-rx` in `~/finish`.

### Complete pairs before the ordinary search

On c-1, `runs/braid-attached` used `bin/braid` on VME, four cores, `PAIR=1 LPAIRS=1 ATTACH=1 EARLY=1 NEAR=1 BIAS=1000 DENSE=100000 INSET=100`. The timing pass kept 47 signals. Of 54 paired pieces, 25 belonged to pairs with an open end. Removing them before checking the pairs left 29. The check rejected three pieces and the planner removed their groups. The search started with 25 pieces and ended with 18.

Both counters found 137 gaps. No groups broke and no locked copper disappeared. Hash `d4e2fbef23e4`, wall 1,209 s, CPU 2,108 s. It hit the limit, with ten width warnings and one dangling track. This run used the old length guard, not the three-pad fix. Other board probes ran on c-1 during the search, so do not use it as a speed comparison. `~/finish/prior-braid-040.tar.gz` holds all 12 experimental Rust files. `braid-settle` tests the same setup without `EARLY`, to see whether longer negotiation leaves fewer conflicts for the full-board check. It kept none of its copper. The stage summary reads tuned 117.9 s for 47, preflight 153.6 s for 29 with three dropped (/WR_CLK.MAIN_N, /WR_CLK.AUX_N, /PCIE.REFCLK_N), and look 1098.8 s with open 150, faults 81, pairs 25 and reject {0, 1, 2, 11, 12, 19, 20}, but the result board carried no added copper: 3,745 open, 0.0% done, wall 1,189 s, CPU 2,069 s, peak 4,134 MB, zero new errors, and the second open count stayed 4,651 in and out. The braid-settle classification of the opens gives other 2,090, pour 1,433, time 119 and pair 103, with /PP_OE_N 65, /IOEXP.ALL_RST_N 20, /IOEXP.ALL_OE_N 17, P3V3_VME 9 and P2V5 8. Longer negotiation does not leave fewer conflicts; EARLY stays.

### Continuing the recovered runs

The equal-hop test on c-4 now tries both file orders. The straight route measures under 13 mm and the bent route over 16 mm. Disabling the last check let the bent route pass a 13 to 18 mm rule even though KiCad could pick the straight one (`logs/red-from-to`). Restoring it caught the error, but only 18 of 19 tests passed. The three-pad test `each_from_to_window_of_a_net_is_met_on_its_own_segment` failed (`logs/green-from-to`). Do not ship that version.

In `logs/from-to-diagnose` the middle pad touches two tracks that also touch each other. One search order moves the entire 6.75 mm end segment into the wrong rule. On c-4, `/var/tmp/kelvin040-pad-order` reproduces the 82 segments. In `show-center`, a reporting rule made KiCad 10 print both lengths on ten shuffled record orders. Nine read 18.0000 and 21.8912 mm. One read 11.2500 and 28.6412 mm. Ending each track 0.105 mm from the middle of the pad gave 17.8950 and 21.7862 mm ten times in `show-apart`. With the original limits, ten checks of each layout in forward and reverse order had no gaps, new errors or dangling tracks.

Discard the first KiCad 11 chain probe at `/var/tmp/kelvin040-bus/untouched` on c-1. It joined `HWBYTE` to `F_HWBYTE` by name, across a chip rather than the series resistor. Its `lead` run timed out at 70 seconds. On c-2, `/var/tmp/kelvin040-bus/bare` holds the demo board, project and rules without schematics. `bin/corridor do vme-wren.kicad_pcb - --json <H1.js` found the resistor from `HWBYTE.H1_6` to `Net-(IC123-2B7)`. H1_6 went from 29.665 to 37.849 mm, still 4.283 mm short of the longest signal. The other seven matched 42.132 mm. This bus runs to a connector, not a memory chip. Check a memory bus too.

The tuner trace `logs/from-to-apart` confirms the separation inside Kelvin: the guard rejects the tuned board, separating the two leads at the middle pad verifies both rules (17.8950 and 21.7862 mm, one path choice), and only the own-contact check then refuses it: the walk that excuses planned contacts follows exact endpoints and misses a tip that ends inside a pad.

The half-width contact in `joined()` fixes it: a pad or via whose centre lies within half the copper width counts as reached, so the meander passes its own-net check. With the fix, on c-4 all ten `cargo checks` gates report 0 problems and the three tune modules pass 19 of 19 tests, with `each_from_to_window_of_a_net_is_met_on_its_own_segment` green again after the 18 of 19 run. Checked out alone on c-4, 206cdeb616 passes the same ten gates and the same 19 tests. Committed as 206cdeb616 together with `separate_at_pads` in the new `paths` module, the removed early return in `tune()` for the equal-hop case, and the saved-path plumbing through `cached_paths`. The mesh timing trial (auto, mesh, judge, timed) stays unmerged.

The unmerged neighbour-shift design from `040-router-escape-bus` closes the boxed-in signal on this baseline. On c-2, `/var/tmp/kelvin040-bus/trial` holds the board-only copy and `spread` is the trial binary. It extends the length matcher with `plan/spread.rs` and a room-making pass; H1_6 went from 29.665 mm to 42.132 mm, matched like the other seven, on the first of seven neighbour slides. The preview ran without `--save`; the saved rerun in `/var/tmp/kelvin040-bus/saved-h1` on c-2 confirms it: ok, applied and persisted, revision 1, 847 segments added and 33 removed, and the debug trace shows the short signal at 4,182,727 nm missing before the first of seven neighbour slides and 0 after it. The saved board is archived at `~/finish/saved-h1-vme-wren.tar.gz` on c-2. `~/finish/prior-spread-040.tar.gz` keeps the experimental sources.

### What a local repair can still do

On c-3, `/var/tmp/kelvin-040-rx-repair/{report,repairs.txt,copper,finish}` gives a manual OpenRX route with all 136 connections and zero KiCad errors after refill. All 97 drills avoided 491 pad shapes. It kept the 86 footprints and the project rules. The last MISO repair needed a change to TXEN24, VR_PA, RFO_HP_LF and CTRL2. Two 0.09 mm tracks run between OSC1.4 and U6.1 at x = 110.035 and 110.215 mm. The 0.45 mm opening just fits both tracks and three 0.09 mm spaces. This proves a route exists. It does not establish radio performance or manufacturing margins.

On c-3, `/var/tmp/kelvin-040-duo/REPORT.md` reproduces two manual repairs. KiCad 10.0.8 refilled the copper and reported zero errors and zero gaps on both. Neo started with one gap. Eight 1 mm tracks from an existing VBUS via to a new 0.46/0.20 mm via at (173.8, 149) mm reached the back fill through In3. Ocellus started with two gaps. Moving the 1V0_ETH via, sharing space between the X1 and X2 exits and diverting 3V3 to In3 made room for both. The narrow 0.10 mm ETH_5V section still needs a current check. Neither board needed a hole through a surface pad. The scripts show that those gaps are solvable. The automatic router still needs to find them.

On c-3, `/var/tmp/kelvin-040-sisu/REPORT`, `micro.py`, `out2.py`, `cut.py` and `j.rpt` cover Sisu. Short holes between nearby layers and a change to the U7.66 exit let RF and I2S connect. A separate route closed MODEM_USB_N with nine extra holes. KiCad found zero errors and five remaining gaps on this edited copy. Three USB pairs have no path with fixed copper, outer layers and through holes inside the rectangle x = 15 to 75, y = 60 to 105 mm. Paths outside that region remain possible. One gap has a stronger bound. The LS1.1 front contact is a solid 1.00 mm radius disc inside the LS1.2 ring of inner radius 1.20 mm. Without drilling into LS1.1, even a 0.10 mm hole needs its centre at least 1.05 mm away. The 0.20 mm clearance to the ring requires at most 0.95 mm. A larger hole needs more room. No front track can cross the ring.

### Integrated retry at a5a8bc2dc0

On c-2, `bin/spine` retries signals whose contacts had no path. It lets the outer copper of a via reach the same signal's pad. The drill still stays outside. A connection to a filled area may be open because the area changed, so this retry excludes those signals. No new errors, split groups or lost locked copper on any of the twelve boards. In `runs/spine-rare` Koppar went from 168/171 to 171/171, Radian from 493/496 to 496/496, Apple stayed at 200/200 and Falera at 235/235. OpenRX kept 130/136 and Ocellus 658/661. In `runs/spine-mid` Sisu rose from 370/396 to 388/396 and Neo retained 398/400. Sisu had four width warnings and twelve tracks off the centres of holes. The other seven had no new warnings. In `runs/spine-core` CM5, Stickhub, Pic and qa25101 closed 208, 128, 86 and 89, with 77.14% and 71.17% together on the two with pairs. CM5, Stickhub and Pic reproduced the starting copper. Wall times were 235, 32, 7 and 2 s with concurrent checks. Recheck speed in isolation.

On the same box, `runs/spine-cores` ran Apple, Koppar and Radian at 1, 4 and 16 cores. The nine results had zero errors added, gaps or lost locked copper. Each board gave identical copper at all three counts. The SHA-256 prefixes are cea120d82, da4cae612 and d5816e7c6 respectively.

### A limit on Zynq

Zynq has eight layers, 1,243 connections to make, no retained tracks or vias, and an uncapped second count of 1,243. On c-4 run `TRY=1 python3 zcuts.py cross-mild settle-default` in `~/finish`. The script reads the stripped router input and the recorded gaps. It finds 40 round front-only contacts at 31 sites on 27 distinct signals. Each sits under a chip pad of a different signal, with the centres coincident. The chip pad has radius 0.17 mm and a 0.05 mm expansion of the opening in the insulating coating. Its 0.22 mm opening covers the entire 0.17 or 0.20 mm target. No existing filled area serves those signals. Each signal has a gap on both checked layouts.

New copper touching even the rim of any target must enter the other signal's opening. The design allows the two pins of the connecting part to meet. That permission does not extend to a new track and the chip above it. The project also excludes individual old findings, which do not transfer to new copper. No project rules, exclusions or identifiers were changed. On a copy I placed 40 separate tracks ending 0.004 mm inside the rim. KiCad reported 40 new solder mask bridges, one for each new track identifier. See `z-tie/covered/{covered.json,b.kicad_pcb,report.json}`. On NT2045, moving the start of a 0.1493 mm track from the centre out to 0.240, 0.255, 0.263 and 0.271 mm gave the same error every time. See `rim.py` and `logs/rim`.

At least 27 connections stay open with fixed contacts, ordinary new routing copper and no new errors. At most 1,216 of 1,243, or 97.83%, can close. The 98% target permits 24 gaps. This accounts for only 27 of the 446 left in the zero-new-error experiment `runs/stack-base`. That run took 915 s and had no split groups. Assigning the overlapping chip pad to the other signal cut the number of unreachable groups from 54 to 34 but produced 15 solder mask findings on the first draft in `runs/stack-map`.

## Time and memory

`aa4c14c1b8` limits the search to the eight jobs in each batch. Obstacle work still uses up to sixteen cores. On vme this removes 6,430,654,464 bytes from the upper bound for 50,239,488 cells. The 11-style experiment fits under 16 GiB. A trial with the cheaper search loop visited the same 356,159,831 positions in the first pass and repeated the 226-gap copper c8a3698eeb. On c-1, `runs/stride-control` repeated the earlier copper on cm5, pic, qa8909 and stickhub with zero gaps, new errors or split groups in 192, 4, 104 and 20 seconds.

On c-4, `4149fef88a` allows the location cache to use net identity for the comparison of two NetName values. All 368 Zynq conditions then qualified. The first search started after 81.74 s against 263.39 s in `runs/{cached-all,prof-all}`. The same 583 jobs remained at the first accepted result. All ten source checks passed. A debug test build ran out of space. Moving the interrupted files to scratch and testing under the performance profile gave 54 passed, 2 ignored and 0 failed across route_field_tests, route_command_tests, pns_basics and route_run_tests. See `logs/test-stride`.

Zynq's reported extra length error in `runs/prof-solo` and `runs/prof-all` was already on the input. KiCad stops after 199 length reports. On scratch copies, `~/finish/timingProof.py` checks five partitions of the 246 length rules, retaining the other checks. It compares rule and item identifiers. U1 G5 to NT2039.1 already measured 63.57 ps against 405.30 ps. The input has 362 reports. The base, solo and all trials had 362, 361 and 359, with zero added. Keep the original arena verdicts. No score or saved project changed.

## Repeating the arena

On c-2, `runs/area-core` used `bin/area` (SHA-256 starts ebb1e5b803), four cores, 1,200 seconds, and the old judge. 18 finished cleanly before the thor result. qa8909 never ran. Kelvin asked for a voltage decision and the arena added the text after the net name to its answer. Only the test runner needs the fix. It still gives the same project-rules answer as before. The app and CLI still require the user's decision. The new `bin/judge2` (520d2b89ed) on the same machine and same prepared input 47a698317 brought all 296 opens to zero in 101.2 seconds. No warnings, errors, broken groups or locked copper lost. The c-1 preparation 94b4011dd differed in 814 UUID lines only. Removing UUIDs for comparison gave the same bytes, SHA-256 prefix 3f60a6e4bacc. Both runs gave the same copper f4b052d51f. The 1-core pic and stickhub copies also matched their 4-core hashes. Ten source checks passed.

On c-2, `runs/area-open` finished all 12 controls on two cores with a 900 second limit. No new errors, broken groups or lost locked copper. See [historical controls](040-finish-comparison.md), [54 earlier open connections](040-finish-open.md) and [pair geometry](040-finish-pair-bound.md). The other eight are in `runs/area-rare`. Both `bin/base` and `bin/area` left 26 opens on Sisu, SHA-256 prefix 999e8b943d. An older run had 18. The seven others had 16 on Apple, three each on Koppar, Neo, Ocellus and Radian, nine on OpenRX, and 557 at the 900 second limit on Zynq. No new errors or broken groups on any. See [local exits](040-finish-obstructions.md).

In `runs/gap-control`, pic, stickhub and cm5 finished with the same hashes as before at 4.1, 22.2 and 262.5 seconds wall, 5.7, 28.9 and 397.6 CPU seconds. In `runs/gap-open`, Falera finished, Koppar and Ocellus each had three gaps and Neo had two, one fewer. Zero new errors or broken groups on all seven. On c-4 the [fresh rail search](040-finish-open.md) closed one of three on Radian in one command. I independently repeated the second-command control on c-2 under `again/gap`. It closed two on Radian and Neo, three on Apple, one on OpenRX, none on Koppar and Ocellus. No new errors. Sisu closed one but the command timed out.

### Where the open boards get stuck

The 557 actual gaps on Zynq cover 470 signals. On c-4, see `~/finish/zynq/{count.py,edges.py,edges.csv,report.md}`. Of the 316 marked as out of time, all were excluded before the search. The rules limit differences in length for 120, differences in travel time for 164, the number of holes for 30 and the overall length for two. A further 188 have failed jobs only, 50 have both failed and skipped copper areas, and three have only a skipped area. The engine's 617 unfinished jobs count a different thing. A single KiCad report stops at 499. The arena's second count agreed at 557 and at 465 for the earlier `7a875c475b-open-a` on identical inputs. Of the 92 extra gaps, 74 belong to the default class. The time limit alone cannot explain the 316 exclusions.

On U1, one diagonal 0.09 mm track from AF8 to a 0.4 mm via passed clearance but exceeded the 0.15 mm length difference by matching a 0.7071 mm exit to an empty one. Giving AF7 the same exit removed the error. The two vias stop short of their destinations. Of the 238 gaps with at least one failed job, 134 touch parts that join differently named signals. Some of these parts have surface contacts on an inner layer. Test the layer at each end.

On OpenRX, a front trace can fit the 0.27 mm channel west of U7.6 at exactly 0.09 mm width with the same clearance on either side. See c-3 `~/finish/openrx/report.md`. Both RXEN24 connections and CTRL2 passed KiCad on the input without a layer change. Adding RXEN24 and repairing the ground and supply on the judged copy left six of nine gaps and zero errors. With the other tracks fixed, four of the remaining contacts cannot reach a through hole even inside the pad. The fifth needs drilling in a pad or moving copper. This bounds only that fixed layout.

On c-2, `runs/trapped` left 0, 0, 2 and 8 open on Koppar, Radian, Ocellus and Sisu respectively with zero new errors or splits. The trial lets a via's outer copper touch the same signal's surface pad while keeping the hole off the pad. It retries a trapped signal with a smaller hole. The follow-up `runs/exits-small` uses the narrowest pad as a lower bound when narrowing the entrance. Koppar and Radian both closed, OpenRX had eight gaps and Ocellus three. No new errors or broken pad groups. These runs do not establish a safe change for all boards.

### Spare pins on Apple

On c-2, `~/finish/free-escape/REPORT.md` and `single.py` show 16 simultaneous local exits, including 13 through a free contact. All passed KiCad on the stripped input. These exits alone close only two gaps. A name like NC is insufficient. The pad must match KiCad's free pin type and the unused net naming convention.

In `runs/borrow` a trial treats free pins as obstacles while building the grid. A launch can go through the centre of one explicitly free neighbour before joining the grid. This left two of 200 connections open in 49 seconds, with no new errors, warnings or broken groups. Extra 45 degree launch directions in `runs/star` left one gap at U2 pad B4 on TDI after 53 s. Longer launches in `runs/depth` and a penalty for using a free pin in `runs/cost` also left one gap, this time at U2 pad C3 on ORA0. The trials used two cores, a 900 s limit, and no board names or saved solution geometry. Check the last conflict and the guard on a board where a spare pin already touches copper.

### Dense board trials

The [slot trial](040-finish-slots.md) left both RXEN24 gaps on OpenRX. Trace candidate generation before repeating it. On c-4 the three rules containing `A.NetName != B.NetName` disabled reuse of all 368 clearance conditions on Zynq. Both operands resolve to integer net codes. The cache key already compares the two codes. Recognising the comparison reduced the first search setup on 579 nets from 263.39 to 81.74 seconds on four cores (`prof-all`, `cached-all`). The first check still finds the same wrong widths on layers two and five. The layer-wide minimum differs from the one at the first pad.

On c-1, charging more for layers with wide pair spacing proposed 143 of 144 on Thor. Measured together before the full run, 79.38%, versus the earlier 73.98%. Of the seven under 3 mm, only 30.6% on average ran together. This measures the proposal from `logs/close-cost`, not the board. The lower charge on vme proposed 28 of 42 at 46.00% in `logs/close-vme`. The thresholds from the human board are used only for judging. See `pairs2.py`.

## Hand routing

`board.route_ribbon` already takes the path. On c-1, `python3 ~/finish/ribbon.py base` makes two eight-pad connectors. The path in mm goes through (41,50), (57,34), (78,34) and (94,50), changing layers on the first and last points. Both the CLI and MCP saved 198 segments, eight tracks on each side and 16 vias. KiCad 10.0.8 found 8, 0, 8, 0 opens on the starting, routed, undone and CLI copies, with no errors or warnings. One MCP undo removed all 214 items. Saving the intentionally open copy required accepting the reported eight opens. KiCad 11 RC1 checked the routed copy with zero errors and no opens. Inspected `~/finish/snaps/ribbon-base.png`, the app's route-ribbon-via scene at 1440 by 900 in light mode. The readout shows eight traces. The scene shows the first bank at a small scale. It does not exercise the whole gesture.

I then replayed the whole gesture through Rune input on the running Linux app. Marquee the eight pads, X, V at the first bend, click through the guide points, V at the last bend, F to finish on the other connector. End instead stops at the cursor and left the far end unconnected. Escape leaves the tool. Save wrote 198 tracks and 16 vias, 0 errors, 0 opens. A second replay followed by one Undo and Save returned to 0 tracks, 0 vias, 0 errors and 8 opens. Inspected `~/finish/snaps/lane-drag.png`, `lane-done.png` (End), `lane-f.png`, `lane-keep.png` and `lane-undo.png`. The red and blue runs switch layers at both banks and all eight land on the right pads. The dark and light 1440 by 900 captures use the project next to each saved file. The scripts with suffix `-input.json` are in the same folder. No second routing tool.

KiCad 11 on c-1 uses the official Ubuntu 24.04 package `11.0.0~rc1~ubuntu24.04.1` with the four matching wx packages, all compared with the PPA package SHA-256 values. From a scratch folder with copied input, set `KICAD_CLI=$HOME/finish/oracle11/run-k11` and call `timeout 60 "$KICAD_CLI"`. The container mounts only that folder, uses temporary settings, and runs with no network. The normal box wrapper remains KiCad 10.

## Pin swaps

The [pin checks](040-finish-pins.md) cover a stock STM32 symbol, a valid two-file change, undo and five refused changes including the missing fill. KiCad 10 found no board error and no open connection on each input and output. The small fixture still has its original 12 schematic errors.

## Ground vias along a trace

[Fence checks](040-finish-fence.md) list the live edit runs, native area layouts, generator membership, collisions and retained manual vias. I checked the 400 reports and repeated the bent trace through the integrated CLI and MCP on c-2. Run `~/finish/fenceproof.py` from its scratch area. At a 2 mm spacing and a 1 mm offset, 26 of 27 places fitted. The crossing V at (16.330033, 8) mm blocked the only larger gap. Moving V left 0.8 mm added one via. Undo restored the 26, and undoing placement removed the recipe and all vias. All ten KiCad checks returned 0 errors and 0 opens. Version 10 retains a board property with ordinary vias. Version 11 also keeps a native area. KiCad 10 refuses a native 11 generator on a 10 board.

I inspected the Linux app at 1220 by 760 in light and dark modes on c-2. See `~/finish/snaps/{arc-view,arc-proposal,arc-accept,arc-undo,accepted,rejected,undo2}.png` with their input scripts and accessibility trees. The app used Show all, Run, then Accept, Reject or Accept and Undo, then Save. The last three files saved 26, 0 and 0 vias and 1, 0 and 0 recipes, with zero KiCad 10 errors or opens in all three. I fixed the missing obstruction name in the preview and result, and a stale count and overlay after undo. A further replay in `undo3.png` also retired the stale Undo notice. Its saved board matched undo2 byte for byte and again had zero errors and opens. All ten source checks passed. The earlier preview cropped the board until Show all. Manual regeneration inside KiCad's GUI and full custom rule parity remain unverified.

The integrated stitching filter passed seven engine and two AX tests. The release test of via sizes on the three copied demos also passed. The app binary passed all 14 plugin tests including previews on old revisions. Logs on c-2 in `~/finish/logs/{tests-stitch,test-size040,tests-panel-real}`.

## Placement

[Placement evidence](040-finish-place.md) includes twelve app images on c-3. I inspected cut-dark-800x560, after-cut-1280x820 and probe040-dark-800x560. The readout showed 15 mm and the report fit in the smaller window. I found a separate problem in combined clearance. On c-3 two tracks 0.65 mm apart got 0.6 mm test contacts at the same distance along each one. Adding both to a scratch board gave one new clearance error. Keeping earlier choices in the trial board moved the second contact from x = 70 to x = 45 mm. Repeating the same case on c-1 removed that error and kept two existing track-width errors. With 0.2 mm tracks the board had zero errors and opens before and after adding both contacts. Reproduce with `~/finish/points.py` and `points2.py`, passing `~/target/debug/kelvin` as the sole argument. My rerun of `~/finish/place/mcp040.py` on the integrated debug binary passed the shuffled 24-part order on all three patterns, with 0 / 0 KiCad errors and opens before and after each, schematic placement and stretch. The arc, group and overflow cases made no edit. All five read-only probe cases left the files alone. The integrated app and CLI built again after splitting palette code. File lengths fell from 1,539 to 1,534 and from 1,291 to 1,287, and both previous limits fell with them. All ten source checks passed. No new permanent tests.

## Matching a memory bus

The [memory bus run](040-finish-bus.md) has the exact recipe and limits. Before `1f9d7a225e`, the short line on the constructed SRAM board stopped at 41.4155 mm. Moving the selected neighbours brought all eight lines to 43.7397 mm. KiCad 11 RC1 reported seven length errors on the input, one with the old matcher, zero with the new matcher. KiCad 10 and 11 both found zero opens and no new errors. Both locked segments survived. One undo restored all 25 segments, redo all 501. One and 16 cores gave the same geometry. On H1 the real connector group now matches 8/8 at 42.132 mm. The helper ran ten source checks. The integrated build still needs to run.

## Checking fast signals

The [30 cases](040-finish-faults.md) were frozen in `8f9f85649c` before detector changes. The first run on c-3 and independent repeat on c-1 used 60 KiCad 10 boards with saved ground fills, no errors or opens and 210 missing library warnings. The 24 KiCad 11 checks give nine different answers from what the automatic warnings must report. A nearby ground connection cannot remove a hole in a ground area. RC1 also counts a whole wire as a branch if its ends are unresolved. The score keeps these questions separate. The detector and editor are in progress.

### Results on 26 December, 23:46 UTC

The [automatic results](040-finish-signals.md) and [rule comparison](040-finish-faults.md) meet the frozen signal test together. On c-1, `bin/signals` at the source of efb1931e01 passed the two parts through the same command. Three gap cases have one extra warning each. The CLI measured all 24 explicit rule cases even with an empty automatic selection and matched another 15 valid rule variations in `exam/native-more`. No new permanent tests. All ten source checks passed. The [editor](040-finish-signal-ui.md) passed 28 pointer checks on the automatic results. I inspected `pick-1440x900-dark.png` and `toggle-960x640-light.png` on c-2. The background snapshot omits the board rules. Prove and repair that before closing this row.

On c-4, `python3 ~/finish/z-recovered/count.py` recounts three saved Zynq results. The 446 openings in `stack-base` include 164 from limits on signal arrival times, 120 from mismatch within pairs, 30 from limits on holes and two from length. Of the remaining 130, 27 are the trapped contacts measured above. In `z-link`, connectivity removed 37 of the 60 proposed pairs and the first rule check removed another ten. The full check reported 70 gap warnings. One pair closed, with 447 total gaps. In `z-plus`, 107 became 29, the full check reported 166 warnings and two pairs closed with 530 gaps. No new errors on these three runs. Work on the geometry without relaxing these checks. The two left-over partial compiler files and an old compiler cache in our scratch were removed, freeing 3.9 GiB on the root disk. The current cache and all boards remain in place.

In [21 pad-exit runs](040-finish-exits.md) no change met the no-regression bar. Verify the hole at TP2 independently. In the [Thor analysis](040-finish-thor.md), 10.13 percentage points of the lost 20.62 in the proposal are within 1 mm of pad centres. Two shorter exits gained 1.19 points in isolation. Check those with real geometry and whole-board checks.

### Pairs before memory lines

On c-1 `runs/storm` left 127 actual open connections in 1,210 s wall time, 2,112 CPU s, peak 5,302 MB, copper b2e8aa8827. There were eight new width warnings, no new errors and no split groups. This is an experiment. To compare runs, use `cd ~/finish && python3 classV.py braid-attached door storm`. Rebuild from `storm-src.tgz` over efb1931e01 with its timed mesh changes on c-1. The original program is `bin/storm.zst`. Use `PAIR=1 LPAIRS=1 ATTACH=1 EARLY=1 NEAR=1 BIAS=1000 DENSE=100000 INSET=100 PORTS=1 ALLPORTS=1 WIDE=1` with the four-core judge at 1,200 s.

| Trial | Length limit | Paired | Signal with filled copper | Other | All | Side by side |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| braid-attached | 46 | 46 | 29 | 16 | 137 | 32.54% |
| door | 46 | 43 | 70 | 130 | 289 | 36.55% |
| storm | 29 | 42 | 31 | 25 | 127 | 36.58% |

The paired exits left room for 52 of 59 memory signals to meet their limits. The first full check then rejected 12 of 35 proposed pair sections. In `runs/proof` the separate gap check ran before the memory search. Fourteen distinct pairs had a spacing or length finding then, including two RS485 signals with parallel sections 1.345 mm apart where the rule sets a 1 mm maximum gap. This can change the shape of later routes. Just 42 of the 59 memory signals survived that order. No acceptance rule has been relaxed.

### Integration through 254d750b78

The [Signal panel](040-finish-signal-ui.md) omitted the KiCad rule on case 19 before the fix. The board snapshot now includes the rule file. A rule error still appears in red after unchecking the last signal on case 01. The automatic warnings appear in amber. I inspected the three final 1120 by 720 filter and selection images. Tab and Enter toggled the filtered net. The engine and editor share a typed result. This removed a second parse, and the panel uses the board's display units. All ten source checks passed after initially flagging formatting, raw names and the query boundary. Repeat the 60-board command exam on the combined build.

The [drill check](040-finish-drills.md) found one overlap on the starting OpenRX copper. With 3a6a06305e, zero overlaps and no change to the 130 of 136 joined connections. Minimum distance to any pad was 0.073698 mm. Independent KiCad refill found zero errors on OpenRX and Falera. Falera retained all 235 connections, identical copper and times of 70.48 and 69.70 s.

On Zynq [192 of 236 gap findings](040-finish-zgap.md) involved a short segment twice the width of the trace. That is the top of a turn inserted to equalize lengths. Removing the flat part and restricting pad exits cut the first draft to 0 and 5 gap warnings, but the larger draft also had 106 more clearance findings. Test both changes with the real maximum gap before keeping either.

### What the paired trials cost

Read the actual open list in the record. The summary line for Thor counts three pairs with a gap. Across the whole board the independent check found **13 open connections** in `runs/proof-t` on c-1, 73.92% together, 1,171 s, 6e431c0e0d, zero new errors or split groups. The [breakdown by link](040-finish-thor-loss.md) shows 1,238 mm apart on eleven incompletely planned pairs. Saving all 190 proposed sections would not by itself pass the test. The [VME timing analysis](040-finish-vme-bound.md) verified all 46 pad identifiers on the 23 paths at risk. It excludes two full trips to the bottom and back on six short legs. It leaves other paths available.

## Measurements on 27 December

On c-1 `runs/pad-trial/thor/record.json` reports 142 of 144 pairs complete and 80.05% side by side. The board has eight open connections, including C2_CLK on both sides, the positive side of DP2.TX3_C and five other signals. At 1,202 s wall and 1,922 CPU s, hash 782df3c76e, the check found four new width warnings and one dangling track. No new errors, split groups, lost shapes or missing locked copper. The [clock probe](040-finish-thor-clock.md) proved both clock gaps avoidable on a copy. The [short offset](040-finish-offset.md) is in 4faaeba94c. The remaining choices are still experiments.

On c-1 compare `cd ~/finish && python3 classV.py storm after`. Moving the spacing check after length tuning in `runs/after/vme` left 130 actual gaps. Of those, 29 had length rules, 43 were paired, 32 shared a filled area and 26 were other signals. The run took 1,214 s wall, 1,928 CPU s and 5,224 MB peak, with 12 extra width warnings, no new errors or lost copper, and 17 of 42 pairs closed at 36.58% together. In [the chip contact check](040-finish-vme-fill.md), 43 of the 56 ordinary and filled-area gaps on `storm` touch just 38 contacts. The alternative with more room there opened more memory and paired signals.

The private `logs/{retime-v,pocket-v}` on c-1 both retained 53 of the 59 memory signals. A second pass with a lower price per hole joined DQ16 after the initial 52. A smaller search area with 0.05 mm spacing reduced this run from 246 s to 201 s. DQ8, DQ0, BG0, A6, A8 and A11 still failed this stage. The effect on the whole board is under test. `logs/clock-t` projected 89.13% from 143 proposed pairs with two new 0.1 mm clock traces. This includes incomplete proposals. Only the saved copper counts.

### Power contacts and timing controls

In [the Neo check](040-finish-neck.md), bc0e711b4d joined +5V without thinning its 1 mm track or adding a hole. The independent replay of just those four tracks left only VBUS open. On the already routed copy the command limited to +5V still failed. The whole board and the command scoped to one net take different paths. Recheck both.

[Six Zynq trials](040-finish-ztune.md) on c-4 used four cores and 900 s. In `constrained-link`, five of seven completed Free IO pairs exceeded the 0.15 mm difference from pad to pad even with the sums of the straight segments equal within 1 nm. One pair differed by 0.240644 mm. A turn can be bypassed when its arms nearly touch or land in the same pad. The check has to follow the connected path including layer changes.

## Power areas and control boards, 27 December

On `040-finish`, `42146df09d` includes the [Neo bridge](040-finish-islands.md) and [OpenRX repair](040-finish-local-power.md). Independent KiCad 10.0.8 refill and the arena found no new errors, broken joins, lost locked items, lost shapes or holes in pads on those tests.

- C-2 Neo reached 400/400 in 531.65 s, copper 6271787e0a98, up from 399/400. Six 1 mm tracks and a 0.46 mm via with a 0.20 mm hole connect VBUS. All previous tracks stayed. PIC 86, Stickhub 128, CM5 208 and Koppar 171 all finished. This change can connect two groups using a via in the first, one bridge per pass. This checks connectivity and spacing. It does not establish current capacity.
- C-3 `/tmp/lp040/third/openrx` reached 133/136 in 287.72 s, 44.90 s longer than its control. Three power gaps closed. Same 92 warnings. All 90 holes clear the pads. Falera 235/235 and four smaller controls kept their copper. `/tmp/rxs` repeated 133/136 at 260.87 s with hash 45733c98aa. [492 trials](040-finish-rx-signal.md) established why removing any single obstacle cannot free NSS_A. Only removing a three-layer SCK via gave either enable signal an exit. KiCad then found two SCK gaps. This limits one move on that result, not all routing orders.
- C-1 `~/finish/c2clock/saved-{base,fresh,explicit,anchors}` checks [two clock connections](040-finish-thor-clock.md) on a saved Thor with 13 openings. Kelvin added two 1.379 mm tracks at 0.1 mm, leaving 11 gaps without new errors. Asking for a 5 mm minimum still leaves all 13. The direct track statistic excludes these short tracks.
- The [shared contact regression](040-finish-offset.md) from `4faaeba94c` changed Stickhub from 71.17% together to 41.61%. C-1 `runs/{solo-stick,offset-stick}` changed only the exit setting on `bin/squeeze`. `09ad22b21c` keeps shared contacts centred. `runs/anchors` restored 128/128 and 71.17% with the original a463dbb64c in 19 s. CM5 finished 208/208 and 77.14% in 225 s (78bef153c9). No new errors or broken joins. This build excluded the unfinished dense routing experiment.

C-1 `bin/fresh` passed all ten source checks. In `~/finish/exam/score-fresh` the signal check found all 30 faults, with one extra report on each of 01 through 03 and none on 30 clean controls. All 24 native comparisons agreed with KiCad 11 RC1. Another 15 matched type, severity and message. In `~/finish/bus/check-fresh`, one and sixteen cores gave the same [bus](040-finish-bus.md). The agent command changed 25 tracks to 501, undo restored 25 and redo restored 501, with both locks. KiCad 10 counted no gaps and 12 missing library warnings. RC1 went from seven length errors to none. Tightening the rule for the audit measured all eight paths at 43.7397 mm. The [VME pair probe](040-finish-vme-pair-rules.md) reproduced ten violations and cleared four on a copy. Full routing is the outstanding check.

## Thor, 144 closed pairs, 27 December

On c-1 `~/finish/runs/steep-full-t/thor`, KiCad 10.0.8 and the second count both found one remaining connection, U56.22 on /Recovery USB/USBC2_ADDR. No new errors, broken joins, lost locks or lost shapes. Twenty new connection_width warnings. All 144 pairs connect, averaging 85.5476%. `proof-t` had 13 gaps at 73.92%. The starting router had two gaps at 14.24%. The actual input has 2,946 open edges. The separate arena percentage uses the capped list.

The hash starts 78bd055574. The router completed in 767.76 s wall, 1,192.41 CPU s, 2,394 MB peak, without reaching the limit. A compiler used separate cores near the end, so repeat for timing. This is an experiment. In `~/wt/kelvin` export `KELVIN_ARENA=$HOME/arena` and run `PAIR=1 LPAIRS=1 EARLY=1 NEAR=1 BIAS=1000 DENSE=100000 INSET=100 PORTS=1 ALLPORTS=1 WIDE=1 PRUNE=1 DIRECT=1 SMOOTH=1 JOIN=2500000 NOBACK=1 ORDINARY=1 TURN=1 REALPITCH=1 KEEPGRID=1 NODES=1 FOLD=0.5 ~/finish/bin/judge2 router-arena --set core --board thor --limit 1200 --cores 4 --jobs 1 --no-pictures --kelvin ~/finish/bin/fold --out ~/finish/runs/replay-steep`. Source in `~/finish/fold-src.tgz`. After the initial check 192 sections remained. Replanning took out nine sections that blocked other contacts, so the final single paths cost paired length. See [the exit experiment](040-finish-thor-access.md) and [the 12 surface pairs](040-finish-direct.md). The latter passed 3,456 geometry cases. These were isolated cases, without adjacent copper or fills.

On c-4 `8e51ad3d30` retried incomplete branches after removing tracks that collide. [Ocellus](040-finish-ocellus.md) reached 659/661 from 658. The manual trial reached 661/661. The automatic result is 08a7d62be0, 347 vias, 118.69 s, 58.24% together, zero new findings or lost joins. Five controls kept the copper of the earlier base used for the comparison. Repeat on the combined branch with the new Neo and OpenRX repairs.

## Short exits and paired bends, 27 December

On c-3, e44fd0942d moved four nearby signals to reach NSS_A. The [OpenRX run](040-finish-pockets.md) at 900 s and two cores improved 133 to 134 of 136 in 257.73 s, cc9d4864b6. All 92 drills clear 491 pad shapes, the closest by 4.271 µm. The independent KiCad refill retained all 92 warnings and reported no errors. Falera, PIC, sonde and mixer kept identical copper. On 040-finish bc2f0681f9 this step runs before the ground check. Repeat it in that order. The two enable signals still need automatic routes.

On c-4 the automatic Ocellus trial moved a new hole to (70.025, 40.20) mm, then another to (67.325, 37.15). The first joined 660/661 in 116.75 s, 3fafd55918. The second joined 661/661 in 37.92 s, c4ad8edcc2. KiCad's refill found no errors or gaps. All 348 drills cleared all 1,073 pad shapes. All 21 pairs connect at 58.24%. Repeat on the combined branch after preserving the last checked pad groups.

On c-1 the [hand check at U56.22](040-finish-thor-last.md) closed the last Thor gap. Three courtyard errors already existed and remained. Ten of the 20 added width warnings came from two nearby power holes. The current combined search starts at c2cc3388fa. In `~/finish` the isolated pair checks use `python3 pairs2.py runs/base/thor logs/landing-crease-t runs/gauge/thor`. The probe kept 193 sections and rejected none in the early spacing check. Its 92.20% estimate includes incomplete routes and omits competing unpaired wires. It is not a board score. Five of seven proposed short layer changes survived the first geometry check. Archive `landing-src.tgz`, command environment `PAIRSONLY=1 DETAIL=1 LAND=1 PINCH=1 FOLD=0.5`, CLI `bin/landing pcb autoroute board.kicad_pcb --max-seconds 1200 --check full --json` on a copy of the arena router input.

On c-2 the 199 length reports from the stripped Zynq board mask 163 other nets with length failures. H16 has just one pad and a minimum delay of 225 ps. With 162 of the hidden nets restored on a copy, restoring PS_QSPI_CS0_B exposed H16 as the only new length report. This limits what the unmodified judge can show, even with legitimate copper. It says nothing about how many other routes fit.

## 27 December, 01:55 UTC. Distinguish the first usable route from the saved result

On c-4 the repair in `db90badfd2` moved two holes to let the last three signals out of the chip on Ocellus. The automatic route closed 661 of 661 connections. KiCad's refill found zero errors and zero gaps. The independent check compared 348 holes with 1,073 contacts and found zero overlaps. See [Ocellus](040-finish-ocellus.md) for the controls. I merged that work in `869e8f5c9d`. A rerun with all the other work is still due.

On c-1 the arena used four cores and a 1,200 second limit. See `~/finish/runs/<name>/<board>/{record.json,router/log.txt,judged}`. KiCad and the second count agree on both runs. Neither introduced an error or broke a join.

| Trial | Gaps | Pairs complete | Length together | New warnings | Seconds wall / CPU | Peak MB | Copper |
| --- | ---: | ---: | ---: | --- | --- | ---: | --- |
| bed-full-v, VME | 199 of 4,651 | 16 of 42 | 26.07% | 4 thin connections and 2 unused holes | 1,210.69 / 2,187.08 | 4,939 | c511f11f19 |
| fitted-full-t, Thor | 1 of 2,946 | 144 of 144 | 85.28% | 8 thin connections | 746.89 / 1,021.15 | 2,327 | d264c02bda |

VME ran out of time. `python3 classV.py bed-full-v` counted 37 gaps on signals with length rules, 46 on pairs, 46 on copper areas and 70 elsewhere. The final board-check loop kept blaming one fault for 16 rounds. [Unused exits](040-finish-vme-loose.md) explains both unused holes and a KiCad control with the same 199 gaps. Thor again missed U56 pad 22. The paired proposal at 92% included paths that failed later checks. The final number is 85.28%.

The timed part of `logs/deflect-v` on c-1 kept 54 of 59 signals in 174 s. The trial used 0.4 mm pads around 0.2 mm holes to find 32 places worth saving for other wires. This measures just the length stage. The router still has to finish those wires and pass the fill check.

## 27 December, 02:18 UTC. Integration and new measurements

On `040-finish`, `557f23f1d9` integrates the [Zynq repair](040-finish-limited.md) with the current pair code. It requires a newly connected pad pair and no broken groups before keeping the improvement. `b6cf903e4a` includes [the OpenRX trial](040-finish-enables.md) and [evidence of cuts to power areas on VME](040-finish-vme-splits.md). On c-2, `CARGO_TARGET_DIR=/dev/shm/limited/target cargo build --profile perf -p kelvin-cli -p kelvin-app --bin kelvin` built `~/finish/bin/link` with SHA-256 prefix e00a8c9085. All 10 source checks passed. The existing dependencies nom 3.2.1 and quick-xml 0.22.0 produced future incompatibility warnings.

The c-2 comparison uses `KELVIN_ARENA=$HOME/arena ~/finish/bin/judge2 router-arena --set open --board zynq7035-hardware,ocellus,openrx,neo-81 --limit 900 --cores 2 --jobs 4 --no-pictures --kelvin ~/finish/bin/link --out ~/finish/runs/link-test2`. A separate `link-z4` uses four cores on Zynq. The earlier 446-gap result used four cores. The 465 to 463 improvement used two. The current results must be compared within each core count.

Ocellus regressed to 660/661 on this combination. KiCad found one gap on ETH1_ENSW between R208 pin 2 and U203 pin 25, no new errors or warnings and no split joins. The two-core run took 139.29 s, 171.34 CPU s and 467 MB, with 57.87% together and copper 1cc7683b14. The isolated worker's 661 remains a real target.

On c-1 `runs/hold-full-v` found 145/4,651 gaps by both checks. Of those, 39 had length rules, 41 belonged to pairs, 33 shared a copper area and 32 were other signals. 21 of 42 pairs closed with 46.147% together, versus 16 and 26.07% before the early rule check. The run took 1,208.66 s wall, 1,991.80 CPU, 4,625 MB. It reached the 1,200 s limit with six new width warnings, two unused holes, zero new errors, zero splits and no lost shapes or locked copper. Copper b3dadad3a6d. Rebuild from the private `hold-src.tgz` on c-1, use `HOLES=1 LOSSES=1 EARLYCHECK=1 FOLD=0.5 NECK=1 LATER=1`. The first usable draft took 21 failed inspections. Two verified examples show that the hole that cuts a narrow copper area can be several millimetres from the disconnected pin. The next trial follows missing copper through the prior fill to find the responsible path. See [the pair losses](040-finish-vme-pairs.md) for the separate signal work.

## 27 December, 02:30 UTC. Combined public boards

These are the completed c-2 tests above on `b6cf903e4a`. The independent count and KiCad agreed. Across all five runs there were zero new KiCad errors, zero broken joins, zero missing shapes and zero lost locked items. A sliver is a very thin piece of copper. Both Zynq runs hit the time limit. Their judged board files compared byte for byte with `cmp`. Check the c-2 `~/finish/runs/link-{test2,z4}` directories for the records.

| Board | Cores | Open / initial | Added warnings | Wall s | CPU s | Peak MB | Copper hash prefix |
| --- | ---: | ---: | --- | ---: | ---: | ---: | --- |
| Neo | 2 | 0 / 400 | 0 | 540.40 | 778.80 | 872 | 6271787e0a |
| OpenRX | 2 | 1 / 136 | 0 | 283.80 | 302.45 | 414 | cb2a1f4671 |
| Ocellus | 2 | 1 / 661 | 0 | 139.29 | 171.34 | 467 | 1cc7683b14 |
| Zynq | 2 | 463 / 1,243 | 1 sliver | 923.76 | 1,457.39 | 932 | 614accbad6 |
| Zynq | 4 | 463 / 1,243 | 1 sliver | 914.66 | 2,072.62 | 998 | 614accbad6 |

The [Ocellus inspection](040-finish-ocellus-delta.md) in `9f7c8d7a40` found two obstructions. On a copy, KiCad accepted a narrower 1.125 mm stretch of power trace with the signal restored. Widening that stretch again caused three clearance errors. An automatic retry still has to preserve the power rule.

On c-1 `runs/deflect-full-v` kept four more memory connections at the end of the length search than `hold-full-v` but saved a worse board at timeout. KiCad and the second count found 227 gaps, including 27 with length rules, 38 on pairs and 47 on signals with poured copper. The remaining 115 were ordinary connections. The result closed 21 pairs at 46.147% together. There were eight new width warnings, two unused holes, no new errors, no split joins and no missing shapes or locked copper. Time was 1,207.84 s wall and 1,920.38 CPU s, peak 4,881 MB. Copper eda5b4013d.

## 27 December, 02:47 UTC. The missing power connection

All four tests below used the same c-1 arena command, with four cores and 1,200 seconds. These are development builds on top of `869e8f5c9d`. The script and logs for each build are on c-1 under `~/finish`. The judge counted every connection again, including any that crossed copper fills, after a KiCad 10.0.8 refill. All four reached the time limit. There were zero new errors, broken joins, missing shapes or lost locked items.

| Run | Open | Joined pairs | Length together | New warnings | Wall s | CPU s | Peak MB | Copper |
| --- | ---: | ---: | ---: | --- | ---: | ---: | ---: | --- |
| gap-full-v | 144 / 4,651 | 21 / 42 | 46.147% | 9 narrow joins, 2 unused holes | 1,221.30 | 1,799.75 | 4,839 | 27342afddc |
| mate-full-v | 149 / 4,651 | 22 / 42 | 48.19% | 6 narrow joins | 1,218.33 | 1,786.87 | 5,197 | a7ed77a4ab |
| row-full-t | 1 / 2,946 | 144 / 144 | 45.193% | 2 narrow joins | 1,208.27 | 1,660.93 | 2,553 | c501c24201 |
| spare-full-t | 1 / 2,946 | 144 / 144 | 90.676% | 13 narrow joins | 1,201.02 | 1,569.41 | 2,156 | 2631f14097 |

On VME, `python3 classV.py gap-full-v` counted 51 ordinary gaps, 37 on pairs, 29 on copper areas and 27 with length rules. The corresponding counts on mate-full-v were 59, 40, 23 and 27. Neither beat the 127-gap run. The search across a severed fill identified the owners of 16 cuts. The pair exits still need the whole-board check.

Thor's spare-full-t protected short exits from crowded rows of pads, allowed the natural distance between holes at the ends of pairs, and omitted optional length tuning. It reached 176 paired sections with all 2,886 planned jobs complete at 560 s and 184 at 1,000 s. A third attempt ran out the clock. U56 pad 22 was connected. The only open connection was between two pieces of one B.Cu power fill, `/Power/USBPD2_HV`, UUID `2d3d1b86-0783-4a9b-81a5-e96cc550a370`. The plan does not include edges between fills. On this path the final repair also skipped boards saved by the mesh.

Copied the three project files from `runs/spare-full-t/thor/judged` to `bridges/spare`. Ran `../../bin/socket pcb autoroute judged.kicad_pcb --net /Power/USBPD2_HV --not-hv /Power/USBPD2_HV --max-seconds 120 --check full --json` under a 145 s timeout. This used the project's own rules. The command connected the pieces in 15.242 s with one hole and 8.089188 mm of wire. A fresh `timeout 75 "$KICAD_CLI" pcb drc --format json --refill-zones -o drc.json judged.kicad_pcb` counted zero gaps. The three pre-existing component courtyard overlaps had the same item IDs, and there were still 234 findings in total. This is a two-command proof only.

## 27 December, 02:54 UTC. Ocellus restored

On `040-finish`, `3288b90cd3` brings in `c623dbb4ec`. The planner now follows short pieces through a turn before counting how many wires would move. It can reduce the outside diameter of one unlocked via it made, retaining its drill and the required copper ring. The [automatic Ocellus check](040-finish-ocellus-delta.md) kept the 0.40 mm power trace. On c-4 `/tmp/occlusion040/{baseline,final}-open` records show 660 to 661 of 661 in 192.72 to 45.34 s, 178.39 to 54.34 CPU s. Both used two cores, 900 s. All 21 pairs stayed connected at 57.865% together. Final copper 48c2197868b, 467.51 MB peak. Falera finished 235/235, c7d4380cc33, in 97.33 s. Stickhub finished 128/128, a463dbb64cd, in 26.74 s. Their copper is unchanged. No new KiCad errors, warnings, lost previous joins, lost locked items or shapes across the three.

C-4 ran the arena judge from c-1 under `/tmp/040-freeroute/judge2`. The initial `/dev/shm/free040/open` results are invalid. Java on PATH is 25 but JAVA_HOME selected 21, so the jar refused to start. Repeated with `JAVA_HOME=/usr/lib/jvm/java-25-openjdk-amd64` in `/dev/shm/free040/fr25-open`, three jobs, two cores each and 900 s. Java processes started on the assigned cores. Results pending.

## 27 December, 03:02 UTC. Two unused clock exits

On `040-finish`, `963e98e279` assigns each chip exit to the section that uses it. The older code put every exit on the first section of a net. When another section failed, its exits could survive, leaving two holes with no connection to a second layer. On c-1 `python3 bclk.py cuts-full-v owner-full-v` shows the six old pieces and the two that should stay. Both runs kept the 1.76 mm top tracks joining pads. Only the older run kept the two remote holes and their two short tracks. This reproduces the [loose exits on VME](040-finish-vme-loose.md).

| VME, four cores, 1,200 s | Open | Length | Pair | Fill | Other | Added warnings | Wall / CPU s | MB | Copper |
| --- | ---: | ---: | ---: | ---: | ---: | --- | ---: | ---: | --- |
| cuts-full-v before | 137 | 39 | 41 | 29 | 28 | 6 narrow joins, 2 unused holes | 1,223.77 / 1,700.49 | 4,925 | 693f7de4b96 |
| owner-full-v after | 127 | 39 | 40 | 30 | 18 | 4 narrow joins | 1,220.10 / 1,722.82 | 4,510 | 368f5e33121 |

These c-1 development builds included the same experimental check for wires cutting a fill. Each stopped at the limit. Both completed 21/42 pairs, 46.147% together, and both checks agreed on the remaining connections out of 4,651. Reproduce with `HOLES=1 LOSSES=1 EARLYCHECK=1 FOLD=0.5 NECK=1 LATER=1 GAP=1 TOGETHER=1 NODROP=1` using the arena command above and `bin/stagger.zst` or `bin/shore.zst`. The saved boards have different search depths. The evidence attributes the two removed holes to this change. The different stopping points prevent attributing the ten other connections.

On Thor `touch-full-t` let a track end inside the copper of its own through via. It finished all 144 pairs at 91.842% together, c4dd5949750. KiCad and the independent count found two gaps in 2,946. Seven new narrow joins. On 144 pairs with measurable lengths the median, 90th percentile and largest difference were 0.566, 1.766 and 24.212 mm. The arena recorded 1,169.83 wall and 1,708.58 CPU s, 2,087 MB and a time limit. All three boards above had zero new errors, broken original joins, lost shapes or lost locked copper.

## 27 December, 03:19 UTC. All of Thor connected

The integrated branch `040-finish` includes `a19e198546` at `8c25db1a94`. [Sisu](040-finish-sisu.md) went from 388 to 394 of 396 on c-4 with the new end-of-route searches. Both two-core trials at 900 s saved copper `152d19facf35`. The independent refill counted zero errors, the same warnings and no new drill overlaps against 784 holes. Wall times were 895.34 s with a time limit and 872.63 s without, against 798.18 s. Three control boards kept identical copper on the worker build, which preceded the Ocellus fix. LS1 has no legal exit. MODEM_USB_P needs changes to other routes. The evidence is specific to this build.

On c-1, the development router charges for leaving the other wire behind as it chooses where to leave a pad. It also retries pairs rejected before the other wires were drawn. The judge and KiCad checked both boards with unchanged rules. There were no new errors, lost shapes, lost locked copper or broken original joins. The warnings were all narrow connections.

| Thor, 4 cores, 1,200 s | Open of 2,946 | Closed pairs | Together | Added warnings | Wall / CPU s | Peak MB | Copper |
| --- | ---: | ---: | ---: | ---: | --- | ---: | --- |
| fuse-full-t | 0 | 144 | 90.756% | 13 | 1,200.71 / 1,678.46 | 2,164 | 61c0d4e4d42 |
| close-full-t | 0 | 144 | 93.040% | 3 | 695.49 / 977.66 | 2,189 | 5ca37610db4 |

Both are experimental builds from c-1. Replay the core arena with `bin/fuse` and `ROW=mask BROAD=1 PINCH=1 LAND=1 RIM=1 CORNER=1 NOTUNE=1 MEND=1 MATE=105 LOSSES=1 FUSE=1 RESTORE=1`, or `bin/cost` and `ROW=mask BROAD=1 PINCH=1 LAND=1 RIM=1 CORNER=1 RULED=1 MEND=1 MATE=105 LOSSES=1 FUSE=1 RESTORE=1 SAVED=1 CUTROW=1 TIGHT=3`. Only the first hit its limit. The log shows no attempt to bridge a fill on that run. Its zero cannot be credited to that code. The second first proposed 142 pairs at 95.44%, lost 17 sections to other wiring and recovered 17 on a later pass. `python3 scanpairs.py close-full-t` measured all 144 length differences. The median was 0.541 mm, 90th percentile 1.524 and worst 10.705. The three worst shares were DP2.AUX_C at 2.7%, USB1.D at 9.5% and DP2.TX3_C at 12.5%. `python3 mapThor.py close-t` and `python3 mapThor.py fuse-full-t` show three chip contacts between pairs at U33. Their escape routes need room before the pairs are fixed.

On VME, [four reconstructed memory pairs](040-finish-memory-pairs.md) cleared all four coupling warnings and two clock path errors. [The contact study](040-finish-vme-contacts.md) rules out treating ten more perfect pairs alone as sufficient. On c-1 a separate partial replay `rsprobe/{orig,shifted}.json` with `slidecheck.py` moved the two sides of one bend per RS485 pair 0.30 and 0.10 mm. KiCad dropped the 1.1748 and 1.0334 mm gap warnings. Both copies still had 499 opens, 90 clearance errors, 28 isolated areas and seven pad errors. The log used for these two scratch boards contained segments only and omitted vias. The first native length trial, `logs/folds-v`, cleared the DQS0, DQS2 and DQS3 coupling warnings in Kelvin. Final routing, actual path lengths and the independent DRC are still pending.

## 27 December, 03:22 UTC. OpenRX complete

`040-finish` at `aed9b8a92c` includes `15a3275cde`, the [joint exit search](040-finish-joint.md). On c-3 the router moved newly generated connections together to free both pads. The new build took 293.17 s to close 136/136 against 266.42 s for 135/136. The arena found no broken original joins or lost locked copper or shapes. An independent KiCad 10.0.8 refill gave zero errors, zero opens and 92 warnings matching the input by type, text and item IDs. All 94 drills cleared 491 pads by at least 4.271 µm. The command reports 132 of 135 planned requests routed directly, with three failed attempts. Refill and readback show no actual opens. Check reporting separately. All 10 source checks passed. Four controls kept identical copper across 24 paired runs, with no consistent time increase. This is the worker build. The combined Sisu and Ocellus changes need another check.

C-1 `runs/round-full-v` at 1,200 s and four cores closed 25/42 pairs for 55.891% together but left 311 of 4,651 open, with no new errors or losses, eight narrow-connection warnings and copper `ec3152c9d1e`. Length rules accounted for 25, other pairs 34, fills 99 and ordinary signals 153. Wall 1,199.90 s, CPU 1,533.29 s, peak 5,278 MB. Its last saved board came from an early attempt. A later draft with 148 opens had 47 outstanding faults. It did not qualify. C-1 `logs/glide-v` now automatically adjusts the two RS485 bends by 0.2875 and 0.0575 mm. One of the previous six pair warnings remains in the first check, the memory clock. The full result is pending.

## 27 December, 03:43 UTC. Counting finished connections

At `6c5db9beb8` the final check reads which pads the saved wires and filled copper actually connect. It preserves deliberate exclusions. Before this fix, OpenRX reported 132 of 135 planned wires, three failures and a skipped connection to a filled copper area. Afterward it reported 135 of 135, no failed or skipped wires and no gaps on the board. The independent count starts from 136 because it includes the area. The [prior OpenRX result](040-finish-joint.md) has the same copper.

On c-1 use `KELVIN_ARENA=$HOME/arena ~/finish/bin/judge2 router-arena --set open --board openrx,ocellus,neo-81,falera --limit 900 --cores 2 --jobs 3 --no-pictures --kelvin ~/finish/bin/account --out ~/finish/runs/account-open`. All four outputs agreed with KiCad after refill and the independent count. Zero new errors and warnings, broken joins, changed shapes or missing locked copper. All four copper hashes match the earlier finished boards. Times include concurrent work. This is not a controlled timing comparison. All ten source checks passed.

| Board | Planned wires joined | Gaps closed | Wall s | CPU s | Peak MB | Copper |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| OpenRX | 135 | 136 | 329.21 | 311.56 | 414 | a67f645f5f8 |
| Ocellus | 659 | 661 | 48.13 | 54.12 | 450 | 48c2197868b |
| Neo | 387 | 400 | 586.52 | 785.71 | 851 | 6271787e0a9 |
| Falera | 234 | 235 | 102.22 | 126.76 | 862 | c7d4380cc33 |

C-1 `guide-full-v` proposed 39 usable stretches of paired wire. The log lists the same loose track at (174.427, 194.347) mm 50 times. The fixes targeted nearby ordinary wires after the timed paths were already fixed in place. At 1,197.90 s, 2,017.71 CPU s and 4,999 MB peak, the router had no checked result. It left the input unchanged with all 4,651 gaps. The next run, `tend-full-v`, checks the timed paths before fixing them in place. It caught BA0, a memory address line, at connection 2615. Its second timing pass kept 48 entries.

See the [Zynq repair trial](040-finish-limited-repair.md). An edit to the checked copy reached 461 gaps, but its automatic counterpart gave 463 and 467, so it was discarded. On c-4 the inactive experiments in `~/finish/{ztune,zgap,exits,bin,z-delay,oc040,z-tie}` are now verified tar.zst archives beside their original paths.

## 27 December, 04:14 UTC. Dense-board integration

`c8d4009fb4` reserves room beside chip contacts and lets two wires approach a pad from different sides. The production build `turn` also includes the next memory-pair changes in the working tree, before the [mesh speed change](040-finish-search.md) in `90ee925538`. Kelvin and KiCad agreed on the gaps below. Each board kept all original connections, shapes and locked copper. No new KiCad error. These four-core runs use c-1 `~/finish/bin/judge2 router-arena --set core --board thor --limit 1200 --cores 4 --jobs 1 --no-pictures --kelvin ~/finish/bin/turn --out ~/finish/runs/turn-full-t` with `KELVIN_ARENA=$HOME/arena`. The VME input name is `vme`.

| Run | Gaps | Closed pairs | Together | Added warnings | Wall / CPU s | Peak MB | Copper |
| --- | ---: | ---: | ---: | --- | ---: | ---: | --- |
| turn-full-t | 0 | 144 | 91.895% | 4 narrow, 2 loose ends | 699.35 / 969.88 | 2,071 | 380348aa66d |
| alone-full-t | 1 | 144 | 92.602% | 6 narrow, 1 loose end | 783.22 / 1,211.37 | 2,220 | 1c0271c59cd |
| lead23-full-t | 1 | 144 | 94.339% | 4 narrow | 1,204.17 / 1,565.49 | 2,241 | 04cfb888cd4 |
| tend-full-v | 153 | 30 | 67.045% | 7 narrow | 1,211.39 / 1,672.41 | 6,050 | 74cad46639b |

The last two runs hit their limits. The two Thor experiments used the close-full-t settings without MATE and with TIGHT=2.3 respectively. The integrated build's median, 90th percentile and worst pair length differences were 0.595, 1.930 and 29.265 mm. The [VCC inspection](040-finish-thor-vcc.md) found two fills still apart on alone-full-t despite zero open jobs. A two-hole link on a copy closed the gap. Its single loose end belongs to USB.

For tend-full-v use `bin/tend.zst` after decompression, with `SOCKET=1 MULTI=1 NECK=1 RULED=1 HARBOR=2 HOLES=1 LOSSES=1 EARLYCHECK=1 TOGETHER=1 LATER=1 SLIDE=1 COMPACT=2 GAP=1 NODROP=1 TEND=1`. The early timing cleanup prevented the BA0 failure. `python3 classV.py tend-full-v` attributed 37 to length limits, 24 to pairs, 39 to filled copper and 53 to other wires, in that order. Thirty gaps touch pairs when length-controlled pairs are included. The [pair-by-pair replay](040-finish-vme-retention.md) reproduced 67.045154% and found three complete pairs lost to the refill check. The original proposals top out at 93.2955% even with free leads. Checking the actual saved board matters.

On c-1, `bin/kite` passed all ten source checks and the [bus proof](040-finish-bus.md) with eight 43.7397 mm paths. KiCad 11 counted seven errors on the tight copy before, zero after. KiCad 10 read both, with 12 library warnings and no opens on each. Undo and redo matched. The [fast-signal exam](040-finish-faults.md) caught 30/30, three additional warnings in total, at most one per case. The 24 native cases and 15 additional probes agreed with KiCad. The c-3 search change preserved the returned path and number of expansions. Eight runs repeated the saved copper. Its roughly 12% saving applies to the measured searches. The whole-board times did not show that much improvement.

Freerouting 2.6.0 completed the 20 public open boards on c-4 at 900 seconds and two cores. Four had zero gaps. Two of the four had errors. `~/finish/free/records.jsonl` and `fr25.log` contain these results. The core run is separate. The integrated Kelvin open run uses the same judge, prepared designs and limits. No sealed board was read.

## 27 December, 04:34 UTC. Measuring what survived on the board

All these c-1 runs used four cores and a 1,200 second limit. There were zero new KiCad errors, zero broken joins and no lost shapes or locked copper. KiCad and the second count agreed. Both VME runs stopped at the time limit. `turn` is the production build described above. The others are experiments.

| Run | Gaps | Closed pairs | Together | Added warnings | Wall / CPU s | Peak MB | Copper |
| --- | ---: | ---: | ---: | --- | ---: | ---: | --- |
| lead75-full-t | 0 | 144 | 93.760% | 4 narrow | 592.02 / 898.51 | 2,285 | 4f8f19fa2a9 |
| lead15-full-t | 1 | 144 | 91.060% | 5 narrow | 790.07 / 1,165.21 | 2,436 | 7399571fc26 |
| turn-full-v | 154 | 30 | 67.045% | 7 narrow | 1,208.50 / 1,638.63 | 5,585 | 34518c9f7b0 |
| lean-full-v | 137 | 30 | 67.045% | 7 narrow, 2 loose ends | 1,206.54 / 1,733.58 | 5,817 | 75d2150014f |

On c-1 use `~/finish/bin/aid` with `ROW=mask BROAD=1 PINCH=1 LAND=1 RIM=1 CORNER=1 RULED=1 MEND=1 MATE=105 LOSSES=1 FUSE=1 RESTORE=1 SAVED=1 CUTROW=1 TIGHT=7.5` for lead75, or change TIGHT to 1.5 for lead15. On lead75 the middle pair differed in length by 0.489 mm, nine in ten differed by at most 1.949 mm and the worst difference was 13.835 mm. [Three edits to a copy](040-finish-thor-recover.md) reach 95.0344% but cut ground planes. That does not pass the automatic test. The [memory clock trials](040-finish-clock.md) still miss the 5 mm limit.

On VME `python3 classV.py turn-full-v lean-full-v` counts 37 and 25 gaps on timed nets, 24 and 22 on other paired nets, 40 and 37 on copper areas and 53 each elsewhere. Lean uses `bin/aid` with the tend settings and `ORDINARY=1 LEADS=2`. The first stow build ran out of memory beside several whole board checks. Seven build jobs and a single concurrent VME run finished the build in 259 s.

The public two-core check at 900 s found an OpenRX regression. `rep-kite` on c-1 and `rep-account-open` on c-4 both closed all 136 with copper a67f645f5f81 in 232.30 and 234.12 s. `rep-turn` and `turn-open` on the same machines left eight with d3737b26fc3 in 199.93 and 196 s. No new warnings or errors on either. The change lies between `c8d4009fb4` and `2c31367309`. C-4 keeps its 20 public Freerouting 2.6.0 results in `~/finish/free/records.jsonl`. Only Mochi and OpenAirScope closed cleanly. They reach the physical maximum, so a strict win on connection count is impossible on those two.

## 27 December, 04:50 UTC. Isolated copper and whole-board counts

The [20 open boards](040-finish-public.md) used one binary. On c-4 `turn-core` then closed 18 of the other 19 public core boards. There were no new errors and no lost locked copper or pad groups. QA14559 left one gap. QA22475 joined every pad, but the input was stripped of three coils. Its output contains only 6.57, 6.85 and 6.47 mm on nets that held 2,419, 2,410 and 903 mm in the original. A completed connection does not restore a coil. The judge compares against the original design, not just the copper available to the router. Keep the shape warning visible. The other two core boards were Thor and VME on c-1.

At the first change of decision on OpenRX, KiCad's isolated patch marker was at (108.056294, 109.471258) mm. The through via on net 41 was 8.25 grid steps away. It displaced a track 25 steps away on the affected layer. The grid was 0.045 mm. A marker on a patch is not the point where the copper was cut. `f412599d19` keeps the trace for that layer when there is no measured limit. A via on any layer still counts when there is a distance limit or no trace.

| C-1 trial | Board | Gaps | Wall / CPU s | Copper |
| --- | --- | ---: | ---: | --- |
| double-rx | OpenRX | 8 | 151.54 / 171.01 | d3737b26fc3 |
| track-rx | OpenRX | 0 | 204.61 / 221.61 | a67f645f5f8 |
| seek-rx | OpenRX | 0 | 199.50 / 216.55 | a67f645f5f8 |
| kite14559 | QA14559 | 0 | 46.07 / 90.19 | 2d0d33f4492 |
| seek14559 | QA14559 | 0 | 18.44 / 36.89 | d6713e1fcf4 |

All five runs added zero errors and zero warnings. The saved reports show no broken joins or lost copper. `bin/split` with DOUBLE=1 repeats the old inspections, TRACK=1 uses the old trace choice. `bin/seek` is the narrower change plus board-wide scoring and area repair. The two copies of QA14559 differed only in generated UUID lines. On c-4 `turn` saved 205 of 205 planned routes, yet two ground zones remained apart at (166.75, 100.75) and (173.75, 100.75) mm. On c-1 the new check discarded a first bridge that left a 0.1421 mm connection at a 0.2 mm minimum. The next candidate joined all 240. One closed pair fell from 86.32% to 68.59% together versus kite. `9dd4105307` keeps the board-wide count and checks the refill before accepting the extra via.

On VME [52 of 53 ordinary gaps](040-finish-vme-ordinary.md) have a bare chip or component pad. [Unused branches](040-finish-pair-ends.md) on the saved pair copper explain two loose ends. On Zynq [368 of 463 gaps](040-finish-delay-limits.md) have a minimum or maximum arrival time. Of these 230 also need to match other signals. Six independent links have a plausible same-layer delay. A projection of time alone does not prove space for a trace.

## 27 December, 05:00 UTC. Joined pairs and intact coils

On c-1, `keel` includes `9dd4105307` and a trial that trims loose branches after checking the copper. The ten source checks passed. At two cores and 900 seconds the open set controls finished with zero gaps, zero new errors or warnings, no broken joins and no lost locked copper. OpenRX finished 136/136 in 200.09 seconds (217.90 CPU, a67f645f5f8), Ocellus 661/661 in 31.95 (40.64 CPU, 48c2197868b), Falera 235/235 in 72.77 (101.17 CPU, c7d4380cc33). Under `~/finish/runs/keel-core`, QA14559 kept d6713e1fcf4 in 19.69 s, PIC 19487408294 in 4.22 s, StickHub a463dbb64cd in 22.44 s and QA22475 74d5b16e677 in 28.37 s. The coil warning on the stripped input remains.

I removed RX1 or LED2 on two copies of the unstripped QA22475. The save guard refused both on the KiCad 8 input, reporting 128 more clearance errors. In c-1 `/tmp/coil040/upgraded` I first saved each copy with KiCad 10 via `timeout 110 "$KICAD_CLI" pcb drc --save-board --refill-zones --all-track-errors --format json -o upgrade.json issue22475.kicad_pcb`. On both upgraded copies `~/finish/bin/keel pcb autoroute issue22475.kicad_pcb --max-seconds 84 --json` wrote three new items, removed none and restored the one missing connection. `python3 geometry.py after` matched all 266, 601 and 677 items of G2_OUT, A2_OUT and B1_OUT by geometry, layer and UUID. Their hashes start with d1184f3b089af, af9bb5f201136 and 37e2a90b13f4c. An unchanged control added and lost zero items. `python3 compare.py` found no report on a new item. All three had 1,354 errors before and after. Five error categories reached the display cap. Repeating the unchanged input changed 449 listed item sets on the control, 219 on LED2 and 423 on RX1. Equal counts alone cannot rule out a new finding. The original KiCad 8 refusal needs a separate diagnosis.

On c-1 VME `stow-full-v` retried missing pairs against the remaining pairs after refill. Its first retry kept SFP0.TX and PCIE.REFCLK, its second kept nothing. Together with the shorter ends it gave 33/42 pairs and 73.690% together. KiCad and the independent count left 143/4,651 open, 23 on time limits, 16 on other paired signals, 53 on filled nets and 51 on other wires. Zero new errors, nine new width warnings, zero joins broken and no locked copper or shapes lost. Copper 3d4909be29f, 1,208.21 s wall, 1,902.74 s CPU, 4,830 MB, hit the limit. Run the same VME command as tend with `bin/stow` and `LEADS=2 TRYMORE=2` added. [The four working Zynq detours](040-finish-delay-paths.md) remove four timing failures as well as four gaps on a copy. The count drops from 360 to 356 after accounting for the 199-item report cap. The other two direct routes cross solder mask openings.

## 27 December, 05:24 UTC. A complete Thor with the pairs together

The arena on c-1 checked the repaired copy with `bin/judge2 router-arena --set core --from /tmp/fullusb/changes --board thor --limit 1200 --cores 2 --jobs 1 --no-pictures --out /tmp/fullusb/replayed`. The result is 2,946/2,946 and 144/144 pairs with 96.011% together, five width warnings, no new errors, joins broken, locks or shapes lost. Copper 82de17cefbc. This proves the shape fits. There is no automatic timing result for that edit. The separate proof on `lead75-full-t` reached 95.034% with copper 5e5bfb222fd and three width warnings. See [the changes to the pair ends](040-finish-thor-shares.md).

The first board came from c-4 `/dev/shm/free040/near75`, the lead75 options with MATE=65. That automatic run finished in 935.96 s (1,578.58 CPU) on four cores at 1,200 s with 144/144 pairs, 96.011% together, 4 gaps, five width warnings and no errors or broken joins. Copper 13bb4dd384c. On c-1 `python3 strand2.py add right` joined three ground pads along the front to a through hole at (123.33, 71.45) mm. [The USB edit](040-finish-thor-usb.md) gave the interrupt signal room by shifting both neighbouring tracks 0.2 mm. A new automatic surface search against the original four gaps, `TESTSURFACE=1 ~/finish/bin/reef pcb autoroute judged.kicad_pcb --max-seconds 180 --json` in `/tmp/near75/surface1`, found the same way out for all three ground pads in 23.22 seconds with zero new holes. KiCad refill found one gap and the same five width warnings. This run used a diagnostic entry point to isolate the repair.

The full `stern-full-t` run at 105 reached 144/144 paired, 95.415%, 3 gaps on the same ground row and USB interrupt, six width warnings, no new errors or lost objects, 812.48 s wall, 1,288.93 CPU, 2,242 MB, copper a056c2e8636. All ten source checks passed before that run. On VME, `keel-full-v` left 132/4,651 open (40 ordinary, 37 timed, 31 on filled nets and 24 paired). 30/42 pairs at 67.045%, seven width warnings, no new errors or broken joins. Copper a5f8aef519e in 1,207.17 s wall, 1,894 CPU, 6,979 MB, hit the limit. Both are independent public trials, ahead of the combined check.

## 27 December, 05:45 UTC. Paired exits, ordinary repairs and coil safety

On branch `040-finish`, `1912fe088a` restricts a refill to the connected layers and nets when all changes are additional tracks, the previous fills are current and no teardrops can change. It leaves the save guard alone. [Independent checks](040-finish-coil-recheck.md) and [the cause](040-finish-coil-save.md) show why the difference matters. On c-1 in `/tmp/coil040/shell`, run `python3 ~/finish/qaCompare.py` to compare the previous and saved geometry and private KiCad reports. The old KiCad 8 RX1 and LED2 cases, each refused with 128 extra clearance faults in keel, both saved with `~/finish/bin/shell pcb autoroute issue22475.kicad_pcb --max-seconds 84 --json` without forcing a write. Each added three 0.2 mm front wires, kept 666 locked arcs, 849 tracks and 543 vias, and left both inner fills untouched. KiCad on the saved copies counted zero opens against one before, 1,355 errors against 1,356 before with caps. All 16 uncapped partitions found no new errors. The In2.Cu ground area still has 26,506 coordinates and hash prefix 46f725311f00. KiCad's own full refill creates the same 128 clearance errors both before and after. They remain real limits of refilling that design.

`613cbd7b23` and `22e3351208` integrate [the ordinary repair](040-finish-ordinary.md). The worker's Zynq went from 463 to 451 of 1,243 open. Both 900 s runs hit the limit. On two cores it took 921.43 s wall and 1,487.84 CPU, on four 911.76 wall and 2,129.27 CPU. Both judged files have SHA-256 prefix 5a9b0a14438886c and copper 2b4095d9cb63. No new errors, warnings or lost joins. The changed areas used 587 safe drills. It still trails the older stack-base result of 446. Of 17 lost connections versus that build, nine are absent signals and eight are on two power nets. The new build gained 12. The old missing tracks clash with new copper. The four independently proven timed connections still need combining.

[The 21 core and 20 open comparisons](040-finish-public.md) now include all Freerouting controls. At the turn milestone Kelvin wins on gaps 29 times and ties 12 times at zero. The sealed set is still closed.

C-1 `bin/tide` (at 65) reproduced the c-4 Thor geometry 13bb4dd384c with four gaps, 96.011% paired, no new errors and five width warnings, in 876.00 s wall and 1,492.22 CPU. On VME it cut the bad branch after failed length matching and retried missing pairs. The normal layer order, `tide-full-v`, gave 150 gaps in 4,651, 33/42 pairs and 73.829%, 1,208.12 wall, 1,985.78 CPU, 4,850 MB, eight width warnings, 637f765d35c. In `~/finish` run `python3 classmore.py tide-full-v`. There are 56 plane gaps including 25 ground and 20 P1V2, 55 ordinary gaps, 23 timed and 16 on remaining pairs. The reversed trial now saves copper, but has more gaps. Both hit the limit.

For Thor, c-1 `bin/pass` reserves the width of a third ordinary exit beside closely spaced pins on the layer with the pads. `PASS=3` added a clearance width to this lane. In `runs/drift-full-t` the automatic route finished 2,946/2,946 and 144/144 at 94.436%, two width warnings, copper 65cd9eed61f in 657.51 s wall, 1,049.55 CPU, 2,460 MB. The last surface bridge closed two ground pads. The worst length difference was 27.749 mm on USB1.D, median 0.460 and 90th percentile 1.515. The narrower lane at `PASS=1` in `pass-full-t` finished 2,946/2,946 but only 90.929%, six width warnings, cd87ea65326, 870.65 s wall, 1,294.92 CPU, 2,256 MB. All four VME and Thor trials here used the core arena at four cores and 1,200 s with no new errors, broken pad groups, lost locked copper or shapes. The experimental binaries and sources stay on c-1. `bin/clip` also removes a corner on the longer side of [the VME debug clock](040-finish-debug-clock.md). KiCad accepted just the two end edits on N in `/tmp/kelvin-debug-clock/shorter`, removing the same coupling warning without editing P. The full run is in progress.

## 27 December, 06:05 UTC. What survives the final checks

`5f333ed926` removes loose pair ends only when a new refill still passes the checks. `8f4a26acec` links an isolated pad on a nearly complete board to an existing via on its own power plane. In the c-1 sandbox `~/finish/bin/shoal` also tried already connected pads. With `CONTACTS=1 TESTSURFACE=1` and `pcb autoroute judged.kicad_pcb --check full --max-seconds 235 --json` on a copy of `runs/tide-full-v/vme/judged` it added four ground wires in 151.07 s without an extra via. Private KiCad 10.0.8 refill in `/tmp/near75/shoal-all/again.json` confirmed 146 open, seven padstack errors, five isolated areas and eight width warnings. The narrower request with `--net GND --net P1V2` bypassed the mesh. It added four vias in 180.80 s and left 147 open with the same error and width counts in `shoal-v`. Both are diagnostics on prior copper.

[Two hand changes on Thor](040-finish-drift.md) passed the full judge with `~/finish/bin/judge2 router-arena --set core --from /tmp/pairedmix/changes --board thor --limit 1200 --cores 2 --jobs 1 --no-pictures --out /tmp/pairedmix/replayed`. All 2,946 joined, 144/144 pairs at 95.100401%, two width warnings, no new error or lost join, copper `325d452499c`. The length difference fell to 24.849469 mm on USB1.D and 0.000281 mm on DP3.TX2. In `/tmp/mix040/first` the experimental Rust binary `mix` found the same eight pieces of USB1.D− from the board alone. The second change still needs a search across layers.

`5056f82ac3` joins [four automatic delay paths](040-finish-detours.md) to the prior ordinary repairs. The stand-alone result was 459 of 1,243 open on Zynq, zero new errors, one sliver warning, 918.55 s on two cores and 911.15 s on four. Both saved the same bytes. The integrated version searches the actual accepted board including the 12 ordinary repairs. It removes a restriction in the experiment that skipped signals listed before KiCad's reporting limit. Every independent connection is eligible under the same rule. The combined run is pending.

On c-1, `/tmp/pair040/first/log` shows why the VME debug clock drops out even after shortening the pad ends. The inner-layer run cuts off part of 5VREG on In7.Cu around (159.51, 260.52). Run `python3 ~/finish/isles.py first m0-` to match isolated areas to the nearest wires. The other clock, GTH_BCLK_B2, has a branch at (181.7785, 227.8245) running 0.0165 mm past the centre of its own wire. Its clearance to the partner is 0.1085 mm instead of 0.125. In `/tmp/pair040/offset/log` the shorter branch passed that check. On the original three checks rotating the next inner layer by one or two positions on the retry retained 45 or 44 sections respectively against 43, before any timing or ordinary connections.

## 27 December, 06:25 UTC. Both changes found from copper

Branch `040-finish` at `c6a4562f83` contains the [VME chip recovery](040-finish-exits.md) and `c58e548f52` for the neighbouring exits on Thor. In the separate c-3 VME measurement, a late retry once cleanup freed space reduced 132 gaps to 126 in 1,207.7 s wall and 2,014.7 CPU. Three of the six improvements reached IC14. Both counts agree, no extra error, seven width warnings as before, no joins or shapes lost, 30/42 pairs at 67.045%, copper d58db3da41. It used an older pair plan, so check the combination before relying on that number.

C-1 `/tmp/mix040/a150b32k4` is an automatic repair of the 94.436% Thor result. Run `ALONG=150 BEND=32 DRYPAIR=mix.kicad_pcb ~/finish/bin/salt pcb autoroute judged.kicad_pcb --max-seconds 1200 --check full --json` in a copy of drift-full-t/thor/judged. This diagnostic stops after writing the repair. It follows the negative USB wire on In7, then puts both display wires on In5 without their middle via. A wider search around the first wire and a charge for bends balance the lengths. Run `~/finish/bin/judge2 router-arena --set core --from /tmp/jointmix/changes --board thor --limit 1200 --cores 2 --jobs 1 --no-pictures --out /tmp/jointmix/replayed`. The replay measured 95.076600%, all 144 pairs and 2,946 connections closed, zero new errors, two width warnings and no lost join, locked item or shape. Copper f3212092a10. The judge reports 0.027257 mm difference on the display pair and 24.849469 mm on USB. The initial production route and automatic repair still need measuring together. The stored replay has zero route time by construction.

## 27 December, 06:50 UTC. The difference at the first check

`4447973888` brings both legs of a pair back together once all the wires connect. Only new, unlocked tracks can move. The new length difference must be no larger, all pads must still connect, and the saved result has to pass the placement, refill, isolation and voltage checks. On a copy of the closed Thor result, `~/finish/bin/buoy` again found the changes to the display pair and USB in `/tmp/mix040/crosslayer/log`. On a bare board, `joint-full-t` on c-1 never reached this step. Its 194 proposals lost four sections in the first check. A further build, `buoy-full-t`, proposed the same count but lost just one section. The three input file hashes match each other and `drift-full-t`. Test the first pass across core counts before judging the cause.

C-1 `runs/salt-full-v` on `bin/salt` with `JOIN=1` reconnected 10 wires after the last round removed conflicting tracks. It left 143 gaps in 4,651 in 1,206.64 s wall and 1,884.45 CPU, peak 5,093 MB. The judge found 34 of 42 complete pairs at 75.937% side by side, five width warnings and no new errors or lost joins, shapes or locked copper. Copper 9669f83b20c. The benchmark rows in this section used `~/finish/bin/judge2 router-arena --set core --board vme --cores 4 --limit 1200 --jobs 1 --no-pictures` or `--board thor` with `--kelvin` and `--out` set to that run. Both `salt` and `dory` hit the time budget. `5b2786070a` contains the first implementation of the [VME power search](040-finish-supply.md), awaiting the Linux build and replay. The [receiver study](040-finish-optical.md) separately proves there is room for both missing RX pairs. Kelvin has yet to find these automatically.

## 27 December, 07:00 UTC. An extra pair and a repeatability failure

`34246aa590` treats all the branches of the USB data pair together. On c-1, `TURN=70` with `bin/wake` closed that pair in `runs/wake-full-v`. It also met the short lead rule on BCLK_B1_DBG before refill. That clock still cuts a piece off a power plane. The result kept 35 of 42 pairs at 77.204%, 163 gaps, five width warnings, zero new errors and no lost copper, locks or joins. It took 1,207.95 s and 2,039.77 CPU, peak 5,524 MB, copper 79b12a74881. The first refill blamed SansDAC B2 and the next attempt gave up its long section. Try the closest ordinary path before breaking up a pair, then repeat the full check without exceptions. The [four strobe pairs](040-finish-strobes.md) already survive and pass their timing rules.

C-1 `python3 ~/finish/ckcheck.py old both` replays the [memory clock](040-finish-memory-pairs.md) on the original 58-section proposal with every via and a fresh refill. Use one short fold on each of the two branches. The private KiCad 10.0.8 check went from 45 errors and 253 warnings to 45 and 252. The 7.4815 mm uncoupled warning went away with no timing errors. The reports in `/tmp/ck040` cap the open count at 499, so check pad groups separately. This is a feasibility result.

C-1 `PART=1 ~/finish/bin/port pcb autoroute board.kicad_pcb -o routed.kicad_pcb --json --force --max-seconds 1200` on copies of the same Thor arena input stops just after screening. `/tmp/port040/port-two` and `port-four` agreed at 190 sections, ordered geometry f7c54249a14ad7af, 76.24 and 56.33 s. A second four-core run in `repeat` kept 192 at 46.91 s, 25d9465358a056ee. The difference is real even with no change in core count. The first trial of the supply search on a saved VME board still counted only 150 requests, so its threshold left the new holes untested. The four ground wires that join existing pads brought this to 146.

## Three different ways to lose a connection

The [automatic Sisu run](040-finish-ground-joins.md) at `bf84d35451` removed one gap with one new ground via after moving two signal wires. KiCad refilled both projects, found no new error and matched every open. The 674.48 s Sisu result had 772 drills clear of all 1,089 pads, and the 219.85 s OpenRX run kept the same copper. Sisu's last open is LS1 to FB5. The modem pair has 17.793 mm skew and 0% side by side, so this is only a connectivity result.

On c-1, replaying the saved `tide-full-v` copper through the dense supply experiment in `bin/helm` with `TESTSURFACE=1 BIGPOUR=1 SUPPLY=1 CONTACTS=1` took 122.48 s. Six paths through holes and four surface links took 150 opens to 139. The independent `judge2 router-arena --set core --from /tmp/supply040/helm/changes --board vme --limit 1200 --cores 2 --jobs 1 --no-pictures --out /tmp/supply040/helm/replayed` found 139, 33/42 pairs, 73.829% coupled, eight width warnings and no new error, broken join, lost lock or missing shape. Copper `de812587412`. The time in the copied record belongs to the earlier run. The original 1,200 s limit still applies to any combined run.

On Thor I recorded the copper on both sides of each operation before the main search. One of six ordinary runs differed at `landing::reserve`. Two proposed crossings, DP3.TX0 and DP2.TX3, intersect in four places. The check blamed the first track in each report. Replacing only the identifiers in the same 97 pieces six times gave four removals of both pairs, one of DP3 alone and one of DP2 alone. See c-1 `/tmp/port040/quay-trial/log`. The next experiment breaks ties by proposal order, and tries the other order separately.

The [long clock arm](040-finish-long-clock.md) at `e50efa81c5` combined with a sketch of the short one passes the clock limits in the unscreened 58-section VME proposal. KiCad after refill counted 45 errors, 252 warnings and 499 opens on that partial board. The original had 45, 253 and 499. The open report is capped. This does not prove that the complete router will keep the clock.

## Repeated crossings and both clock branches

`4e18c55444` uses the proposal list to settle ties when temporary copper crosses. One two-core and one four-core pass in `/tmp/port040/ferry-{0,1}` on c-1 kept 93 pieces before chip exits, hash df973726db0e19b7, then 192 sections, hash 25d9465358a056ee. Reversing priority in `ferry-2` left 193 sections, 55c2db340fc835aa. Each used the same stripped Thor and settings up to the first check. Whole-board timing may still affect checkpoint selection.

`7261cc5faa` replaces a second trip through the back of a resistor pad with a direct continuation through its other hole. A common turn on the longer branch keeps the two wires together. All 137 old pieces came from the current proposal. The replacement has 75. Kelvin measured 42.577952/42.577950 mm between the first two chips and 16.999999/17.000000 mm on the last section. The permitted ranges are 42.5–43.5 and 16.5–17.5 mm. All three clock sections survived, 52 in total, 96.67 s before timing. The scratch perf build `barge` on c-1 ran `TURN=00 DUMPAIRS=$PWD TRIALONLY=1 timeout 270 taskset -c 8-11 ~/finish/bin/barge pcb autoroute board.kicad_pcb -o routed.kicad_pcb --json --force --max-seconds 1200` on a copy under `/tmp/pair040/barge`.

The independent KiCad 10.0.8 check copied each `m0-58-{true,false}.kicad_pcb` to its own folder as `board.kicad_pcb` with the same project and rules. `timeout 175 "$KICAD_CLI" pcb drc --refill-zones --format json -o r board.kicad_pcb` found the 7.4815 mm warning before and no clock finding after. All edits in that check together took 46 errors and 254 warnings to 45 and 251, with 499 opens at the reporting limit both times. These are partial drafts. A wholly routed board must still have no new errors. The ten source gates passed with no change to the number of tests.

`f7d516bfc3` contains the [Zynq timing results](040-finish-delay-joined.md). From 1,243 opens, two cores saved 451 and four saved 434, all 17 new routes inside their time limits, including four with a change of layer. The normal judge still flags 16 additional length errors. The second list beyond KiCad's display limit found all 16 on the original board. The combined total changed from 360 to 343 with no new or changed failure. Fix the two-core delay and keep the original gate visible.

## 27 December, 20:59 UTC. Resumed from d0feb808d2

The 07:29 pause preserved three live routing processes and a build on c-1. The restored four-core Thor run `ferry-full-t` with `NOSWAP=1 TURN=0` used the whole automatic path, including the final replacement of 26 pieces with 33. The core judge at 1,200 seconds recorded 144 of 144 pairs, 95.069325% together, no opens by either count, no new errors, two width warnings, no split groups and no missing locks or shapes. The input’s first count stops at 2,347, the second counts 2,946. Copper SHA-256 starts with `237554bc04f5`. The elapsed 916.75 seconds and 1,345.73 CPU seconds span a suspension. Exclude those times from comparisons.

## 27 December, 21:14 UTC. Failed cuts and usable exits

On c-1 the same 150-gap VME input with `TESTSURFACE=1 BIGPOUR=1 SUPPLY=1 CONTACTS=1 STAMP=1 TARGETS=1` on `bin/bank` gave the same 139 gaps as `helm` in 105.54 seconds. The judge replay is in `/tmp/supply040/bank/replayed/vme`, copper de8125874129. Both the eight width warnings and the 33 pairs at 73.829% stayed. No new error, split group or lost lock. The replay inherits the original run's timing and is not a speed result.

The [simultaneous exit check](040-finish-vme-bound.md) in `b9deee6a4b` found exits for 356 of 356 VME pads together on stripped copper. The [clock detour](040-finish-debug-bend.md) in `0906ef71c0` removed the isolated piece of 5VREG on In7. Both wires meet the 5 mm rule and each gained 14.374 mm. The proof uses an edited copy, before the remaining wires. Neither result proves the final route.

## 27 December, 21:22 UTC. Thor meets the routing and pair targets

C-1 used the stock build at `41d8cc9710` (last code commit `7261cc5faa`) for both runs. The ten source checks passed. The command was `KELVIN_ARENA=$HOME/arena ~/finish/bin/judge2 router-arena --set core --board thor --limit 1200 --cores N --jobs 1 --no-pictures --kelvin ~/finish/bin/harbor --out ~/finish/runs/harbor-N-thor` from `~/wt/kelvin`, with 2 and 4 for N. Binary SHA-256 2bd8e571e8914888e5a65a36ab5db575f05829110167125c419950cac9cea679.

| Cores | Gaps before and after by the second count | Pairs | Together | Wall seconds | CPU seconds | Peak MB |
| ---: | --- | --- | ---: | ---: | ---: | ---: |
| 4 | 2,946 to 0 | 144 of 144 | 95.069325% | 836.47 | 1,254.95 | 2,319 |
| 2 | 2,946 to 0 | 144 of 144 | 95.069325% | 939.73 | 1,219.04 | 2,079 |

No timeout, no new error, no broken group, no lost shape or lock. KiCad 10.0.8 issued two width warnings on B.Cu, at U6.1 on VCC_IN (0.0304 mm) and J18.H22 on GPIO.USER_BTN0 (0.0520 mm) against 0.0969 mm required. Both runs and the resumed diagnostic have copper SHA-256 237554bc04f5515027153aa61463d60cb2f13ed10ff8b13af6fb50bbecdc34c8. A compiler ran at the same time, so repeat for an isolated speed comparison.

[The VME supply check](040-finish-supply-sites.md) at `821ac2d090` identified 15 of 27 chip pads that cannot reach a 0.40 mm through via with the bank route fixed. At AF24 four surrounding vias and four foreign pads enclose the contact. DQ8, DQ9 and DM1 are alternate exits to investigate. The new result concerns the placed copper only. It does not establish a whole-board lower bound.

## 27 December, 21:33 UTC. Where VME loses wires

The Thor build `harbor` (code `7261cc5faa`) on VME at four cores and a 1,200 s limit left 174 of 4,651 connections open by the second count. In `~/finish/runs/harbor-full-v`, 78 are ordinary signals, 49 power, 33 length-constrained and 14 paired. No new KiCad errors, changed groups, lost shapes or locks. The three warnings are narrow spots. The run took 1,211.92 s wall and 1,981.19 s CPU, peak 4,915 MB. Copper `73f0fab9437e`. It kept 36 of 42 pairs, 79.6824% overall and 92.96% among those complete. SFP0 and SFP1 receive, WR_CLK.MAIN, SansDAC_BCLK_B1, SansDAC_BCLK_B2 and BCLK_B1_DBG are still open. This beats neither the best earlier VME count nor the 95% pair target.

The [Thor contact replay](040-finish-thor-contact.md) at `20b9c3dc22` checked all 1,809 via drills against 4,808 pads. The closest gap was 0.1740003 mm. Two hand-drawn links restored full contact where a via rim grazed a pad. KiCad's 223 findings became 221, removing exactly the two width warnings. No pair copper changed. The second link runs at an arbitrary angle. Both improvements need an automatic route before they count as a router result.

## 27 December, 21:41 UTC. Which wire cuts a copper area

On c-1 `bin/edge` with `BORDER=1 DEFER=2 JOIN=1 TURN=00` examined the full outline around each detached piece of copper. It then retried ordinary signals after removing clashes. Four cores and a 1,200 s limit gave `edge-full-v`, copper `e97e2f85dfec`, 143 by both counts, 38 of 42 pairs at 83.7721%, 0 new errors or losses, 5 width warnings. Wall 1,205.38 s, CPU 2,065.70 s, peak 5,101 MB. Of the 143 gaps, 60 were ordinary, 40 in power areas, 33 length-constrained and 10 paired. Only SFP0.RX, SFP1.RX, WR_CLK.MAIN and BCLK_B1_DBG were open among the pairs. The 174-gap control reproduced on c-2 at the same hash and count.

The isolated piece at (147.543037, 212.502018) on P0V85 appeared in 18 successive reports. The minimum distance to its boundary picked different wires and through holes as their clearance changed by one or two nanometres. It identified SansDAC_BCLK_B2 twice. A later clean candidate kept that pair. The next experiment looks for a second piece across each wire and penalizes crossing the actual cut on the next search.

## 27 December, 21:47 UTC. VME reaches 118 in a trial

C-1 `bin/cove` (SHA-256 `f578ce6803a6`, source archive `~/finish/cove-src.tgz`) with `BORDER=1 JOIN=1 FEED=1 PRECISION=4 BOOK=1 ENDROUND=1` in `runs/cove-tight-v`. The public arena used four cores and 1,200 s. Both counts gave 118 open, compared with 174 on the current control. KiCad 10.0.8 found no new error, four narrow connections and no broken groups or lost shapes or locks. The input second count was 4,651. Wall 1,217.49 s, CPU 1,923.41 s, peak 4,637 MB, copper `960bcd6b4450`. Pairing stayed at 38 of 42 and 83.7721% together. The remaining gaps are 42 ordinary, 34 power, 33 timed and 9 paired. Both optical receive links, WR_CLK.MAIN and BCLK_B1_DBG remain open.

The change kept resolving crossings until 111 paths clashed instead of stopping at 396 on the first pass. That left 88 gaps after pruning instead of 244. Ordinary retries helped during cleanup. The automatic power repair took the first checked candidate from 152 to 140 gaps at 889 s, then the second from 123 to 118 at 1,129 s. The log records 2,785 million search steps before that second cleanup. No new rule or setting is required.

The working version `raft` retains the first clean offer before further repair, reuses the board just checked, and applies the deeper search to dense boards with length constraints. No experimental switches. The ten source checks passed before compilation. These numbers belong to the diagnostic build until the stock runs finish.

### Connector bends and timed connections, 27 December

On [a copy of Edge](040-finish-vme-legs.md), changing 15 pairs lifted the mean on the 38 connected pairs from 92.5902% to 95.0462%. KiCad 10.0.8 found the same 12 errors and 254 warnings by type, severity and affected item IDs, and the same 143 missing connections by net. Across all 42 pairs that is only 85.9942%. The four remaining pairs would need 94.5612% together on average. The next experiment is to let the router choose the last bends from the connector dimensions and try the same edits on stripped input.

C-1 pilot started with 52 paired sections. Treating the available space beside power pads as free during memory routing kept 46 timed routes covering 72 requested connections. Charging for all available exits in inverse proportion to the number of choices kept 49 routes and 81 connections. Charging 1,800 in the quadrant with the most sites at each pad kept 53 and 91. These are counts before routing the rest of the board. See /tmp/early040/pilot/log and ~/finish/pilot-src.tgz on c-1.

### Replaying the automatic end edits

On c-1 the small Rust driver in /tmp/fork040 reads the Edge board with Kelvin's engine, loads the new path functions, and uses the 0.125 mm space between these wires. The first version changed 11 of the 38 connected pairs. The private KiCad 10.0.8 refill found the same 143 gaps by net, 12 errors and 254 warnings as before. One width warning named another neighbour and two open lines changed the items named. A second version in nearby.rs also considers pairs of pads in separate parts. It changed 17 pairs and took the measured mean on connected pairs from 92.5902% to 94.8356%. The mean over all 42 was 85.8037%. The second version still needs the full checks. This driver starts on already routed copper.

For the [debug clock](040-finish-debug-bend.md), the new rectangle search took the unchanged barge draft m0-58-false from /tmp/pair040/barge. It chose six segments on each leg from the edges of the zone, the pitch of the existing pair and its terminal bends. The private refill in /tmp/fork040/bar removed exactly one of the 296 findings and added none. That was the second isolated piece of 5VREG. The graph kept both endpoint chains. Lengths rose from 106.7493 and 104.9795 mm to 121.1049 and 119.3351. Both reports stop at 499 unconnected items.

In /tmp/early040/power, 600 and 1,200 at the quadrant with the most room both gave 53 timed routes and 91 requests. They retained different memory pins. At 3,000 the count dropped to 52 and 90. A full-board run must show which survives. The contact and detour probes make no changes to arena inputs or rules.

### Check both sides of an isolated area, 27 December, 22:13 UTC

The c-1 diagnostic build pilot with BORDER=1 JOIN=1 FEED=1 PRECISION=4 BOOK=1 ENDROUND=1 EXACT=1 on VME at four cores and 1,200 s left 117 of 4,651 missing by both counts. The only new reports were four width warnings. No lost shape, lock or joined group. Copper 9a6a83bcc975 in runs/pilot-seam-v. Wall 1,206.72 s, CPU 1,874.62 s, peak 4,697 MB. The remaining gaps are 46 ordinary, 29 power, 33 timed and nine paired. The same 38 pairs remain at 83.7721%. The method looks for a wire or through hole between two pieces of the same poured area. This may matter on layouts where the nearest obstacle lies along the edge rather than across the break. The gain over 118 is only one and the run hit the deadline. Test on matched work before attributing it to that choice.

The production run raft (code 9e50ccb828) reported 140 gaps on four cores and 142 on two. This is a failure of repeatability under the 1,200 s limit. The full external counts and timing are next. The early results also show that routing the memory first and choosing the clean layout only at the end can leave too little time for the second repair. The next test combines the optical detours, main clock retry, debug pair and contact work on the same source snapshot. The experimental binary is ribbon. Its controls stay outside the repository.

## 27 December, 22:21 UTC. Repeated runs and pair contacts

On c-1 the production change at `9e50ccb828` did not repeat the trial. Both counts agreed on each result. KiCad 10.0.8 found no new errors and four width warnings on each board. No joins, locked copper or shapes were lost. Both attempts reached the 1,200 s limit. They retained 38 of 42 pairs at 83.772%. These are different results for the same options. The next measurement separates interrupted repairs from changes in the search order.

| VME run | Gaps | Ordinary | Power | Timed | Pair | Wall s | CPU s | Peak MB | Copper |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| raft-2-v | 142 | 71 | 29 | 33 | 9 | 1205.25 | 1533.67 | 4039 | d9e64e5d2532 |
| raft-4-v | 140 | 70 | 28 | 33 | 9 | 1198.32 | 1892.55 | 4866 | 4b5736922dbc |
| pilot-feed-v | 165 | 64 | 68 | 24 | 9 | 1207.49 | 1974.94 | 4852 | d35b4b279980 |

[Zynq](040-finish-delay-resume.md) at `606f6ac2bd` went from 451 and 434 gaps to 433 on each core count. The judged files matched byte for byte, hash `36b2d8e549d6`. The normal gate still reports 17 extra errors, all lengths that the uncapped check confirmed on the input. The complete count fell from 360 to 342, with every remaining value unchanged. C-4 is free for the next assignment.

[The receiver detour](040-finish-skirts.md) and [the branch to a third pad](040-finish-terminal.md) passed separately on partial copper. In `ribbon-full-v`, the combined trial kept 56 sections before routing unrelated nets. The first attempt to bring the wires together at their pads rejected one changed pair for a clearance issue and then blocked 17 more because of unrelated memory length reports. The latter were on untouched tracks, before the memory tuning pass. Commit `7d54f36255` checks the items being changed against the full board and still rejects any broken group or fill. This correction and the world-coordinate checks in `a6e2aaafa9` need a combined run.

## 28 December, 14:56 UTC. Suspended after the Codex usage limit

Work is local on `040-finish`. The four Astra workers all returned the usage limit, with a retry date of 2 January 2027 at 22:34. The brief calls for a stop at that point. Instabox reported $0 remaining on 28 December and all four boxes suspended with their processes preserved. I did not resume any box. Do not assume that a job finished because its local shell is gone. No release, push, tag or merge to main.

### What the measurements show

* C-1 `common040.py raft-2-v raft-4-v` matched 26,871 of 27,089 and 27,058 track, arc and via records after ignoring UUIDs. Twelve nets differ, including GND, OUT7, USERIO_A.IO1 and IO2, VMEF.A4 and A5. The different 142 and 140 counts reflect different copper. The best complete VME measurement seen here is still `pilot-seam-v` at 117 gaps and 83.7721% together. Of the 46 ordinary gaps, the interrupted analysis found 33 touching bare IC14 pads. That is a count of unconnected pads, not a proof they are unreachable.
* [The search change](040-finish-search-speed.md) in `8267a6eff6` matched every one of 860,407 expansions and 2,474 returned nodes in 12 VME searches. The replay used 16.3% less CPU. The branch contains this change at `5b2a429c4b`. Whole-board wall time and repeatability remain open.
* On the partial receiver replay `order27-result`, `5f9ae79d94` closed 40 of 42 pairs at 88.414572%, six fewer opens by both counts and no new finding or loss. `3c9e37902d` adds checks on transfer holes and their destination. With the debug clock bend added, `ribbon-full-v` kept 56 sections before ordinary routing but lost WR_CLK.MAIN. The SFP1.RX route occupies In9.Cu between 206.46 and 211.55 mm at the old crossing. Three manual shifts on c-2 preserved the partial board's 35 errors and 249 warnings. `95ab105c76` retains the initial two sections as well as later alternatives. Automatic use of the new space still needs proof.
* In the standalone replay on c-1, the USB pair went from 54.092% to 67.891% together with 0.245 mm less copper. `1810f8e251` includes the new pad approaches and two geometry guards. The replay used a fixed gap on copied copper. The integrated check uses the actual project rules. The first 18 proposed edits included one bad SFP0.TX, so `check-elt` tests the other 17 on the copied board. Production must reject a bad edit automatically and check all retained joins after refill. The last observed `cargo checks` for the diagnostic `elm` source passed all ten checks. The build was still running when the session ended. No new tests. Local rustfmt for the changed file and git diff --check passed. No local Cargo run.

### Where to resume

C-1 grew from 120 to 135 GB without restarting. The completed trial files were copied to `~/finish/durable040` and checked with diff before replacing the old folders with links. `/dev/shm/finish-040-engine` now points at the verified `~/finish/engine-cache` on disk. Preserve those links. Run `~/kelvin-build/box-sh kelvin-c-1 --peek` before any sync. Inspect processes and `~/finish/logs`, then `~/finish/runs/<name>/vme/record.json`, `router/log.txt` and `judged/judged.drc.json`. Read `open_by_second_count.result` too. Use `python3 classmore.py <name>`, `python3 scanpairs.py <name>` and `python3 common040.py <first> <second>` in `~/finish`.

The uncollected run names are `pilot-one-v`, `pilot-rate-v`, `ribbon-full-v`, `tally-full-v` and, if the build succeeded, `elm-full-v`. For the latter, first check `logs/build-elm`. It uses `FIXED=1 PRICES=-1200`, four cores, 1,200 s, and writes the pair proposal to `/tmp/fork040/elm-raw.kicad_pcb`. Its diagnostic code lives only on c-1. Keep `ribbon-raw.kicad_pcb` and `tally-raw.kicad_pcb` in the same folder. In `/tmp/fork040/check-elt`, check `log` and `new` before running `python3 summ.py` against `old`. The original 480 s check on one core might have timed out. If so, use the private CLI on that scratch copy with more cores. Build the next production trial from the branch, never the instrumented scratch tree.

The clock worker left uncommitted `pcb_pair/terminal.rs` on its branch `t3/vme-clock-tap-and-third-terminal` at `b74afce9f7`, with evidence in c-2 `~/terminal-resume`. The receiver worker left a progress update on `t3/vme-optical-receiver-pair-recovery` at `3c9e37902d`, with full runs on c-3. The Thor width worker left uncommitted `pcb_route_auto.rs`, `pcb_route_verify.rs`, `pcb_route_auto/contact_width.rs` and a report on `t3/resolve-near-touching-via-and-pad` at `a2df26c74a`. Its c-4 scratch is `/dev/shm/width040`. Two manual links took 223 KiCad findings to 221, with zero opens and no additions. The automatic result is unknown. The ordinary gap worker's scratch is on c-1 in `/dev/shm/ordinarycuts040`. Leave the workers' checkouts intact.

## 28 December, 15:07 UTC. Local comparison

The owner resumed work on the MacBook, mini and Windows PC and excluded Instabox. Leave all cloud machines suspended. Prior measurements on those machines remain historical evidence. The five unfinished Linux trials are unavailable. The branch snapshot is `ab658bd8a1`. Current remote main `eb6940f7a5` is the 0.2.8 merge. Its routing, pair, escape and arena sources match `0217ecba9e`, the original branch point. Other engine files differ, so the 621 and 2 baseline counts still need a fresh comparison.

The project, rules and board files for both VME and Thor match byte for byte across the MacBook and PC. Use the same optimized Cargo profile and the same judge for each comparison. Mac KiCad is 10.0.7 and Windows KiCad is 10.0.8. Keep their results separate and check the Mac outputs again in Windows. Use `target/bench040` on the MacBook, `~/Honey/kelvin-wt/040-finish-bench` on the mini, `C:/kelvin-build/040-finish-28` for the PC source snapshots and `D:/kelvin/bench-runs/040-finish-28` for PC evidence. Every KiCad run uses a private settings and cache folder and a scratch project. The MacBook built the branch and judge in 298 s.

## 28 December, 15:25 UTC. Comparing the same router on three machines

On the MacBook the old coordinator failed to start because macOS has no `taskset`. The Windows runner refused to measure any trial, and the standard parallelism call reported 32 CPUs even in a process restricted to four. Use the native judge on both systems. The Windows judge measures its process with the existing sampler and counts the CPUs in its inherited affinity mask. The Mac uses `wait4`. The coordinator rejects an unavailable core count. Linux still reserves CPU numbers with `taskset`.

After the change the Mac coordinator and a four-CPU Windows trial both routed Sonde, all 48 connections, with copper `d2110980893a` and no new findings. On Windows run the judge under the required affinity mask. KiCad 10.0.8 recorded 1.70 s elapsed and 1.56 CPU seconds for the router. All ten source checks passed. No added tests.

Both builds on both Macs connected all 643 control links in PIC, StickHub, Sonde, Mixer and CM5. Every board had identical copper across all four runs and no new error, warning or lost connection, footprint shape or locked track. For this single pass the MacBook used 339.91 CPU seconds on main and 319.15 on `ab658bd8a1`. The mini used 326.51 and 304.77. Overlapping jobs affect elapsed time. The 20 records are under `target/bench040/arena/runs`, in `mb-stock`, `mb-control`, `judge-mini-stock`, `judge-mini-ab`, `judge-mini-ab2` and `judge-mini-cm5`.

## 28 December, 15:29 UTC. Public boards and first large results

The original Linux folders remain suspended. The local history contained the names and repository links for all 20 public boards, 16 complete paths and a ten-digit key from the SHA-256 of the repository name, a space and the path. The four missing paths each had one matching key in its repository. For each project we selected the last default branch commit at or before 24 December 06:52:52 UTC. The reconstructed set is pinned in [040-finish-public.json](040-finish-public.json). It has 8,719 historical gaps. The judge confirms 136 on OpenRX and 661 on Ocellus. The original source hashes still need comparison when the original records become available.

Run `python3 scripts/router-open.py "$KELVIN_ARENA"` to create the public set in a fresh arena. On this Mac the python.org build needed `SSL_CERT_FILE=/etc/ssl/cert.pem` for that command. A second download of all 20 boards, 20 projects and five rule files matched the Windows copy byte for byte. The script checks the same group digest as the judge and refuses to replace an existing set. It never reads the sealed set.

Both Macs used KiCad 10.0.7 on the MacBook to refill and judge the routed boards. On the mini `ab658bd8a1` finished OpenRX and Ocellus with zero new findings. Main on the MacBook left seven and three gaps respectively. The MacBook at `1ec80c5a41` finished Thor in 499.79 s. All 2,946 connections and 144 pairs closed, with 95.069% of the length together. The two prior narrow connections were gone. No new finding. See `mb-branch-t` copper `6781e3cb4c48`.

On VME `mb-initial-v`, `ab658bd8a1` hit the 1,200 s budget. Both KiCad and a separate connectivity count found 135 gaps in 4,651 connections. It closed 41 of 42 pairs with 92.750% of their length together. Only WR_CLK.MAIN remained open among the pairs. No new errors, eight narrow connections, no lost joins, shapes or locked copper. Copper `7dedfdb2395f`. A fresh comparison with main and a trial of the clock change follow.

## 28 December, 15:36 UTC. Direct comparison against 0.2.8

The current remote main was still `eb6940f7a5` at 15:28. Same MacBook, 14 logical cores available, optimized binaries, 1,200 s per board. Times are indicative because these runs overlapped. The judge used KiCad 10.0.7. It split VME into smaller groups after KiCad's first 499 reports, and its count agreed with the independent count. The inputs matched across binaries, SHA-256 prefixes `57a87b929dd8` and `889b376ab126`.

| Board and build | Open | Connected pairs | Together | New errors | Narrow spots | Wall s | CPU s | Copper |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| VME main | 621 | 7/42 | 2.19% | 0 | 6 | 1204.47 | 1453.11 | `9ed266bc5a16` |
| VME ab658bd8a1 | 135 | 41/42 | 92.75% | 0 | 8 | 1201.56 | 2027.15 | `7dedfdb2395f` |
| Thor main | 2 | 143/144 | 14.24% | 0 | 5 | 925.80 | 1610.36 | `0d755e6d8ffb` |
| Thor 1ec80c5a41 | 0 | 144/144 | 95.07% | 0 | 0 | 499.79 | 805.70 | `6781e3cb4c48` |

Use `mb-stock-v`, `mb-initial-v`, `mb-stock-t` and `mb-branch-t`. Compressed copies have a `.gz` suffix. Uncompressed routed files and records are on the PC in the same relative paths. Both VME runs hit the limit. The branch used 39.5% more CPU time on VME. No board lost a join, a shape or locked copper.

By net function the VME counts on main and the branch respectively were 313 and 50 ordinary, 121 and 45 supply, 119 and 38 length-restricted, 68 and two other paired. The earlier method counted supplies only if they used a poured copper area. It gives the branch 54 ordinary and 41 supply gaps. All 38 length gaps come from 16 missing memory nets. Forty isolated ordinary pads on IC14 are open in both versions. P1V2 regressed from five to ten. If all other pair scores hold, WR_CLK.MAIN needs 94.502% paired length to reach 95% overall. A trial on the old surrounding copper scored 95.59% for this clock.

On the mini with a 900 s allowance per board, both versions produced the same main OpenRX and Ocellus copper as the MacBook main runs. The mini closed 129 and 136 links on OpenRX in 278.13 and 190.30 s respectively. It closed 658 and 661 on Ocellus in 93.99 and 35.05 s. Neither branch result added any finding. Neo-81 reached 400 of 400 on the mini compared with 397 on the MacBook main run.

## 28 December, 15:55 UTC. The VME clock and repeatability

On the MacBook, `mb-branch-v` at `1ec80c5a41` matched `mb-initial-v` exactly, copper `7dedfdb2395f`, 135 gaps, 41/42 pairs and 92.750% together. It used 1,205.47 s wall, 1,604.94 s CPU and 5,602 MB. Both counts agreed, with eight new width warnings, no new errors and no losses. Searching the next via column did not solve the clock by itself.

The first two positions where both wires could change layer lay beyond the area with a 0.2 mm minimum hole. The project requires 0.3 mm there. Checking the actual diameter and drill limits at the proposed position skips both. The third choice at y = 214.274395 mm is valid for one of the three approaches. The diagnostic `clocks1` tried 12 positions per approach. Its paired copper and the first choice with the new check (`mb-pairs3.kicad_pcb`) matched byte for byte. On the saved partial board `diag-clocks1`, KiCad 10.0.7 after refill and the arena measured 42/42 pairs and 95.010808% together, 94.955912% on WR_CLK.MAIN, zero new errors, warnings, splits or loss. This is only the paired stage. The replay clock times the copy. On the next memory pass Kelvin kept 49 nets covering 85 requested links. Verify all of these on the saved full route.

The same `ab658bd8a1` source on Windows with four logical processors and 1,200 s produced different copper `174f4ac84520`, 320 gaps by both counts, six width warnings and no new errors or loss. `pc-branch4-v` took 1,274.24 s wall, 1,629.30 CPU, 5,486 MB peak. The quota inside Kelvin elapsed at 1,202.916 s. The process time also includes reading and writing. Check which complete search passes each machine reached. Do not treat the lower score as equivalent.

On the mini, `judge-mini-main-neo` confirmed main left three links on Neo-81. Sisu went from 26 to one open out of 396 and from 2/6 pairs to 6/6. Wall 393.00 to 364 s. The one LS1 exit is physically blocked under the no-drilling-through-pads rule, as measured in [the Sisu study](040-finish-sisu.md). New warnings rose from six to sixteen. Two off-centre reports remained, four disappeared, ten came from six new via junctions and four were narrow spots. Full records in `judge-mini-main-sisu` and `judge-mini-sisu`.

The local stdio MCP check `target/bench040/place040/check.py` used a shuffled set of D1 through D24 and the optimized `branch-1ec80c` binary. All 72 expected positions and all 46 endpoints in each layout matched. Each undo restored every byte of the saved input and each redo restored the placed file. Independent KiCad 10.0.7 checks of all 12 copies in `place040/oracle` found zero errors, warnings or opens.

## 28 December, 16:04 UTC. Trace fences through the agent shorthand

The `do` tool on `1ec80c5a41` rejected `follow=` even though direct `board.stitch_vias` worked. With the new parser, `stitch GND along=trace trace=UUID offset=1 spacing=2 follow=true` runs the same command. On the scratch build `lab4b`, the direct call, JavaScript and shorthand all placed 12 vias with the same association, pitch and offset. One undo removed all 12. Both trace commands refused the single-layer case. The earlier `stitch GND spacing=2` retained its separate copper-area check. Run `target/bench040/fencedsl/check.py` with the absolute binary path. No permanent test added.

The mini's matched 900 s Zynq runs left 549 of 1,243 open on main (`7b0759ab3e97`) and 433 on `ab658bd8a1` (`1a7526453a4d`). The main run hit its internal limit before 900 s. The raw KiCad reports on the branch flagged 29 additional length and 32 skew errors. The length list stopped at 199. On copies with the rules partitioned into four disjoint net sets, KiCad 10.0.7 showed 362 length errors before and 342 after, 85 skew and 95 footprint overlap errors in both. No new error by net and measurement. The original records keep their raw counts. Check the partition on KiCad 10.0.8 as well.

## 28 December, 16:25 UTC. The first saved route

On VME at 1,200 s, identical optimized binary `branch-drill` (engine `c2f5f8a934`, shorthand in `0faca95dd0`) produced copper `85cdc1d57c1a` on both Macs. KiCad 10.0.7 and a second count agreed on 248 open, eight new width warnings, no new errors and no lost joins. MacBook `mb-drill-v` used 1,205.35 s wall and 1,873.22 s CPU. Mini `judge-mini-drill-v` used 1,093.60 s wall and 1,858.72 s CPU. The clock now connects. Both SansDAC pairs were present before negotiation and absent at the end. That leaves 40/42 pairs, 90.639% together. The 248 gaps include 24 memory gaps, down from 38, but 218 ordinary and supply gaps. Do not present 135 as the latest result.

Two Windows runs of `ab658bd8a1` at 1,200 s disagreed. `pc-branch4-v` left 320 and `pc-branch2-v` left 4,651 with no new tracks. The second count on two cores confirms 4,651 despite the truncated raw report. The two-core run used 1,234.47 s wall, 1,053.42 s CPU and 3,208 MB. The first reliable save must happen before a long search. In contrast, when judging the same Mac copper the PC confirmed 621 and 135 on VME and two and zero on Thor. KiCad 10.0.8 on Windows also confirmed the four disjoint Zynq rule groups with 542 errors before and 522 after, no new failures by net and measurement.

On a copy of the 135-gap board, a 25 µm exit grid followed by a 50 µm search connected IC14.E12 and R19 to existing copper on signal layers. KiCad 10.0.7 after refill found 133 gaps and unchanged errors and warnings. The source is `target/bench040/exitjoin/graph.py`. This is a feasibility check. The two paths use five vias and 133.36 mm.

The first contact repair in `mb-center1` kept Sisu at 395/396, six pairs intact, zero new errors and two new width warnings. The old result had 12 off-centre ends and four narrow spots. The two remaining spots are SW17 pad 2 and a +3.3V neck on In3.Cu. Shifting the adjacent signal via 75 µm solved the neck in a separate KiCad copy.

The shipping command at `0faca95dd0` passed the direct, shorthand and JavaScript fence cases. The STM32C011 pin swap moved TIM3_CH2 from A2 to B3 in KiCad exports. Undo restored both assignments. Six copies under `target/bench040/pin040` had no DRC errors or gaps, with 12 pre-existing ERC reports. The app interaction remains to be checked.

## 28 December, 16:55 UTC. The first 19 public boards

Remote main was still `eb6940f7a5` at 16:55. On the MacBook the 19 public boards other than Zynq had 7,476 connections, with 61 gaps on main and one on the candidate. Complete boards rose from 12 to 18. Of the 12 boards main finished, every one also finished here, each in less wall time in this run. The machines were shared. The observed times do not establish a speedup. Apple IIe, Koppar, Radian, Ocellus, OpenRX and Neo-81 all finished. Both counts agreed. No new errors or split groups. The 900 s runs used `mb-public-stock` and `mb-open-main-2` against `mb-open-seed` and `mb-center2`. The latter two used the same `branch-seed` binary before the SW17 change, including experimental early save and distance skew eligibility. Zynq is still running. It accounted for 455 of main's 516 public gaps.

Sisu retained 395 of 396 and six pairs on copper `ae60f176aee2` in 474.49 s wall and 845.55 s CPU. The contact repair removed all 12 off-centre warnings and two of four width warnings. The custom pad at SW17 still had a thin connection. At `f45cf28465` the router also recognises a via that the width check identifies on a custom pad even when the approximate hit test misses it. Replaying the last repair from the original 16-warning copper left one width warning in `contact-replay/c6-id`. A manual 0.15 mm diagonal across the remaining +3.3V neck cleared the last warning after refill. Neither result counts as a fresh automatic run. All 10 source checks passed. No tests added.

With 560 seconds requested on the mini, `judge-mini-mid-pre-v` and `judge-mini-mid-seed-v` confirmed 375 and 296 VME gaps with no new errors and 9 and 7 width warnings. The programs stopped after 451.37 and 453.26 s. The unfiltered early save never published, so attribute none of the 79 connections to that change. The isolated copper check compared the first vertex, which moves when a via cuts the edge of the same disconnected region. `mb-pilot7` removed pairs five times and still could not save. On exactly the unpruned first placement, refilled KiCad 10.0.7 counted the same 28 isolated copper errors by zone as on the stripped input, no new error and one new width warning. Check geometric containment one island at a time and retain the whole-board guard.

The 1,800 s diagnostic `mb-frames-v` closed 42/42 pairs at 95.0108% together, left 260 gaps with nine width warnings and no new errors, and took 1,798.77 s wall, 2,617.76 CPU and 5,343 MB, copper `cb3da2ec150d`. It used a stored negotiation experiment. The 1,200 s result remains 248 open at 90.639%. A replay after 19 rounds that first removed ordinary tracks along a cut kept all 42 at 95.0108% but left 308 open. The 19-round replay excludes the initial routing time.

## 28 December, 17:13 UTC. All 20 public boards

The MacBook runs compared main `eb6940f7a5` with the candidate under the same 900 s limit and KiCad 10.0.7. The records are in `target/bench040/arena/runs`, main in `mb-public-stock` and `mb-open-main-2`, candidate in `mb-open-seed` with the Sisu result from `mb-center2`. All 20 records have the same router SHA-256, `b19fa03092169beac805df4f0cfc11d56068d5594ec347a792bb733af941493e`. Rerun after the latest changes for the final comparison.

| Measure | Main | Candidate |
| --- | ---: | ---: |
| Fully connected boards | 12/20 | 18/20 |
| Missing connections out of 8,719 | 516 | 434 |
| Missing on Zynq | 455 | 433 |
| Missing on the other 19 | 61 | 1 |
| Time across all 20, seconds | 3,046.8 | 2,655.0 |
| Time on the 12 main finished, seconds | 890.8 | 737.8 |

All 12 that main finished stayed complete and took less time individually. The six new finishes were Apple IIe, Koppar, Neo, Ocellus, OpenRX and Radian. Sisu took 474.5 s against 340.7 s and Koppar 27.3 against 22.6. The machine ran other work during these single measurements. Zero broken joins. The two Sisu width warnings were the only new warnings.

The raw Zynq score named 152 length and 49 skew errors as new. The board exceeds KiCad's 199-entry limit for length. The four non-overlapping groups of timing rules in `zynq040/mac-seed-complete/check.py` found 362 length, 95 courtyard and 85 skew errors before and 344, 95 and 85 after. The full comparison in `logs/mac-seed-complete.log` had 18 removed and zero added. The same 433 gaps on the mini hid an exchange of two pairs. The late distance trial gained one and lost another. It stays out.

The Sisu trial `judge-mini-c8-sisu` ran the full route on the mini in 382.07 s wall, 789.12 CPU and 1,592 MB peak. It left the same one LS1 gap, closed all six pairs and removed the last two warnings. Copper `96239d77bf34`. It added one short diagonal inside the same +3.3 V zone on In3.Cu. A replay of the original output with 16 warnings in `contact-replay/c8-necks` removed all 16 as well. Check the production version and KiCad 10.0.8 separately.

A clipped patch of isolated copper can have a new first vertex. For each moved marker, `ada0c08c93` checks that the zone and layer match and the new outline minus one unused old outline is empty. On `mb-pilot8` that corrected all five false rejections. KiCad found the same 28 isolated patches and no new error. The first saved VME route retained 202 connections versus none on the failed short run. This was a replay of the first stage, before general routing. The timing probe in `cut-probe/round8/log` compared four prefixes of the same VME route. All four answers matched. `9b75589435` cut the number of zone refills from 22 to 5 and the time from 14.33 to 7.13 s.

On the same VME round 26, adding vias into isolated copper and wiring to nearby vias on other layers gave `mb-r26-feed` 292 gaps against 307 on `mb-r26-strap`. The replay held all 42 pairs at 95.011% together, no extra errors, nine width warnings. It still discards successful repairs when a previously connected group splits. `exitlate/clean.tsv` independently found 24 further joins on the 225-gap diagnostic layout. These are separate measurements.

## Production zone repair and first VME save, 28 December 17:27

On 040-finish at `e5617c1a6d`, `mb-pour-s` took 331.27 s wall, 708.19 CPU and 1,608 MB peak. It made the same copper as the mini trial, `96239d77bf34`. Both the Mac and Windows KiCad 10.0.8 replay `wcheck-pour-s` found 395/396 connections, 6/6 pairs, no new errors, no new warnings and no lost joins. The unresolved gap is LS1. Ten source checks passed. Remote main moved to `6b5bc85751` with the case design work. The routing code is unchanged since the measured `eb6940f7a5`.

A 360 s mini run saved 206 VME connections, copper `3c71bd532e2f`, in 244.40 s before the next phase could start. The independent count found 4,445 open in both `judge-mini-pour-short` and Windows `wcheck-pour-short`. Native KiCad stopped counting at 3,539 for this route and 3,745 on the input. One new width warning and zero new errors. The Windows settings check still reports the same pre-run timestamp described below.

The scratch mesh can now bridge a split filled area and feed a newly isolated piece of copper before removing good routes. From saved pre-prune rounds 12 and 26, `mb-r12-split` and `mb-r26-split` left 224 and 233 open, all 42 pairs connected, 95.011% together, no new error or lost join, 7 and 9 new width warnings. These took 99.43 and 105.25 s after restoring the round. Neither includes the search that produced that round. Full production VME, identical copper across core counts and fewer than 135 gaps together remain unproven.

## Checking VME after each group of short routes, 28 December 17:40

The four focused tests in `logs/test-prefix9` passed on the build with the early save and the zone width repair. They cover old clearance data, a change that cuts ground copper, locating that cut and rejecting a cancelled offer. No tests added. The ten source checks passed again on the initial bridge code.

The branch now has the bridge method and a save after negotiation round 12 at `7cf18d8d40`. Rounds here start at zero. The scratch test of round 7, `mb-r7-split`, left 236 gaps and 11 new width warnings. The round 12 result had 224 gaps and seven. About half of the latter gaps are at the large chip or its memory signals. The scratch run `mb-r12-near` checked the closest ends, joined them along a surface where possible and searched for one legal hole that both surfaces could reach. It tried 32 routes, split failing groups, saved each improvement and left 192 gaps on both counts in 243.93 s after restoring the saved search. All 42 pairs remained connected, 95.011% together. KiCad 10.0.7 found zero new errors, seven width warnings and no lost joins, copper `8737c1513c34`. Check the short links on a fresh run and with KiCad 10.0.8.

On Zynq, `judge-mini-lead10` left 515 gaps and one new sliver warning. The two batches offered 32 and 58 pairs, with six and eight accepted. The uncapped checks in `zynq040/mini-lead10-complete` found 542 existing errors before, 517 after, none added. This loses against 433. The next experiment finishes the two ends before checking each pair.

## An independent check of the short routes, 28 December 17:52

KiCad 10.0.8 on the Windows PC read the saved Mac replay, refilled it and confirmed 192 open connections by both counts, with seven new width warnings and no new errors or broken groups. See `wcheck-r12-near` on D and `mb-r12-near` on the MacBook, copper `8737c1513c34`. On `040-finish`, `5e47ebea8d` carries those short links and the earlier bridges through later attempts. The optimized build and all ten source checks pass. The full automatic run still has to reproduce the replay.

The two-core Windows control for the earlier `e5617c1a6d` saved only the first 202 joins. In `pc-pour-2-v`, the independent count is 4,449 open and the capped count is 3,543. Copper `06bbd3a6d64e` had one added width warning, no new errors and no lost joins. The limit was 1,200 s. Wall time was 1,204.56 s and CPU time 1,532.45 s. This build had neither the fixed round nor the bridge changes.

A separate VME routing experiment in `target/bench040/bothends` found reachable via positions at both ends of 36 of 92 long IC14 gaps. Of those, 33 had a common reachable inner layer. Five connections on a copy lowered 192 to 187 with no new KiCad 10.0.7 violations. This is a sample and still needs the pad group check. On Zynq a separate local experiment in `zdelay` closed a timed pair on a copy of the 433-gap board with a 0.70 mm triangular bend. The four uncapped checks found no added issue. Neither experiment is in production.

## First automatic VME route over the pair target, 28 December 18:05

Starting from the arena input, the optimized MacBook build of `7cf18d8d40` produced copper `09be98ac567c`. In `mb-span-v` both counts found 224 of 4,651 connections open. All 42 pairs connected and ran together for 95.011% of their length. The 1,200 s run took 1,204.61 s wall, 1,690.40 s CPU and 5,773 MB peak. KiCad 10.0.7 found seven new width warnings, no new errors and no lost groups. The copper matches `mb-r12-split` byte for byte by the arena's normalized hash. This is 397 fewer gaps than main's 621. The earlier 135-gap result connected only 41 pairs, so the remaining goal is to keep this pair quality and beat 135.

The mini completed the earlier `e5617c1a6d` with 141 gaps in 1,092.25 s, 1,643.24 CPU seconds, peak 2,896 MB. Both counts agreed on `judge-mini-pour-v`, copper `f88d169b8e40`, nine new width warnings and no new errors or lost groups. SansDAC BCLK B1 stayed open. The 41 pairs gave 92.904% across 42. The Windows two-core run of that source stopped with only the initial routes saved. The new fixed round still needs the two-core check.

On Zynq, `mb-lead12` and `judge-mini-lead10` had the same copper `0e43307841c4` and 515 gaps. The capped lists differed on identical geometry. The full rule groups on that copper removed 25 existing length errors and added none. This still costs 82 joins against `branch-seed`.

## Full run with short connections, 28 December 18:16

Starting from the original stripped VME input, the MacBook build of `5e47ebea8d` saved copper `8737c1513c34` in `mb-near-v`. Both independent counts found 192 of 4,651 open, 429 fewer than main and 32 fewer than `7cf18d8d40`. This is the same copper as the earlier checked replay on Windows. All 42 pairs connected and ran together for 95.011% of their length. No new errors or lost joins. Seven new width warnings remain. Time limit 1,200 s, wall time 1,204.71 s, CPU time 1,857.00 s and peak memory 5,417 MB. This does not beat the earlier 135 gaps with one pair open. On the mini, `mini-near-v` reported 192 too but could not write the output for lack of space. It does not prove repeatability. I moved our inactive compressed outputs to the PC after checking their hashes. The older four-core Windows control `pc-pour-4-v` had 272 open, nine new widths, no new errors or lost joins and copper `cf5e85c79637`.

The integrated `5e47ebea8d` memory bus check in `target/bench040/bus-recheck` matched 8 of 8 signals independently at 43.739692 to 43.739701 mm. The target was 43.7397 mm with a 0.1 mm tolerance. The shortest signal began at 35 mm and reached 43.739692 mm. Locking both neighbours limited it to 40.670414 mm. All 13 locks survived. Undo restored all 24 original segments and their IDs and redo restored the 612 tuned segments. The four KiCad 10.0.7 runs found no errors or open connections and ten identical library warnings. See `run.sh`, `measure.log` and `drc.log`. This repeat did not use KiCad 11.

## VME search speed and Zynq timing, 28 December 18:34

The via index in `63ed0ca503` checks holes already used by this net. On the MacBook I loaded the same paired and length-controlled copper from `vme5` in both diagnostics. `cmp` passed on every `via14/rN.json` and `via15/rN.json` for N from 0 through 12. The old code reached round 12 in 345.946 s and the index in 301.171 s, with 2,288,946,503 search steps, 214 conflicts and 20 pending connections on both. Both reached the same first checked offer with 224 actual gaps, at 415.24 and 361.73 s. The runs had different background load. I stopped each after that measurement, so neither is a final arena result. The standalone check compared 587,246 via positions.

The `mb-r12-inner` replay on the MacBook allowed inner signal layers that carry small copper areas. It found nine routes and kept seven, giving 185 gaps by both counts, 42/42 pairs at 95.011%, seven new width warnings, no new errors or split connections. Copper `737fda14ad63`, 421.62 s after restoring round 12. This still needs a fresh run. A separate KiCad replay in `areapaths` lowered the earlier 192 to 182 using five new vias and five links to existing copper. No net gained gaps. It did not check the full pad partition.

Zynq on the mini used a separate diagnostic build, `lab15` with `EARLY_GROUPS=01 JOIN_EARLY=1 PITCH_LEADS=1 APEX=1 HARD_LEADS=1`. It routed pairs with strict timing early and used pointed bends where a flat cap would separate them too far. The saved run `mini-pitch15` took 808.33 s wall, 2,227.89 CPU and 1,289 MB peak under the 900 s limit. `judge-mini-pitch15` confirmed 410 of 1,243 open instead of 433 on the previous candidate and 549 on main on this machine. Copper `45cd0e269ab4`. Eleven of 109 pairs were complete. The raw arena still lists 142 new length and 32 new skew findings. In `zynq040/mini-pitch15-complete`, KiCad 10.0.7 checked the 246 length rules in four disjoint groups below the 199 finding limit, with the same other errors in all four. Input 542 errors, output 504, 38 length errors removed, none added. The saved `input.txt`, `output.txt` and `added.txt` have the counts and identities. This change is not yet in the branch.

## VME on both Macs and the Zynq memory byte, 28 December 18:46

The mini repeated the MacBook run of `5e47ebea8d` from the stripped input. The saved boards from `mini-verified-v` and `mb-near-v` are byte-identical (SHA-256 prefix `6a33a12da1d71ae09`). The mini used 1,087.95 s wall, 1,795.69 s CPU and 3,319 MB peak of its 1,200 s allowance. Both runs reached the time limit with 192 gaps.

The diagnostic `mb-r12-area` began at the same round 12 as the short-link replay. It took 601.17 s after restoring that state. The first checked board had 224 open, then 192 with short links, 185 with longer links between two vias and 175 after joining pads to the main filled area on their net. Both judges counted 175. All 42 pairs connect with 95.011% coupled length. KiCad 10.0.7 reported seven new width warnings, zero new errors and no lost joins. Copper `c4110a70fbbe`. On a separate copy of the 192-gap board, `contact-replay/rotated19` cleared the seven warnings by extending six contacts and exchanging the legs of one bend without changing its length. It left all other counts unchanged.

The Zynq experiment `target/bench040/bytezero` connected the eleven signals of the first PL byte on a copy of the stripped board. KiCad reported 2.42 ps of skew against a 5 ps limit and both strobes at 260.01 ps. All 734 ground pads kept their groups. Some exits were placed by hand. In another diagnostic `mb-tripac19` proposed 46 address and control lines before the general search. Only 23 survived the ground checks. Neither experiment counts toward the arena result.

## Checking the same VME route with a faster via search, 28 December 19:04

The round 12 replay `mb-r12-mask` cached the places where holes cannot fit. It kept the same copper as `mb-r12-area` (`c4110a70fbbe`) and took 331.79 s instead of 601.17 s. Both counts were 175, with no new errors, seven narrower contacts and 42 of 42 pairs at 95.011%. These times exclude the first twelve routing rounds. The two-core Windows run of `5e47ebea8d` from the original input stopped at 235 gaps in 1,215.84 s. All pairs closed at 95.006%, with eleven narrower contacts. The two Macs had 192 gaps on the same input. The PC and Mac pair routes differ by seven versus eight short segments on two nets. The 5,590 DDR items match exactly.

Kelvin's seven automatic contact edits on the 192-gap board produced `contact-replay/seen22/tested.kicad_pcb`. Independent refill in `final22` took the finding count from 270 to 263 and changed nothing else in the counts. The sequential check rejected both copies for the same twelve nets because it compared fills against each supply routed in isolation. The mesh check passed. The new checkpoint path checks the original board and the previously accepted board, including pad groups, the counts by net, the surviving violations and the high-voltage rules.

The Zynq run `judge-mini-leads19` left 419 open. The raw KiCad report appeared to gain 103 length and 49 skew errors. Splitting the rules into four groups to stay below KiCad's cap gave 362 to 330 length errors, 85 to 85 skew errors and 95 to 95 courtyard errors. No new violation survived the comparison.

## Which routes to keep and when to check them, 28 December 19:17

Two versions rerouted contested paths before resolving the remaining conflicts. Keeping the signal routes in preference to supply branches gave 173 gaps on `judge-mini-r12-prune12` in 335.68 s. Both counts agreed, 42 pairs at 95.011%, no new errors, no lost joins, nine new width warnings, copper `5c40d148421d`. The other order had fewer missing connections before refill, 115 against 132, and more after, 189 against 173. These are replays from round 12. On Windows the independent KiCad 10.0.8 run `wcheck-r12-mask` reproduced 175 gaps and the same seven warnings on the Mac replay.

The four-core Windows run of `5e47ebea8d` returned the initial checked timed routes only. `pc-near-4-v` reached the limit in 1,206.26 s with 1,678.58 s CPU and 5,569 MB peak. KiCad listed 3,543 unconnected items, and a separate pad count found 4,449. The report says 4,413 requests untried. No new errors, one width warning, no lost joins, copper `06bbd3a6d64e`. This fails the same-copper check against `pc-near-2-v`. The two Windows routes retained identical paired copper with 1,363 items. The separate Mac difference on two pair ends is real. `fork235/tips/tips.rs` on the PC gave equal magnitudes for the sine and cosine at both diagonals. On the Mac the cosine was one unit in the last place larger. Test an integer comparison of the two projected steps separately from the deadline.

`c6a5bc4c51` and `d591c94ba8` implement the longer links, pad-to-fill routes and width edits. All ten source checks passed. Run the originals with `mb-links-v` and `mini-links-v`. The preliminary checks on Zynq found legal places to drill for both previously obstructed PS1 pads when using the actual 0.25/0.15 mm minimum via. The two short tracks still need to reach their destinations.

## Full VME with contact repairs, 28 December 19:29

Starting with the stripped board, the MacBook run `mb-links-v` of `d591c94ba8` closed 4,476 of 4,651 connections. Both counts found 175 open, down from 192 on the previous full run and 621 on main. All 42 pairs were connected and 95.011% of their length ran together. KiCad 10.0.7 found no new errors or warnings and no previously connected pads separated. Copper `b16c3f8793e2`, 1,203.64 seconds wall, 2,257.48 seconds CPU, 6,762 MB peak, 1,200 second limit. The run reached the limit. The mini repeat and Windows checks are pending.

The separate round 12 replay `mb-r12-sort23` tested the grouping in `ed878b92a0`. After a failed check it separates the proposed routes closest to the new gap and checks the rest together. The number of full checks fell from 36 to 21. Both counts gave 174 open, 42 pairs at 95.011%, no new errors or warnings, no lost connections, copper `06b0b938f3ee`, 286.41 seconds without the first 12 rounds. The 45 paths removed for loose ends span 22 nets. Of those, 16 still account for 47 open connections. This is a place to investigate, not 47 guaranteed fixes. Scripts and counts are in `target/bench040/trim174`.

## The two Macs agree on VME and two memory groups pass in isolation

Both full VME runs of `d591c94ba8` at 1,200 seconds produced copper `b16c3f8793e2`. In `mb-links-v` and `judge-mini-links-v`, both counters left 175 of 4,651 connections open. All 42 pairs connected and ran together over 95.011% of their length. Neither lost a join or added a KiCad 10.0.7 error or warning. The MacBook used 1,203.64 s wall, 2,257.48 s CPU and 6,762 MB. The mini used 1,096.71 s wall, 2,178.10 s CPU and 3,363 MB.

A replay from the same twelfth round of VME allowed a short trace to end inside a via or the end of a track when its centre missed the fine grid. The result improved from 174 to 171 open, with no new findings and unchanged pair figures. See `mb-r12-sort23` and `mb-r12-ends27`, copper `7fd17c8c57f9`. It still needs a complete run. Separate scripts on the earlier board moved two blocking vias and closed two more connections. That result needs an automatic search.

In `mini-pair26`, a joint search connected two complete 11-signal groups on the stripped Zynq board. KiCad 10.0.7 on the MacBook counted 340 length errors instead of 362 and 69 skew errors instead of 85. The same 95 courtyard errors and 333 warnings remained. These counts come from the four partitions of `memory26-both` to avoid the report cap. The complete router has yet to reproduce them. A third group split the ground pour. The trace alone reproduced the extra gap in `splitps0`. Removing that trace and its via restored the original ground connections.

## VME endpoints and the first full memory-board trial, 28 December 20:15

In `d6b4b81f88`, both platforms now use the same sine, cosine and inverse tangent calculations when choosing a diagonal pad exit. On all 16,929 projections in `diagonal27/bits.rs` the old direction checksums differed. Both hosts now give `42e3436927b56fa5` for direction and `db6cd703c1bcc7ba` for coordinates. At the start of the four-core Windows run `pc-clock28-4-v`, the first four conflict counts now agree with the Mac. The deadline still matters.

`7ea185811f` accepts an endpoint inside the copper on the right layer. After the 171-gap replay, `mb-pass30-trade` made one short join between two sections of P1V2, then moved a via on a different signal to free an exit. Both counts found 169 missing out of 4,651, all 42 pairs at 95.011%, no new warnings, errors or splits, copper `87d3baa88607`. This started from the previous board. It cannot stand in for a fresh run. The trial changes after 171 are still separate.

On the mini `mini-memory28-full` took 797.11 s on Zynq and left 424 of 1,243 open (main on this machine left 549). Only three of 109 pairs finished. `memory28-auto` checked four portions of the rule file to get around KiCad's reporting cap. Length errors fell from 362 to 319 and differences in travel time from 85 to 69. The 95 existing courtyard errors remained. The 333 warnings fell to 321. Shortening a connection changed the measured length on 158 existing findings. No additional rule failed by signal.

Isolated checks `memory30ps` and `memory30pl` kept respectively one and two groups of 11 on clean input. The first removed 11 length and 7 timing errors. The second removed 22 and 20. All other error and warning counts held. Counting the earlier result, four different groups now work across separate runs. In `dqs30` rerouting one data line by hand gave both parts of a blocked clock 255.71 and 255.50 ps, inside 254 to 256 ps. This makes simultaneous selection worth testing.

## Full VME on the Mac and PC, 28 December 20:31

`mb-landing-v` started on the original stripped board. With `7ea185811f` it reproduced the replay exactly, copper `7fd17c8c57f9`, 171 gaps by both counts, all 42 pairs at 95.011%, no new errors, warnings or splits. At the same 1,200 s limit, main left 621 gaps, routed seven pairs and had six new warnings. The new run closed 450 more connections, 72.5% fewer gaps. It took 1,202.12 s wall and 1,997.81 s CPU, with 4,897 MB peak memory.

On the PC four assigned CPUs ran `pc-clock28-4-v`, the build of `d6b4b81f88` with stage timings. The first 13 rounds followed the Mac. The router saved a checked route at 1,056 s. At 1,200 s it had 192 gaps by both counts, copper `8737c1513c34`, all 42 pairs at 95.011%, no new errors or split joins and seven new connection-width warnings in KiCad 10.0.8. Wall time 1,227.27 s, CPU 1,844.66 s, peak 5,285 MB. The original two-core PC run on the earlier router had 235 open, the four-core run 4,449. Recheck the two CPU counts on the same revision before attributing the whole difference to the trigonometry change. The Windows settings check still reports the same change at 08:37:26, before the run.

On the saved 171 board `mb-pass31-wide` joined the two P1V2 sections and moved two vias. From round 12 instead, `mb-r12-wide31` freed three chip pads by moving only vias and leads in the new route. Both results have 168 open, no new errors or warnings, no split joins and 42 pairs at 95.011%. The first has copper `137ac771439d`, the second `3cb6f9b2d8ec`. The second pass must consider track ends created by the pad-to-area routes. On the earlier 169-gap copper, `bound169` proves 49 of 78 ordinary IC14 pads trapped if tracks stay fixed, assuming through holes and the minimum allowed trace. Ignoring all movable copper gives a pad-clear first step for every one. This is a limit on additions alone.

On Zynq, `mini-outer31` selected all four memory groups together in 113.70 s. KiCad's split check `memory31outer` on the isolated 44 routes found 318 length errors instead of 362, and 52 timing differences instead of 85. The other 95 errors and all 333 warnings are unchanged. `mini-rev31` selected 33 signals including a fifth group, PS2, which conflicted with PS3. Its independent check removed 60 rule failures. The four together have yet to hold beside the whole board.

## Rechecking Wren and counting every Zynq rule, 28 December 20:49

KiCad 10.0.8 on the PC independently refilled the MacBook routes in `wcheck-landing-v` (171), `wcheck-links-v` (175) and the partial trial `wcheck-pass31` (168). All three had 42 of 42 pairs at 95.011%, zero new errors or warnings and no broken joins. The Windows route at 192 with seven width warnings differs because of the route it reached before the deadline. Both versions of KiCad agree on the saved Mac copper.

On the MacBook, `mb-anchor33` restarted from the 168-gap board `mb-r12-wide31`. A short link to an existing track removed one gap. The router then tried using nearby through vias already attached to each end, or looking for a free site aligned with the main grid. It connected seven more of 11 proposals on inner layers. Both counts found 160 open, 42/42 at 95.011%, zero new errors or warnings and no broken joins. Copper `bf6247a3401d`, 172.11 s wall, 439.23 s CPU, 3,878 MB. This is a follow-up trial. Two independent constructions on the 168-gap board showed ten more power and ground connections with no new holes (`pours32/outside.add`) and three on the A5 memory signal by moving six A2/A3 items (`wren-mem32/center`). The private KiCad refill retained the same 263 findings in each case. These counts overlap and cannot be added together.

The mini routed Zynq from the stripped input in `mini-memory32-full`. The solver retained three groups of 11 signals each. It took 810.80 s wall, 2,109.23 s CPU, 1,571 MB and reached its internal stop. `judge-mini-memory32-full` confirmed 386 of 1,243 open by both counts, down from 424 in the previous experiment and 549 on the same mini with main. It closed 15 of 109 pairs, 11.18% together. No joins lost or new warnings. Copper `6af8b5137a53`. The raw judge reports 63 length and 16 skew errors as new. KiCad stops after 199 length reports and changes which items it lists when connected tracks replace empty pads. The four disjoint checks in `zynq040/memory32-auto` counted every rule against the same refill. Length errors fell from 362 to 293, skew errors from 85 to 62. The same 95 courtyard errors remained. Comparing by net and rule found zero additions. Warnings fell from 333 to 321, zero additions by item.

A front-layer route for PL DQS1 passed both timing windows on two copied boards in `z-fast32`, with 255 ps per side and at least 0.2879 mm between them. In `mini-surf34` the same path blocked every exit for DQ12. Only the isolated pair is proven.

The timing replay on the mini kept the same 49 connections. Filtering the tracks before copying them and avoiding a copper sliver calculation when its check is disabled took 105.26 s wall and 168.21 s CPU against 110.03 s and 181.76 s. Start board and route list were byte identical, hashes `0df009c29693` and `a19b129bdb10`.

## Moving vias to clear exits, 28 December 20:53

On `040-finish`, `d2dda3f` considers a through via only if this job added it. Both ends and every straight track taken back to move it must belong to the job. The router reconnects both leads before submitting a change to the full refill and connectivity check. It leaves paired and length-constrained signals alone. A second search starts from nearby ends of the tracks just connected to a power or ground area.

Starting from the stripped board in `mb-transfer-v`, both counts showed 167 of 4,651 open, 454 fewer than main. All 42 pairs connected, 95.011% side by side. KiCad 10.0.7 found no new error or warning. No lost pad group, lock or shape. The 1,200 s limit stopped the search. Wall 1,203.22 s, CPU 2,098.19 s, 6,887.5 MB peak. Copper `b3f76143634b`. The ten source checks passed. PC and mini runs at 1,800 s are separate controls. The Windows user-files check still reports the same pre-existing timestamp as before these tests.

## Where the remaining Wren connections go, 28 December 21:08

On the saved 160-gap route, looking beyond the two items that KiCad puts at the ends of a gap found vias on both separate sections of the same net. Joining them on a signal layer took the independent count to 150 in `mb-groups35` and 149 on the next pass in `mb-sites35`. KiCad 10.0.7 and the separate count agree. Both keep all 42 pairs, 95.011% together, without new errors, warnings or lost pad groups. Copper starts with `5faa0acd5987` and `351546dfa1fd`. The second pass added one P1V2 connection. Looking at nets without fills found no extra connections. These runs read saved routes and do not count as full results.

Of the 149 remaining gaps, 88 are ordinary signals, 41 are supplies and 20 have length rules. IC14 accounts for 75, 12 and 10 respectively. Of all 88 ordinary gaps, 38 have no existing router copper. The source is `classes040/mb-sites35.tsv` under the Mac benchmark folder. The remote head of main is still `0e9b030d8f` at 21:06.

For Zynq, adding a through via 0.50 mm west of the ground pad at (113.35, 61.65) on a copy of the fourth memory group brought ground back to its initial 23 openings. All 11 data and strobe connections survived. The 19 new drills clear all pads by at least 0.154 mm. Separate scratch searches on the 386-gap board closed 20 storage connections and both legs of one pair between opposite faces. A whole-board run still needs to prove the three changes together.

## Using existing vias from either end, 28 December 21:14

The full route in `mb-clusters-v` left 161 of 4,651 open on the MacBook. KiCad 10.0.7 and the second count agreed. The same machine left 167 on the previous build and 621 on main. All 42 pairs joined, 95.011% of their length together, no new errors or warnings and no lost shape, lock or pad connection. The 1,200 s run took 1,201.59 s wall, 2,158.24 CPU and 5,634 MB. Copper `17260bdbec15`, binary `8f2f3533d506`. The endpoint search is in `a86956defb`. The next build also measures the timing changes.

Replaying the fixed Wren connections compared `mb-time32-base36` with `mb-time32-fast36`. Avoiding the first duplicate world rebuild and sharing scratch tracks moved 116.52 s to 102.53 s. The two executions produced identical SHA-256s for both copper and route records, each with 32,860,620 collision pairs and 49 accepted routes. Rebuilds fell from 1,346 to 1,010. This is one pair of measurements under concurrent load.

The Zynq `mb-mend37` trial found its own through via 0.40 mm west of the separated ground pad. It kept the 11 signals of PL byte 1. The full rule count in `memory37mend` fell from 542 to 522, removing 11 length and 9 skew faults with no new faults. The 333 warnings stayed the same. This is an isolated byte on the stripped board.

## Matching Wren on three machines, 28 December 21:34

At `d2dda3f26e` the MacBook with 14 cores, the mini with 10 and the PC with four all wrote copper `b3f76143634b60` with 167 of 4,651 connections open. The judge counted all 42 pairs connected, 95.011% together, no new errors or warnings and no broken groups. The MacBook took 1,203.21 s at a 1,200 s limit. At 1,800 s the mini took 1,695.60 s and the PC 1,805.22 s. See `mb-transfer-v`, `judge-mini-transfer-v` and `pc-transfer-4-v`. This checks agreement on this route. More time can still let a slower machine reach another checked draft.

The PC rechecked the MacBook's full 161-gap route `wcheck-clusters-v` and its 149-gap continuation `wcheck-sites35` with KiCad 10.0.8. Both counts and copper hashes match. In two more continuations on the MacBook, a 25 µm grid in reverse layer order reached 148 in `mb-groups39`, then allowing power connections on layers with large copper areas reached 141 in `mb-inner39`. Both kept the pair figures, broke no groups and added no errors or warnings. The latter used two layers that normally carry power. It needs a check of which areas the traces cross before use. Neither is a fresh route.

On the 149-gap board, 75 of 88 open ordinary signals have an end at IC14. A geometric search at the 74 distinct pads found 13 possible exits without moving a track, six after moving one and three after moving two. The other 52 have no exit in this sample. `signal39/choices.tsv` has the five complete paths found so far. A separate manual experiment in `memory38` closed six gaps by routing A5 and RASN with their resistor branches. KiCad 10.0.7 counted 143 open and the same 263 existing findings. Moving A6 as well split P0V85.

On the stripped Zynq board, `mb-tree39` connected ten storage signals and restored the ground connections. `memory39tree` counted 352 length errors instead of 362, 85 skew errors, 95 part clearances and the same 333 warnings. The five pairs in `mb-socket39` removed ten length and two skew errors and added five warnings where their wires ran 0.6171 mm apart against a 0.18 mm limit. Both are isolated experiments.

## Wren on ordinary signal layers, 28 December

The full MacBook run of e6b04e5f8d left 150 of 4,651 connections open. Kelvin and KiCad 10.0.7 agreed. That is 11 fewer than a86956defb and 471 fewer than main (75.8%). The input, budget and judge match. All 42 pairs stayed connected, with 95.011% of their length together. No new error, warning or broken connection. The run hit its 1,200 s limit at 1,203.47 s wall, 2,335.80 CPU s and 5,528 MB peak. Copper 360f87ef8fe5, MacBook record mb-regions-v. The change tries nearby pads and existing vias between disconnected pieces of the same filled net. It adds tracks only on ordinary signal layers. All four inner ground layers still have a single connected fill each.

On the mini, 20c6ab5cd5 removed a repeated setup during length tuning. The isolated Wren timing pass took 106.53 s before and 99.28 s with both changes, compared with 99.21 s for the setup change alone and 105.06 s for sharing unchanged tracks alone. All four produced the same board and routing record. See logs/mini-time32-*. The 44 focused tests passed. The separate release test tried 44 edits across pic_programmer, ecc83-pp and StickHub. It retained 34, preserved all existing copper and introduced no new findings. See logs/test-regions38 and logs/tune3-regions.

## 29 December. The PC reproduced the 150-gap Wren route

The four-core PC run of e6b04e5f8d (`pc-regions-4-v`, KiCad 10.0.8) kept the MacBook's copper `360f87ef8fe5`. Both counters found 150 gaps. All 42 pairs connected with 95.011% of their length together. No new error, warning or broken join. The PC used 1,805.98 s wall, 3,246.20 s CPU and 5,735 MB peak at a 1,800 s limit. The MacBook had a 1,200 s limit. These runs establish identical copper at those budgets. Use equal limits for speed comparisons.

Two replays from the 149-gap draft closed MGT_1V8 (`check-pivot41`, 148, `e92793e78459`) and P0V85 (`check-micro41`, 147, `1b4c0ff88f74`). KiCad 10.0.7 and the second count agreed. No new findings or broken joins. On separate copies, the supply search closed 15 of the 150 gaps and a signal search closed four of the 147. Both retained four intact ground layers and the 263 source violations. The supply search used 527.54 mm of track and 23 vias. This shows physical access. The automatic router still has to choose the contacts and prove these paths on the complete board. No current capacity or signal integrity claim.

On the mini, `mini-stack40` spent 481.7 s on the initial Zynq groups, opposite-face pairs and storage trees. The first recovery took a further 216.8 s for 15 inspections. Five trials passed design rules but broke 20, 17, 10, 8 and 5 existing joins. The deadline left no accepted result. A cut from 1,243 to 177 in the provisional mesh is not a routing score.

## Wren supply paths on the saved PC route, 29 December 14:24 UTC

A saved route from `pc-regions-4-v` started with 150 gaps. Replaying that exact copper in `mb-weave42c` on the MacBook with 87b3a6f386's redundant branch removal closed one gap in 26.98 s including reload and refill. Searching paths across the six signal layers closed ten more by 56.61 s. KiCad 10.0.7 refilled the copy in `weave/drc42c` and found 139 gaps. It added and removed zero findings relative to the PC's 14 errors and 249 warnings. No net lost a connection.

The change removed eight tracks and one ground via, then added 119 tracks at 0.1 mm and 12 vias. The nearest new hole cleared its closest pad by 0.104166 mm. All four internal ground pours retained a single connected region. No tracks went onto those reference layers. Neither the board checks nor the clearance measurement establish how much current the new tracks can carry. This is a replay, separate from the full automatic result of 150. A copy of the experiment and proof scripts lives on the PC under `D:/kelvin/bench-runs/040-finish-28/resume29/keep/lab43.tgz`.

## PR verification, 29 December 14:34 UTC

The Mac mini's full run of the same `branch-regions` executable as the MacBook (`d18e06a972ff`, source e6b04e5f8d) saved different copper. In `judge-mini-regions-v`, KiCad 10.0.7 and the independent count both found **109 open out of 4,651**. All 42 pairs connected with 95.011% together. No new error, lost lock or broken join. Eight connection-width warnings were new. Copper `8c6abac0c78e` took 1,705.73 s wall and 3,085.04 s CPU, with a 1,800 s limit and 3,872 MB peak. The PC at that limit and the MacBook at 1,200 s each saved `360f87ef8fe5` with 150 gaps and no new warnings. Completion varies across these runs. Do not treat the mini's count as reproducible on all machines.

The PC checked 17 of the 19 smaller core controls before wrap-up. All 3,097 connections closed, with zero new errors and zero broken groups. Royalblue had two connection-width warnings and Coldfire two off-centre track warnings. The run stopped on Tinytapeout before Video. The PC settings check still reported the same pre-existing timestamps recorded below.

The multilayer repair in 4d48dfd131 uses only allowed signal layers. A replay of the saved 150-open route with the same search reached 149 after removing a redundant branch, 136 after reconnecting pours and 135 after a signal escape. KiCad refilled `weave/drc43/test.kicad_pcb` and confirmed 135. All 263 previous findings remained identical, with no net regression. The 24 new vias cleared all pads and the four ground planes retained one connected region each. This measured the repair stage on saved copper. The final integrated head has no fresh end-to-end arena run.

Merged `a8c53fc51d` into the feature branch in 66332d9f6e. The resolved edit still refreshes stitching before checking board constraints, and both preview and agent review state settle on acceptance or rejection. `cargo check --locked --offline --workspace --all-targets` passed on macOS including the last routing change. All 10 `cargo checks` passed. No tests were added for the final repair.

## For the orchestrator

At 15:04:05 UTC on 28 December, `timeout 45 C:/kelvin-build/kcli version` returned 10.0.8. The following `sh C:/kelvin-build/user-files-check` reported a November baseline mismatch. Its two user timestamps were 20 November 01:23:13 and 28 December 08:37:26. Both predate this session. The private settings file at `C:/kelvin-build/kicad-config/10.0/kicad_common.json` changed at 15:04:05. A repeat read at 15:04:12 showed the same user timestamps. Keep the owner's files and baseline untouched.

## Refuted

| Experiment | Measurement |
| --- | --- |
| Replace one clock blocker before the first negotiation and keep the original time-based save | `mb-exchange-v` on the MacBook. Five fewer open timed requests, but 288 final gaps, 41 of 42 pairs, 92.745% together, seven new width warnings, no new errors. The clock closed but the second SansDAC pair opened. |
| Reserve the most available supply exit per pad by pricing its sites at 1,200 | `mb-sites-v`, 1,200 s. The first check had 29 mesh opens, 167 after removing conflicts, 133 after rejoining ordinary nets. Removing area cuts lost further joins. The saved result had 350 open by both counts, 38/42 pairs, 86.18% together, three width warnings and no errors or losses. CPU 1,643.91 s, wall 1,203.67 s, copper `32f32ea63995`. |
| Turn on timed pair routing without checking its copper first | c-4, `runs/pairs`, 1,200 s. vme 571 open, 23 / 42 pairs, 41.10% together. On thor, 13 disconnected pads persisted through repeated removal of nearby traces. The only accepted board had no new copper and 2,347 or more opens. Both had zero new errors. |
| Assign long paths to a single inner layer and the two outer ones for the first three tries | c-4, `logs/spread`. The first search took 117 million expansions instead of 346 million. The second repair still had 688 clashes against 581. By the 450 s stop there was one unreachable connection and 460 clashes. Do not use that assignment for repair. |
| Treat the router's reason totals as the count of open board connections | 754 requests for 621 KiCad gaps on vme |
| Give each signal its own combination of local and normal holes | Two extra styles would raise the estimated 16,465,062,462 bytes by 1,004,789,760 past the 16 GiB limit. No mesh started. Stopped the fallback after 167 s. Group candidates by class and check the location instead. |
| Take all three changes from hunt/autoroute-speed on trust | Identical copper on three controls, 57.1 extra CPU seconds on cm5. The first two on their own won on all three controls. |
| Check pad attachments only against the stored fill when swapping pins | Deleting the cached polygon, keeping its outline and refilling with KiCad gave zero opens before the swap and one after. The command had saved the broken connection. |
| Use the first guarded pair trial on every board | Thor regressed from two to nine opens and still ran only 66.08% side by side. Vme improved by 51 over the first local via trial. |
| Force long routes onto fewer layers only for the first search | c-1 `runs/spread-1`, 327 open after 1,207 s and 1,932 CPU seconds. |
| Force a coupled trunk even on short jumps | Thor precheck dropped 11 of 192 instead of five, leaving 131 proposals instead of 137. |
| Extend pair launches to 6 mm and include the timed mates | vme precheck dropped 15 of 53 with 27 proposed pairs. The shorter reach and ordinary mates gave 29. |
| Ignore all track splitting choices during length checks | Two new errors in `runs/mixed`. The same copper can pass or fail the rule. |
| Treat every unused chip pin as an obstacle and try four extra directions | Apple rose from 16 gaps to 28 in `runs/solid` on c-2. |
| Permit the smallest drill on every net | Sisu fell from 26 to 13 gaps, but OpenRX rose from 9 to 11, in `runs/drill` on c-2. |
| Narrow all power tracks to the board minimum | Koppar finished and Ocellus had one gap. On Koppar, 25.87 mm of the 1.37 mm +5V rail fell to 0.10 mm in `runs/neck`. Try only the trapped contacts. |
| Place the hole closer to the same signal's pad on the first attempt everywhere | On c-2, CM5 finished in 134.4 seconds but the length of pairs running together fell from 77.14% to 43.05% in `runs/exits-ctrl`. |
| Prefer layers with a smaller distance between pairs throughout the pair search | On c-1, Thor had 143 gaps, 137 of 144 pairs closed and 66.22% together after 1,198 s in `runs/bias`. A better score before checking the whole board did not survive. |
| Accept the first lengths measured after adding short folds | On c-1, vme reached 222 gaps with only 30.38% together. KiCad found three new length errors in `runs/tighter`. |
| Check every possible length, route the memory lines first | c-1 `runs/safe-timed`, 267 gaps, zero new errors. Only 32 signals with 38 links passed the length check. The ordinary 226-gap run still wins. |
| Route memory on top of a finished grid | c-1 `logs/after-gap`, 59 nets, 79 jobs open after 166 s, five more checked connections in 189 s. |
| Rejoin ground after the fill before removing cutters | c-1, 299 gaps on vme. Thor with protected pairs still had seven gaps, 66.07% together. No new errors on either. |
| Add exits without first reserving free pins, or reserve them without adding exits | c-2, 17 gaps in `runs/loose`, 30 in `runs/solid2`. Combining the two gave two gaps. |
| Try the first exact-width exit finder where straight exits are missing | c-3, OpenRX stayed at nine gaps including both on RXEN24 and took 66 s longer. Falera had the same copper. |
| Apply smaller pad exits on every net that ever failed in a search | c-2 `runs/retry-ctrl`, Stickhub closed but pairs fell to 36.87% and wall time rose to 27 s. Neo had three gaps and 2.90% together in `runs/retry-rare`. |
| Turn through just one free chip contact | Apple stalled at one gap for all eight choices of direction, ordering and penalty. The local sample above explains why. |
| Charge even more for layers with a wide gap between paired tracks | c-1 `runs/near-thor`, 73.01% together but 17 gaps with zero new errors. |
| Enforce board-wide minimum widths alone on Zynq and route all signals with count and delay limits | c-4 `runs/minima-all` removed 28 width findings on the first draft and left 586 gaps at 900 s. The same cache without adding those signals gave 474 in `runs/cached-base`. |
| Offer turns through narrow gaps even where an ordinary exit exists | c-2 `runs/spare-controls` closed CM5 with 49.92% of paired tracks together. Restricting the turn to trapped pads restored the earlier copper 78bef153c9 and 77.14%. OpenRX then had six gaps in `runs/trapped-rx`. Restricting the turn by gap width alone left seven in `runs/thin-rx`. |
| Search all the unpaired memory tracks with the ordinary ones on vme | c-1 `runs/joint` and `runs/joint-pairs` left 297 and 278 gaps with no new errors at 1,200 s. |
| Allow every narrow turn on signals without filled areas | c-2 `runs/w-only` reached five gaps on OpenRX and two on Ocellus. CM5 in `runs/w-ctrl` reopened one and dropped to 31.73% paired. Stickhub fell to 57.18%. |
| Take the first short path into the stacked pads on Zynq | U12 L2 and NT2045.3 share a centre but differ in signal. All five trial lengths triggered a solder mask bridge. See the bound above. |
| Tighten the entire OpenRX grid to fit two tracks through a 0.45 mm channel | c-2 `bin/corridor`, EXACT=1 WALLS=1, 2 cores. CELL=30000 (`tight-step`) left 12 gaps in 261 s. CELL=36000 (`tight-narrow`) left 11 in 233 s. Both had zero new errors. The branch left six. |
| Fix all accepted memory tracks before searching the rest, without pairs | c-1 `time-applied` and `safe-vme` left 468 and 459 gaps at 1,200 s. Both left 46 on length rules. The other signals lost too much time or space. |
| Remove and retry only the five blocked signals after the less conservative OpenRX search | c-2 `bin/corridor`, `EXACT=1 WALLS=1 REUSE=1 STUCK=1 PEEL=1`. The second search left nine gaps instead of five. After the final repairs, `soft-peel` matched `cx-soft`: four gaps, no new errors, broken groups or lost locked copper, hash `ccca85c462`. It took 165 s instead of 136 s. |
| Use exact grid clearances and every slot without a filled area on other small boards | c-2 `soft-clear`, `EXACT=1 WALLS=1`, 2 cores, 600 s limit. Ocellus went from three gaps to two of 661 in 199 s. Neo went from two to five of 400 in 427 s. Neither split a group, lost locked copper or added an error. |
| Run the same pair setup without EARLY so the negotiation can settle | c-1 `runs/braid-settle`, 1,189 s wall, 2,069 CPU s, 4,134 MB peak. 0.0% done, 3,745 open, no added copper kept, zero new errors. The EARLY variant stays ahead at 137 open. |
| Repeat the fast pair trial with only the three-pad correction | On c-1, `braid-guard` spent 1,195 s and saved nothing, 3,745 open at the reporting cap. It followed the previous run through the first seven discarded pairs. The clock crossed the halfway point earlier in the second search and triggered a costly series of refills. |
| Add paired exits through adjacent layers at all surface pads before searching the rest | In c-1 `door`, 28 of 42 pairs proposed at 57.92% together became 17 closed at 36.55%. At 1,205 s, 289 gaps and zero new errors. The reference trial left 137 gaps. |
| Broaden tight-corner choices from trapped pads to every slot, pads with no nearby hole or every failed signal | See the 21 runs above. Two variants dropped Stickhub from 71.17% to 27.12% paired. The third matched the starting gap counts. |
| Wait for full rounds before collecting every partial solution | In c-1 `mark` the first salvage ran 30 refills from 559 to 818 s with no solution. The result left 168 gaps at 1,206 s and 32.54% together. Zero new errors. Track which conflicts cause the repeated removal of one section. |
| Remove every incomplete pair before adjusting lengths | On c-1, `proof` left 133 open on VME, 34.23% together at 1,195 s (6939ced2a6). Zero new errors or splits. The 57 gaps with length rules outweighed the reduction to 15 fill and 12 ordinary gaps. Thor `proof-t` also fails with 13 gaps. |
| Add full-width pad contacts throughout the grid | C-2 closed Neo +5V with 1 mm copper. Moving the surrounding tracks opened I2C1_SCL and SYS. Three open instead of two, no new findings or pad drills. Five control boards retained identical copper. |
| Divide the length adjustments into batches of four | C-1 logs/fan-v kept 52 of 59 in 183 s, the same count and time as the serial search, with a different failed signal. |
| Reserve 1.2 mm around future power connections during the memory search | C-1 logs/hold-v tuned 50 but only kept 47 of 59, at 237 s. |
| Extend the direct paired turn to 12 mm | C-1 logs/smooth-t improved USBC2_TX1 from 7.8% to 75.2%, but left 137 proposed pairs at 83.85%. Six sections split filled copper. Limiting direct turns to 2.5 mm gave 140 proposals at 86.36% in logs/pad-t-all. |
| Use the fine local grid from the first pass on VME | C-1 logs/fine-v routed 59 of 59 before adjusting lengths but kept 43 after adjusting them. A second pass kept four more, 47 total in 479 s. |
| Search once for trapped contacts and immediately drop the interfering pairs on Thor | C-1 runs/cut-t left 12 open with 78.63% together in 1,212 s, no new errors or broken joins. The early pass still missed seven sections dropped later. |
| Limit matching turns to the maximum pair gap on Zynq | C-4 constrained-link tied 446 gaps in 921 s, with five excessive pad-to-pad differences. Constrained-plus left 492 and added three length errors and a narrow sliver of copper. See the six runs above. |
| Stop a pair from returning through the same hole and scout exits first | C-1 runs/back-t left 27 openings on Thor, 83.88% paired in 1,209 s, 074666cad8. |
| Let a short clock pair shrink the grid across Thor | C-1 runs/exact-t left 257 gaps at 82.60% in 1,198 s, 6e4de507b7. The first pair check rose from 48 to 205 s. |
| Keep partly finished pairs and scout early on VME | C-1 runs/rise left 722 open at 31.98% in 1,199 s, b8f185f662. The rules cut 47 proposed sections to 31. Only 49 of 59 length adjustments survived by 647 s. These three trials shared a machine with builds. All had zero new errors and no split joins. They cannot measure speed in isolation. |
| Use tighter turns in the VME length retry without checking the other end | C-1 logs/fold-v kept 52 of 59 at 147 s. Combining sliding starts and fitted pad contacts in logs/fold-fit-v kept none of the first 50 tuned signals and 47 on the retry at 255 s. The earlier local grid in logs/pocket-v kept 53. |
| Tighten every pair of contacts at the start on VME | Four short optical pairs went from 0 to 99% in the proposal, but only 18 sections passed the independent early check, down from 23. Two memory pairs missed their lengths. See c-1 logs/landing-v versus logs/bed-v. |
| Steeper bends on all short legs of memory pairs | With chamfers half a track wide, all four DQS pairs fell outside their length limits. At 0.8 times the width, two still did. See logs/bed-crease-v and logs/sweep8-v. |
| Rely on the last check to find every problematic pair | C-1 bed-full-v lost 72 more connections than storm at the same limit. Two unused exits survived. |
| Use the default 0.6 mm via to identify sites to protect | C-1 logs/hold-v found zero sites in the chip. Its allowed 0.4 mm alternative found 232 candidates. |
| Treat a direct landing and a steeper bend as enough to fix Thor | C-1 fitted-full-t still left U56.22 disconnected. Its 85.28% share is below steep-full-t's 85.55%. |
| Try more distances between the two holes at the same pair exit | C-1 logs/many-t offered 142 pairs at 92.01%, below 143 at 92.82% in widen-t. The two trials varied only the distances. Neither number is the final board. |
| Protect local holes without changing the final whole-board checks | C-1 deflect-full-v saved 227 gaps against 145 on hold-full-v. Its faster length pass closed four more, but the ordinary routes ran out of time. |
| Pull ordinary mesh paths toward their partner during the dense VME search | mate-full-v closed one more pair and left five more gaps than gap-full-v. |
| Move traces into the ring around a via and still test for exact contact at its centre | row-full-t rejected 98 paired sections, leaving 45.19% together. It also left U56.22 open. |
| Treat contact anywhere inside a via as sufficient to recover missing pair routes | touch-full-t recovered 91.84% together but still left two gaps, and one pair differed in length by 24.21 mm. |
| Charge for all copper crossing a small internal power area | The c-1 flow-v, dike-v, waters-v and channel-v proposals kept 22, 31, 22 and 25 pairs, against 32 on loop-v. |
| Use a single sharp detour whenever it fits | On VME slim-v that added a DQS1 gap warning to the three remaining pair warnings in folds-v with two detours. |
| Wait for deeper negotiation on VME's revised chip exits | With `bin/socket` and `SOCKET=1 MULTI=1 NECK=1 RULED=1 HARBOR=2 HOLES=1 LOSSES=1 EARLYCHECK=1 TOGETHER=1 FRESH=1 LATER=1` the result was 311 opens. More finished pairs did not yield a better board. |
| Double the cost of exposed wire at a Thor pad and allow a second retry | `plus-full-t` gave 93.807% together, 143 of 144 pairs and four gaps with 15 width warnings at 1,203.66 s. The earlier 93.04% board had zero gaps. |
| Fix the position of a wire that meets its timing rule before checking both its ends | `guide-full-v` never saved a VME route. The repeated loose end was on BA0. |
| Change the price of leaving a pair to 2.3 on Thor | The proposal sampled at 95.88%. The saved result reached 94.339% with USBC2_ADDR open at timeout. |
| Plan Sisu's modem pair before the separate routes | [Two runs](040-finish-modem-route.md) kept 394/396 and did not repeat a timing gain. |
| Reduce the price of leaving a pair to 1.5 | Thor left one opening and only 91.060% together. |
| Extend the memory clock with one taller bend | At best 6.3314 mm exposed against 5 mm. It also left two loose vias on a neighbouring pair. |
| Repeat the old inspection schedule | On OpenRX the same eight gaps and identical d3737b26fc3 copper remained. |
| Finish Thor VCC with only the direct walkaround | The trial connected VCC but left a new gap on net 41 in Kelvin after refill in either direction. The check refused both. |
| Raise the mesh separation fee to 225 | Thor duty-full-t left 4 gaps, 143 of 144 pairs at 92.256%, seven width warnings at 1,202.32 s, against lead75 at 105. |
| VME reverse the order of inner layers for re-planning (exchange-full-v) | The pair count before timing rose from 43 to 45. The length check then removed 78 tracks and one join. An unowned BA0 segment blocked every later candidate. The router saved no new copper after 1,192.73 s. |
| Thor row joined to the closest pin on the left | This took a hole from the +5V fill and opened that net. Going to the right preserves it. |
| Sort signal layers by local crowding on VME, RESTACK=200 | quiet-full-v gave 164 gaps, 33 pairs at 71.652%, 19 width warnings and two loose items in 1,206.89 s wall, 1,879.05 CPU, copper 4b37e1baa75. No error or join loss. |
| Reverse VME's inner-layer order after discarding failed groups | reverse-full-v saved 34 pairs at 76.472%, but 167 gaps (72 ordinary, 55 pours, 23 timed and 17 paired), five width warnings, copper cc60c5fbeb1 in 1,211.41 s wall, 2,064.81 CPU, 4,277 MB. |
| Clip the VME clock ends without moving the long part off the 5 V area | `clip-full-v` still lost the pair and saved its first checkpoint at 689 s. At the 1,200 s limit it had 399 gaps instead of 150, 32 pairs at 71.812%, six width warnings, no new errors or losses, 1,203.96 s wall and 1,955.00 CPU, a74b51e315f. Rejected. |
| Smaller reservation on Thor, or reduce the price of separating the pair | At price 105 and PASS=2, middle-full-t left one open, 93.105%, 15 width warnings, 1192.56 s wall and 1612.08 CPU, 91e1180bb68. At 65 and PASS=3, slack-full-t finished at 92.614%, ten width and one dangling warning, 839.87 s wall and 1274.36 CPU, fa5b5a771db. Each kept 144 pairs without a new error or join loss. |
| Reserve chip exits on dense timed boards before routing | On c-3, 274 pads competed for exits. Reserving space changed 132 gaps to 133. Starting 116 wires through those holes left 142. No new KiCad errors. |
| Keep the search for a new paired path on one layer as narrow as the final check | Thor’s two display wires differed by 0.377032 mm after the move against 0.227208 before. Widening the search by 35% still left 0.250255 mm. Both rejected. |
| Skip the third exit beside a supply pad on Thor | `crisp-full-t` with `SKIPPOUR=1` and `joint-full-t` both left the U8 control wire open. Both gave 93.946%, 144 pairs, six width and two dangling warnings, 0 new errors, no lost joins, shapes or locks, copper 907d7583774. Respectively 1,202.13 and 1,201.50 s wall, 1,690.91 and 1,692.95 CPU. |
| Prefer paired wires that avoid all thin pieces of a fill | VME `scar-full-v` left 158 open with 31/42 pairs at 69.292%, seven width warnings in 1,208.30 s wall, 1,882.37 CPU. No new errors or losses. Copper 9ece5549fda. |
| More frequent intermediate saves with a rotated VME layer order | `dory-full-v` at `TURN=70 RATE=3 INTERVAL=3` left 162 open, 34 pairs at 75.216% and six width warnings in 1,207.03 s, 1,951.46 CPU. No new errors or losses. Copper 68edee19101. |
| Reserve both conflicting pairs with repeatable item IDs | All three checks dropped both. Two and four cores kept the same 190 sections, hash f7c54249a14ad7af. Two more proposal sections survive when DP2 takes priority. |
| Defer the VME checkpoint and protect all pairs from isolated copper blame | `pier-full-v` kept 36/42 pairs at 79.316%, but 157 opens with 14 width warnings in 1,206.80 s wall, 1,939.93 CPU. No errors or lost joins. Copper 12ae8d030bc. |
| Let isolated copper remove the nearby VME pair while recovering ordinary tracks | `dock-full-v` needed 16 rounds of cleanup on one attempt. 278 open, 32/42 pairs, 70.66%, 8 width warnings, 1,206.81 s wall, 1,832.70 CPU, no new errors or losses, 5d784300e70. |
| Reverse the crossing choice on Thor | `ferry-last-t` kept 144 pairs, 93.062% together, one gap and 15 width warnings. No new error, split group, lost shape or lock. Copper 3053976c9b54. The interrupted run took 1,206.12 s wall and 1,653.04 CPU. |
| Exempt every pair from responsibility for isolated copper | With `PROTECT=1 HOLE_FIRST=1 DEFER=2 JOIN=1 TURN=00 CONTACTS=1 SUPPLY=1 BIGPOUR=1`, c-1 `barge-full-v` had 104 gaps after removing 76 conflicts at 792 s. The next pass restored 12 but 22 rounds reported one bad path each. No candidate passed in 1,198.49 seconds. The output was the unchanged input. |
| Include mid-track targets and mark forbidden holes on the fine grid | `bank` hit no mid-track target. Same 139 gaps and identical copper as `helm`. |
| Wait for the final fifth of the time allowance to try both ordinary exits and nearby power links on the old search | C-1 `moor-full-v` with the new supply method still gave 174 gaps, 36 of 42 pairs, three narrow spots, no new errors or losses and identical copper `73f0fab9437e`. Wall 1,207.28 s, CPU 2,028.41 s. |
| Stop resolving crossings at 16 times the unreachable count and wait for a second check before salvage | `cove-long-v` (precision 16 and book 2) reached 214 open, 37 connected pairs, 81.661% together and 11 width warnings. No new errors, splits or losses. Copper d4953f9e6eaa, 1,205.40 s wall, 2,072.59 CPU and 5,042 MB peak. |
| Charge every potential power exit when routing memory signals | C-1 `pilot-feed-v` saved nine length-constrained connections but left 68 power gaps, 165 total, 38 of 42 pairs, seven width warnings, no new errors or losses. |
| Delay the first VME result until 26 rounds and repair every conflict first | `mb-stable0` needed 1,043 s to offer 314 open. It kept 40/42 pairs. The final record had the same 314 gaps, nine width warnings, no new errors or lost joins, copper fc1c09b26198. Wall 1,800.87 s and CPU 2,952.63 s. |
| Remove pairs implicated by the first vertex of each isolated region before a provisional save | Five iterations in `mb-pilot7` still identified both P0V85 regions after ten groups were dropped. Each was already disconnected on the input. |
| Plan distance-skew pairs together with time-skew pairs at the end of Zynq | Both mini runs left 433 gaps. The added GTX_B111_TX1 pair displaced PL_B13_L15. |
| Assume that later negotiation always improves the checked route | Restoring round 26 instead of 12 left nine more opens after reconnecting separated copper. The initial mesh conflict count alone cannot select the best checked board. |
| Repeat the original VME exit search immediately after reconnecting the split plane | `mb-r12-extend` took 155.36 s after restoration, 55.93 s longer than `mb-r12-split`, and kept the same copper and 224 gaps. Rebuilding the paths had dropped the repair during that search. |
| Join loose leads before screening the timed Zynq groups | The later check still rejects 14 pairs. It finds 86 gap warnings and four dangling vias in `mb-lead12`. Keep the geometry check. |
| Wait for every dangling track and isolated area to go away before addressing broken pad groups | On `mb-r12-postpone`, one P0V85 island repeatedly blamed a different neighbouring signal. After 30 turns and 242.19 s no checked result survived. |
| Use the two separate clock passages on the mini's 141-gap result | In `clock141` the copy had 139 gaps but three new coupling warnings, including 13.1581 mm apart. |
| Trim just the loose segments before removing the paths that own them | On the same round 12, `mb-r12-trim` removed 41 then 71 segments but left 201 open instead of 192, same seven width warnings. |
| Exclude every layer with a copper area from a long connection | `mb-r12-long` had 26 proposals with reachable vias at both ends but all twelve layers had at least one area, even signal layers. No gain in 117 extra seconds. |
| Test timed memory signals one at a time | `mb-trip17` drew 18 of 72 individually within range but cut ground connections. The survivors failed the common arrival time limit on each eleven-signal group. None remained. |
| Route address and data signals as a single early batch | `mb-tripac17` found 66 individual paths. After eight checks it still had eight group timing violations. The whole batch was rejected. |
| Require identical ratsnest endpoints after fixing the width of a pad contact | `contact-replay/spine19` removes exactly six width findings and leaves 192 gaps. Kelvin changes which item marks some gaps on the same net, so the old check rejects the whole repair. Compare the actual pad groups, gap count on each net and the other findings. |
| Route extra address lines before the main Zynq search | `mini-leads19` left 419 gaps in 791.68 s against 410 with `mini-pitch15`. Twenty of 44 early proposals survived. |
| Keep the supply routes first when the mesh looks better before refill | The 115-open mesh ended with 189 open and seven width warnings in 426.48 s, copper `3bbee8e11a86`. The 132-open mesh reached 173. |
| Round diagonal escape ties toward the horizontal axis, or trim loose ends on lost nets | The four-core Windows trial `pc-axis24-4-v` reached its first harvest at 736 s, ran 15 repair passes and returned no new copper by the deadline. The fixed direction also changed a stub in the Mac replay. Selective trimming left 178 gaps against 174 in `judge-mini-r12-trim27`. |
| Force the short routes onto a previous VME draft without its final width check | `mb-pass29-trade` got to 170 but left an extra warning on DDR4-PS.A3. Keeping the contact check restored the warning count on the next replay. |
| Choose all 22 memory connections from adjacent groups at once with 850 paths per unit | With the limit of 16,384 paths the 20 units need fewer than 820 each. At 780 the separate `mini-ps31` and `mb-joint31` runs found no complete assignment. Reversing the order and checking one group at a time kept up to 44 signals. |
| Search longer over the same paired Zynq memory groups | An exhaustive check of the combined choices from two seeds in `bwire/joint32` ruled out all three group pairs even with the smaller local spacing. A new assignment for 341 passed between tracks but hit 29 pads on eight back-layer routes. |
| Add four independent exit repairs calculated before closing AM5 | On the 160-gap draft they closed all four target gaps but opened MGT_1V8. BERR_OUT crossed AM5 and P0V85 lost a connection to a fill. KiCad found 18 extra violations. Recompute at each step. |
| Extend the second island search to every Wren net | `mb-sites35` added one P1V2 join on the second pass. It found no extra join on a net without a fill. |
| Also move vias with a single approach trace and split long approaches | `mb-ex37` tested 68 candidates on the saved 149-gap Wren board. Seven vias could move. Only one route reached the other end and it made no net gain. Copper unchanged. |
| Start the first full Zynq check as soon as half the time has passed | The mini's `mini-memory37-full` spent 350 s on three memory groups. The first check interrupted round one with 268 conflicts. It ended at 468 open with 14 pairs in 803.75 s, against 386 and 15 in `mini-memory32-full`. The extra group had no valid path at its second data pad. `memory37-auto` verified 63 fewer length errors, 23 fewer skew errors and no additions. |
| Let the remaining signals use the uninterrupted inner ground layers | mb-inner39 got down to 141 after a refill, but split the first ground layer into four pieces and lost 58.28 mm² there. Rejected. |
| Combine the partial Zynq routes without budgeting the first validation | mini-stack40 saved the unchanged board after 787.68 s at a 900 s limit. The first recovery ran out of time before it kept any draft. |
| Reuse the pre-tuning memory checkpoint to judge changes to later copper | The checkpoint kept the IDs of two A3 tracks but missed their final geometry. KiCad added a width warning even on the unchanged route. Replaying the matching A3 geometry in `42a-exact` and `42c` removed the warning without a rule change. |
| Apply independently routed signal additions unchanged after the supply repair | A separate scratch board closed three more gaps but produced 104 errors where the routes met the changed supply copper. Reject those additions. |

## Next

The owner asked for a PR on 29 December. Recheck the final head on the public boards before treating earlier benchmarks as head measurements. The remaining limits include the machine-dependent Wren result, the Sisu ring, Zynq timing and the two unfinished core controls. The sealed set remains separate.
