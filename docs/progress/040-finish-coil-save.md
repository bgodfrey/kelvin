# QA22475 save refusal, 27 December

KiCad 10 creates all 128 new clearance errors when it refills the unchanged RX1 input. The new ground copper comes too close to locked coil arcs on In2.Cu. Keep the save refusal. Both repairs on the upgraded copies added only three F.Cu segments each, with no via.

## Proof on kelvin-c-1

In `/tmp/coil040-check`, I copied the KiCad 8 board from `/tmp/coil040/RX1`. I ran Kelvin `keel pcb drc` and private KiCad 10 separately with `--save-board --refill-zones --all-track-errors --format json` on fresh copies, without routing. Both wrote the same In2.Cu GND zone (UUID d6ae57b0, SHA-256 prefix c1b680e603b8). Its coordinate count fell from 26,506 to 24,055.

The full reports stop at 499 clearance findings. On copies **after** filling, I kept the 189 In2.Cu arcs and that zone, removing other tracks, vias, footprints, groups and zones. I ran KiCad again without refill. The stored fill had four clearance pairs. Both refills had the same 132 pairs, retaining all four. One arc pair stayed unchanged. The zone went from three to 97 A2_OUT findings and zero to 34 B1_OUT findings. LED2's refusal names the same first three pairs. I isolated the full set on RX1 only.

I checked all 128 new pairs independently in `all.py`. Fit the circle through each arc's three points, measure to the filled polygon edges within the arc sweep, include the end caps and subtract half the track width. The old gaps ranged from 0.200493 to 0.200501 mm. The new ones ranged from 0.196215 to 0.199441 mm. All 128 fall below 0.200 mm even allowing 0.0005 mm tolerance. A timed routing probe completed no route and supplied none of these measurements.

## Fix to try

In `pcb_route_auto_job.rs`, any change on a board with pours makes `land` call `fill_zones` for the whole board. Use the actual change set and `pcb_zone_damage::damaged_within_reach` to select affected zones, including dependencies, previously dirty zones and missing fills. Reuse the subset fill path in `pcb_zone_tools::fill_indices`. Keep search, final verification and saved copper consistent. Check via spans and cross-layer connectivity before preserving a fill. Keep the full guard against the original board and refuse any genuine increase.

Replay both original repairs without force. Check the saved In2.Cu polygon coordinates, all coil identities, joins and uncapped findings. Separately compare both sides after KiCad refill. A later full refill can still create these errors. Selective refill remains unproven and does not fix KiCad's own fill geometry.
