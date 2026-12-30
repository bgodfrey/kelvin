# Why seven open boards still have gaps

The 54 open connections on these boards need different repairs. On Koppar and Ocellus, other tracks occupy every straight exit I found on the input. On Sisu, 16 gaps belong to keypad contacts encircled by another net, so following the front surface alone cannot join them.

## What the judge saw

These are archived KiCad findings, with new local geometry checks on scratch copies. The root on kelvin-c-4 is `/data/home/arena/runs`. Use `fb4b44ccee-open-light` for Koppar, Radian, Neo, Apple and OpenRX, `29742f79e1-open` for Ocellus and `757756ad25-open-u` for Sisu. Each board has `record.json`, `judged/judged.kicad_pcb` and its project and rules. For the run before rejudging, drop the final -u to find `router/said.json` and `router/board.kicad_pcb`. All seven inputs and judged boards matched their SHA-256 records. All seven had zero new errors. No whole-board routes ran.

For each unique pad named by KiCad I added eight tracks spaced 45° apart on its layer. Each starts at the pad centre and runs half its larger dimension plus 0.30 mm, at the board minimum width. I ran KiCad 10.0.8 pcb drc with --all-track-errors --refill-zones --format json --severity-error on the input and judged board separately. I matched findings to each added track UUID and discarded conflicts between probes. A clear direction means no reported error on that stub against existing geometry. It can overlap same-net copper. A local pass does not establish a complete path, permission to narrow a power trace or a place to drill. A failed eight-way sample cannot rule out turns or an offset start.

Of 76 distinct pad endpoints, 13 had no clear sampled direction on the judged copper.

## Repairs in priority order

**Koppar.** The three DVDD pads of U5 are 0.20 × 0.875 mm on 0.40 mm pitch. Each has only north and south clear on the input. On the result +3V3 takes both sides of pin 50, the inside of 45 and the inside of 23. RP_USB_DM takes the outside of 45 and a SWCLK via and track take the outside of 23. The 0.20 mm inter-pad gap cannot carry a 0.10 mm track plus two 0.10 mm clearances. Reserve the short inward tie from 50 to 45 and an outward neck on 23 before routing +3V3. The matching f-open-best-u board joins DVDD without vias, with a 0.10 mm horizontal link at y = 46.1502 and a 0.1998 mm exit from 23 to y = 54.1463. Its two remaining opens are GND. This is a geometry witness on differently routed copper.

**Radian.** The GND balls have four diagonal exits apiece at 0.15 mm. Kelvin tried 0.55/0.25 mm vias and reported shortages of 125 µm against JTAG_TMS and 41 µm against V3V3. U1.106 retains three diagonals, but the V1V8 search reports a 239 µm via shortage against GND and a 100 µm shortage for a 0.40 mm track against V1. Try the four half-pitch offsets before the general search. Freerouting joins these nets, using 0.30 mm GND diagonals to (95, 97) and (105, 93). Its opens are FLASH_CLK_RAW and INIT_B.

**Neo.** The planner skips U2.23 to PWR_PMID because one end is a zone. Its 0.825 mm long pad ends at y = 149.225 and the nearby filled copper ends at 149.0. Its north exit is clear. Target the nearest filled boundary. The two VBUS fills on In2 and B have no overlap, with 5.855 mm between their closest filled points. A single vertical via cannot directly touch both fills. Search for a track and via together. Kelvin reports no room at the VBUS start. The +5V attempt asks for 1 mm at U8.6, where U8.5 leaves 0.325 mm from centre to copper. Subtracting 0.15 mm clearance leaves at most 0.35 mm centred width. A minimum-width escape can fit locally, subject to current requirements. The zero-open Freerouting result has 29 new errors.

**Apple.** The rotated U2 array has 0.30 mm balls on 0.50 mm pitch. The 0.20 mm gap is smaller than two minimum clearances of 0.125 mm alone. Use perimeter escapes and test alternate layers before consuming them. The field search found 25 paths and laid 17. Clearance checks rejected A15, ORA6 and ~{INH} at 0.0707, 0.0260 and 0.0500 mm. A2 failed to reach the endpoint during laying. The recorded constrictions are +3V3 for the two GND gaps, A10 for A12, A1 for A4 and Q3, Q3 for A6, ORA2 for A7 and ORA3 vias, A6 for ORA0, ORA5 for TDI and GND for ~{DMA}. TCK names its own net, so inspect the existing stub before treating it as a foreign obstacle.

