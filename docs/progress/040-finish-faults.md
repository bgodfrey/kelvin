# Fast signals, frozen exam for 0.4.0

Registered against 40ae038a7d before detector work. The existing Signal tab checks a selected impedance target. The two-track estimator in crates/engine/src/pcb/crosstalk.rs assumes a 1 ns edge. Neither supplies these answers. These are routed interface coupons, not field measurements or full products.

Each row gives ID, signal, fault, x and y in mm, size and optional second signal. The track runs east. The last row of each group uses the HighSpeed project class on an opaque name. Other rows use names. No manual selection.

```
01 DDR_CLK gap 32 20 2
02 SD_CLK gap 42 26 4
03 RMII_REF_CLK gap 54 32 6
04 SPI_SCK return_via 35 24 8
05 MCLK return_via 48 30 12
06 N106 return_via 58 36 16
07 PCIE_REFCLK stub 31 22 1
08 DDR_DQ0 stub 38 28 1
09 DDR_DQS0 stub 45 34 1
10 ETH_TX_CLK stub 52 40 1
11 FPGA_CLK stub 59 25 1
12 N112 stub 66 31 1
13 DDR_DQ1 crosstalk 20 20 32 DDR_DQ2
14 SD_CLK crosstalk 24 26 36 SD_CMD
15 SPI_SCK crosstalk 28 32 40 SPI_MOSI
16 RMII_REF_CLK crosstalk 22 38 44 RMII_TXD0
17 DDR_DQ4 crosstalk 26 23 48 DDR_DQ5
18 N118 crosstalk 30 29 52 N218
19 CLK branch 30 20 5
20 SD_CLK branch 37 26 7
21 DDR_DQ3 branch 44 32 9
22 SPI_SCK branch 51 38 11
23 ETH_RX_CLK branch 58 23 13
24 N124 branch 65 29 15
25 REFCLK impedance 29 22 0.45
26 DDR_DQ6 impedance 36 28 0.50
27 MCLK impedance 43 34 0.55
28 SD_CLK impedance 50 40 0.60
29 SPI_SCK impedance 57 25 0.65
30 N130 impedance 64 31 0.70
```

## Physical controls

- Gap removes the listed width of ground centred under the track. Keep a path around the end. Restore the plane for the control. Even 2 mm exceeds ten times the 0.15 mm dielectric height.
- Return via changes from front to back between ground planes. The nearest ground stitch is the listed distance away. Move it to 1 mm for the control. Require one within 2 mm to bound the return loop.
- Stub leaves at least the listed mm of open barrel beyond the inner signal exit. A blind hole stopping there is clean. A 1 mm tail adds roughly 13 ps round trip in glass epoxy. This is a geometry warning, not a claim of bit errors.
- Crosstalk starts at x and extends for the listed length. Use 0.20 mm tracks with 0.20 mm edge gap, 2 mm gap in controls. At about 6 ps/mm even the shortest run couples over 190 ps of a 1 ns edge. Require both nets.
- Branch adds the listed length south from the junction to a third pad on a point-to-point link. Remove the tap and pad for the control. Require zero forks. A third arm loads the junction even with a connected end.
- Impedance changes width from 0.20 mm to the listed width at x through the receiver. Keep 0.20 throughout the control. More than doubling width at fixed plane height lowers line impedance.

## Frozen marking

Require kind, exact net set and a point within 1 mm of the site. For a gap accept the missing interval, for coupled tracks the common run on either line. All other sites are points. One hit maximum per row. Every other warning, including repeats, counts against that board. Require all 60 reports, at least 27 hits and at most one wrong warning on each individual input including controls. Separately require identical yes/no answers to KiCad 11 on each applicable return and branch rule and control. Record disagreements even if the aggregate passes. Never infer agreement from an absent or rejected rule.

Next generate the pairs, validate both revisions and score the independent detector.

## KiCad 10 run

In private scratch with the box wrapper set, save the fills and check every report. Keep the project beside each board.

```sh
set -euo pipefail
python3 xtask/router-signals/exam.py generate boards
for b in boards/*.kicad_pcb; do
  timeout 25 "$KICAD_CLI" pcb drc --refill-zones --save-board --format json -o "${b%.kicad_pcb}.drc.json" "$b"
done
python3 xtask/router-signals/exam.py drc boards
```
 The six copper layers have 35 µm foil and spacings of 0.15, 0.15, 0.79, 0.15 and 0.15 mm. The unused barrel from In2.Cu to B.Cu spans 1.195 mm between copper centres.

On c-3 in /var/tmp/kelvin-040-signals, 10.0.8 saved all 60. The 60 JSON reports contained zero errors, zero opens and 210 lib_footprint_issues warnings. Every pad is embedded and its Coupon library is absent. No settings suppressed warnings.

