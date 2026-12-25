# 024-from-board: draw the schematic of an open board

Brief: `~/kelvin-build/briefs/024-from-board.md`. Branch `024-from-board`, from `024-tokens`, with `024-sch-drawing` (e006ad9e8f) and `024-tokens` (5194119037) merged.

## Done

- `schematic.create`: an empty root sheet beside the open board, one undo step, saved with the next save.
- `board.footprint_pins`, `board.link_symbols` (engine), `kelvin.build({from:"board"})` (`crates/plugins/src/from_board.js`).
- `library.item`, `kelvin.lib.symbol` and placement read a symbol library that is not saved yet.
- The save check covers a new symbol library. Parity findings do not hold a save when the saved project had no schematic.
- More than 250 parts: 150 to a sheet, ordered by board position. More than 120 parts on a sheet: no `schematic.tidy` (it took 284 s of 292 s on 163 parts and then declined).
- Pads that share a net named `unconnected-(...)` stay joined, in the drawing and by `link_symbols`.
- A library symbol whose pin types do not fit the wiring (a wired no-connect pin, outputs tied together) is drawn as a box. A reference with no number is skipped.
- `kelvin.build` does not arm write-back on the rows it reads: with it, `vme-wren` passed the 5 s script limit.
- `schematic.tidy` does not retry a sheet of only new parts group by group: a 24-part board ran for more than 10 minutes.
- Three faults of multi-sheet drawing in `build.js`: power symbols and no-connects were skipped when another sheet had a pin at the same point; `rowFor` was quadratic.

## Proof

Harness: a script outside the repository (`~/fb.py` on box `kelvin-c-5`) that builds each demo board alone, compares pads per net with KiCad's netlist, runs KiCad's ERC, and runs `board.update_from_schematic` after `link: true`.

## Gate, 2026-12-24 (box `kelvin-c-5`, debug build, merged head 654d165e53)

- Tests: plugins 233, ax 135, cli all, engine 3019; 0 failed. Source checks pass except `test-bar`: `crates/app` has 575 tests and 574 are allowed. This branch does not change `crates/app`.
- 17 demo boards with a schematic: same pads per net, references, values and footprints equal, 0 KiCad ERC errors, board byte-identical without `link`, `link: true` saved. 1 to 103 s; `vme-wren` 1489 parts, `jetson` 1120 parts in 91 s.
- 15 boards not used before: 12 saved with the same results, 2 held, 1 refused (its only part has no number).

## Remaining

- Readability: 14 of the 17 demo sheets stay in labelled rows. `schematic.tidy` declines ("a pin would leave its net" on most), and is not run above 120 parts on a sheet. `complex_hierarchy` was tidied before the guard; now it declines (`no_connect_dangling`).
- `link: true` was held on 5 of those 12 unused boards: `starved_thermal` (issue832, issue3812, issue6284), 128 `clearance` (issue22475), footprint check settings changed (issue11814). Not compared with what KiCad's own update reports on them.
- issue14559 and connect are held without `link`: their projects make library findings errors. Kelvin's check before the save does not see the new project symbol library, and footprint libraries they name are not installed.
- After `link: true`, `board.update_from_schematic` still lists pads the board had no pin for (`no_net_for_pad`), and `openair-max` one field update on D1.
- A part with three or more units: KiCad may name another unit in the footprint link after a reload. `link_symbols` follows the order of the written file.
- A board whose saved project already holds capped DRC errors can need `accept: ["capped"]`. `kelvin do` has no accept.
- No test pins the shared `unconnected-` net, the pin-type box rule or the tidy retry rule. The test count is capped.
