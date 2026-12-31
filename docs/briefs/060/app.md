# Lane app (the PC)

The assembly workspace in `crates/app`: a person opens or makes a product of several boards and works on it.

Read `docs/design-bar.md` in full, load the skill `design-engineering`, then `product-design`, before you design. The owner's bar: a tool that a hardware engineer enjoys, calm and exact, not a form with cards. Light is the default look.

**What a person does**
1. **Start.** From an open board: "Add another board" makes an assembly with this board and the chosen project. Also New assembly and Open for `.kelvin-assembly` in the project manager, recent files, and as an argument of `kelvin-app`. Saved, autosaved and recovered like other work, with undo and redo: moving a board is one step.
2. **Place.** One 3D view with all boards fully populated. Click a board or thing to select it, drag it on the ground plane, a handle for height and for rotation, arrow keys to nudge, exact numbers in the inspector at once editable. Snap to edges, equal gaps, hole on hole and connector to connector, with the measured distance shown on the geometry while you move. Double-click a board to open it in its own tab as the normal editor; what you change there shows in the assembly at once, before saving, through `Loaded.boards`.
3. **Connect.** Select two connectors, or start from one: Kelvin proposes the pin map. Show it as the two real connectors with lines between the pins, coloured by what the line carries, and a table you can edit with the keyboard. Select a net to follow it across boards end to end. Import a known-good map.
4. **Check.** Findings in the Checks panel on the right, as everywhere in Kelvin. Choosing one frames both places in 3D and marks both pins. "Not checked" is its own group with a count and never looks like a pass. Checks run by themselves in the background after a move, off the interface thread, and an old result is marked old.
5. **Hardware and case.** Add a screw, standoff, insert, cable, battery or label, or a STEP file; bring in the case that Kelvin built. Hide or lift the lid. A screw offers to go into the mounting holes of a board.
6. **Revisions.** After a board changed: what changed since it was accepted, by connection and by clearance, with Accept.
7. **Make.** Entries for the parts list, the guide and the box-build package. The guide lane owns what they produce; call its functions, and until they exist leave the entries out.

Where it lives: a new `View` or document kind beside Board and Schematic, whichever fits the present structure with the least special casing. Projects can already be open side by side in tabs: use that. Put it in a new folder `crates/app/src/shell/assembly/`. Two more surfaces: an assembly shown inside a chat reply in agent mode (the agents lane supplies the data and asks you for one function that draws it), and an empty state that shows what to do.

The live scene comes from the fit lane (`assembly::scene`). Until it lands, build the document, inspector, connection view, findings and commands.

Every state in the design bar's list needs a scene for `--scene` (`asm-empty`, `asm-place`, `asm-connect`, `asm-findings`, `asm-changed`, `asm-missing-board`, and so on), in light and dark, 1440x900 and 960x640. Use the wiring lane's `tools/assembly/example`. Look at each, fix, look again, and grade with `docs/screen-grades.md`. Drive the main paths with `--script`, by pointer and by keyboard alone.
