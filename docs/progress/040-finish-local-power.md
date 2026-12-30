# Local power contacts on OpenRX

## Baseline

On kelvin-c-3, /tmp/lp040/build built b8d184355b and ran the open arena with two jobs, two cores per board, balanced routing and a 900 s limit. The arena and a separate KiCad 10.0.8 refill agreed. Run `bash verify before/openrx before/falera` inside /tmp/lp040. Each check uses a separate copy.

- OpenRX joined 130/136 in 242.82 s. Copper 34893a66d2, 88 vias, zero errors, 92 warnings. The closest drill was 0.073698 mm from a pad. Three +3V3 gaps, TXEN24 A, RXEN24 A and NSS_A remained.
- Falera joined 235/235 in 77.82 s. Copper c7d4380cc3, 155 vias, zero errors, 143 warnings. The closest drill was 0.075532 mm from a pad.
- Neither board lost a shape, locked copper or an input join. Neither added an error or warning. Full check and connectivity readback ran on both.

## Geometry probes on copies of the same copper

The free area reported after removing MISO is the same 0.01936 mm² for all three pads. It contains the MISO via joining front, back and In4.Cu. C5.1 already reaches R3.1 and U1.11. U3.15 reaches C11.1 and a via. R12.1 and C16.1 each stand alone.

- Removing the crossing ground segment between C5.2 and C16.2 left six gaps. A diagonal from C5.1 to C16.1 then left five with zero errors and 92 warnings at 0.09 and 0.15 mm. At 0.30 mm it violated clearance to both ground pads. See probe.py and diag*.
- Eight approaches from R3.1 to a via near (103.98, 109.1) mm traded one power gap for an isolated ground area containing C5.2 and C16.2. Five added a narrow connection warning. See rail and rail*/check.json.

These probes changed saved copies by hand. The automatic repair must pass the full board checks separately.

## Three power gaps closed on a saved copy

The group at R3.1 reaches a narrow opening north of it. The via interrupts a strip of ground on B.Cu between the hole and two parallel tracks. Shifting both whole tracks caused seven to nine errors. Bending only the nearby sections of CTRL1 and CTRL2 by 0.225 mm preserved the ground strip, both signals and their 0.09 mm widths. Placing the via one grid step farther south added a narrow copper warning.

On c-3, jog.py and combine made alljog0.225_0. This copy includes the ground crossing change, the rail via with a diagonal then a straight track from R3.1, and the R12.1 via clear of the lettering. KiCad refilled it and counted three gaps, zero errors and 92 warnings. All 90 drills cleared all 491 pad shapes by at least 0.073698 mm. MISO did not move. This is a geometry result only. TXEN24 A, RXEN24 A and NSS_A still need routes.

## First automatic repair

The local via search closed R12.1. The independent arena and KiCad refill agreed on 131/136, zero errors, 92 warnings and 89 drills clear of the pads. Falera kept 235/235, identical copper, zero errors and 143 warnings. No new warnings, input joins broken, shapes lost or locked copper lost on either board. OpenRX took 327.10 s and Falera 84.92 s during the next build. See first-check.log. The next trial tests the crossing ground segment. The first version repeats a refill for each failed pair.

## Second automatic repair

The crossing search closed C5.1 to C16.1. In /tmp/lp040/second, the arena and KiCad both report 132/136 in 297.41 s, copper 41b0fcf23c, zero errors, 92 warnings and all 89 drills clear of the pads. No broken input joins, lost shapes, lost locked copper or new warnings. A saved copper diff shows a single ground segment removed, a 0.09 mm diagonal added and the R12.1 connection at the full 0.300387 mm preferred width. The scratch binary printed candidates to stderr. No diagnostics ship.

The remaining power gap separates the C5 group from U3.15. The third trial tests the short bend around a via in the geometry proof. It caches the last successful refill and checks minimum copper connection width.

## Controls on c-3

The local open set contains OpenRX and Falera only. An attempt to include Apple and Koppar stopped before the judge started a child. I used all four boards from the loop set. In /tmp/lp040, `bash core /tmp/drills040/drill old` ran the earlier drill fix. Its routing directory matches the baseline. Its verifier predates two net-chain checks, so the four-board baseline uses an earlier binary. `bash core /tmp/lp040/third-bin new` ran the third build. Two cores per board, four jobs, 900 s limit. The two primary boards use the fresh b8d184355b baseline.

All four controls kept identical copper. Both independent counts agreed. Zero errors, new warnings, broken joins, lost shapes, lost locked copper or drill overlaps. The scratch checker now includes rectangular anchors on StickHub's two custom pads. PIC has no vias.

| Board | Joined | Seconds before and after | Warnings | Vias | Copper |
| --- | --- | --- | --- | --- | --- |
| PIC | 86/86 | 8.13 and 8.58 | 63 | 0 | 1948740829 |
| Sonde | 48/48 | 1.12 and 1.14 | 25 | 1 | d211098089 |
| Mixer | 173/173 | 6.25 and 6.23 | 120 | 18 | 69b2d93e04 |
| StickHub | 128/128 | 35.23 and 32.23 | 94 | 65 | a463dbb64c |

See controls-before.log, controls-after.log and results.py. All 10 source checks passed after removing two macOS metadata files from the scratch copy. No new tests.

## Final automatic result

OpenRX now joins 133/136. All three power gaps closed automatically. The remaining signals are TXEN24 A at U3.19, RXEN24 A at U3.20 and NSS_A at U3.24. Signal escape work belongs with the neighbouring routing change. The 136/136 goal remains open.

- /tmp/lp040/third/openrx on c-3 took 287.72 s. Both the arena and KiCad 10.0.8 refill counted three gaps, zero errors and the same 92 warnings. Copper 45733c98aa. All 90 drills cleared 491 pad shapes. Minimum gap 0.073698 mm.
- The saved copper diff replaced three router-created CTRL1 and CTRL2 segments with local bends at the original 0.09 mm width. This left ground connected beside the R3.1 via. The two R3.1 segments and the R12.1 segment kept the preferred 0.300387 mm width. The C5.1 to C16.1 diagonal used the board class width of 0.09 mm. An explicit width still applies. MISO and the initial mesh stayed unchanged.
- Falera kept 235/235, 155 vias, copper c7d4380cc3, zero errors, 143 warnings and minimum drill gap 0.075532 mm. It took 94.72 s. A concurrent comparison against the earlier drill build took 120.03 s before and 120.85 s after with identical copper. Machine load varied. OpenRX took 44.90 s longer than its fresh baseline. The two main boards ran without a competing build in the final trial.
- No new warning, broken join, lost shape or lost locked copper on either board. Full verification, zone refill and connectivity readback ran. No stop or prefix check. No new fallback. The code tries a bounded set of via sites on small power groups and accepts only candidates whose refilled boards preserve the old pad groups. The bends apply only to new signal segments.
- To check saved evidence on c-3, run `cd /tmp/lp040 && bash verify third/openrx third/falera && python3 results.py third/{openrx,falera} controls/new/{pic,sonde,mixer,stickhub}`. The arena command is the last line of run-third. The perf target in /tmp/drills040 is 1.9 GB. The pre-existing shared target was left alone. The box is paused.
