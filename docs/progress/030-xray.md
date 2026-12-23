# Lane 030-xray: voltage loss and heat solver

State on 2026-12-23 (0.2.3 run, brief `~/kelvin-build/briefs/023-xray.md`). Branch `030-xray`, seat `seat-eng`. Nothing merged into `main` or pushed. Commits the screen lane can use are listed in `~/kelvin-build/023/xray-solver-ready.txt`.

## Setup without help, on KiCad's 19 demo boards

"Useful" means the board gives at least one path from a supply to a chip with no setup file and no `--power`. 13 of 19 do (8 at the start). A path needs no guessed current; where nothing states a voltage, it gives the resistance, no current limit, and asks. Run at `f175dbd80f`, debug build; raw output in `~/kelvin-build/023/xray/sum39.txt` (`run39.sh` and `sum39.py` beside it).

| Demo board | Paths | What it still asks, or why there is nothing |
| --- | --- | --- |
| cm5_minima | 8 | nothing |
| complex_hierarchy | 3 | where +12V comes in; one LDO voltage |
| interf_u | 6 | the voltage on the ISA bus connector (`VCC` names none) |
| jetson-agx-thor-baseboard | 59 | VCC_IN voltage and 7 rails with no source on the board |
| kit-dev-coldfire | 8 | nothing |
| multichannel_mixer | 5 | nothing (J5 taken at 12 V, guessed) |
| openair-max | 12 | where the two battery rails come in |
| pic_programmer | 2 | VCC_PIC, switched by transistors |
| royalblue54L_feather | 3 | 2 voltages, 2 rails behind jumpers |
| stickhub | 3 | VIN |
| tiny_tapeout | 7 | one regulator voltage |
| video | 21 | nothing (bus connector) |
| vme-wren | 135 | 8 rails fed by parts whose pins the file does not mark |
| ecc83-pp | 0 | a valve amplifier: no chip on a named supply. Asks which pad power enters at |
| ecc83-pp_v2 | 0 | the same |
| microwave | 0 | nothing is routed |
| multichannel_mixer-unrouted | 0 | not routed: supply and chips found, no copper joins them |
| nfc_antenna | 0 | an antenna: no chip |
| sonde xilinx | 0 | power comes in at P1 or J2 and nothing says which. Asks |

The 20 qa boards: 9 give paths, the rest are unrouted, have no chip on a supply, or ask where power enters. All 39 exit 0.

Fixed in this run, each from what the files already say: pin names with KiCad markup (`V_{IN}`), shunt values written `R_0R001_0805`, 0 ohm jumpers, unfitted (dnp) parts left out, the sense pin of a switching regulator no longer taken as an output, and pins that nothing draws from and nothing names (BYP, VCAP, charge pumps) no longer listed or asked about.

## Speed, release build (2026-12-23, `f175dbd80f`, one `cargo build --release --bin kelvin`, PC shared with other lanes)

| Board | Whole command, no heat | Target | Paths | After a track edit (rebuild + paths) | Target |
| --- | --- | --- | --- | --- | --- |
| Glasgow, published currents | 0.78 to 0.81 s (first run 1.14 s) | 1 s, met | 21 | 0.19 s | 0.1 s, **missed** |
| Glasgow, guessed setup | 0.67 to 0.74 s | 1 s, met | 53 | 0.19 s | 0.1 s, **missed** |
| Jetson, guessed setup | 7.7 to 8.8 s | 10 s, met | 59 | 2.2 s | 1 s, **missed** |
| vme-wren, guessed setup | 15 to 20 s | ends | 135 | 3.6 s | none |

The live timings come from a temporary, uncommitted hook that widens one track of the first path by 1 um. The paths call alone takes 0.01 to 0.29 s of it. The rest is `Xray::rebuild`, which reuses unchanged meshes and factorisations but still redoes the copper join, the matrix assembly of every net, and the factorisation of the edited net. Next step for the target: keep the assembly per net.

Glasgow with heat: 5.7 s of heat solve without chip heat and 8.1 to 11.7 s with it (the higher temperatures take more rounds). The 3 s heat target of the earlier run is **missed**.

## Heat from chips, and the Glasgow comparison

With the published currents every load is stated, so chips now heat by the power they take in (1.0 W in all) and the peak is 44.5 C. HyperLynx (28.5 C) and KiPI (31.7 C) are copper and series-part figures as far as their page shows. With chip heat left out (every load marked guessed) Kelvin gives 28.16 C. A chip that passes power on to something off its supply pins is overstated.

## Against KiPI's published page, differences over 2 %

The outside check is the published result page only; KiPI's code was not opened or run. Of the pins with a drop of 0.1 mV or more from their regulator pin:

- KiPI: 42 of 65 differ by more than 2 %, the largest 3.3 % and 0.033 mV, on the +1V2 and +3V3 planes, Kelvin lower. The cause is not established (the page does not give its mesh or pad model).
- HyperLynx: 34 of 57 differ by more than 2 %, all within 0.049 mV. The page gives HyperLynx's volts to 0.1 mV, so two rounded values can differ by that much.

## Last round (2026-12-23)

Widening on real boards, through `kelvin do` (the code the agent's `do` tool runs) on a debug build of `fc20a16124`; one real MCP `do` call was also made on pic_programmer. Design checks: Kelvin and kicad-cli, both with `--severity-all --all-track-errors --refill-zones`, on the board before and the saved copy. The counts by type are the same before and after, and the same in both programs, on all four boards (lib_footprint_issues stops at 199, KiCad's cap).

| Board | Chip, net | Tracks | mOhm before, after |
| --- | --- | --- | --- |
| pic_programmer (2 layers) | U4, VCC | 17 | 50.93, 25.29 |
| coldfire | U202, +3.3V | 6 | 20.47, 10.02 |
| Glasgow | U31, +5V | 8 | 269.34, 254.58 |
| Jetson | U49, +1V8 | 9 | 468.18, 348.88 |

Glasgow without a named part refuses: the default pick, U30, has no track worth widening, and no other chip is tried.

One Undo (engine test on the PC, not committed, run before the all-track-errors fix, which does not touch undo): the saved bytes are not the file's bytes, because Kelvin on Windows writes CRLF as KiCad does and an older format is upgraded on save. Line endings aside: pic_programmer and coldfire equal the original; Jetson equals `kicad-cli pcb upgrade --force` of the original; Glasgow equals it with uuids ignored (the 2022 format has items without one).

Stop, release build of `6a110c7fa0` (before the all-track-errors fix): a whole widen took 20.8 s on Jetson and 40.3 s on vme-wren. A stop ended 0.12 to 1.12 s after the press on Jetson (presses at 1, 4, 8, 12 s) and 0.19 to 3.09 s on vme-wren (1, 4, 8, 12, 20 s). The 3.09 s was inside one zone-fill step: the zone filler looks for a stop only between steps. The board was unchanged each time. The widen time with all track errors on was not measured in release (drive C had 22 GB free).

After a track edit, same release build: rebuild 0.97 s on Jetson (was 1.70), 0.110 s on Glasgow (was 0.152), 1.74 s on vme-wren (was 2.25); paths again 0.23, 0.012 and 0.25 s more. Rebuild plus paths is 1.20 s on Jetson (target 1) and 0.12 s on Glasgow (target 0.1): missed, accepted. A chain of 60 random edits matches a fresh build bit for bit.

Heat on Glasgow (one profile): first thermal factorisation 2.0 s, five later rounds 0.3 to 0.6 s each, electric solves about 1 s in all. No change that reaches 3 s without risking accuracy was found; left as it is.

KiPI gap (Kelvin 2 to 3 % lower on the planes): not the copper constant, temperature or plane thickness. 1.68e-8 or 20 C would both lower Kelvin's drops, and +3 % would need copper 7.6 K above 25 C where KiPI's board is at 25.5 to 26.6 C; the stackup is 35 um on all four layers.

## Left

- Live update and Glasgow heat targets missed (above).
- The default widening pick does not try a second chip when the first has nothing to widen.
- Narrowest place inside a zone: not done.

## Done

- Copper to mesh to solve (`crates/engine/src/xray/`): filled zones, tracks, arcs, pads, vias and plated holes per copper layer, joined by via barrels.
- Heat on a graded grid (0.25 mm where the heat is, up to 2 mm elsewhere, at most 30,000 cells) with 4 layers through the board: copper and series-part losses, convection from the average temperature of each face, local radiation, resistance rising with temperature. Series-part heat goes into the part's own pads on its own side.
- Without given currents the output leads with what the copper alone says: for each chip, mV lost per 100 mA from its supply, the largest series part, the narrowest track, then the missing values as questions. Drops and temperatures are labelled an example. With every current and series resistance given, they are the headline.
- `--save-setup` writes each guessed value as `null` with an empty `source`; a blank left in the file is assumed again when read with `--setup`.
- `kelvin pcb xray BOARD [--setup FILE] [--save-setup FILE] [--no-heat] [--json] [--mesh]` and `kelvin ax xray [...] [--project PATH]`, wired like `kelvin ax diff`. No new MCP tool: `tools/list` is 3447 B under a 3450 B ceiling.
- A guessed switch or protection chip carries current from its `power_in` pins to its output pins, not through enable or sense inputs.