**OpenRX.** U6.10 on CTRL2 loses its north and south exits to DIO1_B and RST_B tracks and vias. U8.5 has no sampled exit even before routing. Try an offset start there. C16.1 on +3V3 drops from six directions to northwest only. RXEN24 must leave U7.6 east. The U1 ends of NSS_A and CHIP_EN retain north only. TXEN24 and XTAL_P have local exits, so the records do not establish where the remaining corridor fails. Keep the oscillator pair together when considering a repair.

**Ocellus.** Reserve the sole west exit of U203.26 for 3V3_ETH before ETH_5V. Reserve the sole south exit of U203.35 for ETH1_X1 before the 1V0_ETH via and track. Neither exit survives routing. Both nets remain open in the matching Freerouting record too.

**Sisu.** Each keypad column contact is a 4 mm disc inside the other net’s continuous ring of radius 2.75 mm and width 0.70 mm. The inner ring edge is 2.40 mm from the centre. The 2.30 mm probes stop inside the ring, explaining the many apparently clear exits. Use a different layer. CHR_STAT1 takes the only east exits from U8.10 and U8.11. The remaining audio route reports LS1.2 blocking Net-(C66-Pad1) even though LS1.1 has local exits. The planner skips the RF antenna drawing-to-zone case. Check the intended antenna shape before bridging it. This run hit the time limit.

## Stage attribution

All seven read_back reports show zero dangling removals and zero unjoined paths. Koppar, OpenRX and Ocellus have no field expansions. Their generic no-path message is assigned to searched but unjoined mesh connections in pcb_route_auto/one_by_one.rs. It cannot identify which search step failed. The zone skips are in pcb_route_plan.rs, the no-room start in pcb_route_field.rs and path-laying failures in pcb_route_connect.rs. The remaining reasons above come from failed and skipped in said.json. A search attempt and the final KiCad gap can have different endpoints on the same net.

## Local KiCad experiments

Fresh baselines on Radian, Neo and Sisu had 3, 3 and 18 opens respectively and zero errors. All edits here were isolated experiments on copies under ~/finish/open-proof on kelvin-c-4.

- **Neo, verified improvement.** One 0.15 mm B.Cu segment on PMID from (171.45, 149.6375) to (171.45, 148.9) reduced three opens to two with zero errors after refill. Prefer a short pad-to-fill connection over the unconditional zone skip. For +5V, the straight leg to (182.8, 106.5) followed by a diagonal to (183.5, 107.2) failed even at 0.127 mm. It crossed two tracks. Narrowing alone cannot fix that path.
- **Radian.** For each of the three U1 balls, I tested four separate 0.15 mm diagonals ending in a 0.50/0.25 mm through via at x ± 0.5, y ± 0.5. All twelve produced errors. Even the two successful Freerouting locations fail against Kelvin’s existing copper. Reserve GND before JTAG_TMS and V3V3. The closest V1V8 trial at (101, 94) had only one clearance error, 0.1334 mm against 0.15 mm required.
- **Radian, verified improvement.** Moving that via 0.03 mm in eight directions gave three clean results. A 0.15 mm F.Cu segment from (101.5, 93.5) to a 0.50/0.25 mm V1V8 via at (101.03, 94), (101, 94.03) or (101.021213, 94.021213) reduced three opens to two with zero errors after refill. Each segment departs slightly from 45°. Try nearby via centres after a clearance failure and validate the approach angle separately.
- **Sisu.** I tried vias 2.10 mm east of each of the 12 regularly spaced contacts, with 0.25 mm diameter, 0.15 mm drill, 0.15 mm tracks and straight column trunks. Each of the four inner-layer variants left nine opens but introduced 22 errors including the U11 keepout. B.Cu left 11 opens with 117 errors. Reject those layouts. The nominal annular space is only 0.40 mm. A 0.125 mm radius via with 0.15 mm ring clearance can sit at radius 2.125 mm at most. A 0.075 mm radius drill outside the centre contact needs at least 2.075 mm before manufacturing margin. Removing the trunks and trying eight common via directions across all 12 contacts still gave 16 to 49 errors per layout and left all 18 opens. Choose the offset separately for each contact. Check mask exposure and switch contact requirements separately.
- The large initial Apple probe batch produced ambiguous clearance counts. I split it into eight groups of at most four pads per board state. Each report had at most 107 errors. The table uses the split results.

