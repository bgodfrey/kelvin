# KiCad 8 coil repairs, 27 December 2026

Both repairs closed their only open connection. KiCad found no new error on the changed copper in either the saved or refilled boards. Full-board reports still hit limits, so this result covers the repairs only.

## Contacts and retained copper

Each repair added three 0.2 mm F.Cu segments with matching endpoints at both bends. RX1 joins the centres of J3 pad 4 and U4 pad 19. LED2 joins U4 pad 12 to (137.790, 73.110) mm inside R4 pad 1, offset by (−0.035, 0.010) mm from the centre of its 1.025 by 1.4 mm rounded rectangle. Both full checks went from one open to zero. Neither report named a new segment in a violation.

I matched existing copper by UUID and resolved numeric nets to names. All 666 locked arcs, 849 straight tracks and 543 vias retained their geometry, nets, layers and lock state in each repair. Ten front zones and one back zone changed coordinates. Both inner fills stayed fixed. After KiCad refilled both sides, all 21 zone coordinate sequences matched across each repair.

## Independent KiCad 10 checks

On kelvin-c-1 I copied the three cases from `/tmp/coil040/shell` to `/tmp/coil040-verify`, using the same project settings on both sides of each repair. I ran `pcb drc --all-track-errors --format json` first as saved, then with `--refill-zones --save-board`. Each repair went from 1,356 to 1,355 errors as saved and stayed at 1,354 after refill. Each report also had 58 warnings. The untouched control stayed at 1,356 and 1,354 respectively, with zero opens.

I compared multisets of type, severity, sorted item UUIDs and description. The saved control files were byte-identical (SHA-256 prefix cb4afffb5b01), yet 852 findings changed identity at the 499 clearance and 199 short and hole limits. RX1 gained 63 report entries and lost 64 as saved, then exchanged 425 after refill. LED2 gained 53 and lost 54, then exchanged 501.

I split copies **after** each full check and ran KiCad without further refill. I kept all footprints, outline, outer tracks, arcs, zones and vias, removing inner tracks and zones and group records. The only saved difference was the loss of a back +5V zone edge error (48d0c4e8). After refill six dangling-via warnings changed identity in each all-via comparison at the 199 limit. I repeated both modes with vias partitioned by the first eight UUID hex digits modulo four. All 16 comparisons stayed below the limits (largest category 131). Each saved pair lost only that edge error. Every refilled pair matched exactly. Removing inner copper changes connectivity, so only intact boards establish the joins.

With just the 189 In2 arcs and GND zone among tracks, footprints and zones, both repairs retained four clearance errors and five edge errors as saved. One edge UUID changed from 088500ac to dd040449 at the same zero gap. Swapping only those two outline records on the intact RX1 input reproduced that change without moving copper. After full refill each side had the same 132 clearance and four edge errors. The 128 extra clearance findings remain a risk whenever KiCad refills the original design.

Scratch scripts and reports occupy 264 MiB on the shared box. No engine changes or builds.