## Calling it from the app

No command line is needed. `kelvin_engine::xray`:

```
guess_setup(&Board) -> Setup
from_file(&str, &Board) -> Result<Setup, String>     to_file(&Setup) -> Result<String>

Xray::build(&Board, &Setup, &Stop) -> Result<Xray>   mesh and factorisation; Xray is Send
xray.paths() -> Vec<Path>                            resistance from supply to each chip, needs no current
xray.field(&Path, amps) -> Result<Vec<LayerField>>   the copper picture of one chip's path
xray.set_loads(Vec<Load>)                            new currents, no new mesh or factorisation
xray.solve() -> Result<DcResult>
xray.heat(&ThermalOptions) -> Result<ThermalResult>
xray.report(Some(&ThermalOptions) | None) -> Result<Report>
xray.setup() -> &Setup
analyze(&Board, &Setup, heat) -> Result<Report>      build, then report

let stop = Stop::default(); stop.clone() elsewhere; stop.stop() ends a running build or heat with XrayError::Stopped
```

`set_loads` takes only pins the build already had (`XrayError::NewPin` otherwise). Heat still factorises its own matrices. A stop is checked between nets and layers, between factorisations and between heat rounds, and it stays set.

Building takes seconds in a debug build; run it off the UI thread.

Positions are board internal units (nm, i32), the same as `geom::V2`.

Added for 0.2.3:

- `Path { pieces, supply_volts: Option, limit_amps: Option, copper_ohms, copper_limit_amps: Option }`. `pieces: Vec<Piece>` is the path from the chip's worst pin up to its supply, largest resistance first: `kind` (Track, Zone, Pad, Vias, Part, Other), `layer`, `part`, `width_mm`, `length_mm`, `from`, `to`, `vias`, `ohms`, `millivolts` (at the chip's current), `share`. The pieces of a path add up to `ohms` (within 1 %).
- `Setup.limit_percent` (default 5). `limit_amps` is the current at which the whole path loses that share of the supply voltage; `copper_limit_amps` leaves out series parts. Paths come ranked by `copper_limit_amps`, lowest first, unknown last.
- `supply_volts`, `limit_amps` and `copper_limit_amps` are `None` when nothing in the design states the supply's voltage (`Kelvin` then solves with 3.3 V and says so). The voltage is asked for in `questions`.
- `report.questions: Vec<Question{net, text, candidates}>` (also in `setup.questions`): voltages that nothing states, then nets whose supply pin is unknown. The answer to both is `guess_setup_with(board, schematic, &["J1=19".parse()?])`.
- `report.nothing: Option<String>`: why there is no path to show.
- `report.incomplete: Option<String>` (also `xray.incomplete()`): set when the board is a KiCad 11 file with copper or edge items Kelvin does not read. Show it with any result. `board.xray_widen` refuses such a board, like the routing commands.
- `xray.rebuild(&Board, &Setup, &Stop) -> Result<Xray>`: a new `Xray` after an edit, reusing every mesh whose copper polygons and pad points are identical and every factorisation whose matrix is identical, so it answers exactly as `Xray::build` does. The join, the assembly and the solves are redone in full.
- `Piece.tracks: Vec<Kiid>` (strings in JSON): the tracks a track piece runs along.
- Heat: `ThermalOptions.part_heat` (default true) adds the power a chip or regulator takes in minus what it gives out, at its pads, when every current that decides it is stated (not guessed). Connectors are left out, their power leaves the board. `ThermalResult.part_watts`, `Report.part_watts`.
- Fix finder: command `board.xray_widen` (`part`, `power`), an ordinary undoable edit. It widens the unlocked tracks that hold at least 5 % of the loss on the path by 2, 1.5 or 1.25 times, keeps the widest step for which design checks on the refilled board report nothing new and a new solve shows at least 5 % less resistance, then refills the zones. Its output gives the part, net, track count and milliohms before and after.