## All 54 KiCad gaps

Coordinates are millimetres. F and B are the upper and lower copper layers. After each pad, the number before the slash counts clear input probes. The compass directions after it passed on the routed board, with north toward decreasing y. A dash means none passed. Non-pad positions are the locations KiCad reported for those items, which need not be the closest points on the copper.

### koppar-lte-modem (3 open)

Input e7a893842c, judged fb448be0b5. 4 layers. Test width 0.100 mm.

| Net | First item (x, y) | Second item (x, y) |
|---|---|---|
| `DVDD` | U5.50 F (18.88, 45.5425) · 2/– | U5.23 F (19.68, 52.4175) · 2/– |
| `DVDD` | U5.23 F (19.68, 52.4175) · 2/– | Track F (20.66, 55.18) |
| `DVDD` | U5.45 F (20.88, 45.5425) · 2/– | U5.50 F (18.88, 45.5425) · 2/– |

### radian (3 open)

Input b755fe9e44, judged 2f4503357b. 6 layers. Test width 0.150 mm.

| Net | First item (x, y) | Second item (x, y) |
|---|---|---|
| `GND` | U1.148 F (95.5, 96.5) · 4/SE,SW,NW,NE | C119.2 B (95.766655, 97.233345) · 5/SE,S,SW,W,NW |
| `GND` | C116.2 B (104.766655, 94.233345) · 5/SE,S,SW,W | U1.109 F (104.5, 93.5) · 4/SE,SW,NW,NE |
| `V1V8` | U1.106 F (101.5, 93.5) · 4/SE,SW,NE | Track In2 (101.125, 94.25) |

### neo-81 (3 open)

Input 21bf5c8126, judged 4cc113749f. 6 layers. Test width 0.127 mm.

| Net | First item (x, y) | Second item (x, y) |
|---|---|---|
| `VBUS` | Zone In2 (143.2, 153.4) | Zone B (172.9, 150.15) |
| `PMID` | Zone B (171.3, 149.0) | U2.23 B (171.45, 149.6375) · 1/N |
| `+5V` | Track B (183.5, 107.2) | U8.6 B (182.8, 103.5875) · 5/E,SE,S,N,NE |

### apple-iie-mmu-3v3 (16 open)

Input b70f9e238a, judged d93a824d07. 4 layers. Test width 0.150 mm.

| Net | First item (x, y) | Second item (x, y) |
|---|---|---|
| `GND` | U2.A5 F (148.902145, 106.802907) · 4/NE | U2.D2 F (151.023466, 106.802907) · 0/– |
| `GND` | U2.P10 F (151.730573, 100.438945) · 5/E,SE,NW,N,NE | U2.L13 F (149.609252, 100.438945) · 0/– |
| `A15` | U2.N10 F (151.377019, 100.792499) · 2/SE,SW | U8.4 F (151.944036, 85.55751) · 1/S |
| `~{DMA}` | U2.N6 F (152.791233, 102.206712) · 3/SW | U8.7 F (153.444036, 85.55751) · 1/S |
| `~{INH}` | U2.M3 F (153.49834, 103.620926) · 3/NE | U8.8 F (153.944036, 85.55751) · 1/S |
| `TDI` | U2.B4 F (149.609252, 106.802907) · 2/NW | U4.1 F (152.7394, 123.125637) · 6/E,SE,SW,NW,N,NE |
| `TCK` | Track F (152.319, 122.104) | U2.B6 F (148.902145, 106.0958) · 2/SE,NE |
| `A2` | U7.7 F (146.4578, 116.9926) · 1/N | U2.B7 F (148.548592, 105.742246) · 1/NE |
| `ORA0` | U2.C3 F (150.316359, 106.802907) · 2/– | U6.9 F (152.7772, 115.1864) · 4/S,SW,W |
| `A4` | U7.9 F (145.4578, 116.9926) · 4/N | U2.C13 F (146.780825, 103.267373) · 2/NW |
| `ORA3` | U2.E1 F (151.730573, 106.802907) · 4/E | U6.6 F (152.7772, 113.6864) · 1/W |
| `A6` | U3.3 F (147.4094, 93.594637) · 1/S | U2.F13 F (147.841485, 102.206712) · 2/SE,SW |
| `Q3` | U2.G13 F (148.195039, 101.853159) · 3/SE,NW,NE | U7.3 F (148.4578, 116.9926) · 1/N |
| `ORA6` | U6.3 F (152.7772, 112.1864) · 1/W | U2.J2 F (152.791233, 105.03514) · 2/NW,NE |
| `A7` | U3.4 F (147.9094, 93.594637) · 1/S | U2.K13 F (149.255699, 100.792499) · 2/SE,SW |
| `A12` | U2.N13 F (150.316359, 99.731839) · 0/– | U3.9 F (150.4094, 93.594637) · 4/E |

