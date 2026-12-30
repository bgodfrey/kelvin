# Thor contact check, 27 December 2026

Two short traces removed both width warnings. KiCad found no new
faults and no open connections. All 144 pairs kept the same copper
and 95.0693% average side-by-side length.

## Input

I copied the judged board, project, rules and JSON report from
`~/finish/runs/harbor-4-thor/thor/judged` on kelvin-c-1. The board SHA-256
matches the run record, `47927b53e444ca9a4340e8b27f017e31baae0f566de8d51347e63dcbdb59a8e0`.
The first scratch refill timed out at 115 seconds. With a 600-second
limit and all track errors enabled, KiCad 10.0.8 reproduced the archived
report exactly. The edited rerun used those same flags.

KiCad measured 0.0304 mm at U6.1 (VCC_IN) and 0.0520 mm at J18.H22
(GPIO.USER_BTN0), both below the 0.0969 mm minimum on B.Cu. J18 already
has a 0.1 mm diagonal trace from inside its pad to (74.23, 105.35).
The adjoining horizontal trace ends at a via at (74.03, 105.35).
The via rim almost touches the pad away from the trace centreline.

## Drill clearance

All 1,809 via drill disks cleared all 4,808 copper pads, including pads
on the same net. The smallest edge gap was 0.1740003 mm from the 0.1 mm
drill at (163.53, 56.65) to R257.1. No drill moved.

The scratch script transforms the drill centre into each pad's local
coordinates. It bounds distant candidates by enclosing circles, then
subtracts the drill radius and corner radius from distance to the inner
rectangle, line or point. It covers 2,557 rounded rectangles, 1,476
circles, 694 rectangles and 62 ovals. For 19 custom pads it takes the
minimum over the anchor and 25 filled polygons, using containment and
distance to each edge. No copper shape was unsupported. The 52 paste-only
custom pads and two mask-only circles have no copper.

Separately, 91 round component holes and 20 slots were checked against
other pad records. The only overlaps were built into U30. Six holes
each share pad numbers 57 and 58 with surface copper, and 11 share 59.
The first two groups have distinct unconnected net labels. The last
group is GND. None of these holes is a routed via.

## Copper experiment

The first trial added two 0.1 mm wide B.Cu segments. A vertical link
from the VCC_IN via at (187.03, 73.25) to (187.03, 72.95) cleared U6.
Extending the J18 horizontal track from (74.23, 105.35) to (74.53, 105.35)
left the same 0.0520 mm warning. KiCad now named the track and via.
That run had 222 findings and zero opens. It used default severities.

For the second trial I kept the U6 link and replaced only the trial
extension with a link from the J18 via at (74.03, 105.35) to
(74.33, 105.517183). This puts the new copper across the narrow contact.
Both links begin at a via centre, cross the rim and end inside the pad.
The links are 0.300 and 0.343 mm long. Neither net is part of a pair.

For a router implementation, look for same-net via rims that graze a
pad on a shared layer. Include vias attached to the reported segment.
Find the closest pad boundary to the via centre, then extend through it
until the full trace end fits inside the pad. Prefer a legal axial or
45-degree direction when it covers the contact. Otherwise try the local
normal if the routing mode allows that angle. Use the net's legal trace
width, check the entire link against obstacles and keep it only if the
narrow contact clears without new faults. A path into the pad elsewhere
can leave the narrow contact in place.

## Verification

I compared the JSON findings as multisets, sorting each finding's items
and retaining UUIDs, locations, descriptions, severity and multiplicity.
Only the two width warnings disappeared. Of 223 original findings, 221
remain. Three are existing courtyard overlap errors. The 218 warnings
cover footprint libraries (199), silk near edges (10), silk over copper
(5), plated holes inside courtyards (2) and unplated holes inside
courtyards (2). KiCad substituted Noto Sans Regular for Lato.

The edited file retains every one of the 19,648 original track, arc and
via records byte for byte. The two additions touch none of the 288 net
names in the run's `quality.pairs.pairs`. With zero opens, this preserves
144/144 and 0.950693246840205 by the calculation in
`xtask/src/router_bench/arena/pairs.rs`. I did not rerun the router or
the pair scorer. The edited board SHA-256 is
`a2ab59bda4b50ee7d5d7b29d7c3b5de4e470dbb87f88a457bba38dc2430ace9d`.

## Replay

On kelvin-c-1, unpack `/dev/shm/contact040/contact040.tar.gz` into a
private scratch directory. The archive is temporary. To recreate the
edit without it, copy the three judged project files and insert the
two B.Cu segments above before the first segment. Use UUID
`08d1d60d-a36d-51f3-b822-c1e16e636c8b` for J18 and
`65892e71-7076-503e-8e7e-031523fac88f` for U6. Leave the existing
tracks intact. J18 uses the full net name
`/Expansion connector/GPIO.USER_BTN0` and a non-45-degree link.

Run the following in the unpacked directory with the box environment,
one nice CPU and private temporary storage.

```sh
export TMPDIR="$PWD" MALLOC_ARENA_MAX=2 OMP_NUM_THREADS=1
for d in base bridge; do
  (cd "$d" && timeout 600 "$KICAD_CLI" pcb drc --refill-zones \
    --severity-all --all-track-errors --format json -o replay.json judged.kicad_pcb)
  python3 compare.py "$d/replay.json"
done
python3 full.py bridge/judged.kicad_pcb
python3 verify.py
```
