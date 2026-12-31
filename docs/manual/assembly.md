# Several boards in one product

An assembly puts two or more boards together in one 3D view, with the wires, screws and case around them. Kelvin checks the wiring from board to board and shows what does not fit. An assembly is its own file, `<name>.kelvin-assembly`. It never changes your board files, and each board still opens on its own.

## Start an assembly

- On the start screen, choose **New assembly**, name the file, then choose the first board.
- With a board open, choose **Add another board** in the project menu. Kelvin puts the open board and the new one side by side.
- In the command palette, run **New assembly of several boards**.

Keep the assembly near its boards. It stores their paths relative to itself, so you can move the whole folder.

## Place

Drag a board, or type its position and turn on the left. Kelvin shows the gap between boards while you move, and the screws in a board's holes move with it. **Top** and **Isometric** change the view. `Ctrl+Z` undoes a move (`Cmd+Z` on macOS).

## Connect

Choose **Connect**, then pick the two connectors to join. Kelvin pairs their pins by net name, or by pin number if the names don't match. Check each pair, choose **Wires**, **Cable** or **Mate** (two connectors pushed together), and press **Apply**. Press a pin on the right side to step to another one. **Import pin map** reads a CSV file with two pins on each line, for example `main:J1.1,output:J1.1`.

Press a net name to follow it through every board it reaches.

## Hardware

**Hardware** adds screws, standoffs, inserts, cables, a battery or a STEP file. A screw for a mounting hole gets the size that fits the hole, from M1.6 to M5. **Import saved case** brings in the case that the **Case** bot or `kelvin.case.build` made for these boards.

## Checks

The Checks panel runs again after each change. It reports:

- crossed or reversed pins, a supply that meets ground or a different supply, and pins with no wire
- boards, parts, screws, standoffs and the lid that overlap, with the distance to move
- a connector that does not reach its opening in the case
- mounting holes without a fastener
- what changed in a board since you last chose **Accept revision**

A part without a 3D model, or a pin that is not mapped, is listed under **Not checked**. It never counts as a pass. Check those by hand.

## Make

**Make** lists every part of the product with its quantity: bare boards, components, cables, screws and case pieces. Set the number of units, then choose:

- **Assembly guide**: a folder with a PDF, a web page that works offline, the parts list and the wiring table. Each step has a picture of what to add.
- **Box-build package**: one ZIP with the fabrication files of each board, the case files, the guide, the parts and wiring lists, and an order sheet. Kelvin does not send it to anyone.

Read the guide against the real parts before you build. Kelvin can't test how tight a printed case is or whether a cable is long enough once it bends.

## Height limits on one board

A board can have a maximum part height in an area, for example under a lid. Checks then lists each part that is too tall, with its height and the limit. Ask an agent to set it, or run `board.set_height_limit` in a script.

## A case that snaps shut

Ask the **Case** bot for a case that closes with hooks and no lid screws. Kelvin sizes the hooks for FDM printing, printed nylon or moulded plastic, and refuses materials that would break. It can make one case for all boards of an assembly. The hooks are calculated and have not been proven in every plastic, so print one and try it first.

## From the command line and with an agent

```
kelvin assembly check product.kelvin-assembly
kelvin assembly trace product.kelvin-assembly GND
kelvin assembly bom product.kelvin-assembly --units 10
kelvin assembly guide product.kelvin-assembly -o guide
kelvin assembly package product.kelvin-assembly -o product.zip
kelvin assembly picture product.kelvin-assembly -o product.png
```

`check` exits with 0 when all is clear, 1 on an error and 3 when something could not be checked. In agent mode, bots can work on the boards of one assembly at the same time, and the Reviewer checks the wiring and fit between them before you accept the result.
