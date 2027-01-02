# Altium import: nets, libraries, parameters, 1 January

Branch `altium-import-fixes`. Checked with one real binary Altium project (one sheet, 58 symbols, one board) and small ASCII sheets.

## Done

- A junction between two collinear wires keeps its pin connected. `LibSymbol::sort_items` returns where each item went, and `append_symbol` uses it for the pins. All importers that call `append_symbol` share this.
- The root sheet is named `<project>.kicad_sch`, so `pcb drc --schematic-parity` runs (docs/deviations.md has the one exception: another sheet already has that name).
- Opening a `.SchDoc` imports the project that lists it, or the board beside it. If the project cannot be imported, the named sheet is imported alone, with a note.
- Symbols link to a native `<project>-altium-import.kicad_sym`. If the project's table already has another row of that name, the library gets a free name. Footprint fields take the ID of the footprint that the part has on the board, then of their own library. A field that names no library takes the only library that has a footprint of its name. If several have one, a note says so.
- `.PrjPcb` parameters and sheet parameters become text variables. The sheet's value wins.
- Power symbols are numbered. Other references do not change.
- ERC and DRC open symbol and footprint library files of other tools. DRC reads an Altium, Eagle, CADSTAR or legacy KiCad library once for all its footprints.

The steps after KiCad's own import are in `core/import_altium_finish.rs`. They run only from `import_any`, on the staged files. `project.import` stays KiCad's.

## Follow-up on 1 January

The 0.3.6 CLI reproduced #348, #349 and the three diagnostics in #350. The patched Mac CLI kept the board and schematic for both paths, exported U1_Left and U1_Right separately, named the missing sheet and malformed table, and reported the unreadable PCB once. The BOM still treats suffixes ending in letters as unannotated.

## Open

1. A `.PrjPcb` in Windows-1252 gives wrong characters in the parameters (`Jürgen Müller` becomes `J黵gen M黮ler`), because `decode_ini_bytes` reads each file that is not UTF-8 as GB18030.
2. Rows of the target folder's `fp-lib-table` with `${KIPRJMOD}` are not searched for footprints, because the import runs in a stage folder. The fields stay without a library, with a note.
3. A `.PcbDoc` whose schematic is left out gets no project parameters.
4. A malformed library table in the target folder can make a `.SchDoc` import fall back from the project to the named sheet. The note gives the error.
5. The note for an unmapped layer kind says that the drawings are on a user layer. By reading, this is wrong for a disabled mechanical layer and for layers past User.45.
6. When a second sheet has the project's name, no note says that the root sheet kept its own name.
7. DRC opens library files of other tools, but not libraries that are folders (gEDA). It reports that the library is not enabled.

Board variables such as `${PCB_FILE_NAME_NO_PATH}` are not project parameters and stay unresolved.

## Not run

The KiCad corpus was not on the machine, so `roundtrip`, `oracle` and the corpus tests did not run. The ported functions that changed are `sort_items`, `append_symbol`, `import_schematic`, and the library lookups of ERC and DRC. The app's own screens, macOS, Linux and a real Altium project with several sheets were not tried.
