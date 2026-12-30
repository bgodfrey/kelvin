# OpenRX needs more than one copper move

On saved copper 45733c98aa, adding 90 µm tracks and 350/200 µm through vias cannot close any of the three gaps. Even moving one existing segment or via cannot free NSS_A. The bound applies to continuous track centre lines on this layout. A different routing order, several moves together or a different via technology fall outside it. No engine change.

## Where the paths stop

On kelvin-c-3 in /tmp/rxs, source /tmp/channel040/env and run `python3 certificate.py judged.kicad_pcb`. The saved board and project came from /tmp/lp040/third/openrx/judged. The calculation uses continuous polygons, with no routing grid. It ignores custom pads, mask, keepouts and pours to give paths extra room. No gap net has a zone or arc. Round buffers use inscribed chords.

For a track centre, expand other copper on its layer by 135 µm and other drill edges by 245 µm. For a via centre, expand other copper across all layers by 300 µm, drill edges by 300 µm and same-net pads by 100 µm. These distances include the 200 µm hole clearance. Reduce every expansion by 10 µm. Collect every free region within 46 µm of the starting pad. A track can touch a via at most 220 µm away, the sum of their radii. Check direct via contact with the pad separately.

- TXEN24 A and RXEN24 A at U3.19 and U3.20 share the same front pocket. Even with the extra room, a via centre stays at least 377 µm away. The nearest other copper of each signal on the front stays at least 3.916 and 4.588 mm away respectively.
- NSS_A fails at U1.4 on the back. A via centre stays at least 1.685 mm away. No other NSS_A copper lies on that layer.

## Moving one obstacle

With 1 µm extra room, exhaust.py ran eight partitions numbered 0 through 7. The 492 results are in all-*.log. Each probe removes one foreign segment or via, including its hole, without requiring reconnection. Its via exclusion must reach within 221 µm of the pocket to affect a path or via there. This also covers the smaller track exclusion. extra.py found no additional exclusions within 176 µm of the pad.

Of 221 removals per enable signal, only the SCK via at (107.620, 109.405) mm gave either track access to its destination. Removing just that via in a project copy and refilling with KiCad added two SCK gaps, front to In2 and In2 to back. See cut/check.json. All 50 removals at U1.4 still left at least 738 µm to a via site. A repair needs to reconnect three layers at SCK if it moves that via, and move multiple obstacles at U1.4.

## Fresh arena and independent KiCad 10.0.8 refill

Run `bash run` in /tmp/rxs with fresh output directories. The saved third-bin SHA-256 matches the 133/136 record. This repeats the power fix before the combined branch's pair and neck changes. The 900 s limit, full checks and connectivity readback applied to all five boards. All five reproduced their prior copper hashes with zero errors, new warnings, lost joins, missing shapes, lost locked copper or drill overlaps.

- Two cores each. OpenRX 133/136 in 260.87 s, 92 warnings, 90 vias against 491 pad shapes, minimum drill gap 73.698 µm. Falera 235/235 in 84.74 s, 143 warnings, 155 vias, minimum gap 75.532 µm.
- Four cores each. PIC 86/86 in 4.87 s, sonde 48/48 in 0.71 s, mixer 173/173 in 4.25 s. Respectively 63, 25 and 120 warnings and 0, 1 and 18 vias. The previous runs used two cores, so these times do not measure a speed change.

See final.log, openrx.verify, falera.verify, control-check and controls.audit. The original drill checker expects circular custom anchors. The scratch audit.py also checks PIC's rectangular anchors and their filled polygons.
