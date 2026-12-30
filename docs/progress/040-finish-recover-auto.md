# Thor after routing, signal layers only

The engine hook on kelvin-c-3 raised lead75 from 93.759892% to 93.945768%. It moved one section of CAM2.CSI4_CLK− on In7. The two traces now run together for 26.7661% of their length, up from zero. The planar length difference fell from 2.2142 to 2.0314 mm. The positive leg also had a route at 27.4748%, but that raised the difference to 3.6142 mm.

Neither leg could cross the full distance from the first via to the last on In5 or In7 in the one-leg search. That search used 0.05 mm steps, 5 mm of room around the endpoints and the existing opposite trace as a guide. It leaves open the possibility of moving both legs. In5 carries two power pours. In7 was the only inner layer with no pour.

## Private probe

The inputs on c-3 are in `/tmp/renew040/runs/lead75-full-t/thor`. The scratch directory is `/var/tmp/recover_auto`. The standalone search (`run.rs`, `log`) tried the 24 worst measured pairs and each leg in turn. Only the clock gained more than one point without increasing skew. The single-pair replay (`single`) kept both vias and the original 0.125 mm width.

The independent Python sampler in `/tmp/renew040/recoverthor/score` counted 18,140 segments and 144 pairs. The other 143 scores stayed within 1e-8 of the record. KiCad after refill found zero opens, three existing courtyard errors and 222 warnings. Of 225 findings, 224 matched by severity, type, description and item IDs. The front 0.0561 mm width warning named another neighbour. No dangling trace or via appeared.

## Engine run

Commit `ed2df4b692` exposes `pcb_pair::recover(board, inputs, movable, job)`. It ranks spans on inner signal layers without pours by the weaker leg’s share within 1.3 times the project pitch. It searches up to 24 spans. It returns at most one patch with the IDs to remove and the new tracks. The caller supplies the IDs it owns and keeps the final board check.

The private harness opened a copy of the whole project and marked all tracks movable. The hook chose the clock without any names or gauge data. The unoptimized engine took 5.78 s. Comparing the copper in `out.kicad_pcb` with the input, ignoring UUIDs, found exactly three segments removed and six added. No other copper changed. The input has 18,137 straight segments. The final independent measurement in `final.measure` and the refill in `final.json` gave the figures above. The three error item pairs matched exactly. The hook still needs its mesh caller and a run with that caller’s ownership and time limits.

To repeat on c-3, use the box environment, set `TMPDIR=/tmp` and work in `/var/tmp/recover_auto`. The private engine tree there includes the harness. Run `KELVIN_ENGINE_SOURCE_HASH=private_recovery_probe python3 build` and `./probe`. Run `timeout 300 "$KICAD_CLI" pcb drc --refill-zones --format json -o final.json out.kicad_pcb`. From `/tmp/renew040/recoverthor`, run `python3 score /var/tmp/recover_auto/out.kicad_pcb`.

## Moving both legs

The separate search tried both orders with 0, 0.1 and 0.225 mm of extra clearance on the first leg. It kept each span on its original layer and rejected increases in planar skew. On the 24 worst measured pairs, In7 yielded 35 complete routes in 72 attempts. Two changes survived. The clock reached 25.1402% and USBSS1.RX rose from 12.9802% to 13.0066%. The board reached 93.934660%, below the one-leg result. KiCad found zero opens, the same three errors, 222 warnings and no dangling copper in `both.json`.

Allowing In5 outside the two power polygons with a 1 mm margin gave 89 complete routes in 222 attempts including In7. The saved copper matched the In7 trial exactly apart from IDs. See `both.log`, `extended.log` and `changes`. Neither experiment belongs in the engine.

The scratch script `ceiling` grants perfect coupling to every segment on In7 for all 60 pairs with both legs there. It holds other layers fixed and keeps each pair’s total length. That caps the board at 94.830827%. Allowing 10% more length on each affected pair raises the bound to 95.048348%. At fixed lengths, including In5 raises it to 96.317100% across 88 pairs before obstacles. These bounds apply only to those assumptions. Reaching 95% warrants changing where pairs enter and leave layers before ordinary routing closes the board.
