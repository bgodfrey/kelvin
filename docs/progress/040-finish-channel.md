# OpenRX passages

## The six gaps on 34893a66d2

KiCad found three missing +3V3 connections and one each on TXEN24 A, RXEN24 A and NSS_A. Kelvin's failed attempts include three other connections that survived in the saved board. Use the refilled board for the count.

- Both enable signals report an 8 µm shortfall beside ground at (107.775, 109.704) mm. Neither U3.19 nor U3.20 could reach a place to drill within 2 mm of the pad in the geometry probe. Removing SCK tracks and vias opened 0.052826 mm² for U3.20. For U3.19 removing BUSY_A opened only 0.000072 mm².
- NSS_A falls 85 µm short near DIO1_A on the back at (108.750, 114.000). U3.24 had room for a via. U1.4 had none even after removing any one nearby net's routing.
- C5.1 to C16.1 and U3.15 to C16.1 both failed Kelvin's ground fill check. Removing MISO gave all three pads access to a via site. C5.1 to C16.1 also fell 144 µm short at the requested 300 µm width.
- R12.1 had room. A 90 µm track to a 350 µm via with a 200 µm hole at (116.105, 102.980) closed the gap but exposed the via through the “RX” lettering on the back. Skipping sites under that lettering put the via at (115.970, 102.980). KiCad found five gaps, zero errors and the original 92 warnings. All 89 drills cleared the pads.

The removal probe estimates space for 90 µm tracks using buffered shapes. It ignores keepouts and approximates custom pads. It tests one net at a time within 1.2 mm of the pad. A patch of free space does not prove a route.

## Two tracks between OSC1.4 and U6.1

The manual repair starts from different copper. On this board six +3V3 segments and one VR_PA segment cross the proposed paths or their clearances. I inserted isolated 90 µm tracks from y = 110.530 to 111.145 mm. The centres at x = 110.035 and 110.215 leave three 90 µm gaps in 450 µm.

KiCad reassigned the single MISO probe to +3V3 where they touched and reported one error. Both probes together gave 13 errors. Removing conflicting segments first gave zero errors but nine gaps with one probe and ten with both. Two of the ten are the isolated probes. The other two added gaps are +3V3 and VR_PA. A repair must move both crossings and connect the new tracks at both ends.

## Router trial

I rejected the change. In a scratch copy of e53e6c969e, I added board text on the mask layer to `bare_openings` with `transform_text_to_poly_set`. This affects both the escape search and mesh costs. OpenRX closed all three power gaps and TXEN24 A but opened CTRL2 and two connections each on MISO and MOSI. RXEN24 A and NSS_A stayed open. The next experiment should move a rejected via locally after routing, leaving unrelated copper in place.

On kelvin-c-3, `/tmp/channel040` holds the scripts and logs. The paired runs used two cores per board, two jobs and a 900 s limit. Both used the balanced preset and full checks without a stop or a new fallback.

- OpenRX fell from 130/136 in 229.94 s to 129/136 in 248.92 s (9f23240a2f). Via count fell from 88 to 77.
- Falera kept 235/235, identical copper (c7d4380cc3) and 155 vias. Times were 72.68 and 72.56 s.

Run `bash verify {repeat,trial}/{openrx,falera}` on the box to recheck copies with KiCad 10.0.8. All four had zero errors or drill overlaps, 92 warnings on OpenRX and 143 on Falera. The arena found zero broken input joins, lost shapes, lost locked copper or new warnings. Keep Falera's .kicad_dru beside the board. Omitting it in the first scratch check produced four false hole clearance errors at J1.

The scripts `run`, `cuts` and `runmask` cover the channel, obstacle removal and R12.1 respectively. The 131/136 result is a geometry experiment on saved copper. No automatic route achieved it here.
