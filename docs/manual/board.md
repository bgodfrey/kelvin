# Board layout and routing

This page walks through laying out and routing a `.kicad_pcb` board in Kelvin: bringing in footprints from the schematic, setting up the stack-up and design rules, placing and orienting parts, routing tracks and vias, tuning lengths or autorouting, pouring zones, managing layers, and inspecting the finished board.

Open the **Board** view to edit a project's `.kicad_pcb`. The left sidebar holds the appearance panel (**Layers**, **Objects**, and **Nets**), the tool strip sits at the bottom of the canvas, and the right panel has two tabs, **Properties** (`Alt+I`) and **Checks** (`Alt+C`). With nothing selected, Properties shows the board's size, title block and counts. All of KiCad's board menus (**File**, **Edit**, **View**, **Place**, **Route**, **Inspect**, **Tools**, and **Preferences**) are present, and every command named here can be run from the [command palette](window.md#search-and-the-command-palette).

## Get the netlist onto the board

Run **Update PCB from Schematic...** (`F8`) whenever you change the schematic. New footprints arrive beside the board, unrouted, while existing placement and routing stay in place. See [Schematic editing](schematic.md#send-the-schematic-to-the-board).

A project that has a schematic and no `.kicad_pcb` opens on its schematic. Choose **Board** and Kelvin shows an empty board named after the project, with a note that it has no footprints yet. Nothing is written to disk until you save the board. Run **Update PCB from Schematic...** to bring the parts in.

## Multiple layouts for one schematic

One schematic can have several boards, for example a two-layer **Debug** board and a six-layer **Production** board. Each layout is a project file and a board file beside the schematic, and each project file names the same root sheet.

Open the menu under the project name in the title bar and choose **New layout…**. Enter a name without a folder or extension and choose how to start:

- **Copy of** the active layout, with its outline, footprints, tracks, vias, project settings and custom design rules.
- **Empty board**. Use **Update PCB from Schematic** (`F8`) to bring in the footprints, then draw the outline and route.

Once there are two layouts, the title shows the active one, and the project menu lists them all. Choose a row to switch. The command palette has **Switch to layout** commands, and the board editor has **File > PCB Layouts**.

**Manage layouts…** lists the layouts with their status, and opens, renames or deletes the selected one.

- Renaming changes the board and project file names. The schematic keeps its name.
- Deleting moves the board and its files into `.kelvin-deleted-layouts` in the project folder. The schematic stays, and so does the project file that has the schematic's name. The last board cannot be deleted.
- Kelvin saves unsaved work before it creates, renames or deletes a layout, and the dialog says so.

Schematic edits affect every layout. Run **Update PCB from Schematic** and DRC separately in each layout, and use a separate output folder for each.

KiCad's `kicad-cli pcb drc --schematic-parity` looks for a schematic with the board's own name, so the parity check from the command line works only for the board named after the schematic. DRC in Kelvin checks every layout against the shared schematic.

## Board setup

Open **File > Board Setup...** to configure the board stack-up, net classes, design rule constraints, pre-defined track and via sizes, and the severity of each DRC rule. Kelvin saves this setup in the project files so KiCad 10 reads it directly. For board-house stack-ups and the track widths that hit a target impedance, see `kelvin pcb stackup` in [Command line](command-line.md).

### Regional stackups and bends

Use a project with a closed board outline and a defined stackup. Draw each region as a closed polygon or square-cornered rectangle on a user drawing layer. Draw a straight line across the flexible region for each bend. Keep those drawings on the board. Kelvin uses their UUIDs when the outline or fold moves.

Read `kelvin.query("board.rigid_flex", {})` in code mode. The result includes the saved definition, copper layers, thicknesses, bend widths, estimated copper strain and folded board warnings. A strain of 0.01 means 1%. The following example adds a flexible section to a four-layer board. Replace the two UUIDs with the ones from your drawings.

```js
const { definition } = kelvin.query("board.rigid_flex", {})
const cover = [{ material: "Polyimide", thickness: 25000 }]
definition.regions.push({
  name: "Ribbon", kind: "flex", outline: "50000000-0000-4000-8000-000000000002",
  top: "In1.Cu", bottom: "In2.Cu", top_cover: cover, bottom_cover: cover
})
definition.bends.push({
  name: "Fold", line: "50000000-0000-4000-8000-000000000003",
  angle: 90, radius: 6000000, usage: "static"
})
kelvin.apply("board_layers.set_rigid_flex", { definition })
```

Lengths are in nanometres. List each cover from the core outward. Positive angles fold toward the front. For repeated movement choose `dynamic`. Set `min_radius` on the bend to use a supplier limit in place of Kelvin’s strain and thickness estimates. Set `hole_to_flex` and `folded_clearance` on the definition to the shop’s drill and folded gap limits. They start at 1.27 mm and 0 mm.

Run DRC after applying a definition. Check copper at transitions, hole spacing, bend radius and folded collisions. Kelvin checks the board and stiffeners. Check assembled parts, cables and the folding path separately. Ask the manufacturer to verify the stack drawing and bend limits before fabrication. The regional definition lives in the project file. The board carries ordinary rule areas and labels.

After moving a drawing, read and apply the definition again. If you edited a generated rule area or label, Kelvin stops before replacing it. Keep a copy of your edit and restore the original generated item, or remove that item and regenerate it. Undo reverses the project and board changes together.

## Place footprints

- To place a footprint from a library, choose **Place** in the tool strip or press `A`, then search the footprint libraries in the chooser.
- To find a footprint on the board and pick it up, press `T` (**Get and Move Footprint**).
- To move the selection, press `M`.
- To select every unconnected footprint, press `O` (**Select All Unconnected Footprints**), or press `Shift+O` (**Grab Nearest Unconnected Footprints**) to grab the nearest ones.
- To pack selected footprints together and move them, press `P` (**Pack and Move Footprints**).
- To duplicate the selection, press `Ctrl+D`, or press `Ctrl+Shift+D` to duplicate and increment pad numbers. To arrange copies in a pattern, run **Create Array...** (`Ctrl+T`).
- To lock or unlock the selection, press `L` (**Toggle Lock**).
- To measure between two points, choose **Measure** in the tool strip or press `Ctrl+Shift+M`.

### Pick a track or part

Where straight tracks meet, point at the junction to see the net, layer and segment length. When two or more segments are in reach, press `Tab` to preview the next one, then click to select it. Clicking first opens a numbered list. Press a number, or use the arrows and `Enter`. Press `Esc` to leave the list without picking.

Right-click a footprint for the common edits. Choose **Drag with tracks** to move connected copper with the part. **Move part only** leaves the tracks in place. Start typing to find another action, including **Move Exactly**.

### Move, rotate and flip

Items snap to the active grid. Press `N` and `Shift+N` to switch to the next and previous grid, and press `Ctrl+U` to switch units.

- **Rotate by 90 degrees:** Press `R` to rotate counterclockwise and `Shift+R` to rotate clockwise. To change the step angle for each `R` press (default: 90 degrees), open **Preferences > PCB Editor > Editing Options > Step for rotate commands**.
- **Rotate by any angle:** Select the part (or point at it) and press `Ctrl+R` (`Cmd+R` on macOS), or run **Rotate by Angle**. A small card named for the part, for example **Rotate U1**, opens below it with a field in degrees. Type an angle and the part turns on the board as you type. A positive angle turns counterclockwise, like `R`, and a comma works as a decimal mark. Press `Enter` to apply it as one undo step, or `Esc` to put the part back. An empty field or `0` changes nothing. With several items selected they turn around the center of the selection. Any other command, an undo, or a click on the canvas closes the card without applying. It works in the board and footprint editors. The schematic turns items in steps of 90 degrees only, so use `R` there.
- **Move to coordinates, or rotate around a point:** Run **Move Exactly...** (`Shift+M`). The **Move Item** dialog includes a **Rotate** field and a **Rotate around** choice: **Item anchor**, **Selection center**, **Drill/place origin**, or **Local coordinates origin**. To position relative to another object, run **Position Relative To...** (`Shift+P`). To move each selected item one at a time, run **Move Individually** (`Ctrl+M`).
- **Pan while you move:** While you hold a move, a route, a drawn shape, a measurement or a selection box, push the pointer to the edge of the canvas and the view pans that way. It pans faster the closer the pointer is to the edge, and it stops when you move back, release, or switch to another window. The view also keeps panning if the pointer leaves the canvas at its edge. Turn it off with **Preferences > Common > Mouse and Touchpad > Automatically pan while moving object**, and set the speed with **Auto pan speed** (1 to 10). It is on by default. If your settings already turned it off, it stays off.
- **Flip sides:** Press `F` (**Change Side / Flip**) to move the selection to the opposite side of the board.
- **Constrain angles:** Turn on **Preferences > PCB Editor > Editing Options > Constrain actions to H, V, 45 degrees** to constrain moves. While drawing, press `Shift+Space` to cycle the line mode.

### Edit a footprint, pad, track or via

Double-click a printed footprint value to edit it on the board. To edit several, select unlocked footprints and choose **Edit values**. The panel shows the order. Use `Tab` to save and advance or `Shift+Tab` to go back. `Esc` cancels the current field. Changes you already saved stay on the board. The schematic keeps its own values.

Press `E` or double-click. The **Properties** panel opens with the common value ready to type: width for a track, diameter for a via, size for a pad, position for a footprint. `Enter` saves, `Tab` moves on. Press `E` again, or choose **Properties** in the right-click menu, for the full window.

### Find similar

Select one part, track, via, pad or text, then press `Ctrl+Shift+I` (`Shift+Cmd+I` on macOS) or right-click and choose **Find similar…**. The **Properties** panel lists what the others can share: value, footprint, side, width, size, layer, net or net class. Switch conditions on or off and watch the count. All switched-on conditions must hold. **Select** selects them all. Change a property in the panel and every selected item changes in one undo step. A property whose values differ shows as mixed and stays as it is unless you type a new value.

## Route

Choose **Route** in the tool strip, or press `X` for a single track or `6` for a differential pair. Click a pad or track end to start, click to place corners, and press `End` to finish. Kelvin runs KiCad's push-and-shove router.

While you route, a readout beside the track shows the segment length, total net length, width, and an estimated impedance with the stack-up it assumes (for example, **Microstrip over bottom_layer**). The sidebar displays the current route's layer, width, corner mode, and router mode.

Track widths and via sizes come from each net's net class and the pre-defined sizes in **File > Board Setup...**. Run **Differential Pair Dimensions...** to set a differential pair's width, gap, and via gap.

| Action while routing | Key or command |
| --- | --- |
| Place a via and switch layers | `V` |
| Place a blind or buried via, or a microvia | `Alt+Shift+V`, `Ctrl+V` |
| Pick the via layer from a list | `Shift+,` |
| Remove the last segment | `Backspace` |
| Finish the route | `End` |
| Attempt to finish the route to the target | `F` (**Attempt Finish**) |
| Continue from the other end of a track | `Ctrl+E` |
| Switch the bend direction | `/` |
| Set corner style (45 degrees, 90 degrees, arcs) | `Ctrl+W`, `Ctrl+Alt+W`, `Ctrl+Shift+W`, `Alt+W` (`Ctrl+/` cycles them) |
| Pick the next or previous track width | `W`, `Shift+W` |
| Increase or decrease the via size | `'` and `\` |
| Enter a custom track and via size | `Q` |
| Cycle the router mode (shove, hug and push, walkaround, highlight collisions) | `Shift+R` |
| Open the router settings | **Interactive Router Settings...** (`Ctrl+Shift+,`) |

By default a track leaves and enters a pad straight along one of the pad's axes, for one track width past the pad edge, before it bends. For a pad that is turned by an angle that is not a multiple of 45 degrees, the bend after that stub can be shallower than 45 degrees. To turn this off, clear **Leave and enter pads straight** in **Interactive Router Settings...** (`Ctrl+Shift+,`), or run **Straight pad exits** to switch it. The routing readout shows **Straight pad exits** or **Free pad exits**. The setting belongs to the router session: Kelvin writes it to no board, project or settings file, and the command line router and agents start with it on.

You can also switch router modes directly with **Router Shove Mode**, **Router Hug and Push Mode**, **Router Walkaround Mode**, and **Router Highlight Mode**.

**Hug and push** tries a short detour around an obstacle before pushing movable copper aside. Move back and the pushed tracks can return to their original positions. During a drag, pause to let Kelvin finish checking a tight spot. It also checks the route before you drop it.

**Preview delay** estimates the travel time through the proposed copper in picoseconds. It uses the stack-up shown beside the impedance estimate and the mean length for a pair. It excludes vias and package delays. If Kelvin cannot identify a reference plane, it omits the estimate.

To route a selected connection directly, press `Shift+X` (**Route Selected**), or press `Shift+E` to route it from the other end. To adjust an existing track, select it and press `D` (**Drag 45 Degree Mode**) or `G` (**Drag Free Angle**). To remove copper from a selected track, press `Backspace` (**Unroute Segment**) or `Shift+Delete` (**Delete Full Track**).

### Route several traces at once

Select pads, or the loose ends of tracks, on two or more nets and press `X`. The traces leave together as one ribbon of 2 to 64 traces, in an order in which none of them cross, and follow the pointer with the spacing your rules ask for.

- **Draw the path:** Each click fixes a point of the path. `Backspace` takes the last point back.
- **Change layer:** Press `V`. Every trace gets its via in a staggered bank, and the click that places the bank carries the ribbon on to the other layer.
- **Finish:** While you hold still, Kelvin draws the rest of the way as a dashed path. Press `F` to lay exactly what is shown, or bring the ribbon to its pads and click.

A ribbon is laid as a whole or not at all, and one undo removes it. When it cannot reach its pads, the readout says why: there is no room, the pads are on another layer, or they are in another order and traces would cross. In shove mode the ribbon pushes other tracks aside once you hold still.

The dashed path also appears for a single track, and `F` takes it there too. Scripts and agents route a ribbon with the command `board.route_ribbon`.

### Drag parts and pairs with their tracks

- **A part:** Select a footprint and press `D`. Its tracks follow, and tracks and vias in the way move aside. Hold `Alt` to push other parts aside as well. Locked items stay where they are.
- **A differential pair:** Press `D` on one of its tracks. Both tracks move together and keep their gap. To drag only one of them, press `G`.

If there is no room, the drag stops at the last position that keeps your rules. Kelvin also checks the copper when you hold still and before you drop it. If the drag would have broken a clearance or opened a connection, it goes back to the last clean position.

### Tune length

Run **Route > Tune Length of a Single Track** (`7`), **Tune Length of a Differential Pair** (`8`), or **Tune Skew of a Differential Pair** (`9`) to add meanders to a track. Press `1` and `2` to increase and decrease meander spacing, and `3` and `4` to increase and decrease amplitude. Run **Length Tuning Settings** (`Ctrl+L`) to open the tuner settings.

### Trace ends, corners and taper

Select a track and run **Route > Trace Shape** (also in the right-click menu and in the **Route** list of the tool strip). The panel shows the new copper on the board before you run it.

| Option | Choices |
| --- | --- |
| **Ends** | **Round**; **Square**, half a width past the end point; **Truncate**, cut flat at the end point |
| **Corners** | **Rounded**, **Square**, **Mitered** with the part of the corner that is cut away in percent, **Adaptive miter**, **Curve** with a bend radius |
| **Taper** | The width at one end, over the whole trace or over a length from that end |

**Adaptive miter** works the cut out for each corner from the trace width, the height of the dielectric below it and the angle of the bend. It takes the height from the layer stack unless you type one.

With **Whole trace** on, the selection grows to the next pad, via, branch or change of width. Every trace also ends there, so a corner that sits on a pad, a via or a branch keeps its shape. If the new shape would come off a via, pad, track or polygon that joins the trace, Kelvin says where and changes nothing.

KiCad tracks always end round. So **Curve** with round ends and no taper stays a track with arcs, and every other shape becomes a copper polygon on the same net and layer. To choose another shape later, undo and run it again: a polygon cannot be turned back into tracks.

### Optimize tracks

Run **Optimize tracks** from the command palette to shorten and straighten routed copper. The router's optimizer merges segments, joins colinear and obtuse corners, and cleans up pad entries and fanouts, wherever the result is shorter or has fewer corners and collides with nothing. The form asks for:

- **items** or **nets**: the tracks to optimize, or the nets whose tracks to optimize. Give one of them, not both. With neither, every track of the board is a target.
- **effort**: `low` merges segments and colinear corners. `medium` adds obtuse corners, pad entries and fanouts. `full` repeats `medium` until nothing improves.
- **remove_loops**: also remove other lines of the same net that join the same two points as an optimized line.

Differential pair lines, lines with arcs and locked tracks stay as they are. One undo step reverts the whole run. When nothing improves, Kelvin says that nothing changed. An agent runs the same command through the edit tools and its change goes through review like any other edit. The command line version is `kelvin pcb optimize-tracks` in [Command line](command-line.md#edit-a-board-from-the-shell).

### Autoroute

Run **Attempt Finish Selected (Autoroute)** (`Shift+F`) to open the **Autoroute** tab in the bottom panel. It routes the whole board, the selected items, or a list of nets in the background. You can stop a run while it is working, inspect routed and failed connections, choose which nets to keep, and press **Keep** (`Ctrl+Enter`) or **Discard** (`Ctrl+Backspace`). One undo removes everything the run added. Existing tracks and vias stay in place unless you allow Kelvin to move them.

When you route the whole board, Kelvin plans every net together and lets nets trade places until none of them overlap. It plans the way out of BGA and QFN chips and keeps differential pairs side by side. Every route passes Kelvin's design rules before you see it.

Very dense boards can still leave connections open, and boards with thousands of connections can run into the time limit. Kelvin uses through vias only. Check the report, refill zones, and run DRC before fabrication. See the [router guide](https://github.com/hridaya423/kelvin/blob/main/docs/release/0.2.4-router.md) for the full checks and limits.

## Zones

- To draw a filled zone, choose **Zone** in the tool strip or press `Alt+Z`.
- To draw a rule area, run **Draw Rule Areas** (`Ctrl+Shift+K`) or pick the second command under **Zone** in the tool strip.
- To cut a hole in a zone, run **Add a Zone Cutout** (`Shift+C`).
- To manage all zones on the board, open **Tools > Zone Manager...**.
- Press `B` (**Fill All Zones**) to fill every zone, and `Ctrl+B` (**Unfill All Zones**) to unfill them. Filling runs in the background, shows progress, and can be cancelled.

For bulk copper cleanup, use **Tools > Cleanup Tracks & Vias...**, **Tools > Remove Unused Pads...**, and **Edit Teardrops...**.

## Layers

Open the **Layers** tab of the appearance panel (`Alt+L`) in the left sidebar to control each layer's visibility, opacity, and color. Click a layer to make it active.

| Display or layer action | Key |
| --- | --- |
| Switch to the next or previous layer | `+`, `-` |
| Switch to the front or back copper layer | `Page Up` (`F.Cu`), `Page Down` (`B.Cu`) |
| Switch layers and place a via while routing | `V` |
| Raise or lower the opacity of the layer | `Shift+]`, `Shift+[` |
| Cycle inactive layer display (normal, dimmed, hidden) | `H` (**Inactive Layer View Mode**) |
| Sketch tracks as outlines | `K` |
| Switch to a layer preset | `Ctrl+Tab` |
| Switch to a viewport | `Shift+Tab` |
| Highlight a net under the cursor | `` ` `` (backquote) over a track or pad (``Shift+` `` clears it) |

**Layer Presets** and **Viewports** at the bottom of the sidebar store reusable layer visibility sets and camera views. The **Objects** tab shows and hides item types such as tracks, vias, pads, zones, and the ratsnest. The **Nets** tab lists every net and sets net colors.

## Inspect

- **Design rule checks:** Run **Run DRC** in the **Checks** panel. See [Checks](checks.md).
- **Clearances, constraints, and counts:** Open **Inspect > Clearance Resolution** to see why two items have a given clearance, **Inspect > Constraints Resolution** to see which constraints apply to an item, and **Inspect > Show Board Statistics** to count board items. Edit custom rules in **Tools > DRC Rule Editor**.
- **Footprints and libraries:** Run **Inspect > Compare Footprint with Library** to check a placed footprint against its library, or **Tools > Update Footprints from Library...** to refresh footprints. Press `Ctrl+E` (**Open in Footprint Editor**) to open the selected footprint in the footprint editor.
- **Ratsnest:** The ratsnest shows unrouted connections as thin lines. Control it with **Show Ratsnest**, **Curved Ratsnest Lines**, and **Local Ratsnest** (for one footprint). Run **Hide Net in Ratsnest** and **Show Net in Ratsnest** to hide or restore one net's lines.

## Signal type

Fast signals need a track width that fits your board. Select a track or pad of the net (one net of a pair is enough), then press **Set** next to **Signal type** in the side panel. Pick USB 2.0, USB 3, HDMI, Ethernet, PCIe, a 50 ohm antenna, or **Other** and type the ohms. Kelvin shows the width (and gap for a pair) for each layer of your board's layer stack. **Set Rule** makes it the rule of the net class in one undo step; routing then uses it. If the board has no layer stack, Kelvin says which thickness it assumes and lets you pick a board maker's stack.

The **Signal** tab of [Checks](checks.md#signal-checks) lists tracks that differ from the rule.

## Crosstalk between two traces

Select a trace that switches, `Shift`-click a quiet one, and press **Estimate Crosstalk** in the inspector. Kelvin finds where the two run side by side, marks those stretches on the board, and estimates the noise that arrives at the quiet trace's input. **Swap** estimates the other direction.

- **Your circuit:** The voltage step, rise time, drivers and input capacitance start as guesses. Type the values from your datasheets and the estimate follows. A slower edge or a wider gap lowers the noise.
- **SPICE model:** **Save SPICE Model...** writes the coupled traces as a subcircuit for ngspice. `A1` and `A2` are the ends of the switching trace, `B1` and `B2` the ends of the quiet one, and `REF` is the plane.
- **What it covers:** Straight tracks on the top or bottom layer over one poured plane. Vias, arcs, inner layers and stretches with other copper between the traces are left out, and the inspector says how much. Solder mask and pours beside the traces are left out too.

An agent or script asks for the same numbers with `kelvin.query("board.crosstalk", {aggressor: "CLK", victim: "ADC_IN"})`.

## X-ray: voltage loss, current and heat

Run **X-ray** from the command palette on a routed board to see how much voltage each part loses on its way from the supply, where the copper is crowded, and where the board gets warm. `Esc` closes it.

- **Where the power comes in:** Kelvin reads the supply from the design. When it cannot tell, it asks you to pick the connector or pin.
- **Currents:** Without them, X-ray shows each path for a current it assumes and says so. Select a part and enter what it draws from its datasheet to get its real loss. The answers are kept in `.kelvin/xray.json` in the project.
- **Results:** Parts are listed worst first. Select one to colour its path on the board, in 2D or 3D, and to find the track that loses the most.
- **Bursts:** Once a part has a current, you can add its peak current. X-ray then also shows the loss with every peak at the same instant. It counts copper resistance only, without capacitors or inductance.
- **Heat:** Once X-ray knows at least one current, switch the picture from **Voltage** to **Heat**. Pick a part in the heat list to give the heat it makes in watts, or the thermal resistance of its heatsink in K/W. Set the air speed for a fan; 0 is still air. The temperature is that of the board copper in a 25 °C room, not of the chip inside. With a fan or heatsink it may be off by about a third.
- **Return paths:** **Show return paths** lists where a signal crosses a gap or split in the ground or power copper beside it, or changes layer without a ground via nearby. Click one to see it. This comes from the shape of the copper alone, so an empty list is not an EMC pass. Current loops are not measured.
- **Make these tracks wider:** Kelvin widens the tracks where most is lost, as far as the design rules allow. **Undo** takes it back.

Fill zones first (`B`), because X-ray calculates only copper that is on the board. All heat, peak and return path results are estimates: they show where to look, and do not replace a measurement or an EMC test. From a shell, use `kelvin pcb xray BOARD.kicad_pcb`.