- `report.dc.layers: Vec<LayerField>`: one per net and copper layer. `net`, `layer` (name), `layer_id` (`PcbLayerId`), `points: Vec<[i32;2]>`, `triangles: Vec<[u32;3]>` (indices into points), `volts: Vec<f64>` per point (NaN where no supply reaches), `amps_per_mm2: Vec<f64>` and `watts: Vec<f64>` per triangle.
- `report.thermal: Option<ThermalResult>`: `x_edges`, `y_edges` (ascending, unevenly spaced), `layers: Vec<ThermalLayer>` with `layer` name and `celsius: Vec<Option<f32>>` row-major, `(x_edges.len()-1) * (y_edges.len()-1)` cells, `None` off the board; `peak: HotSpot{celsius, layer, at}`. Its `dc` field is empty here: use `report.dc`.
- `report.vias` / `report.dc.vias: Vec<ViaResult>`: `net`, `at`, `amps`, `watts`.
- `report.pins: Vec<PinResult>`: `pin` (`PinRef{reference, pad}`), `net`, `role` (Supply, Load, Link, Reference), `at`, `volts: Option`, `amps` (leaving the net), `drop: Option` (V).
- `report.paths: Vec<Path>`: `part`, `net`, `pins`, `ohms` (supply to chip), `through: Vec<Through{part, ohms, guessed}>`, `narrowest: Option<Narrow{width_mm, layer, at}>`. Sorted worst first.
- `report.measured`: false when any current or series resistance is assumed. Do not show drops or temperatures as findings then.
- Also `missing: Vec<String>`, `guesses`, `worst`, `hottest`, `hottest_high_c`, `densest`, `busiest_via`, `total_amps`, `notes`, `seconds{mesh, join, solve, heat}`, and `report.text()`.

## Gates

Run at `639b4ee0b9` (main with KiCad 11 merged), debug build, seat `seat-eng`:

- `cargo check --workspace --all-targets`: finished. comments, dead-pub, dup-fn, swallow, test-bar, file-size, agent-text: exit 0. `021-size-check.py`: 0 over.
- `cargo te xray`: 20 passed, 1 ignored. The ignored IPC-2152 test run with `--ignored`: passed. `kicad11::` 18 passed. `core::board_only_tests::` 3, `core::tests::registry` 1, `command_names` 1 passed.
- `cargo test -p kelvin-ax --lib ax::`: 105 passed. `cargo test -p kelvin-cli --test help`: 6 passed.
- Glasgow against HyperLynx, at `f175dbd80f`: 76/76 within 0.3 mV, worst 0.189 mV.
- Every `.kicad_pcb` under `demos` and `qa/data`, copied (307), `pcb xray --no-heat --json`, 600 s limit each: 306 exit 0; one (`plugins/fakeboard.kicad_pcb`) is not a board and exits 2 with a parse error. No crash, no timeout. Slowest: vme-wren 98 s and jetson 48 s in debug.
- Each new test was seen failing with the behaviour broken.

## Results against the brief

Exact cases (strip, ring, via stack, two-layer via array): all within 0.5 %.

Glasgow revC3, 76 power pins, against the published table:

| Reference | Within 0.3 mV | Worst | Median |
| --- | --- | --- | --- |
| HyperLynx, from regulator pins (series R x1.02) | 76/76 | 0.185 mV | 0.028 mV |
| KiPI, raw volts | 75/76 | 0.301 mV | 0.109 mV |

- The first run had 67/76 and 68/76. The cause was the input, not the solver: the published list has a 0.1 mA sink on U15.3 and its U15 series part, on the board, is EN (pin 1) and IN (pin 3) on one net. With U15.3 in the series part's input side, the 0.34 A runs where the board says. With only U15.1 there, it runs through the 0.15 mm trace from pin 3 to pin 1 (about 10 mohm) and both tables agree. That the published model joins the series part at U15.1 is my inference from these numbers; the page does not say it. An earlier version of this file blamed the F.Cu trunk trace; that was wrong.
- Second proof: +5V F.Cu loss 2.217 mW against the page's 2.24 mW; In2.Cu 2.428 against 2.44.
- The one KiPI miss is 0.301 mV, on the regulator-ground model the page itself describes.
- Vias: 29/29 matched; median difference 0.3 % from KiPI, 1.8 % from HyperLynx.
- Peak temperature: Kelvin 28.1 C on F.Cu at (59.8, 98.2), HyperLynx 28.5 C, KiPI 31.7 C. The place (FB1) agrees.

Inputs assumed because the page does not give them: via plating 18 um; resistivity 1.724e-8 ohm m at 20 C with 0.00393/K, solved at 25 C; 35 um copper from the board file; regulator outputs 3.3, 1.2, 3.3, 3.3 V and sense points U31 to R34.2 and U14 to R28.2 (read back from published sense voltages); regulator ground pins draw nothing; J1 and J5.43 ground at 0 V; J1 VBUS 5.0 V; J5.44 3.3 V; series resistances from the page; load currents are the page's per-pin values.

IPC-2152 published fit (Brooks and Adam form), still air, 1.78 mm polyimide board (k 0.54 W/mK), target 10 %: **met.**

