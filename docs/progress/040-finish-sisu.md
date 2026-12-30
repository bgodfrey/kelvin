# Sisu through holes

The full arena run at e6812258fa closes six of the eight baseline openings. LS1 and MODEM_USB_P remain open. Only the LS1 obstruction is independent of other routes.

## Reproduce on kelvin-c-4

Use the prepared checkout at 869e8f5c9d and a private copy of box-sh with only its worktree line changed. The working directory on the box is ~/wt/kelvin. Scratch files live in /var/tmp/sisu040. The lead supplied /var/tmp/kelvin-040-sisu-evidence as read-only input.

```sh
d=/var/tmp/sisu040
cargo build --profile perf -p kelvin-cli -p kelvin-app --bin kelvin
cp ~/target/perf/kelvin "$d/base"
KELVIN_ARENA=$HOME/arena ~/finish/bin/judge2 router-arena --set open --board sisu-sse-9 --cores 2 --limit 900 --no-pictures --kelvin "$d/base" --out "$d/base-open"
cd "$d"
bash verify base
```

The 253 s build succeeded. The short name sisu failed selection. A duplicate launch failed copying the running judge, so use the records and the individual board log.

## Historical comparison

On a scratch copy with the original board.kicad_pro and board.kicad_dru, `bash verify old` ran `timeout 120 "$KICAD_CLI" pcb drc --refill-zones --format json -o full.json judged.kicad_pcb`. KiCad reported zero errors, eight gaps, 199 library warnings and 11 tracks off via centres. The separate drills.py check found zero overlapping holes across 735 vias and 1,089 pads. The expanded check includes the 17 custom rings, six custom polygon pads and eight exposed copper rectangles. One GND drill at (60.237, 94.975) crosses a GND rectangle. That rectangle is a drawing, separate from the 1,089 pads. The trial excludes new vias on exposed drawings. The project defines microvia size limits but gives no explicit fabrication approval. The earlier five-gap copy used microvias.

The front contact LS1.1 has radius 1 mm. The opposing ring starts at 1.2 mm. A through drill of radius 0.075 needs a centre at least 1.075 mm from the centre of the contact and at most 0.925 mm from it to clear the ring by 0.2 mm. A front track would have to cross the ring.

With PYTHONDONTWRITEBYTECODE=1 and PYTHONPATH=/var/tmp/kelvin-040-sisu-evidence, run `python3 outline.py judged/judged.kicad_pcb` and `python3 limit.py proof-old/geometry`. The outline covers 4,710.48 mm². The model clips each outer layer to the outline inset by 0.349 mm. It subtracts foreign copper expanded by 0.05 mm plus 0.15 mm clearance (0.10 against USB), and permits a layer change where both regions overlap a point 0.275 mm from all foreign copper. Buffers round down by 0.0002 mm. It ignores keepouts, movable pours, self collisions and same-net drill exclusions. It measures individual connections on fixed copper.

| Endpoints | Fewest layer changes in model | With y restricted to 60 to 156 mm |
| --- | ---: | ---: |
| U7.66 and R24.2 | 10 | 10 |
| J5.2 and U6.1 | 1 | 11 |
| J5.3 and U6.3 | 1 | 11 |
| J5.5 and U14.1 | 4 | 8 |
| J5.6 and U14.3 | 4 | 8 |

The first three have no outer path between y = 60 and 105 mm in this model. Expanding to y = 50 to 115 mm restores all three. The table gives conditional limits only. It does not establish a legal simultaneous route.

## Experiments

The first strict field search used the minimum through hole and annular ring, then checked every segment and hole against the routing tool. It searched both directions, restricting differential pairs to the outer layers. On the historical copy, `taskset -c 2,3 timeout 360 ./trial2 pcb autoroute pilot-trial2/judged.kicad_pcb -o pilot-trial2/routed.kicad_pcb --json --force --max-seconds 330` took 214 s. The normal search had already closed I2S before the new pass ran. Both modem paths reached the final check in each direction and failed it. The three RP paths and LS1 had no strict grid path. The drawing was skipped because the pass excluded nets marked protect. The plan uses protect to hold existing copper in place and skip to exclude a net. The next experiment only adds copper and checks both the keep regions and skip.

## Combined baseline and repair

