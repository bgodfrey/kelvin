# 024-gerber-read

Kelvin reads a folder or zip of Gerbers and drills as a circuit and imports it as a board.

## Done

- `crates/engine/src/gerber/copper.rs`, `circuit.rs`: copper clusters from real geometry, holes, lands, pads, nets, outline. X2 `.P`, `.N`, `.C` give part, pin and net names.
- `crates/engine/src/gerber/to_board.rs`: board text from the circuit; non-copper layers go through `export_to_pcbnew` unchanged.
- `kelvin.fab.read(folder | {folder, detail})` (`crates/plugins/src/fab_read.rs`), works with no design open.
- `kelvin.import` takes a folder or zip of Gerbers and drills (`core/import_any.rs`).
- Docs rows: `kelvin.d.ts`, `do_tool/text.rs`, `discovery/script.tsv`.
- `cargo xtask gerber-read [board]`: the comparison gate.

## Gate (2026-12-24, box kelvin-3)

16 boards of the KiCad demos, each exported with and without X2. The gate compares size, holes, pads and the split of pads into connected copper with the source board, then imports the folder, runs DRC and compares the holes of the imported board.

16 of 16 pass: size off at most 0.0023 mm, no missing or extra hole, no unmatched pad, no split or merged cluster, 0 shorts, 0 unconnected, 0 holes changed by the import.

The last full run passed 15; RoyalBlue54L then failed on vias with a 10 nm drill, was fixed, and passed alone. The fix only changes holes under 10 nm, which no other board has in its result.

Tests on the box: `kelvin-plugins`, `kelvin-ax`, `kelvin-cli` and the engine's `gerber`, `import`, `discovery` and `ax::` tests pass. `comments`, `dead-pub`, `file-size`, `dup-fn`, `swallow`, `kicad-cli-check`, `test-bar` report 0 (run before the last one-line fix). `cargo check --workspace --all-targets` is clean. No new test: the gate is the proof.

The gate takes connectivity from geometry alone (all nets of its copy set to 0, footprint copper shapes included): One-Air-Max and tinytapeout hold copper overlaps that join pads of different nets.

## Limits

- The imported project has default design rules, so DRC reports clearance, track width and via size errors on fine boards. Only shorts and unconnected items are required to be 0.
- Net names come from one name per copper cluster. Where the source joins two nets with copper (bridged jumpers, net ties), one of the names is lost (4 to 28 pads on 3 boards, X2 only).
- Without X2 there are no part, pin or net names: nets are `N$<n>`, footprints are rows of equal pads or single lands.
- Zones come back as filled copper polygons, not as zones with rules.
- Debug build times: read up to 6 s, import up to 36 s (video, 4 layers, 1,720 holes).
