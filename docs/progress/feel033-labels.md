# feel033-labels: legible board and schematic

Branch `t3/kelvin-0-3-3-legible-board-and-schematic`, base `b670284999`.
Scope: section 1 of the 0.3.3 plan, "First make the target legible".

## Done

Board (app board editor only, `DisplayOptions::legible_labels`; exports, plots, prints, CLI, agent pictures and the footprint editor keep it off):

- A `${REFERENCE}` text on F.Fab or B.Fab is not drawn when the footprint's Reference field is drawn. Without a drawn field, the first such text stands in.
- Value fields and `${VALUE}` texts on the Fab layers are drawn only for a selected footprint, at a readable size.
- Unselected references drop out at distance in four steps, fixed by the footprint UUID. At 5 points and above all of them show.
- Making a text's own layer the active layer shows it exactly. Silkscreen values and literal texts are never touched.

Schematic:

- Grey blobs behind selected and dimmed text: text halos are painted in the ground colour, and dimming recoloured them. Halo layers are now backdrop layers, so they stay the ground colour.
- Selected items get hairline corner marks outside their glyphs, in the selection colour.

## Proof

On `2c130e66b3`, Linux worker:

- `cargo check --offline --locked -p kelvin-app`: passes. No warning in a changed file.
- `cargo test --offline --locked -p kelvin-render --lib`: 27 passed, 0 failed, 19 ignored (release tests, not run).

## Not verified

- No rendering or screenshot: the parent does the combined app render.
- No new test.
- `kelvin-app` tests and the release tests were not run.

## Gaps

- Picking is unchanged, so a Fab text that is not drawn may still be picked where it sits.
- Selecting only a suppressed `${REFERENCE}` or `${VALUE}` text (not its footprint) draws no highlight.
- Corner marks have a fixed world size (0.5 mm gap, arms up to 1.27 mm), so they scale with zoom. The line stays 1 px.
- Corner marks are off during a drag preview and return when the drag ends.
- The symbol editor keeps its old selection style.

## Integrated checks

The first Linux build be640c4b rendered 14 of 14 cases. Inspected page, foot, sym, field, multi, multib, far, near, small, single, marks, roll, on and off in output/feel-033/implementation/scene-labels. The J1 selection leaves DB9-FEMAL and pin numbers clear. C1 shows one reference and 100µF. The U3 split retains the two highlights. The force-show preference still changes P3 on the same crop.

Added Exact board labels in Layer Display Options, explicit object visibility overrides and repaint for an individually selected footprint label. Windows build a3b571b5 rendered all 43 inputs in pc-labels. Inspected sym, foot, small, multib, far-sym, marks, options, exact, exact-2x, cm5-default, cm5-sheet-plain, cancel-sch and cancel-turned. A clean copy followed by Escape no longer shows Edited in any of the three cancellation trees. The first file-size check failed at 1,018 lines. Placed the new helper in scene/query.rs beside handle_shown and reran cargo checks. All 11 passed. Recheck the selected-label and display cases in the final build.