### openrx (9 open)

Input 71374004a1, judged ec5a9f3cc0. 6 layers. Test width 0.090 mm.

| Net | First item (x, y) | Second item (x, y) |
|---|---|---|
| `OpenRX-Gemini//LR1121_B/RXEN24` | U6.20 F (115.65, 112.7) · 2/E,W | U7.6 F (116.45, 105.8) · 1/E |
| `OpenRX-Gemini//LR1121_B/RXEN24` | U7.6 F (116.45, 105.8) · 1/E | R12.2 F (116.6, 103.62) · 7/E,SE,SW,W,NW,NE |
| `OpenRX-Gemini/+3V3` | C16.1 B (104.8, 112.52) · 6/NW | Track B (105.775, 112.195) |
| `OpenRX-Gemini/+3V3` | Via F - B (116.575, 104.32) | R12.1 F (116.6, 102.98) · 7/E,SE,SW,W,NW,N,NE |
| `OpenRX-Gemini//LR1121_B/CTRL2` | U6.10 F (111.95, 114.9) · 2/– | U8.5 F (112.83, 105.0) · 0/– |
| `OpenRX-Gemini//LR1121_A/TXEN24` | U3.19 F (107.05, 111.55) · 2/E,W | Track F (109.42, 105.67) |
| `OpenRX-Gemini//ESP32-C3/NSS_A` | U3.24 F (107.05, 109.05) · 4/E | U1.4 B (109.2, 113.55) · 1/N |
| `OpenRX-Gemini//ESP32-C3/CHIP_EN` | Track B (102.355, 113.635) | U1.7 B (107.7, 113.55) · 1/N |
| `OpenRX-Gemini//ESP32-C3/XTAL_P` | U1.30 B (111.4, 111.85) · 2/E,W | L2.2 B (113.83, 112.95) · 5/SE,S,SW,NW |

### ocellus (2 open)

Input 9b684adb23, judged 53ede1d247. 6 layers. Test width 0.100 mm.

| Net | First item (x, y) | Second item (x, y) |
|---|---|---|
| `3V3_ETH` | U203.26 F (68.0625, 37.2) · 1/– | Track B (65.625, 37.2) |
| `ETH1_X1` | Track F (67.875, 42.45) | U203.35 F (70.3, 39.4375) · 1/– |

### sisu-sse-9 (18 open)

Input 06d64c95e1, judged cb16b4130c. 6 layers. Test width 0.100 mm.

