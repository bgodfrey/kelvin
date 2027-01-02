# Schematic editing

This page covers drawing and editing `.kicad_sch` schematic sheets in Kelvin: placing symbols, wiring connections, organizing sub-sheets, running electrical rules checks (ERC), updating the PCB, running SPICE simulations, and generating a bill of materials.

Open the **Schematic** view to edit a project's sheets. Placing tools sit in the tool strip at the bottom of the canvas, the **Sheets** tree sits in the left sidebar, and the right panel has two tabs, **Properties** (`Alt+I`) and **Checks** (`Alt+C`) for ERC. With nothing selected, Properties shows the sheet and its title block. All of KiCad's schematic menus (**File**, **Edit**, **View**, **Place**, **Inspect**, **Tools**, and **Preferences**) and commands are present, and you can run any command named here from the [command palette](window.md#search-and-the-command-palette).

## Place and wire

Select a tool from the tool strip or press its shortcut key, then click on the sheet to place items. Press `Esc` to cancel the active tool.

| Tool | Key | Notes |
| --- | --- | --- |
| Place Symbols | `A` | Opens the symbol chooser. Search by name or value, then click to place |
| Place Power Symbols | `P` | Places power and ground symbols that make a net global |
| Draw Wires | `W` | Click to start and place corners. Press `End` to finish |
| Draw Buses | `B` | |
| Place Wire to Bus Entries | `Z` | |
| Unfold from Bus | `C` | Pulls a member signal off a bus |
| Place Junctions | `J` | |
| Place No Connect Flags | `Q` | |
| Place Net Labels | `L` | |
| Place Global Labels | `Ctrl+L` | |
| Place Hierarchical Labels | `H` | |
| Place Directive Labels | Run by name | |
| Draw Text | `T` | **Text Box** and **Table** are in the same tool |
| Draw Hierarchical Sheets | `S` | |
| Draw Lines | `I` | Draws graphic lines, not electrical wires |
| Place Design Block | `Shift+B` | Places a saved design block |

While drawing a wire or bus, press `Backspace` to remove the last segment, press `/` to switch the bend direction, and press `Shift+Space` to cycle the line mode between free, 90 degrees, and 45 degrees.

## Edit

Select several symbols and choose **Edit values** to edit them in reference order, for example R1, R2, R10. `Tab` saves and advances. `Shift+Tab` saves and goes back. You can also click a reference in the list. `Tab` on the last value finishes. `Esc` cancels just the current entry.

When naming a label, type a prefix to see existing names. Use the arrow keys to highlight a name and `Enter` to put it in the field. Press `Enter` again to place it. With no suggestion highlighted, `Enter` uses exactly what you typed.

- **Move and orient items:** Press `M` to move the selection, or `G` to drag while keeping connections. Press `R` to rotate counterclockwise and `Shift+R` to rotate clockwise. Press `X` to mirror horizontally, `Y` to mirror vertically, and `Alt+S` to swap two symbols. Wires follow a symbol you move.
- **Edit a reference, value or footprint:** press `U`, `V` or `F`, or double-click the text. A small box opens on the drawing. `Enter` saves, `Escape` takes it back, `Tab` saves and moves to the next of the three. **All properties** (`Cmd+Enter`, `Ctrl+Enter` outside macOS) opens the full window, and **Choose…** picks a footprint.
- **Name a label:** place a net, global or hierarchical label, type its name in the box and press `Enter`. It uses your last shape and style; **All properties** changes them.
- **Edit other properties:** press `E` for the **Properties** panel (`Alt+I`), and press `O` to autoplace a symbol's fields.
- **Bulk edits and annotation:** Open **Tools > Bulk Edit Symbol Fields...** to edit every symbol's fields in one table, and open **Tools > Annotate Schematic...** to number references.
- **Duplicate, select, and replace:** Press `Ctrl+D` to duplicate the selection and `Insert` to repeat the last placed item. Press `Ctrl+4` to select the connection under the cursor, and press `Ctrl+Alt+F` for find and replace. Open the **Selection Filter** (`Alt+F`) to limit which item types a click selects.

- **Find similar symbols:** Select one symbol, label or text, then press `Ctrl+Shift+I` (`Shift+Cmd+I` on macOS) or right-click and choose **Find similar…**. Choose what must match (value, footprint, library symbol, text) and press **Select**. It selects matches on the sheet in view and tells you how many are on other sheets; **Edit Symbol Fields** covers the whole project.

## Sheets

The **Sheets** tree in the left sidebar lists the root sheet and its sub-sheets along with the number of items on each. Click any sheet in the tree to open it.

To navigate a hierarchy from the keyboard, select a sheet symbol and press `Enter` to enter it, press `Alt+Backspace` to leave a sheet, or press `Alt+Up` to move to the parent sheet. Press `Alt+Left` and `Alt+Right` to move back and forward through sheets you opened, `Page Up` and `Page Down` to switch to the previous or next sheet, and `Alt+H` to open the hierarchy navigator.

## Fonts

**Preferences > Schematic Editor > Display Options > Default font** sets the font of text that has no font of its own. It applies to the sheet on screen, including symbol fields, pin names and labels, and to plots.

## Drawings an agent makes

When an agent adds parts or draws a schematic from a board, Kelvin arranges the new parts so that people can read the sheet: connected parts sit together, short connections become wires, ground and supply symbols point the usual way, and labels keep clear of text. A new sheet goes onto the smallest paper size that holds it, from A4 to A0, clear of the title block. If A0 is too small, Kelvin sets a custom size.

To clean up a sheet you already have, ask the agent to tidy it, or name the parts it may move. Everything stays on the same nets. If Kelvin cannot arrange some parts without risking a connection, it leaves them where they were and says which. One undo brings the old drawing back.

Very large sheets can keep parts in rows, or labels that lie over a part.

## Libraries and symbols

Kelvin includes KiCad's stock symbol and footprint libraries.

- To edit library symbols, open **Tools > Symbol Editor** to switch to the **Symbol** view.
- To open the library entry for a symbol already on the sheet, select it and run **Edit Library Symbol...** (`Ctrl+Shift+E`).
- To change which symbol libraries are loaded, open **Preferences > Manage Symbol Libraries...**.
- To import a part by LCSC number or from a datasheet, run **Part Import** from the command palette.
- Drop a part ZIP from SnapEDA, Ultra Librarian, Samacsys or EasyEDA on the window. Kelvin shows what it found and whether pins and pads match, adds the part to the project library `kelvin-parts` and starts placing it. It asks before it replaces a different part.
- Type an LCSC number such as `C6186` in the command palette to add that part and place it. Stock and price show with the date they were read.

### Component libraries

Open **Component Library** from the command palette. Choose **Add library** and select a folder containing `library.json`. The [command line](command-line.md) can create a library and approve its parts.

Search by value, drawing name, manufacturer or part number. **Symbols** and **Footprints** group the parts that share each drawing. Select a part under **Used by** to see its fields and supplier numbers. Select the manufacturer number you want before choosing **Place in schematic**. Only approved parts can be placed. If the library changes while you are placing a part, reload it and check your choice again.

**Review project** lists linked parts and references that have no link. Select a changed part to compare its current values with the library. **Update** applies the displayed changes to that symbol. Undo restores its previous values. Updating a schematic footprint field does not move or replace a footprint on the board.

### Online parts

Open the parts panel with `\` to search LCSC Mall. **All** searches LCSC Mall and PartReel together and alternates their results. **LCEDA** and **PartReel** search one library each.

PartReel is a community registry of KiCad parts. Its rows show "PartReel" in the Number column, have no price or stock, and say "Unverified" when PartReel hasn't checked them. Check such a part against its datasheet.

**Place** imports the selected part into `libs/kelvin-parts` in your project and starts placing its symbol. Save any open edits to that library first.

## Check the schematic

Before moving to layout, run **Inspect > Electrical Rules Checker** or click **Run ERC** in the **Checks** panel. Use **Next Marker** and **Previous Marker** in the **Inspect** menu to step through findings. See [Checks](checks.md).

## Send the schematic to the board

Run **Tools > Update PCB from Schematic...** (`F8` in the schematic editor, and also available in the board editor) to transfer schematic changes to the board. Kelvin adds new footprints, replaces changed ones, and deletes footprints that have no matching symbol when that option is enabled. Existing placement and routing stay in place; new footprints arrive beside the board, unrouted.

If you open the schematic and board side by side in [split view](window.md#split-view), Kelvin compares the board with the schematic after each edit and displays **Update board (N)** whenever they differ. Turn off **Check the board after each edit** to stop automatic comparisons, or click **Check now** to compare on demand.

To reuse a circuit together with its PCB layout, select it in the schematic and run **Copy the selected circuit with its board layout** (`Ctrl+Alt+C`). Then run **Paste the copied circuit with its board layout** (`Ctrl+Alt+V`) inside a project that has both a schematic and a board.

## Simulate

Open **Inspect > Simulator** to run SPICE simulations with ngspice. Use **Probe Schematic...** (`Shift+P`) and **Add Tuned Value...** (`Shift+T`) directly on the schematic. The Windows, macOS and Linux packages include ngspice.

The first time the simulator opens, a guide takes you through the setup:

1. **A source.** Place a voltage source (**Add voltage source**) and wire it into the circuit.
2. **Ground.** Every circuit needs a GND symbol. **Add ground** places one.
3. **Analysis.** Choose **Over time (transient)**, **Over frequency (AC)**, **Sweep a source (DC)** or **Steady values (operating point)**. AC needs a source with an AC value, such as `ac=1`. If the schematic holds a SPICE directive such as `.tran 5u 5m`, **As the schematic says** uses it.
4. **Signals.** Pick the net voltages to plot. If you pick none, Kelvin plots the first two.
5. **Run simulation.**

Press **Guide** in the simulator header to show or hide these steps.

To try a circuit that already works, choose **Open example circuit**. Kelvin copies an RC low-pass filter (1 kΩ, 159 nF, corner at 1 kHz) into `Kelvin demos` in your projects folder, opens it and runs it. The output is about 71 % of the input and 45° behind it.

## Bill of materials

Choose **BOM** in the title bar, or press `Alt+B`, to work on the bill of materials in the whole window. Press `Alt+B` again to go back to where you were. **Export...** above the table shows the file and writes it.

**Tools > Bill of Materials** holds the same view and the commands that KiCad has for it:

- **Open Bill of Materials** opens the view.
- **Bulk Edit Symbol Fields...** opens the view at the table.
- **Generate Bill of Materials...** opens the view at its export page.
- **Generate Legacy Bill of Materials...** is a different tool: it runs a BOM script of your own.

The table shows the fields of the symbols. An edit goes into the schematic at once and can be undone. Save with `Cmd+S` (`Ctrl+S`), as in the schematic, or with **Save** at the bottom, which shows while there are unsaved changes.

- **Sidebar:** the **Fields** tab lists the columns. The eye shows or hides a column, the stack icon groups the rows by it, and a click on the name renames, relabels, moves or removes the field. The presets, the supplier columns and the options of the table (grouping, which sheets, cross-probing) are at the bottom. The **Files** tab is the one of the schematic and the board.
- **Search:** type in **Search any field**, or press `Cmd+F` (`Ctrl+F`), to see only the rows that hold every word, in the references or in any field, also a hidden one. `*` and `?` stand for any text and any letter. The search changes only what you see: the export and the project keep every row. To leave symbols out of the export, use **References** in Table Options.
- **Groups:** click the arrow of a row (the one beside **Reference** opens or closes them all), or press `Alt+Right` and `Alt+Left`, to open or close it. An edit on the group row changes every symbol of the group; an edit on a row below it changes that symbol only. Rows keep their place while you edit; press **Regroup** to sort and group them by the new values.
- **Ranges:** drag over the cells, or hold `Shift` with a click or an arrow key, to select them. A right click opens the menu of the cells. Copy, cut and paste work with a spreadsheet. One pasted value fills the whole range, and one undo takes a paste back.
- **Columns:** the columns button above the table fits every column to the window and to what it holds, also when the window changes. Drag a heading to move the column: it follows the pointer, the others make room, and `Esc` puts it back. Drag its right edge to size it; that turns the fit off.
- **Footprints and datasheets:** press the button in the selected cell, or `Cmd+Enter` (`Ctrl+Enter`), to choose a footprint or open the datasheet.
- **Variants:** choose a variant above the table; the same menu adds, renames, copies or deletes one. While a variant is chosen, an edit changes that variant only. An orange dot marks each value that differs from `< Default >`; hover it to see the default. The dot is not a sign of unsaved work: the title bar shows **Edited** until you save.
- **DNP and Not in BOM:** the two eyes above the table show or hide the symbols marked Do not populate and those excluded from the BOM, in the chosen variant. The export follows the first eye. Symbols excluded from the BOM are never in the export, the count or the cost, and the table marks them **Not in BOM**.
- **Finding a part:** **Show in schematic** or **Show on board** goes to the symbols of the selected rows.

### Stock and prices

When symbols have an LCSC part number or a manufacturer part number, press **Update prices** to read their stock and prices from JLCPCB. The table then adds the stock, the unit price and the total of each line. Kelvin sends only the part numbers, and only when you press the button. Between updates it shows the last prices that it read and how old they are.

Type the number of **Boards** to see the price for that quantity. A stock that does not cover the line is red. Symbols marked Do not populate cost nothing. Stock and prices are not written into the schematic or into the exported file.

A manufacturer part number must match the supplier's listing exactly. Kelvin takes the matching listing with the most stock.

For a BOM made from the board, run **Fabrication Outputs > Bill of Materials...** in the board editor. See [Fabrication output](fabrication.md).
