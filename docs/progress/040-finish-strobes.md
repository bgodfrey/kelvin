# VME memory strobes, 27 December

All four DQS pairs reached the timed router intact on 6a270a7969. The two saved full runs on kelvin-c-3 also closed all four. The 37 length-constrained gaps in the late run include six clock connections and no strobes.

## Checked copper

I stopped Kelvin at entry to `pcb_route_mesh::timed::route` after writing its input board. The public VME input came from `/tmp/exits040/late/vme/router`. With four cores and a 1,200 s limit the board had 1,017 tracks and vias. At 60 s it had 869. Both had the same 273 strobe items as the control and late judged boards, comparing sorted segment and via records per net with UUIDs removed.

KiCad with refilled zones reported 35 errors and 249 warnings on the 1,200 s proposal and 12 errors and 256 warnings on the saved late board. Neither report named a DQS net. The independent drill check found no overlap with any of 6,883 pads across 71 proposal vias and 3,779 late vias. Both minimum gaps were 0.100 mm.

On a separate copy of the late board I tightened the length maximum to 1 mm and the uncoupled maximum to 0.1 mm to make KiCad print the measurements. Each row gives the path length of both legs in mm. The inner and outer rules each allow 5 mm apart.

| Pair | Allowed | Each leg | Inner apart | Outer apart |
| --- | --- | ---: | ---: | ---: |
| DQS0 | 29.5–30.5 | 29.5326 | 3.3999 | 1.1314 |
| DQS1 | 31–32 | 31.0658 | 4.5588 | 1.1314 |
| DQS2 | 39–40 | 39.2270 | 4.6459 | 1.1314 |
| DQS3 | 33–34 | 33.1683 | 4.9971 | 1.1314 |

The arena measures copper skew separately. It reports 1.748737 mm on DQS3 despite equal KiCad path lengths. The arena's paired shares for DQS0 through DQS3 were 89.79%, 92.27%, 92.81% and 88.81%. All four pass the board rules and fall short of the separate 95% target.

## Where to look

The existing planner adds shared length in `pcb_pair::plan`, then `even::compact` tries two to five outward folds on the shorter leg, longest parallel run first. The 0.71-width chamfer keeps each diagonal longer than a track width. The pair screen runs before `timed::route`, which skips nets with partners. Repeating the tuning there would route over existing copper.

## Full run

On kelvin-c-3, `/dev/shm/strobes040/current/vme` holds the four-core public arena run at 1,200 s. The only instrumentation wrote the pair board at entry to timed routing. All 273 strobe items survived unchanged through final selection. KiCad found no DQS violation or opening. Of 42 pairs, 33 closed at 73.829% together. All 30 from the older late run stayed closed, plus SFP0 TX, PCIe REFCLK and SansDAC BCLK B1.

The run took 1,208.0 s wall and 2,038.4 CPU. Copper hash starts with `637f765d35`. Both counts found 150 gaps, including 23 length, 16 other pair, 56 skipped and 55 ordinary. KiCad reported 12 errors and 257 warnings. The arena found zero new errors, eight new connection-width warnings, zero broken input joins and no lost shapes or locked copper. The drill check found zero overlaps across 3,776 vias and 6,883 pads, minimum clearance 0.098277 mm.

The older late run had 126 gaps, 34 ordinary and seven added width warnings. These builds differ beyond the probe. The current result loses ground on ordinary connections and adds a warning compared with that run. No strobe change can claim a gain here. I removed the probe.

The open memory pair is CK. Each side has three gaps. The [clock study](040-finish-clock.md) measured 7.4815 mm apart and 6.3314 with one shared bend. Try the [short return and shifted long bend](040-finish-memory-pairs.md#ck-needs-a-different-return) together in the pair planner before screening. Keep the IC5 escape vias for the bottom resistor stubs and join the chip escapes directly on the inner layer. Recheck all paths with the actual vias and fills. That needs a hook before `couples::complete` drops the pair, outside this task.
