# Keeping both VME optical receive pairs

Keep the ten RX vias and the front copper. Move the long inner tracks together and change the approach to one adjacent transmit via. KiCad then finds the same 40 errors and 252 warnings as when both receive pairs are absent. The original trial adds five isolated pieces of copper and one narrow joint.

## Reproduce

Use separate directories on kelvin-c-1. From `/tmp/pair040/usb1`, copy `m0-58-false.kicad_pcb` as `board.kicad_pcb` with `board.kicad_pro` and `board.kicad_dru`. To omit a pair, delete its top-level segments and vias on both polarities. Run `timeout 110 "$KICAD_CLI" pcb drc --refill-zones --save-board --format json -o r board.kicad_pcb` in each copy. Compare violations as a multiset of severity, type, description and sorted item UUIDs. The 499 unconnected items hit KiCad's limit. I checked connectivity separately by joining equal endpoints on each layer, linking layers at vias and joining endpoints inside each transformed pad. Each RX net formed one component covering all its pads, ten pads in total. No drill changed.

| RX copper | Errors | Warnings | Extra items against neither |
|---|---:|---:|---|
| Neither | 40 | 252 | None |
| SFP0 | 44 | 252 | 5VREG, MGT_0V85 and two VCC_PSPLL islands |
| SFP1 | 41 | 253 | P0V85 island and RX_N neck |
| Both | 45 | 253 | All six |
| Both repaired | 40 | 252 | None added or removed |

## Smallest successful edits tested together

Coordinates are mm. Keep 0.1 mm inner widths. Replace each indicated span with the listed vertices in order.

On In2.Cu, SFP0 RX_P at x = 151.369675 and TX_P at 152.344675 left copper between them. The first two fragments span x = 151.520 to 152.000 on zones 6b2aa6e0 and 71cc8247. On aafa8e1a the two pieces span y = 214.600 to 226.227 and 226.320 to 227.027. Moving RX alone still leaves a pocket between the TX vias.

* RX_P from (121.753502,129.488322) through (151.946725,159.681545), (152.059675,159.794496), (152.059675,225.630000), (151.549675,226.140000), (151.549675,227.791095), (151.632975,227.874395) to (152.727820,227.874395).
* RX_N from (121.594402,129.647422) through (151.787625,159.840645), (151.834675,159.887694), (151.834675,225.536802), (151.324675,226.046802), (151.324675,228.071250) to (151.927820,228.674395).
* TX_N from (152.569675,226.432540) through (152.227820,226.774395), (151.927820,226.774395) to (151.927820,227.074395).

On In9.Cu, SFP1 RX_P at x = 143.609675 cut off x = 143.760 to 144.750, y = 212.500 to 223.392 on dc569120. Cross the corner diagonally. Moving right 1.35 mm earlier left a 0.002825 mm strip on the adjoining 5c84df81.

* RX_P from (143.609675,206.557694) through (143.609675,211.459675), (144.959675,212.809675), (144.959675,223.814496) to (150.056725,228.911545).
* RX_N from (143.384675,206.464496) through (143.384675,211.552873), (144.734675,212.902873), (144.734675,223.907694) to (150.301375,229.474395).
* On In4.Cu replace the RX_N hook from (119.769675,114.397694) through (119.967869,114.199500) to (120.353500,114.199500). This clears KiCad's 0.048 mm neck against the 0.1 mm minimum.

## Retrying before removal

With SFP0 TX, WR_CLK.MAIN and WR_CLK.HELPER removed from both copies, the RX edits above also match their no-RX control at 37 errors and 251 warnings. Skip the TX edit in that case. The adjacent clock routes account for three additional dc569120 polygons in the first comparison. Removing RX alone does not clear them.

Try parallel offsets that bring the facing clearance edges closer than the pour's minimum width. At the first and last obstruction, slide the diagonal transition along the pair. Include the adjacent proposed via approach in the search when a pocket survives between two via disks. Keep existing copper fixed. Check that a displaced strip rejoins the same fill or disappears, then refill once for the whole batch. A straight 0.86 mm SFP1 shift left two islands on dc569120. Moving the In9.Cu section to In7.Cu crossed PCIE.REFCLK and split MGT_1V2.

KiCad accepted the geometry. I did not run Kelvin's guard. In `pcb_route_mesh/judge.rs`, `issue` includes position for isolated copper. Even a single surviving polygon can change its first vertex. For 6b2aa6e0 the vertex moved from (151.981987,183.518013) to (151.666162,183.518013). The zone still has one isolated polygon. The nearest track to the old marker was TX_P, yet removing RX alone cleared the extra polygon.

For a position mismatch, match old and new isolated components by zone, layer and positive area overlap. Require a distinct predecessor for each surviving island. Reject splits, newly detached connected copper and lost pad connections independently. Keep the ordinary clearance and connectivity checks. Counting reports by zone alone can hide a new island when a different one vanishes.