The new baseline at 869e8f5c9d joins 388 of 396 in 798.18 s wall, 1,109.21 s CPU, with no timeout. Its copper starts 04416fa9e46d. The refill found 0 errors, 199 library warnings, 12 off-centre tracks and 4 width warnings. All 757 drills clear the 1,089 pads. One GND drill crosses a drawn GND rectangle at (60.087, 94.975). The earlier and current boards have different gaps. I2S and RP_USB_PHY_N now join. RP_USB_PHY_P and MODEM_USB_PHY_N now fail the pair rule.

The trial4 diagnostic build on that judged copy closed RP_USB_PHY_P, RF and MODEM_USB_PHY_N with six through holes. See fresh/log and freshproof. Refill found five gaps, the same warnings, zero errors and no new drill overlap. The earlier copy in pilot-trial4 closed RF only. The four modem paths on that copy would all disconnect ground. A separate second command on the earlier board closed I2S with normal 0.40/0.30 mm vias and no new error (proof2). These selected repairs do not establish an arena score.

The integrated build d57c343eaa uses whole-board routing only. It tries the outer layers on pairs with skew or uncoupled-length rules, and the allowed layers for pad-to-drawing connections. It never moves a track. The minimum drill, annulus and diameter come from the project. Each proposed hole must clear the pads, existing holes and exposed same-net drawings. After the router checks the copper, the pass refills the board, checks that the whole net joins and checks that every existing group of pads stays together. Use direct in place of base in the command above.

## Four remaining USB connections

On the five-gap pilot, scan.py adds the exposed polygons and U11 and J2 keepouts, checks the same-net pad exclusion, and uses 0.12 mm clearance against the mate and 0.15 elsewhere. With movable fills ignored, the minimum outer layer changes in this model were 5, 5, 4 and 6 for J5 pads 2, 3, 5 and 6 respectively. This does not prove that any of them must stay open.

The independent grid.sh probe routed each alone against the same pilot in a 0.05 mm grid. The checks ran with the original board rules and full refill. Each route passed spacing but lost ground. All four used the same two holes near (40.7, 66.34) and (41.2, 66.94) in separate runs. They cannot share those sites.

| Start | End | Outer route mm | New holes | Ground splits | Gaps after refill |
| --- | --- | ---: | ---: | ---: | ---: |
| J5.2 | U6.1 | 54.276 | 9 | 1 | 5 |
| J5.3 | U6.3 | 57.733 | 9 | 1 | 5 |
| J5.5 | U14.1 | 131.260 | 12 | 2 | 6 |
| J5.6 | U14.3 | 129.835 | 14 | 1 | 5 |

## Independent pair experiments

In /var/tmp/sisu040, run python3 match.py proof-fresh with the supplied evidence directory on PYTHONPATH and PYTHONDONTWRITEBYTECODE=1. The probe offsets a common path on In4.Cu by 0.111 mm each way with mitered corners. Each track is 0.1 mm wide. The coarse variant moves the two connector vias to (23.9, 79.6) and (23.9, 80.0) and starts the paired section at x = 24.04. The original rules and a full refill on coarse/judged.kicad_pcb left three openings and zero errors. The shorter variant passed with 767 vias and only the inherited ground rectangle overlap, but its 1 µm site margin is smaller than the router's pad allowance. Both boards are feasibility experiments. Neither supplies copper to the router.

On the same pilot, jump.sh found a 94.799 mm route for J5.6 with 19 holes and a short inner segment. It passed refill alone with four gaps. The inner USB skew limit applies across the class, so a short jump and the long RP pair cannot simply be combined.

For each endpoint, surface.py intersects the reachable outer copper area with the available through sites. With fixed tracks, movable fills omitted and 0.3 µm slack in the buffers, the closest modeled sites for U14.1 and U14.3 are 4.578 mm apart near (54.853, 135.138) and (54.577, 130.568). Even spending the entire 2 mm uncoupled allowance at each end of that separation gives only 4.23 mm including the largest permitted pitch. This excludes a single inner trunk that must converge immediately after those first changes in this model. It says nothing about multiple jumps or moving other tracks. U6.1 and U6.3 can get within 1.096 mm.

The three controls produced identical copper hashes before and after d57c343eaa. Ocellus held 660/661 (154.95 to 141.62 s), Koppar 171/171 (41.59 to 42.77 s) and Radian 496/496 (18.79 to 14.35 s). The judge used the same command with --jobs 1 --board ocellus,koppar-lte-modem,radian and outputs base-open-controls and direct-open-controls.