| Net | First item (x, y) | Second item (x, y) |
|---|---|---|
| `/KEYPAD_BACKLIGHT/Net-(U4-COL1)` | SW3.1 F (43.9, 99.0) · 7/S,SW,W,NW,N,NE | U8.10 F (31.8, 107.65) · 1/– |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL1)` | SW8.1 F (43.9, 115.85) · 7/SE,S,SW,W,NW | U8.10 F (31.8, 107.65) · 1/– |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL1)` | SW11.1 F (43.9, 124.85) · 7/SE,S,SW,W,NW,N,NE | SW8.1 F (43.9, 115.85) · 7/SE,S,SW,W,NW |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL1)` | SW14.1 F (43.9, 133.85) · 7/SW,W,NW,N,NE | SW11.1 F (43.9, 124.85) · 7/SE,S,SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL1)` | SW17.1 F (43.9, 142.85) · 7/S,SW,W,NW,N,NE | SW14.1 F (43.9, 133.85) · 7/SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL2)` | U8.11 F (31.8, 107.15) · 1/– | SW5.1 F (53.0, 106.25) · 7/SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL2)` | SW7.1 F (57.65, 115.25) · 7/SW,W,NW,N,NE | SW10.1 F (57.65, 124.25) · 7/SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL2)` | SW7.1 F (57.65, 115.25) · 7/SW,W,NW,N,NE | SW5.1 F (53.0, 106.25) · 7/SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL2)` | SW10.1 F (57.65, 124.25) · 7/SW,W,NW,N,NE | SW13.1 F (57.65, 133.25) · 7/SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL2)` | SW16.1 F (57.65, 142.25) · 7/SW,W,NW,N,NE | SW13.1 F (57.65, 133.25) · 7/SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL2)` | SW4.1 F (59.4, 99.0) · 7/SW,W,NW,N,NE | SW5.1 F (53.0, 106.25) · 7/SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL0)` | SW9.1 F (30.15, 124.25) · 7/SE,S,SW,W,NW,N,NE | SW6.1 F (30.15, 115.25) · 7/SE,S,SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL0)` | SW12.1 F (30.15, 133.25) · 7/SE,S,SW,W,NW,N,NE | SW9.1 F (30.15, 124.25) · 7/SE,S,SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL0)` | SW15.1 F (30.15, 142.25) · 7/SE,S,SW,W,NW,N | SW12.1 F (30.15, 133.25) · 7/SE,S,SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL0)` | U8.9 F (31.8, 108.15) · 1/E | SW6.1 F (30.15, 115.25) · 7/SE,S,SW,W,NW,N,NE |
| `/KEYPAD_BACKLIGHT/Net-(U4-COL0)` | U8.9 F (31.8, 108.15) · 1/E | SW2.1 F (28.55, 99.0) · 7/SE,S,SW,W,NW,N,NE |
| `Net-(C66-Pad1)` | Track B (35.5, 47.6875) | LS1.1 F (40.485499, 45.850537) · 8/E,SE,S,SW,W,NW,NE |
| `/RF/ANT` | Rectangle B (59.662274, 46.025893) | Track B (54.875, 48.5) |

## Same-layer pad to fill

The existing plane command now tries a straight stub from a single-layer pad outside the pour to actual same-layer fill. It samples eight directions at 0.25 mm increments within 1.5 mm. It tries the normal width first. A pad-width neck is limited to the pad’s longer dimension and respects the board, rule and intent minimums. Explicit width rules and a requested preferred width disable that fallback. The existing local edit check, refill and connectivity checks still apply.

I built the debug CLI on kelvin-c-4 with `cargo build -p kelvin-cli -p kelvin-app --bin kelvin`. The first build ran out of disk. Cleaning the app’s dev artifacts freed 8.9 GiB. No tests added. These are single wall times including CLI startup, excluding the external KiCad runs. Each used a separate copy under ~/finish/open-proof with KiCad DRC before and after, refilling zones and checking all track errors. Every copy had zero KiCad errors before and after. Kelvin read back zero unjoined and zero dangling removals.

- Neo, fb4b44ccee-open-light judged copy, `kelvin pcb autoroute judged.kicad_pcb --net PMID --no-vias --max-seconds 40 --json`. Class width alone left three opens. Offsetting a half-width exit failed too. The final run in neo-81runm3o6g0la took 11.115 s and left two opens, VBUS and +5V. The only difference among footprints, segments, arcs and vias was one new 0.25 mm B.Cu segment from (171.45, 149.6375) to (171.45, 148.8875). Full check, zone refill and connectivity read-back were true. No prior pad connection broke. The 1 mm class preference exceeds the 0.25 mm pad width. This proves connectivity and design rules, not current capacity.
- Neo, same judged starting point, VBUS alone took 1.145 s and left all three opens. The two zones need a layer change. Falera’s finished fb4b44ccee-open-light board stayed at zero opens in 0.636 s without a net filter.
- On the original router inputs, Neo PMID and /Charger/SW_CHG together reduced 400 opens to 399 in 4.402 s. TP10.1 to PWR_SW stayed skipped. Ocellus A_BAT on 29742f79e1-open took 4.729 s. Kelvin reported three routes but KiCad still counted 499 opens. Both A_BAT zone edges stayed skipped. Koppar +3V8 on fb4b44ccee-open-light went from 171 to 166 in 7.852 s. Both VBAT feed edges stayed skipped, so the five closures do not count as new fill repairs.

These runs cover selected nets and a finished control. They do not establish a whole-board speedup or a full arena result. No mesh or length tuning changes were needed.

## Radian, octilinear escape checks

