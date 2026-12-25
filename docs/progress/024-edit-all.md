# Lane 024-edit-all: what find returns, patch and add can change

Brief: `~/kelvin-build/briefs/024-edit-all.md`. Box `kelvin-2`.

## Done

- `find` returns junctions, sheet pins and groups, and the missing fields of zones, vias, tracks, shapes, symbols, labels, sheets, fields and texts. Text now lists schematic notes beside board texts when no layer is asked for.
- `kelvin.patch` changes every kind by the names `find` returns, takes synonyms, assigns rows (`row.x = 12`), removes with `null`, checks all edits together and keeps one undo step (`crates/plugins/src/assign.js`).
- Library parts (`document: "Lib:Name"`): find, patch and remove pads, shapes, texts, fields and zones of a footprint; pins, fields and shapes of a symbol (`library.js`). A library part opens by itself.
- `kelvin.add` for text, label, shape, zone, keep-out, via, hole, sheet, wire, junction, and in a library part pad, text, shape, pin (`add.js`).
- Agent sheet says the rule once and is 13 characters shorter than before. `kelvin.d.ts`, discovery phrases and code-mode phrases updated.

## Proof

- Sweep test `every_kind_that_find_returns_is_changed_by_its_own_field_names_and_undone`: each kind is changed, read back, undone, and the written `.kicad_pcb`/`.kicad_sch` files compared byte for byte (library parts: rows compared, ids aside). Seen to fail with the junction row removed from the table.
- The late-failure rollback test was folded into the bad-patch test, so `crates/plugins` stays at 234 tests.
- Twelve change requests on `pic_programmer`, one `do` call each, all passed on the first try:

| # | Request | Call | Reply |
|---|---|---|---|
| 1 | Rename net label DATA-RB7 to DATA_RB7 | `kelvin.patch(kelvin.find({kind:"label", text:"DATA-RB7"}), {text:"DATA_RB7"})` | patched 8 |
| 2 | Make R1's value 2 mm on the schematic | `kelvin.patch(kelvin.find({kind:"field", ref:"R1"}).filter(f => f.on=="schematic" && f.field=="Value"), {size:2})` | patched 1 |
| 3 | Put a note "Check polarity" on the root sheet | `kelvin.add({kind:"text", text:"Check polarity", x:30.48, y:40.64, sheet:"/"})` | added 1 |
| 4 | Put JP-CHARRAS on the front silkscreen | `kelvin.patch(kelvin.find({kind:"text", text:"JP-CHARRAS"}), {layer:"F.Silkscreen"})` | patched 1 |
| 5 | Drill all vias 0.5 mm | `kelvin.patch(kelvin.find({kind:"via"}), {drill:0.5})` | patched 6 |
| 6 | Add a keep-out 10 x 5 mm | `kelvin.add({kind:"keepout", layer:"F.Cu", name:"ANT", x1:100, y1:100, x2:110, y2:105})` | added 1 |
| 7 | Widen the pads of R1's footprint by 0.2 mm | `kelvin.find({kind:"pad", document:fp}).forEach(p => p.w += 0.2)` | 1.8, 1.8 |
| 8 | Name the pins of R1's symbol A and B | `kelvin.patch({"1":{name:"A"},"2":{name:"B"}}, {document:sym})` | patched 2 |
| 9 | Move the footprint's value down 2 mm, hide its reference | `kelvin.patch({Value:{y:v.y+2}, Reference:{shown:false}}, {document:fp})` | patched 2 |
| 10 | R2 is 4k7 and its board label goes to the back | `kelvin.patch({R2:{value:"4k7"}}); kelvin.patch(<R2 Reference field rows>, {layer:"B.Silkscreen"})` | patched 1 |
| 11 | Replace the note "13V ADJUST" with "REV B" | `kelvin.patch(kelvin.find({kind:"text", text:"13V ADJUST"}), null); kelvin.add({kind:"text", text:"REV B", ...})` | added 1 |
| 12 | Rename VCC_PIC to VPIC and make its tracks 0.6 mm | `kelvin.rename({VCC_PIC:"VPIC"}); kelvin.patch(kelvin.find({kind:"track", net:"*VPIC"}), {width:0.6})` | patched all |

## Refused, and why

- Computed fields (length, area, counts, a junction's place, pin name and type on the schematic): the reply says what to set instead.
- Ids of items in a library part are new each time the part is opened; name pads and pins by number across calls.

## Found on the way, not changed

- `kelvin.rename` of a power net on `kit-dev-coldfire-xilinx_5213` renames the power symbols but leaves the board pads on the old name (hidden power pins keep it). The reply lists the pins left behind. Same before this lane (`design.js` is untouched).

## Results on the final code (kelvin-2, Linux)

- `cargo check --workspace --all-targets`: passes (warnings only from `rune`).
- `cargo test -p kelvin-engine`: 3120 passed, 0 failed, 161 ignored.
- `cargo test -p kelvin-plugins`: 233 passed, 0 failed, 1 ignored.
- `cargo test -p kelvin-ax -p kelvin-cli`: all passed.
- `cargo xtask comments|test-bar|file-size|dead-pub|dup-fn|swallow`: 0 problems each.
- Not run: `kelvin-app` tests, the `KiCad` oracle gates, Windows.

## Remaining

Nothing from the brief.
