# Guide and box build

Branch 060-guide. The app and CLI call `kelvin_ax::assembly_guide::export`. Its implementation lives in kelvin-plugins so that the script host can call the same generator and keep file writes under its permission and rollback rules.

`kelvin assembly guide FILE -o NEW_FOLDER --units 3 --save-steps` writes A4 PDF, self-contained HTML, parts and wiring CSV. Add `--letter` for US Letter. To revise an instruction, edit its title or text in the assembly, set `edited` to true and keep its id. Generation retains the text, marks changed inputs for review and excludes obsolete instructions from the build sequence. To regenerate an instruction, clear `edited`. A standalone board uses the saved case or repeated `--case PIECE.step` paths. It stays unchanged.

`kelvin assembly package FILE -o NEW.zip` runs wiring, fit and the PCBWay fab preset. [PCBWay’s OEM instructions](https://www.pcbway.com/blog/help_center/How_to_Place_an_OEM_Order_5d91cff0.html), checked 30 December 2026, request PCB fabrication data, BOM and placement files, enclosure files and assembly instructions. The ZIP groups the first two by board and includes case drawings, guide, parts, wiring, order sheet and a SHA-256 manifest. No quote, submission or factory approval.

Access is a raster check of the unobstructed vertical projection at 1024 × 1024, reversed for bottom fasteners. Tool space, flexible leads and subpixel features need hand checks. The wire table gives a minimum pad distance and suggested colours. The order sheet asks for unrecorded cut lengths, material choices and test limits.

Proof on kelvin-g60 used a build123d base 94 × 38 × 18 mm and lid 94 × 38 × 2 mm. Relay has 2 bare boards, 7 main and 2 output placements, 8 screws, 4 jumpers and 2 case pieces. That makes 25 per unit and 75 for three. All four pairs match bridge.csv and span 14 mm. StickHub has 94 footprints less C38 excluded from the BOM, one board and two case pieces, or 96 parts. Its package failed the PCBWay limits for annular ring, silk line width, silk text size and edge clearance.

Reading both manuals exposed missing header models, an ambiguous cable direction, a table spilling one row onto another page, repeated missing-model warnings and a closed lid hiding the test points. The revised guide marks the pads and pin 1, groups unchecked parts by board, shortens step tables, moves the meter checks before lid closure and reserves the last step for the outside test. The full list retains footprints. Nominal voltages come from net names. The owner must supply actual test limits and the expected product response.

Changing the two supply pins produced two conflicts. A shifted board overlapped by 40 × 30 × 1.6 mm. A roof blocked 112,716 pixels. Three wires for four pairs failed the quantity check. Removed edits remain in the file with a warning in the guide. No tests added.

StickHub gave 0402WGF1003TCE to 18 positions across five different values, including 100k resistors and 1uF capacitors. The first export combined all 18 under 1uF. The shared BOM now keeps distinct values and footprints separate. The guide flags repeated numbers for review. The fixture still counts logos and the strap as the board lists them.

The final AX, CLI and plugin run had 449 passes, four failures outside assembly and two ignored tests. Two AX indexes are stale (pcbnew_index.tsv and plugin_raises.tsv). The MCP sheet save and fab_check undo tests expect dirty documents after undo. Commit 2913b694b0 changed that behaviour before the lane started. Both failed again in isolation. This lane left engine core, Python package and indexes unchanged. The words gate reported four inherited issues in words.txt, pcm_dialog/view.rs, shell/checks/library.rs and shell/tools/snap_grid.rs.

Initial evidence is under ~/kelvin-build/060/guide/final. Read all nine Relay A4 and eight StickHub Letter pages in guide-pages. All five changed pages were inspected again after the number fix. The other twelve PNGs were identical. verify-mpn.py read the board properties directly and found all five values and 18 references matched after the fix. The HTML steps, appendix and CSV each matched the hand counts. All three source PCB hashes were unchanged. Script save wrote four guide files and one ZIP, with identical CSVs to the CLI. Reopened v6.zip independently, matched 28 SHA-256 entries and measured both STL bounding boxes against build123d. No live app, electrical test, physical fit or factory acceptance claimed.

Initial workspace check, 11 of 11 source checks and agent-text passed (11,593 bytes for the tool list, 1,060 for instructions). Gate logs sit beside the pictures. The assigned box is paused.

## Builder review

The finished assembly, quantity, step count and loose hardware open the guide. Questions follow on page two. The order sheet carries the fabrication warnings. Each wire has a coloured line between projected pad centres, a separate numbered pin diagram and a row with the same number. The internal test comes before closure. Short adjacent steps share a page when their measured contents fit. Narrow HTML uses labelled rows.

The Windows KiCad install supplied six Relay STEP models and seven more for StickHub. C38 is excluded from BOM and placement, but the board does not mark it DNP. With the radial capacitor loaded, the original StickHub base covered 2,722 pixels. Making the base deeper alone still blocked insertion. The 44 × 86 × 20 mm replacement gives the capacitor room along the board. No board edits.

Current evidence lives in ~/kelvin-build/060/guide/review/revised. Inspected relay.pdf and v12-s/guide.pdf (nine pages each) and every section of both offline HTML files at 960 and 360 px. The narrow table originally split “Vertical” and the wide table split “Each”. Footprints now wrap at underscores and column headings stay whole. The first header fix let the hidden header overflow to 432 px. After clipping it, both guides fit all nine widths from 320 to 1,280 px. See guide-pages, v12-html, mobile.log and crossed-invalid.png (deliberately swapped pins, refused for packaging).

Repeated the three edit cases and all five refusals. The roof covered 113,915 pixels with models installed. CLI and script HTML and CSV matched byte for byte. CSVs still match the earlier proof. Both ZIPs passed 28 of 28 hashes. Step and list counts stayed at 25 per Relay and 96 per StickHub. StickHub still reports eight missing models, no fastener at H1 and four fab failures. Physical assembly and electrical tests remain unverified.

Workspace, 11 source checks and agent-text passed. AX, CLI, plugin and render tests gave 476 passes, 21 ignored and the same four failures above. Words still reports the same four issues. No tests added. kelvin-g60 paused.