## Full run at d57c343eaa

The unchanged arena scored 392/396 in 795.599 s wall, 1148.165 s CPU and 877 MB peak. The combined baseline took 798.18 s wall and 1109 s CPU. The recovery used more CPU but stayed inside the same two-core budget. The full run also joined J5.5 to U14.1, which the pilot missed. The other gains were U7.67 to R23.2, the RF drawing to J1.2 and U11.C15 to U14.6.

The independent check in directproof used bash verify direct. KiCad found no errors after refill, 199 library warnings, 12 tracks off center and four connection width warnings, unchanged from baseline. The 780 drills avoided all 1097 pads. The exposed ground rectangle still has the same inherited hole. The board hash in direct-open/records.jsonl is e91e0c1e0fc6eebc9ebb901c0738ea2e7a4e5689cfd9cd4980850e3d1c8da35f. Repeating Koppar alone took 41.763 s base and 41.751 s direct with identical copper.

## What still fits on the four-gap board

The arena reports zero broken joins, zero lost locked copper, zero lost shapes and zero new errors on both runs. The copper difference from the combined baseline has no removals. It includes 14 MODEM_USB_N vias and 69 segments, four MODEM_USB_PHY_N vias, two each for RF and RP_USB_PHY_P and one ground via.

In dprobe, proof-fresh points to ../proof-direct. Running python3 match.py proof-fresh on this copy produced shorts to a new F.Cu modem track at x = 23.941244. Moving both vias to x = 24.291244 and centering the escape on y = 79.8 cleared it. In centered the via centers are 0.4 mm apart and the common trunk begins at x = 24.436244. The full refill with original rules found two gaps, LS1.1 and J5.6, and zero errors. After normalizing the appended via lines for the reader, python3 manual.py counted 784 drills, zero pad overlaps and the one original ground rectangle overlap. This was a scratch edit.

Run python3 bound.py proof-fresh J5.6 U14.3 in dprobe. It builds connected components of the two outer surfaces and joins them wherever a through hole fits. All legal sites in each component can reach one another for free in the model. Between components, even ignoring inner obstacles, the shortest sum of inner spans is 1.119 mm, or 1.108 mm with an extra 2 µm of clearance slack. The closest points are near (56.276, 110.225) and (57.362, 110.495). Neither the 50 µm grid nor a 35 µm grid with 1 µm margin found a jump below 1.97 mm. A short unpaired inner run would also violate the 0.5 mm class skew against the long RP pair. The supplied rejected.rpt explicitly compares RP_USB_N to MODEM_USB_P.

Run python3 remove.py proof-fresh J5.6 U14.3 via and repeat with segment instead of via. Omitting only the 14 modem vias leaves the outer surfaces disconnected. Omitting only the mate's segments restores a six-change path in the model. All these limits assume the rest of the routed board stays fixed. They do not rule out a different global layout.

## Modem passage with both routes removed

The six B.Cu segments numbered 28, 33, 38, 61, 64 and 65 in dprobe/mincut.py form a bend between (57.691244, 91.788799) and (61.091244, 121.188799). Omitting the group reconnects the outer regions. Omitting any one of those six alone does not.

The stronger test removes **every** track and via of MODEM_USB_N and MODEM_USB_P. In dprobe run python3 barrier.py proof-fresh J5.5 U14.1 and python3 barrier.py proof-fresh J5.6 U14.3. At y = 95.6 on B.Cu, intersect the free surface with x = 60.8 to 61.5. Without that cut the endpoints connect separately with four and six layer changes. Subtracting just that transverse line with a 1 nm buffer disconnects each pair of endpoints. The available interval for the track center is x = 61.108012 to 61.213267 mm between the MODEM_V_INT via and VBATT copper. The interval spans 0.1053 mm. Even allowing an extra 2 µm of obstacle slack, the removal disconnects both and the span is 0.1100 mm. Two 0.10 mm traces with 0.12 mm edge clearance need at least 0.22 mm between centers. Only one can pass.

This bound holds in the polygon model for fixed surrounding copper, outer tracks and through holes. It allows arbitrary layer changes and omits the movable zones. Moving another net or routing a coordinated inner pair changes the problem. For example, omitting the MODEM_V_INT via at (60.762, 95.8) widens this cross section to 0.263 mm. That observation alone does not establish a legal replacement for the via.

