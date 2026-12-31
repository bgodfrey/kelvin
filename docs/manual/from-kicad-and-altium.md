# Coming from KiCad and Altium

Use KiCad's shortcuts and mouse controls, find the tools you know from Altium Designer, or [import a board or schematic](#import-a-board-or-schematic) from another editor.

## From KiCad

Kelvin opens KiCad 10 files as they are (`.kicad_pro`, `.kicad_sch`, `.kicad_pcb`, `.kicad_sym`, and `.kicad_mod`) and saves them in the same format, so a project moves between Kelvin and KiCad 10 with no export step. Kelvin ports KiCad 10.0.8 and keeps KiCad's command names, menus, dialogs, and push-and-shove router. The differences are the single-window layout, a few default shortcuts, and default canvas navigation.

### What is where

| In KiCad | In Kelvin |
| --- | --- |
| Project Manager | The start screen and the project menu in the title bar. Run **Switch to Project Manager** (`Alt+M`) to return to it |
| Schematic Editor, PCB Editor, Footprint Editor, Symbol Editor, Gerber Viewer, 3D Viewer | The **Schematic**, **Board**, **Footprint**, **Symbol**, **Gerber**, and **3D** views inside one window. Open two side by side with [split view](window.md#split-view) |
| Toolbars at the left, right, and top | The tool strip at the bottom of the canvas. Each editor's **Toolbars** page in **Preferences** customizes it |
| Appearance panel (layers, objects, nets) | The left sidebar of the **Board** view (`Alt+L` shows or hides it) |
| Properties panel | **Properties** (`Alt+I`), or press `E` on a selection. On a track, via, pad or footprint a second `E` opens the full window |
| DRC and ERC dialogs | The **Checks** panel on the right (`Alt+C`). See [Checks](checks.md) |
| Python scripting console | **Console** in the bottom panel of the **Board** view, and **Tools > Scripting Console** |
| Plugin and Content Manager | Run **Plugin and Content Manager** from the command palette. Built-in plugins in the palette include Part Import, Fab Bundle, Interactive Assembly BOM, Panelizer, Via Stitching, Trace Shape, and Open in Blender |
| `kicad-cli` | `kelvin`, which takes the same `pcb`, `sch`, `fp`, `sym`, `jobset`, and `version` commands. See [Command line](command-line.md) |
| KiCad IPC API and Python action plugins | Supported. Existing action plugins appear in the board toolbar and under **Tools > External Plugins** |

All of KiCad's menus are present: **File**, **Edit**, **View**, **Place**, **Route**, **Inspect**, **Tools**, **Preferences**, and **Help**. Every command is also in the command palette (`Ctrl+K`), where typing `/` searches menu paths.

### Use KiCad's shortcuts

Kelvin ships four key sets: Kelvin, KiCad, Altium and Eagle. **Kelvin keys** is the default and matches KiCad 10 for almost everything. See [Keyboard shortcuts](keyboard-shortcuts.md#where-kelvin-keys-differ-from-kicad-10-keys) or open **Help > Coming from KiCad** for the exact differences on your platform.

- Press `Alt+K` (**Switch between Kelvin and KiCad keys**) to switch key sets.
- Run **Work like KiCad** from the command palette to change three behaviors at once: the key set, scroll-wheel and trackpad navigation, and smooth canvas motion. Run **Work like Kelvin** to revert them.
- Open **Preferences > Common > Hotkeys** to rebind individual shortcuts or import a hotkeys file. First-run setup imports your KiCad `user.hotkeys` along with your other settings.

Kelvin's default navigation differs from KiCad's in three ways, all of which **Work like KiCad** turns off: a two-finger trackpad drag pans instead of zooming, the canvas pans and zooms with a short animation, and the same scroll distance always produces the same zoom. Open **Preferences > Common > Mouse and Touchpad** for all options.

### Settings and libraries

If you open a project, board or schematic before setting up Kelvin, you can continue straight to that file. With no KiCad settings available, press Enter to use the defaults. You can also open another project or locate your KiCad settings folder.

If Kelvin finds KiCad settings, switch each part of the import on or off, then select **Continue**. Review the changes before you apply them. To skip the import, choose **Start fresh**.

Kelvin only reads your KiCad folders and keeps its own configuration in `~/Library/Preferences/kelvin/10.0` on macOS, `%APPDATA%\kelvin\10.0` on Windows, and `~/.config/kelvin/10.0` on Linux. Open **Preferences > Program > Maintenance** for **Bring in KiCad settings again**, **Remove what was brought over**, **Show the first run screen**, and **Save my setup report**. If you reopen setup while editing, **Cancel** takes you back to your drawing. Press Esc to go back one step or close setup from the first step.

Kelvin bundles KiCad's stock symbol libraries, footprint libraries, and project templates. It leaves out the 3D models: install KiCad's models to see exact part shapes, or let the **3D** view fetch what a board needs and draw stand-in bodies for the rest.

### Files and going back

Kelvin preserves KiCad's formatting, field order, and rounding. KiCad 10 files from the test corpus re-save byte-identical, so git diffs contain only your edits.

A project from an older KiCad version opens in Kelvin and saves in the KiCad 10 format, which older KiCad versions cannot open. With backups enabled, Kelvin saves a copy before the first write.

KiCad 11 files (up to 11.0 RC1) open, edit and save in the KiCad 11 format. Kelvin works on them as it does on KiCad 10 files. Items that are new in KiCad 11 and that Kelvin does not read, such as geometric constraints, are not drawn or checked, but they stay in the file.

- **Ellipses and elliptical arcs** on boards, footprints, schematics and symbols are drawn, checked, edited and plotted. The properties panel changes their radii, rotation and arc angles. A KiCad 10 file cannot hold an ellipse.
- **Line end shapes** (arrows, circles, squares) on board, schematic and symbol graphics are drawn and exported. On boards they are also checked, and you can change or remove them in the properties panel. A KiCad 10 file cannot hold them.
- **Extruded 3D bodies** on footprints are shown in the 3D view and renders and exported to STEP and the mesh formats. Their settings cannot be edited yet. A KiCad 10 file cannot hold them.
- **Copper thieving zones** refill with the pattern KiCad 11 makes. The zone dialog shows the fill type, turns a zone into solid or hatched fill, and edits the pattern.
- **Knockout table cells** are drawn and plotted.
- **Reference images** that are turned or see-through show and plot that way. Kelvin has no control to set the angle or the see-through level.
- **Pin-to-pad maps and variants that replace a symbol** are followed by netlists, the bill of materials and board updates. A SPICE netlist of a schematic with pin maps is refused.
- **The design rules check and the electrical rules check** follow KiCad 11 for the rules it changed, such as line width, copper outside the board and wired hidden power pins. KiCad 11 can still report different items.
- **Scaled footprints** show at their scaled size, and a save keeps the scale. A file does not open when a scaled footprint has a custom-shaped pad, a dimension, a table or a barcode, or, with a different scale on each axis, a rounded rectangle or a polygon with arcs.

To go back to KiCad 10, open the same project files in KiCad 10. Every intentional difference from KiCad 10.0.8 is listed in [deviations.md](https://github.com/hridaya423/kelvin/blob/main/docs/deviations.md). Because Kelvin and KiCad can flag different items on the same design, run checks in both before fabricating an important board.

## Import a board or schematic

Start with an empty project. **Importing replaces the current board or schematic.** For KiCad files, use **Open** instead.

- In the **board editor**, choose **File**, then **Import**, then **Import Non-KiCad Board File...**. Check the layer mapping before you continue.
- In the **schematic editor**, choose **File**, then **Import**, then **Non-KiCad Schematic...**.

Kelvin saves the imported design in KiCad format. Check the nets, layers and design rules before sending a board to fabrication. If a file is damaged, Kelvin reports an error instead of closing. Agents and scripts can also import a folder or zip of Gerber and drill files as a board.

### Check against the old factory files

If you still have the Gerber and drill files of the old board, Kelvin compares the imported board with them. It looks beside the file you import. The result is in **Checks**, under **Old files**: connections, holes, board edge and missing or added copper first, then copper areas with another shape. Click a row to go to the place. For a board that is already open, run **Check Against Old Factory Files**. With no such files it says "Not checked".

### Convert a folder of old projects

Drop a folder on Kelvin, or run **Convert Old Projects**. Every project in it goes into a new folder, with one line each. The old files are not changed. From a shell: `kelvin import old-projects --to new-folder`, or `kelvin import board.PcbDoc --check`. Altium files saved as text are not read.

### Files by editor

| Source | Board | Schematic |
| --- | --- | --- |
| Allegro | `.brd` | – |
| Altium Designer | `.PcbDoc` | `.SchDoc` |
| CADSTAR | `.cpa` | `.csa` |
| CircuitMaker | `.CMPcbDoc` | – |
| CircuitStudio | `.CSPcbDoc` | – |
| EAGLE | `.brd` | `.sch` |
| EasyEDA | `.json`, `.zip` | `.json` |
| EasyEDA Pro | `.epro`, `.zip` | `.epro`, `.zip` |
| Fabmaster | `.fab`, `.txt` | – |
| gEDA | `.pcb` | `.sch` |
| LTspice | – | `.asc` |
| ODB++ | `.zip`, `.tgz` | – |
| PADS | `.asc` | `.txt` |
| P-CAD | `.pcb` (ASCII) | – |
| SolidWorks PCB | `.SWPcbDoc` | – |

The EasyEDA importers also read JLCEDA files, and the gEDA importer reads Lepton EDA files.

ODB++ is made for manufacturing, so some design information is not in it. Kelvin rebuilds the footprints, tracks, vias, zones and nets. The empty areas of a zone come in as cutouts, so a refill keeps them empty. Texts come in as lines, and the design rules start at their defaults. Import a `.zip` or `.tgz` package, or the `matrix` file of an unpacked one.

For PADS Logic, use a `.txt` file. The schematic editor treats `.asc` files as LTspice schematics.

## From Altium Designer

### Open an Altium design

Open a `.PrjPcb`, `.PcbDoc` or `.SchDoc` file with **Open Project**, drop it on Kelvin, or pass it to the app. Kelvin asks, then converts it into a new KiCad project in a folder beside it and opens that. Kelvin does not write Altium files: your changes stay in the KiCad project, and the Altium files are not changed. Text (ASCII) `.SchDoc` and `.PcbDoc` files are read too, except a text board whose through-hole pads differ from layer to layer.

To bring a board or schematic into a project that is already open, [import it](#import-a-board-or-schematic). You can also run `kelvin pcb import` from a shell to convert a board. Check your rules after import. Some Altium rules have no KiCad equivalent.

### Terms

| Altium | Kelvin (KiCad) |
| --- | --- |
| Project (`.PrjPcb`) | Project (`.kicad_pro`) |
| Schematic document (`.SchDoc`), sheet symbol | Schematic sheet (`.kicad_sch`), hierarchical sheet |
| PCB document (`.PcbDoc`) | Board (`.kicad_pcb`) |
| Component | Symbol in the schematic, footprint on the board |
| Net label, port, power port | Label, global or hierarchical label, power symbol |
| Polygon pour | Filled zone |
| Room | Rule area |
| Net class, differential pair | Net class, differential pair |
| Design rules | Constraints and custom rules in **Board Setup**, edited in the **DRC Rule Editor** |
| Design Rule Check | DRC in the **Checks** panel |
| Layer Stack Manager | **File > Board Setup... > Board Stackup** |
| Interactive routing | Push-and-shove routing |
| Output job (`.OutJob`) | Fabrication outputs, the fab bundle, and jobsets. See [Fabrication output](fabrication.md) |
| Cross probe | Select in one view and it is selected in the other when selection is linked |

### Shortcuts

Open **Preferences > Common > Hotkeys** and pick the **Altium** set. It takes Altium Designer's documented keys for the commands Kelvin has, including two-key shortcuts: press the first key, then the second. A small list at the bottom shows what each second key does. Escape, a click or another key ends it.

| In Altium | In the Altium set |
| --- | --- |
| Route a track (`P`, `T`) | `P`, `T` or `Ctrl+W` |
| Place a via (`P`, `V`) | `P`, `V` or `2` |
| Place a part (`P`, `P`) and draw a wire (`P`, `W`) | `P`, `P` and `P`, `W` |
| Move (`M`, `M`) | `M`, `M` |
| Rotate while placing (`Space`) | `Space` and `Shift+Space` |
| Measure (`Ctrl+M`) | `Ctrl+M` |
| Toggle units (`Q`) | `Q` |
| Fit document and board (`V`, `D` and `V`, `F`) | `V`, `D` and `V`, `F` |

The full list is under [Altium keys](keyboard-shortcuts.md#altium-keys). The **Eagle** set adds Eagle's function keys and Alt keys, and the command palette finds Eagle's command names such as `ROUTE`, `RIPUP` and `RATSNEST`. See [Eagle keys](keyboard-shortcuts.md#eagle-keys).
