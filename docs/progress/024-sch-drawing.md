# 024-sch-drawing

## Done

- `schematic.tidy` (`crates/engine/src/core/sch_tidy/`), script function `kelvin.tidy_schematic`, used by `kelvin.build` (and `kelvin.sim.schematic` through it) for fresh parts. Its arguments (`document`, `refs`, `added`) are frozen.
- Whole-sheet mode packs islands on the paper. Beside mode (`refs` given while other symbols stay) puts new parts in free room near the pins they connect to.
- Never worse (`guard.rs`): the same pins on the same nets with the same names, no symbols stacked, and no new ERC finding, checked on the sheet in the order it will be saved. If the whole sheet fails, wire-connected groups are tried (at most 16 attempts, groups up to 24 parts). The report lists `kept_as_drawn`; if nothing holds, nothing changes and the refusal names what stood in the way.
- Same input, same result: three runs on one file give the same output with UUIDs masked. No step depends on time.
- `refs: []` with `added` moves no part and only spaces those labels and texts apart. `kelvin.build` calls it when new parts stay in rows.
- Existing power symbols and labels keep their UUIDs when redrawn.
- A new sheet (every symbol, label and sheet frame on it was just added) is packed at the end (`fit.rs`): connected groups move as rigid bodies onto the smallest of A4 to A0, or a User page, inside the frame and clear of the title block. A sheet that existed keeps its page and positions.
- Hidden pins that carry a wire, label, power symbol or no-connect move with their part.
- Gate: `cargo xtask tidy-gate [--pictures <folder>] [filter]`. It upgrades each corpus sheet once with `kicad-cli`, and re-runs ERC on a new finding, because KiCad's counts vary between runs on one file.

## Gate results (2026-12-24, box kelvin-5, `--profile perf`, head fc66ff8cc7)

| Set | Result |
| --- | --- |
| 20 built circuits | 20 good, 0 failed, slowest build 0.7 s, 0 overlapping texts |
| Corpus schematics | 420 good, 0 failed, 4 unreadable |
| Corpus sheets | 344 arranged, 146 partly kept, 159 unchanged |
| Overlapping texts on arranged sheets | 22865 before, 15114 after |
| Slowest sheet, under 8 parallel jobs | 26.4 s (`vme-wren/fpga-power`) |

Tests of engine, plugins, ax and cli: 3293 passed and 1 failed in the run that stopped at the engine library (`ax::tests::shape_cache_release_cases`, a timing test of the board check's cache; 3 of 3 passes alone). The seven source checks and `cargo check --workspace --all-targets` pass.

From-board, 17 demo boards (33 sheets): no sheet refused, netlist equal on 17 of 17, 0 KiCad ERC errors, 620 overlapping texts, no item outside the drawing frame or on the title block. jetson and vme-wren each have one sheet larger than A0 (User 1426x1009 mm and 1545x1093 mm). `build({from:"board"})`: interf_u 2.2 s, jetson about 70 s, vme-wren about 70 s. Tests of engine, plugins, ax and cli at the head with `fit.rs`: 3627 passed, 0 failed.

Time on jetson (60 s of 70 in `schematic.tidy`): 98 group attempts of `guard.rs` over 8 sheets, up to 16 a sheet after the whole sheet fails ("a pin would join GND"). No single step eats it (ERC 6 s, reading 8 s, layout 9 s, apply 5 s). Letting attempts use bigger pages was far slower (cm5 332 s) and was not kept.

Pictures: `~/kelvin-build/024/sch-drawing/from-board/`, `~/kelvin-build/024/drawing/`, `~/kelvin-build/024/sch-drawing/beside/`.

## Remaining

- Labels lie on pin numbers that are wider than their pin (`interf_u` FPGA, "A10"). The overlap measure does not see it.
- The tip of a ground symbol on a sideways pin touches the wire of the next pin (`pic_programmer` P3, pins 31 and 32).
- The first whole-sheet layout fails on the large from-board sheets (a pin would join GND or a supply), which costs the group attempts and leaves parts in rows.
- `vme-wren` keeps about 500 overlaps and `coldfire` about 90: labels over bodies, pins and wires in parts kept as drawn.
- Which sheets are only partly arranged is not measured for from-board drawings.
- `kelvin do`'s checked save can refuse a tidied sheet that KiCad counts as unchanged: its verify pairs findings by item and position, and on a sub-sheet opened alone it lists 11 `pin_not_connected` where `sch erc` lists 14.
- The three label warnings on `video` (a part put in series on a net with a drawn global label) were not re-run after the guard landed.
