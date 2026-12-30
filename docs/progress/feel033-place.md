# Placement in the board and schematic editors

## Behavior

A opens a 340 point panel beside the drawing. The field has keyboard focus. You can pan and zoom the drawing, return to the field and press Enter. A fitted drawing stays fitted. A user zoom or a zoom to a selection keeps its scale. Escape dismisses the panel. Both a panned view at 471% and a selection close-up returned to the same 1440 × 900 pixels after opening, typing and dismissing.

Type `10k 0603`. The first local result is 10 kΩ, 0603 imperial, 1.6 × 0.8 mm. Down selects 0603 metric, 0.6 × 0.3 mm. Enter starts placement. You can also type the system, choose a row or click Start placing. A second button press is unnecessary after checking Place repeated copies. The toggle keeps its value in the current session. The symbol, pads, value and library ID appear together. During placement the value and size follow the geometry. A board placement shows the next free reference too.

Both editors keep the value as typed. The two sizes write `R_0603_1608Metric` and `R_0201_0603Metric` respectively. Explicit library and manufacturer names still use the library search. Standalone footprints placed by a literal ID retain KiCad's `REF**`. A part found by value and package receives an available reference across the board and schematic. Supplier search and import require a click on the supplier row or a deliberate keyboard selection.

The chooser checks the real symbol and footprint. Missing items stay disabled. A typed value and size can be recognized before the complete library list is ready. The full search, validation and repeat library check run on workers. Only current results can arrive, explicit choices survive completion, and a late preview cannot replace a newer library listing. Results respond as you type. Automatic previews of incomplete words wait 100 ms. Arrow navigation and the specific package preview can update immediately.

Save ends a floating board placement before writing. A first copy that has never been placed stays out of the file. When repeating, Save writes only the copies already placed. Recovery waits while the temporary board item exists. A schematic preview lives outside the document. Escape and the next Undo each retain their separate meaning.

## Replays

Use the scripts and images under `output/feel-033/implementation` in the original checkout. The runs use separate native Windows debug processes on Direct3D 12, private copies of pic_programmer and offline supplier access.

- `pc-place0/sym-query-small.png` and `fp-query-small.png` show the previous modal covering the drawing. The same text found no local part. Grade D. The scripted first cold board index hit the 60 second timeout. Headless replay waits for the complete index. A running window polls instead.
- In `pc-placed1`, three clicks followed by Escape and Redo wrote a fourth footprint. Save with the first footprint still on the cursor wrote a 64th footprint to a 63-footprint board. The board also lost the typed value. Enter after the checkbox or a package click sometimes placed nothing.
- `pc-place6` rendered all 60 inputs. A fast literal search followed by Enter still placed nothing, and a selection zoom jumped back to a full page. In `pc-place7` all 79 inputs rendered and 11 source checks passed. `python3 verify_place.py pc-place7` checked 38 value-and-size saves, 75 placed parts and 11 no-edit saves. Three further saves exercised literal IDs, including both previous misses with Enter 17 ms after the last character. Save on a clean stock schematic updates its old format version from 20260101 to 20260306 and uses Windows line endings. The no-edit schematic files matched a separate clean Save byte for byte.
- I inspected `pc-place7/s-small-default.png`, `s-four-ready.png`, `s-zoom-start.png`, `s-zoom-picker.png`, `s-zoom-cancel.png`, `s-zoom-place.png`, `s-ten-visible.png`, `s-close-a.png`, `parts-offer.png`, `parts-search.png`, `parts-imported.png` and `parts-offline.png`. The picker and deliberate supplier choice meet grade A. The last two imported and search scenes lack cached data. They show real offline errors, grade A for recovery and X for a successful import. No scene contacts the supplier.

## Typing

`python3 summarize_timing.py pc-search-prev pc-speed8` measures the same keystrokes with library indexing before the measurement window. Each replay uses a simulated 120 Hz clock on an Intel UHD 770. Values are CPU frame times from debug binaries. They do not measure display latency or release performance.

| Text and view | Frames | Earlier p95, ms | Later p95, ms | Earlier max, ms | Later max, ms | Earlier / later frames over 16.67 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 10k 0603 in schematic | 84 | 59.553 | 11.160 | 145.225 | 29.291 | 12 / 1 |
| 10k 0603 on board | 85 | 40.820 | 11.224 | 159.049 | 32.130 | 11 / 2 |
| Same schematic after reopening | 84 | 41.407 | 10.544 | 69.648 | 13.514 | 10 / 0 |
| Same board after reopening | 85 | 26.342 | 8.821 | 60.463 | 11.143 | 9 / 0 |

The same runs include two literal searches. The slowest remaining frame is 56.883 ms in the board footprint preview for `R_0603`. The scripted runner waits for the preview worker. Its log distinguishes those waits from ordinary frame work. The new first-load waits remain outside the table.

## Regression checks

WSL Ubuntu ran the existing search and library tests. A forced 0603 imperial substitution failed the package check in `swapped-package.log`. Overwriting a newer library listing with an older result lost R_Tiny and failed in `late-preview.log`. The first runs also showed two missing KiCad QA inputs in the reference copy. I copied the source fixtures including the CADSTAR companion file, checked that plugin row separately, and reran the affected suite after restoring the fixes. All nine passed in `refresh-restored.log`. Test counts are unchanged.

## Library repair and pointer placement

In pc-place8 the symbol and footprint pickers kept the query after enabling a library, but Enter left both projects empty. After restoring focus to the search field, pc-angle2 and pc-angle3 both saved R22 with value 10k and the imperial 0603 footprint on the board and schematic. I inspected the chooser on return from the library dialog, including the cancel path.

Closing the picker with the pointer changed the board from 120% to 117% during placement. In pc-angle-probe the saved coordinates differed from the Enter path in all five drop sequences. The canvas now takes focus immediately. In pc-angle3 all five pairs matched, including rotated placement, bypassing the grid and dropping three parts.

In pc-angle-matrix0 double-clicking either package size left the picker open. In pc-angle4b the same four drops saved R22 on the board and sheet with the selected footprint. The imperial part uses R_0603_1608Metric and the metric part uses R_0201_0603Metric. Neither of the two disabled-library cases saved a resistor. I inspected s-double-wait and b-double-wait before and after and checked all six saved files.
