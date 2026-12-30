# Apple and Sisu local exits

The only unconditional lower bound established here is zero opens. Neither footprint forces a positive count by local enclosure. Global routability remains unknown. KiCad 10.0.8 reported zero errors and 16 Apple or 26 Sisu unconnected items on the two judged area-rare boards. I ran pcb drc --severity-error --refill-zones with the copied project rules under ~/finish/obstructions on kelvin-c-2. Counts below separate DRC violations from unconnected items. These probes do not check warnings, assembly yield or fabrication approval.

## apple-iie-mmu-3v3

On the judged board, adding just two GND through vias at U2 D2 (151.0235,106.8029) and L13 (149.6093,100.4389) mm gave **0 errors, 14 opens** after refill. Both 0.40/0.30 through vias (tg report) and 0.30/0.10 F.Cu to In1.Cu microvias (ground report) worked in separate runs. In1.Cu carries GND, In2.Cu carries +3V3. Both options drill in pad. Check the fabrication process before adopting either.

A 0.30 mm ball on 0.50 pitch leaves 0.20 mm between neighbors. A 0.15 neck plus twice 0.125 clearance needs 0.40. Along a diagonal the available gap is 0.407107, leaving only 0.007107 mm slack. Eight fixed foreign neighbors would close the square around a ball. Inside that square the nearest neighbor is at most 0.50 away, so a 0.50 or 0.60 via requiring 0.525 or 0.575 cannot fit. A 0.40 via needs 0.475 for copper and exactly 0.50 for its 0.30 drill with 0.20 hole clearance. Two neighboring 0.40 vias on different nets need 0.525 separation. The simultaneous 18-center through-via and stub trial failed with 19 clearance errors.

The eight-foreign-neighbor premise fails. U2 has free pins, even though each carries a named NC net. KiCad allows a track to use one. Reserve each such pin for one net. On board.kicad_pcb with no existing tracks or vias, **all 16 exits together reached 0.50/0.30 F.Cu to B.Cu vias with 0 errors** (final.py, paths.kicad_pcb, final.drc, 198 unconnected). No microvias or via-in-pad needed. These are local traces, with some arbitrary-angle ends. They do not solve the rest of the board.

Reproduce with 0.15 mm F.Cu polylines in U2 grid units. Rows ABCDEFGHJKLMNP start at 0, columns start at 1. For row i and column j set x = (j − 7.5)/2 and y = (i − 6.5)/2. Board coordinates in mm are (150.316359 + (y − x)/√2, 103.620926 − (x + y)/√2), rounded to nm. The last point is the via.

```
N13 P12 (14,12) (14.5,12)
D2  E3  (4.3,3.75) (6.7,4.1)
C3  D4  (5.4,5.15)
B4  C4  D5 (3.1,5.07)
B6  C6  D6 (4,6.18)
B7  C7  D7 (3.25,7.2)
N10 M10 L10 (9.7,9.6)
N6  M6  L6 (9.5,6)
M3  L4  (9.5,4.5)
C13 C14 C15 (2,15.5)
E1  E0  (4,-0.5)
F13 F12 F11 (5,10.5)
G13 G14 G15 (6,15.5)
J2  J3  J4 (8,4.5)
K13 K12 K11 (8.6,10.7)
L13 M14 M15 (11,15.5)
```

On a copy stripped of movable routing, 18 centered 0.30/0.10 microvias with 0.15 wide In1.Cu stubs passed together (micro3). The 0.20 board minimum failed the 0.30 netclass minimum 18 times. On the routed board the same larger trial hit A14 and ORA_~{OE}. Omitting P10, N10 and G13 gave 0 errors and 14 opens (fixed). Prefer reserving free pins and exact diagonal escapes before routing other nets. A coarse grid can miss the diagonal opening.

## sisu-sse-9

Sixteen of 26 opens involve SW2 through SW17 column pads. A continuous foreign F.Cu ring with inner radius 2.40 around the 2.00 radius pad blocks a front-only path. If no layer change is allowed inside any ring, each isolated center adds one missing join to its externally connected column. The six-layer board allows other paths.

With movable routing removed, a 0.25/0.15 through via at radius 2.10 clears the center pad with its drill and overlaps its copper. The ring leaves 0.175 copper and 0.225 hole clearance against 0.15 and 0.20 required. A uniform +X trial gave 11 errors including U11's keepout and back pads. A 15-degree sweep gave simultaneous **0 errors** with radial 0.10 In2.Cu traces to radius 3.675 (chosen report, 396 unconnected). Use +X except SW2 at 30°, SW5 and SW10 at 15°, SW9 at 75° and SW12 at 105°, measured toward +Y. Preserve the U11 keepout.

On the judged routing, all 16 F.Cu to In1.Cu 0.30/0.10 microvias at radius 2.08 with 0.10 radial tracks to 3.64 passed together (last.py, last report, **0 errors, 26 opens**). Use −X for SW3 and SW8, +Y for SW11, −Y for SW12 and +X elsewhere. The 0.25 microvia trial failed 16 diameter checks. Reserve through exits before other routing where possible, then route the three column trees. The ten other opens and the historical difference from 18 remain unexplained by the rings.
