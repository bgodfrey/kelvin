# Full-width contact at a narrow pad

Neo's +5V trace can meet U8.6 at 1 mm. The centre of this 0.35 mm pad lies 0.325 mm from U8.5, so a centred track with 0.15 mm clearance can be at most 0.35 mm wide. The command promises at least half of 1 mm. The open side of U8.6 has room for the round end of the full trace.

On kelvin-c-2, I copied the judged board and project from `~/finish/runs/spine-mid/neo-81` into `/dev/shm/neck040`. The input has two gaps and no KiCad errors. Starting at (183.2, 103.5875) mm on B.Cu and going around U8 at x = 183.9 mm closed +5V but left only 0.4284 mm to the edge where the board requires 0.5 mm. Moving the same four 1 mm segments to (183.45, 103.5875), (183.75, 103.8875), (183.75, 106.95) and (183.5, 107.2) left only the VBUS gap and zero errors after KiCad refilled the zones. No drill or narrower track was needed.

## Refuted

Adding this contact to the initial mesh closed +5V at full width but reopened SYS and I2C1_SCL. VBUS stayed open. The result was 397/400 in 359 s, copper a2ed1755ab, with no new KiCad findings or drill overlaps. I removed that change. The five controls matched the starting copper exactly. Koppar closed 171/171, Ocellus 658/661, Pic 86/86, Stickhub 128/128 and CM5 208/208. Input hashes match the spine runs. Results are in `test` and `controls` under the same scratch directory.

## Field search

When a normal field attempt fails and even half width collides at the centre of a narrow surface pad, try a short contact at full width on the pad axes. Keep at least a quarter width of overlap. The same field search routes to the contact. Discard the attempt if it narrows the route. Neither the via policy nor the initial mesh changes.

The optimized CLI built on c-2. Under `/dev/shm/neck040`, `field-open` used two cores per board and `field-core` used four. Both used `~/finish/bin/judge2`, a 900 s limit and KiCad 10.0.8. The six input hashes matched the spine runs. Across six boards there were zero new errors or warnings, broken joins, lost shapes, lost locked copper or timeouts.

- Neo went from 398 to 399 of 400 in 550 s, copper dbbc35f44b. Comparing the two judged boards as multisets showed four added 1 mm +5V segments and zero other track, arc or via changes. The contact runs from (183.12539, 103.5875) to (183.225, 103.5875) mm. The command reported no narrowing on +5V. Replaying just the four segments on the starting judged copy in `replay` and running KiCad with zone refill and all track errors left only VBUS and zero errors.
- All five controls kept identical copper. Koppar closed 171/171 (da4cae612c, 46 s), Ocellus 658/661 (335b0deff2, 114 s), Pic 86/86 (1948740829, 6 s), Stickhub 128/128 (a463dbb64c, 30 s) and CM5 208/208 (78bef153c9, 206 s).
- `python3 check.py field-open/{neo-81,koppar-lte-modem,ocellus} field-core/{pic,stickhub,cm5}` found zero via drill overlaps. Neo has 428 vias and 566 copper pads including 104 custom pads. The independent check covers the standard shapes and custom polygon and circle primitives seen here.
- The command scoped to +5V on the already routed spine board still fails from U8.6 to an existing track. An unrestricted second command on that copy joins +5V with the existing mesh and reports a 0.460 mm section at 0.5 mm. Neither proves the full-width repair. The fresh whole-board run and replay above do. A separate VBUS command skips the zone-to-zone connection before field routing. The parent owns that work.
- A second approach moved the field search endpoint without placing a contact and emitted the grid path directly. It also reached 399/400 (6aae46dcba, 691 s) with zero errors but still failed the saved +5V-only command. A third trial with explicit bends also failed the latter. I kept the version that reuses the normal router and verified all five controls on it. These timings include concurrent work.

No permanent test or gate allowance changed. The build used the existing shared target. It must stay in place for other workers.
