# VME debug clock around the 5VREG corner

KiCad 10.0.8 accepted a left detour on the shortened barge draft. It removed the extra isolated piece of 5VREG and added no reports. Both BCLK_B1_DBG legs already passed the 5 mm uncoupled limit and still pass. The cost is 14.374 mm of extra track per leg.

## Candidate construction

When a parallel run splits a supply zone, try both outside edges of the zone. Extend the incoming diagonals to a parallel run beyond the edge. Turn diagonally past the far corner with clearance for the inner leg. Intersect that return with a horizontal run, then use another diagonal to meet the original straight before the via approach. Offset each supporting line by the pair spacing along its normal and intersect adjacent lines to get the bends. For a 0.225 mm pitch the diagonal intercepts differ by 0.3182 mm. Collapse redundant collinear points. Reject crossings and check the actual refill, both pad chains and pair rules before scoring added length.

Sliding right by 7.5 mm crossed BCLK_B2_DBG and hit J3 pad 2. Returning directly from the left corner hit the N via with P. The horizontal run lets P clear that via. These points in mm reproduce the successful In7.Cu section between unchanged endpoints. All tracks here are 0.1 mm wide.

| N | P |
|---|---|
| 177.097625, 227.151545 | 177.256725, 227.310645 |
| 144.475000, 259.774170 | 144.700000, 259.867370 |
| 144.475000, 288.793200 | 144.700000, 288.700000 |
| 154.906800, 299.225000 | 155.000000, 299.000000 |
| 157.906800, 299.225000 | 158.000000, 299.000000 |
| 159.704675, 301.022875 | 159.929675, 300.929675 |
| 159.704675, 301.424496 | 159.929675, 301.517694 |

## Checks

Errors fell from 45 to 44. Warnings stayed at 251. The multiset of complete JSON records with sorted items, including UUIDs and positions, lost one isolated_copper on e882e4f2-eb7d-458c-9b9a-b5ea7222f75a and gained nothing. Both original reports use the zone origin (145.2, 260.5). The refilled board distinguishes them. The 12-vertex polygon starting at (159.511162, 260.518013) disappeared. The 96-vertex polygon starting at (166.881987, 260.518013) now spans x 145.2 to 166.9 instead of 160.105175 to 166.9. The pre-existing isolated zone remains.

KiCad reported 499 unconnected items on each copy, its cap. Neither leg appeared in either report. Joining exact endpoints by layer and linking F.Cu to In7.Cu at through vias gave one chain per leg before and after, two vias each, no branches or detached cycles. Both tips lie inside their transformed front pads. N joins C482.1 (177.297175, 215.3975) to TR3.4 (157.7775, 309.1475). P joins C484.1 (177.9225, 215.65) to TR3.6 (158.22, 304.8525). Excluding barrels, N went from 17 segments and 106.749267 mm to 20 and 121.123302 mm. P went from 19 and 104.979503 mm to 22 and 119.353538 mm. Removing only these two nets’ In7 segments left byte-identical input boards.

## Replay

The requested revision was d0feb808d2. This checkout started at 7a24430bf2 with only progress files changed since then. No build ran. The supplied PCB already has the shortened N contacts. The tide project and rules match barge byte for byte. SHA-256 follows in PCB, project, rules and edited PCB order before KiCad rewrites.

~~~
a00ce2436951a5ad3d9ac1cfcfae6d1aaa0408473ee133de3963d60938febcf1
202dbdc998da4684cd495a14a129c4fe1688170e57acea142f9ee7c204927acf
90f428d6594827b01257218aaf92a73d4d5307d5535bb7e49462ca426adf0199
129c5389d59d08be37e61cb9307633a044dbe303b1e2ac83fe49222c48cff8e6
~~~

Run from a fresh directory with the scratch scripts while c-1 retains them. The fix script replaces the two approaches and straights above. Each first straight piece keeps its UUID. Further pieces use UUIDv5 with the old straight UUID as namespace and decimal indices 1 through 4.

~~~sh
~/kelvin-build/box-sh kelvin-c-1 --peek 'taskset -c 2 bash -s <<"RUN"
set -e
cd /dev/shm/debugbend040
mkdir replay
cp fix graph check replay/
cd replay
mkdir a
cp /tmp/pair040/barge/m0-58-false.kicad_pcb a/board.kicad_pcb
cp ~/finish/runs/tide-full-v/vme/router/board.kicad_{pro,dru} a/
python3 fix d
sha256sum a/* d/*
python3 graph a d
for dir in a d; do
 (cd "$dir" && timeout 150 "$KICAD_CLI" pcb drc --refill-zones --save-board --format json -o drc.json board.kicad_pcb)
done
python3 check a d
python3 graph a d
RUN'
~~~

The original run also checked an unsaved refill against a saved control with zero differences. This is one first draft. The exact passing uncoupled length, later routing, timing impact and other boards remain unmeasured.