| Trace | Before | Now | Fit | Difference |
| --- | --- | --- | --- | --- |
| 0.5 mm, 1 A | 4.01 K | 4.72 K | 5.08 K | -7.0 % |
| 1 mm, 2 A | 7.81 K | 8.54 K | 9.15 K | -6.7 % |
| 2.5 mm, 4 A | 10.60 K | 11.69 K | 12.76 K | -8.4 % |

No physical constant was tuned. What changed:

- Depth: one node per copper layer was too few. Small test board: 4.00 K with 1 layer through the board, 4.31 with 4, 4.40 with 8, 4.58 with 16 (at 0.25 mm cells 4.42 / 4.51 / 4.58 with 4 / 8 / 16). 4 is used; more would add up to about 4 %.
- Cells: 0.5 mm read 4 % low. 0.25 and 0.125 mm agree within 0.5 % when the trace falls on grid lines and within 3.5 % when it does not.
- Convection used each cell's own rise in a correlation for the average surface temperature.
- Series-part heat always went into the top layer at two points.

Orientation: IPC-TM-650 2.5.4.1A (https://www.electronics.org/sites/default/files/test_methods_docs/2.5.4.1a.pdf, saved in `tm650/`, SHA-256 98769d6134f7109662433f8af0ebe696ff6246e20da1811905f6660c31274f52) says the board hangs by its four corners in still air with the conductors horizontal. It does not say whether the board stands or lies. Standing is used (1.42 (dT/L)^0.25). Lying flat (1.32 up, 0.59 down) reads 7 to 9 % hotter, from 1 % under to 5 % over the fit with 8 layers. The output gives the range from the computed rise to 10 % above it. The two convection constants are the usual simplified air correlations (Holman, Heat Transfer, table of simplified equations for air), quoted from memory and not re-checked against the book.

Glasgow peak with published currents: 28.0 C on FB1 (range printed to 28.2), HyperLynx 28.5 C, KiPI 31.7 C.

## Choice of mesher and solver

`spade` 2.15 (MIT/Apache, already in the lock file) for constrained Delaunay with refinement; `faer` 0.24 (MIT), sparse Cholesky only, sequential, so results do not depend on the thread count. Measured on Glasgow, debug build: meshing about 7 s, pad and barrel joining 0.5 s, faer solve 7.6 s, 340,894 triangles, 146,361 unknowns. The mesh is built once. Debug build, whole command: about 36 s without heat, 92 s with heat.

## Limits

- With no setup file, a filter supply (Glasgow VCCPLL1, through 100 ohm) heads the copper list at 10 V per 100 mA. That is true of the copper and resistor, and the chip draws far less.
- Guessed load currents come from pad counts, not datasheets.
- Copper graphic shapes with nets and unflashed pad layers are not handled.

## Downloads (all under `~/kelvin-build/030/xray/`)

| File | Source | SHA-256 |
| --- | --- | --- |
| `kipi-page/page.html` | https://drewsum.github.io/KiPI/hyperlynx-comparison.html | 342eee1a8115c353b01278bc62447c442664d6a0a6f27d87820bb53309459f12 |
| `faer-src/faer.crate` | https://static.crates.io/crates/faer/faer-0.24.4.crate | 5ab6df3dd147fe8d702a288b95bcd8fcc499ab572fc80da6828f60cd4d524d67 |
| `glasgow/glasgow.kicad_pcb` | https://raw.githubusercontent.com/GlasgowEmbedded/glasgow/main/hardware/boards/glasgow/revC3/ (0BSD / Apache-2.0) | 74ef350bc764a48f750a17e71df6bba7364e0d7fbb48d5555e94afa0b0d97c4d |
| `glasgow/glasgow.kicad_pro` | same | 71b492197836293287ef21694be698939b4469dc4f841f2ace86ef808a9bfc35 |
| `glasgow/glasgow.kicad_sch` | same | c1012888c6128e1c48ce0aca270c4774bc4f3f64a04e92e7aa976f4ec624f73e |
| `glasgow/io_banks.kicad_sch` | same | 871b27c026e42c34395cad7960fea74c229f6cbd80f43d022528c668cc731169 |
| `glasgow/io_buffer.kicad_sch` | same | a93788808491110689d7516347938ef9a2724431e031c9e5e1a791665d01ab10 |
| `glasgow/gerber/F_Cu.gtl` | same repository, `revC3/output/glasgow-F_Cu.gtl` | 6bbddbb6e22650718848bf9a9cfe6e7079080d100a21eb092f5e8c49cbb0d53d |

No KiPI source was opened. Only its published result page was read. Nothing downloaded is in the repository.

Rerun the Glasgow comparison: `bash ~/kelvin-build/030/xray/glasgow/run.sh`.