I repeated the three successful V1V8 offsets on copies of fb4b44ccee-open-light judged copper with a 0.20 mm track, half the power class width. Moving the start inside U1.106 to (101.5, 93.53) permits a straight 45° approach to (101.03, 94) or (101, 94.03). Starting at (101.5, 93.542426) reaches (101.021213, 94.021213) at 45°. The board minimum via is 0.50 mm with a 0.25 mm drill and 0.125 mm annulus. KiCad refill left two opens and zero errors in all three trials.

**Ground is physically blocked at this scale.** For each half-pitch centre I measured the distance to the nearest foreign track centreline, less half its width, the minimum via radius (0.25 mm) and the clearance (0.15 mm). The following amounts are deficits in mm. Moving the centre by 0.03 mm can recover at most 0.03 mm by the triangle inequality.

| Ball | Northwest | Southwest | Northeast | Southeast |
| --- | --- | --- | --- | --- |
| U1.148 | V3V3 0.5500 | JTAG_TMS 0.3866 | V3V3 0.1581 | V3V3 0.2491 |
| U1.109 | adc_sclk 0.3159 | V3V3 0.1000 | V3V3 0.0846 | adc_sclk 0.3159 |

For U1.148 even a 0.15 mm shift cannot clear those tracks. The B.Cu V3V3 segment from (96.025, 96.65) to (95.425, 96.05) covers both eastern sites. In2.Cu JTAG_TMS from (94.825, 96.95) to (95.575, 97.7) covers the southwest. For U1.109 I also tried eight directions at radii 0.09, 0.12 and 0.15 mm at each of (104, 94) and (105, 93). None of those 48 KiCad trials passed.

**Second-pass control.** The archived fb4b44ccee binary on its own three-open judged Radian copy took 15.188 s to leave one open with zero errors after refill. The debug build with the fallback took 83.366 s and also left C119.2 open. No original track, via, arc or footprint was removed or altered. The 13 additions include a 0.55 mm via at (101.149, 93.918), a 0.40 mm approach and a GND detour from U1.109 through (105.175, 93). Neither repair used the half-pitch fallback. The archived Falera control stayed at zero opens and errors in 0.152 s.

**Rejected offset fallback.** After a failed field route, the trial used half the local array pitch and shifts of one fifth of the clearance. It tested both class and minimum legal via sizes, an octilinear start within the pad, local checks and connectivity after refill. The optimized build on c-4 took 57.365 s on the original Radian board (496 opens to the same three, zero errors), 13.304 s on judged Radian (three to one) and 0.110 s on finished Falera (zero to zero). All three had zero dangling removals and unjoined paths. Since the archived binary already achieves those results, I removed that code.

## Rebuild the failed rail connections

The three failed V1V8 requests on the original plan name pads U1.104, U1.138 and C109.1 opposite U1.106. After the other tracks are down those three pads belong to one connected group. The remaining edge runs to an In2.Cu track. A fresh connection to that group can satisfy all three original requests.

The first stitch experiment refilled and grouped the laid board, tried the new edge, then checked the original pairs and the candidate copper before accepting it. Full Radian went from 496 opens to two GND opens in 59.519 s (originalrun7h7ye311 on c-4). The same build left one open on the three-open judged copy in 15.920 s and kept Falera complete in 0.128 s. A separate invocation on that two-open result left one open in 10.847 s, with zero field paths and an empty passes list. That extra closure is outside the field stitch pass. KiCad found zero errors after refill in each run.

A further trial targeted the four nearest existing vias in the opposite connected group after direct search failed. It still left both ground gaps on original Radian (54.914 s), one on the judged copy (14.040 s) and zero on Falera (0.089 s), all with zero errors. I removed that trial and kept the exact earlier stitch implementation. The remaining ground gaps need a path beyond the local via sites or a different arrangement of the blocking tracks.

The retained implementation runs on whole-board full checks with field routing and vias enabled, only for failed power or ground pad pairs without length windows or protection. It adds copper only, checks the allowed layers, stops on the job’s search deadline, and requires the existing settlement and rule checks. No new tests. Timings are single optimized CLI runs on kelvin-c-4 with a 900 s limit, not arena scores. The box reached 295 MiB free during the last build. I removed the stale debug engine archive from my earlier build, leaving 1.3 GiB free, and paused the box. Shared credits last read $11.29.