## Paired implementation at e6812258fa

The B.Cu and F.Cu pad pairs each get two through sites on a 25 µm grid. The search ranks them by separation, alignment and approach distance. A common inner path reserves room for both tracks. The offset lines meet at mitered corners. The router checks skew, all four holes, the reference planes, protected copper, the combined rule check, refill and pad connectivity before accepting both tracks together.

The first diagnostic ranked both vias against one midpoint, leaving too little separation. The second never reached site selection. The third showed that the USB netclass sets a hard plane preference. The fourth applies the router's reference-plane check to the actual geometry. On the already filled direct result every candidate crossed a gap. To reproduce the original planning state, replay.py added the 4718 output copper items to the arena input with its 30 cached fill polygons. The routed copy had 213. The diagnostic build allowed selected nets and reported the attempts. The committed build only runs on a whole board.

With the input fill state, the fourth diagnostic joined both RP nets. See pre4/log, pre4/said.json and pre4proof. Full refill found two gaps, zero errors, unchanged warnings and no new drill overlaps. This diagnostic does not count as an arena run. The final build took 187 s. The inactive cache is back in ~/target/debug/incremental. The inherited shared target is 67 GB and contains other workers' builds.

The paired-open-controls run matched the full baseline copper hashes, gaps, warnings, errors, joins, locked items and shapes on all three boards. Koppar took 41.89 s, Radian 13.44 s and Ocellus 161.07 s. Ocellus still has just ETH1_ENSW open.

## Full paired run

With paired in place of base, the arena at e6812258fa scored 394/396. The router reported time_limit at 892.856 s and saved the result. The judge reported 895.343 s wall, 1174.456 s CPU, 853 MB peak, hit_limit true and normal child exit. The record in paired-open/records.jsonl reports zero new errors, broken joins, lost shapes or lost locked copper. Copper SHA-256 was 152d19facf35e6fd203d8b8b8411fca3f0c09e75f75b841ff2081696c45095e5. The independent bash verify paired run found zero errors, 199 library warnings, 12 off-center tracks, four connection width warnings, LS1.1 to FB5.2 open and J5.6 to U14.3 open. All 784 drills cleared the pads. The original ground drawing overlap remained.

The Ocellus repeat in base-ocellus-repeat and paired-ocellus-repeat took 136.78 and 134.22 s respectively, with the same copper hash. The initial slowdown did not repeat.

On the final board, dprobe/barrier.py with ../proof-paired instead of proof-fresh reproduced both cuts with the same intervals. MODEM_USB_N has 41 B.Cu and 28 F.Cu segments and no inner route. To check the inner alternative, skewprobe/test.rpt comes from adding just one 0.1 mm wide MODEM_USB_P track on In1.Cu from (25, 88.628799) to (27, 88.628799) to a scratch copy and running the same original-rule KiCad refill with --severity-error. KiCad compared the 2 mm span with the RP_USB_N length of 29.1117 mm on In4.Cu and reported skew of −27.1117 mm. At 2.05 mm it also reported excessive uncoupled length in long.rpt. These intentionally isolated test segments add an open on the scratch copy. With the mate entirely outside, the 2 mm uncoupled ceiling and 28.6117 mm minimum for skew do not overlap. In2.Cu and In3.Cu forbid USB tracks. Closing J5.6 would require changing other copper, for example a coordinated reroute of the modem pair. This is a fixed-copper bound, not a global impossibility claim.

## Repeat and handoff

Using the same paired binary, --out /var/tmp/sisu040/repeatpaired-open and bash verify repeatpaired reproduced the exact copper SHA-256, both opens, every warning category, zero errors, zero losses and the 784-drill result. The repeat finished without cancellation or a time-limit flag in 872.630 s wall, 1160.348 s CPU and 867 MB peak. Compared with base that is 74.447 s more wall and 51.134 s more CPU. The six extra joins have a measured timing cost on Sisu. The first paired run reached the internal deadline. Do not assume 900 s always leaves headroom.

The lead took over c-4 for Freerouting and requested that it stay running. The debug cache is restored. The inherited 67 GB target is shared and was left intact. /data has 749 MB free. pilots.tgz contains the old diagnostic directories. No diagnostic binary or board supplies input to the committed implementation.
