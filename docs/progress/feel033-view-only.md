# View only

The lock belongs to the open design. It follows a reload of the same project, board and top-level sheets. Another project opens with its own state. Restarts default to editing.

## How to use it

Choose the lock beside the file name or find View only in command search. Choose Edit to go back. Existing changes stay in the undo history. Finish or cancel a live edit first. A refused edit never runs after unlocking.

Select a part to read its details. Press a value to copy the text and its unit. Show in schematic and Show on board select the matching part and frame it. The short menu and canvas strip keep inspection actions available. The lock leaves the agent’s access level alone. A proposal can still be reviewed or rejected.

## Scope

The engine guards batches, drafts, history, routes, saves, file effects and version control. Board searches and loading a footprint remain available. The app also checks direct writers, plugin launches, assembly marks, project files, jobsets, library tables, X-ray answers, connected sessions and accepting proposals. It waits for writers before offering protection.

Local history and recovery copies follow the user's backup settings. They can create separate files in the project folder. Exports still write the chosen output. The lock cannot stop another program writing directly to disk. Agent work on a private copy stays separate from applying that work to the open design.

## Evidence

The Linux worker passed all six core save tests. The existing save test failed when the batch guard was removed. The first isolated branch had 39 app tests pass and one menu reachability failure on Find test points, also present at b670284999. The integration results are tracked in [Editor workflow](feel033.md).

The Windows runs used disposable pic_programmer copies, native headless rendering, pointer events, keyboard input, accessibility trees, project file hashes and modification times.

- In pc-lock3/search the lock blocked Find. In pc-lock4/search and sch-search the first hit was R2. The 65 scenes in pc-lock4 include C1 and J1 in both editors, the two short menus, copying X, measuring, Ctrl+S, Move, Delete, Paste, Undo, active drafts, the agent decision and 740 to 960 point windows. Editing followed by Save changed the board in the unlocked control. The protected save left it alone. Opening a project can independently create its local history.
- In pc-lock5-before assigning a supply voltage wrote .kelvin/xray.json while locked with Enter, Use and a draft entered before locking. The same three inputs in pc-lock5 left that file absent. The unlocked control still saved. The 17 captures also include the two search results and both directions of cross-probing. All 11 source checks passed.
- Keyboard focus, the selection and the numbers were read back from the running build. A headless run cannot prove delivery to another application’s clipboard. Live desktop dialogs, external file changes and every interleaving of workers and tabs still need separate checks.
