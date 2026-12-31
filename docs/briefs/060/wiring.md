# Lane wiring (box `kelvin-w60`)

Fill `crates/engine/src/assembly/`: `wiring`, `revision`, `bom`. You are first: others wait for you. Commit `wiring` as soon as it is right, then `revision`, then `bom`.

**wiring::check.** From the board alone: pad number, net name, `pin_function`, `pin_type`, plus the symbol pin names where the project has them. Work on whole nets joined across all links (union of board nets through pin pairs), not only on one pair at a time, so a conflict two links away is found.
- `SupplyConflict`: two different supply voltages joined, a supply joined to ground, two regulator outputs (`power_out`) driving one net. Read voltages from names in the forms people use (`+5V`, `5V0`, `VCC_3V3`, `3.3V`, `VBAT`, `VBUS`, `-12V`). A supply whose voltage is unknown is not a conflict; say what is unknown.
- `ReversedConnector`: the mapping disagrees, and the map read in mirrored order (or odd and even rows swapped) agrees clearly better. One finding for the connector that names the affected pins on both boards, not one per pin.
- `SwappedPair`: a differential pair (`_P/_N`, `+/-`, `DP/DM`, `CANH/CANL`, `A/B` of one bus) crossed. TX/RX crossing between two boards is right, TX to TX is a `DriveConflict` or a `SignalMismatch`.
- `DriveConflict`: output to output, from pin types. `SignalMismatch`: both nets have clear names that differ (SCL to SDA). Auto names (`Net-(R1-Pad1)`, `unconnected-*`) never accuse.
- `PinMissing`: a pin that the board no longer has, or mapped twice. `PinUnmapped` (Unchecked): a pin of a linked connector with a net but in no pair and not in `unused`.
- No false finding on a correct product. That matters as much as finding the faults.

Add a way to propose a pin map for two connectors (`wiring::propose`: by number, and by net name when names agree) and to compare with a known-good map from a CSV of two columns (a cable maker's table); a difference is a finding with both pins.

**revision.** `accept` stores the facts of each board that the assembly depends on: linked pins with net and type, connector, hole and part positions, outline, thickness, plus the report. `changes` compares them with the boards now: which connections changed (pin, old net, new net), which parts, holes or outline moved and by how much, and which findings are new, so `ClearanceChanged` can name them. `report` holds the fit report too when the caller passes one. An unrelated edit (a moved trace, silkscreen) gives no change.

**bom::rows.** One list for the finished product: the bare boards themselves, the parts of every board grouped across boards by maker number (else value and footprint) respecting DNP and "not in BOM", and all things. `used` says where (`main: R1 R4`, `sensor: R2`). `per_unit` and `total` for the number of units. Reuse `fab::assembly`; do not write a second field reader.

**Prove it** on two real demo boards with connectors and on a small pair that you make: a known-good map written by hand gives no finding; then each fault alone (reversed header, swapped pair, 5 V on 3.3 V, supply on ground, changed net on one board, missing pin) gives exactly the right finding with both pins, and none after repair. Leave the pair in `tools/assembly/example/` (two small original KiCad projects with an assembly file, under 200 KB, made with Kelvin, valid under `$KICAD_CLI pcb drc`) with a dedicated header, mounting holes and an edge connector on opposite sides. The other lanes use it: make it first, commit it within your first half hour, and make it look like a real product: a controller board with USB-C on the left and a sensor or output board with a connector on the right, joined by four to six short wires.
