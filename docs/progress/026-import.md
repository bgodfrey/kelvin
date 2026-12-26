# 026-import

## Done
- Importer fix (82e106a6f5): an Altium pour built only from tracks and arcs lost its fill.
- Check against old factory files: Checks tab "Old files", `kelvin import --check`, `kelvin.import`, folder conversion. Board facts are apart from copper-area shape.
- Checker faults fixed in the second pass: layers the old files lack, empty drills, hole tolerance 0.15 mm, a folder with two boards' files.

## Changes that differ from KiCad
Three changes differ from KiCad (docs/deviations.md). The owner approved them on 2026-12-25.
- Unplated Eagle holes get no copper ring.
- Eagle's board edge distance (mdCopperDimension) is carried to the project.
- Unplated Eagle holes keep that distance from pours.

## Decisions
- A spot inside a new zone or an old filled area is "copper areas" and does not fail the check.
- A board with under half its pads and holes matched is "not checked".
- "Old files" sits below the checker switch, because a sixth segment cut every label.

## Measurement (96 boards, kelvin-f-7)
- All: 19 same, 20 areas only, 35 differences, 16 not checked, 6 failed.
- Altium: 11 same, 6 areas only, 21 differences, 9 not checked, 5 failed.
- Eagle: 8 same, 14 areas only, 14 differences, 7 not checked, 1 failed.
- "KiCad's import gives the same": `kicad-cli pcb import` then the same check gave equal counts.

## Evidence
- Pictures: ~/kelvin-build/026/import/tab.png, same.png, folder.png.
- Not tried in a running window: clicking a row, the folder rows, the Show in Checks button, the two menu actions, dropping a folder.

## Causes of the rows that are not "same"
- Altium differences and areas: KiCad's own import gives the same counts.
- Eagle areas only: pours filled by KiCad's rules, not Eagle's; on one board the old files have a pour the .brd lacks.
- Eagle differences: factory files older than the .brd; nets that the .brd joins and the old files keep apart; copper inside parts with no net; shapes in the old edge file that the .brd lacks; copper text in another font. Small slivers on two boards are not traced.
- Not checked: the files are of another board or version, or the repository has none.
- Failed: Altium files saved as text, which KiCad does not read either; one panel whose zone fill takes over 240 s.

The list of boards is kept outside the repository.