Place one report per board beside it, e.g. `19-fault.json` with `{"warnings":[{"kind":"branch","nets":["CLK"],"x":30,"y":20}],"rules":{"branch":true}}`. Coordinates are mm. Keep automatic warnings separate from explicit rule verdicts. A synthetic scorer dry run accepted all 30 exact markers. Moving four sites by 10 mm, adding two false warnings on a control and reversing one rule answer returned status 1 with 26 hits, two wrong at worst and one disagreement. No detector has been scored.

## KiCad 11 rule probes

The private RC1 image 05a1c65b2170 reports 11.0.0. Make separate boards/native copies with a single member in SIG_A, a project and an adjacent rule file. On c-1 use the following commands from the same scratch folder as above. On c-3 substitute /var/tmp/kelvin-040-signals/run-k11 for the wrapper.

```sh
python3 xtask/router-signals/exam.py native boards
export KICAD_CLI="$HOME/finish/oracle11/run-k11"
for b in boards/native/*.kicad_pcb; do
  timeout 90 "$KICAD_CLI" pcb drc --format json -o "${b%.kicad_pcb}.drc.json" "$b" 2>"${b%.kicad_pcb}.stderr"
done
python3 xtask/router-signals/exam.py collect boards
```
 Reports end in .drc.json. The 24 booleans in boards/oracle.json are explicit rule answers. True means a violation. Run Kelvin's automatic check on the original 60 and its explicit check on these 24 copies. Put the explicit answer under rules in the matching automatic report, keyed by gap, return_via or branch. Then run `python3 xtask/router-signals/exam.py score boards`. Missing reports or verdicts fail.

| Rule on SIG_A | Faults flagged | Controls flagged | Evidence |
| --- | ---: | ---: | --- |
| return_path, In1.Cu GND, 01 to 03 | 3/3 | 0/3 | All three positions exactly match the gap centres |
| Same rule, 04 to 06 | 3/3 | 3/3 | All six positions match the signal via, including with ground 1 mm away |
| stub_length max 2 mm, 19 to 24 | 6/6 | 6/6 | 85, 87, 89, 91, 93 and 95 mm versus 80 mm in each control |

Nine controls differ from the automatic expectations. The plane rule sees the clearance hole around the signal via. It does not distinguish the distance to the ground stitch here. For a chain without terminals the stub rule counts the entire member. In separate copies in boundary, replacing only `max 2mm` with `max 80mm` flagged the six longer traces and no controls. This diagnostic does not change the exam.

RC1 accepted a terminal_pad string for each end but dropped both on save for U1.1, U1:1 and pad UUIDs paired with their U2 counterparts. Nested fields and two strings failed to parse. These probes do not establish behaviour for recognized chain terminals. The integrated run below compares the behaviour of loaded files.

On 26 December I repeated all 60 fills and 24 native checks on c-1 in `~/finish/exam`. The two oracles gave the same verdicts as on c-3. In `~/finish/term-proof`, a 10 mm trunk plus 3 mm branch with correct pad IDs still measured 13 mm. RC1 resolves both pads while parsing, then drops their pointers when it [rebuilds the net list](https://gitlab.com/kicad/code/kicad/-/blob/11.0.0-rc1/pcbnew/netinfo_list.cpp#L187). Its [length checker](https://gitlab.com/kicad/code/kicad/-/blob/11.0.0-rc1/pcbnew/drc/drc_test_provider_matched_length.cpp#L747) then uses the member's full length.

## Integrated query on 26 December

On c-1, `~/finish/bin/signals` was built with the automatic checker from de2ea95b76 and the new native rules. In `~/finish/exam`, run the following on the saved copies.

```sh
python3 xtask/router-signals/exam.py measure boards ~/finish/bin/signals
python3 xtask/router-signals/exam.py score boards
```

The first command uses `kelvin do` and `board.check_signals`, with automatic detection on all 60 boards. On the 24 native copies it passes an empty selection and records the rule findings separately. No KiCad answer goes into either query. The second command reads the oracle. Result in `score-signals` was 30/30 hits, at most one extra warning per board, and zero rule disagreements. The extra warnings were the three larger distances to ground at the three breaks. All 30 controls had zero automatic warnings.

The full `pcb drc` report in `kelvin-signals` returned the same violation types as RC1 on those 24 copies and no open contacts. In `native-more` another 15 valid rule variations agreed on type, severity and description. These include the 80 mm limit, a changed reference layer, missing copper and chain membership conditions. In `~/finish/term-proof`, the older header of `branch.kicad_pcb` still declared a chain. Both programs measured 13 mm on it. The other two findings there concern the deliberately incomplete board outline and library.
