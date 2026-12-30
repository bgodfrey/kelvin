# Reserve the last joint exit before a pair takes it

On stripped Thor, 13 pads fit a short row pattern that includes U56.22. Three lose every sampled exit when the 144 judged pairs go back on the board. On VME the same pattern finds none. Protect the last option during length routing there.

## Pick the row before routing

Take surface contacts on multi-pad nets in the job without a partner or length rule. Keep axis-aligned standard shapes up to 0.700 mm on each side. Count distinct launch directions with at least one short trace and through hole. For a pad with one direction, look along its transverse axis within 0.550 mm of the centre and 0.035 mm of the row. Require a paired contact on one side and a different ordinary one-direction contact on the other, all on the same face. This uses only pad geometry and the job spec.

Of 2,025 Thor reference and pin keys, 124 have no sampled site and 453 have one direction. Pair copper takes the last site from 69 of those 453. The row filter selects U33.3 and .23, U56.5, .13 and .22, and pins 3 and 8 of U25, U28, U38 and U58. Only U33.23, U56.5 and U56.22 lose all sites. Reserving the shortest option for each of 13 would touch five pairs. Protecting every alternative would touch nine. These counts measure direct collisions with steep-full-t, before any reroute. For comparison, all 453 clouds together touch 61 pairs.

## VME-WREN

Of 2,131 keys, 91 lack a site and 341 have one direction. Only IC30.14, IC30.29, C491.2 and both R391 pins lose all sites to storm's 42 pairs. All 614 screened IC5, IC13 and IC14 contacts retain a site. Of the 38 bare chip contacts from the fill study, only one has a single direction and 31 have four or more.

Overlay length nets as well and 66 of 614 lose all sites, including 24 of the 38. On all foreign copper, 35 of 38 lose all sites. The minimum blocker count is zero for three, one for 25, two for four, three for five and four for one. DQ14 alone blocks a best option at IC13.D1, D2 and E1. IC13.B1 needs at least three nets moved in this sample. Check for an existing connection before charging anyone. Many contacts with no free drill already have a trace.

## Two holes with USB0.D fixed

U56.22, .23 and .24 each have 29 eastward sites. For .22, x 216.925 allows offsets 0 and ±0.050 from y 101.726. At 216.975 add ±0.100. At 217.025, 217.125 and 217.225 add ±0.200 too. All 29 hit TX2_P and USB0.D+. Of those, 12 hit just those legs, five also hit TX2_N, two also hit D− and ten hit both extra legs. Pin 23 keeps nine sites and pin 24 keeps 15. Only 21 of the 29 pin 22 sites fit any pin 23 choice. Of 841 combinations, 173 clear one another, 77 with pin 23 clear of pairs. Across three pins only 178 triples fit, 23 with both 23 and 24 clear of pairs.

Extend the transverse search past half pitch. On F run 0.100 mm from (216.445,101.726) to (216.804,101.726), then (217.025,101.505). From (216.445,101.325) go through (216.660,101.325) to (217.035,100.950). Drill both 0.100 through 0.450 copper. The nearest pad gaps are 0.11456 to pin 23 and 0.115 to pin 24. The first hole now hits only TX2_P. Shift both TX2 bends by +0.195 along x at entry and y at departure. Shift RX2 likewise by +0.105 including its jog. This moves two pairs and leaves the inner pair intact.

KiCad refill on stripped Thor plus all 7,218 judged paired segments and 599 paired vias passed with zero clearance errors. A first try at 0.155 and 0.065 with the second hole 0.020 farther right failed twice (0.0763 to TX2_P and 0.0962 to the INT_R trace). The successful report has 255 findings including three existing courtyard errors, 252 warnings including two dangling vias and the Q23 width warning, and 499 capped opens. This proves only the two launches. The second hole consumes **all 29** sampled pin 24 options. Reject this placement unless FAULT_N already has a surface route or a wider search recovers it. No full routing or share measurement ran.

## Router experiment

Before `couples`, build the small row sets from pads and partner membership. Keep exact V2 bends like `Stub.points` and a separate through centre. Test wire capsules on the launch face and rings on every layer with the actual rules. Link incompatible options on adjacent pads, including ring against wire. Search the smallest remaining domain first. During `screen`, use `Couple::distance_to` and owner indices to remove choices temporarily. Charge only a proposal that destroys the last compatible assignment. Retry the blocking pair with the chosen copper present and recheck neighbouring pairs. Release a reservation on real connectivity. Repeat the test during length negotiation on dense circular arrays, where the row filter misses the loss. Compare against unchanged copper after refill.

## Reproduce on kelvin-c-1

Use `~/kelvin-build/box-sh kelvin-c-1 --peek` with `cd ~/finish/access-order` and `taskset -c 14-15 timeout 100 bash` around the commands. For each of t and v run `python3 -B score.py t`, `python3 -B report.py t` and `python3 -B sel.py t` with the corresponding letter. Run `python3 -B joint.py t`, `python3 -B full.py v`, `python3 -B bare.py > bare.log`, `python3 -B cross.py v` and `bash run`. The last command rebuilds the writable test copy and calls the private KiCad wrapper. Scratch used 90 MB.

The screen tries four normals at ring radius plus 0.005, 0.055, 0.105, 0.205 and 0.305 beyond the pad edge, with the seven offsets above and a final 45 degree bend. Circles also try four diagonals at 0.350 to 0.600 per axis in 0.050 steps. It uses 0.100 clearance, 0.005 to own pads and 0.400 via diameter on VME. Counts are sampled geometric estimates. Keys collapse repeated pin names. Noncircular pads use boxes, custom shapes use nominal sizes, rotated obstacles are approximate and the full VME overlay uses chords for 62 arcs. The screen omits zones, board edges, keepouts and local rules. Only the two-hole trial ran KiCad.
