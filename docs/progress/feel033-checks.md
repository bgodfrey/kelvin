# feel-033: Checks grouped by repair, project library mapping

Branch `t3/kelvin-0-3-3-checks-grouped-by-repair`, on top of `b670284999`.

## The user's task

An engineer opens a project and sees dozens of warnings that come from a few missing libraries. It happens once for each project moved between machines. The path: pick the library in Checks, read the mapping, apply once, read what the recheck changed.

## Done

- `crates/engine/src/core/library_repair.rs`: the fault of each link (missing, unreadable, disabled) from the design item and the same library tables that ERC and DRC read; the stock-library match; a preview; apply; restore.
- `crates/app/src/shell/checks/library.rs`: one group for each source, fault, severity and library. Every finding stays in its group and keeps its jump. Preview, "Locate library", apply, recheck summary, restore.
- A missing footprint, a disabled library, an excluded finding and every other rule stay in separate groups. Ignored tests are unchanged.
- Selecting a group moves no camera and selects nothing on the canvas.
- Apply writes one row in the project's `fp-lib-table` or `sym-lib-table`. The global table is never written. Apply is refused when the design, the table or the library changed after the preview. Restore puts back the exact earlier bytes (or removes a table that apply made) and is refused after a later edit of the table.

## Integration on 30 December

Missing, unreadable and disabled libraries have separate rows. If all visible findings are library issues, the first issue opens automatically. The editor keeps the camera still. Enter reviews a matching library, Escape returns to the list, and Right or Left shows or hides affected links. The review checks part names against parsed files and shows the old path when replacing a mapping. Applying a change updates the project table only. The user can restore each change in reverse order while the document remains open.

On Windows the first implementation rewrote a table with different line endings, then refused to restore the bytes it had just written. The new code patches the URI token or inserts one row, preserves all other bytes, and verifies the previous contents before writing or restoring. If a second editor changes the table, Restore refuses and leaves the change in place. The panel and engine both enforce View only. A check after a mapping change evaluates zone fills on the checker’s copy. Ordinary DRC still merges fills in an editable board.

## Proof (2026-12-29, Linux worker)

- Throwaway engine test on a copy of `pic_programmer`, not committed: 44 footprint link findings group as Resistor_THT 21, Package_DIP 9, Capacitor_THT 8, MountingHole 6. For Capacitor_THT: the stock match resolved all 3 names, 0 findings of the library left after apply, the stale preview was refused, restore gave back the exact table bytes, restore after a later edit was refused.
- `cargo check -p kelvin-app`: clean.
- `cargo test -p kelvin-app -- checks::`: 14 passed, 0 failed.
- xtask `comments`, `file-size`, `dead-pub`, `dup-fn`, `swallow`, `test-bar` (run on f0bda4b9d9) and `theme-check` (run on a033bb1076): 0 problems.

## Integrated build on Windows 11

The real editor, running headless on Direct3D 12, rendered 39 of 39 cases in `pc-repair5` and 24 of 24 in `pc-repair-live`. The refined list rendered 38 of 38 in `pc-repair6`, build cb885b90d0. All 11 source checks passed. The inputs used keyboard events, pointer clicks and named control presses on private copies of pic_programmer.

- ERC opened on Resistor_THT. Review and Apply resolved 21 of 44 warnings, with 23 remaining and 0 new. Repeating the two presses for Package_DIP, Capacitor_THT and MountingHole cleared all 44. Four Restores recovered the original table byte for byte.
- An existing version 6 table kept its CRLF endings, unrelated row, description, order and hidden flag. Only its URI token changed. Removing a table created during the check restored its initial absence. A missing project symbol table was recreated from the project's own library. That resolved 124 symbol links and left 44 footprint links. Restore removed the new symbol table.
- In the concurrent edit case, a second writer changed the table between Apply and Restore. Kelvin refused Restore and left the second writer’s exact bytes in place. A View only run from the board through Checks, DRC, Review and the disabled Apply left the project directory identical by hash and modification time.
- On the board, DRC with no project footprint table went from 63 warnings to 42 to 33. First, the groups disappeared after recheck because the zone merge borrowed the engine. Now the rows are built before handoff. Board and schematic disk contents matched the originals in all checked cases.
- On this example, running ordinary DRC with automatic refill already marks the editable board Edited. The timed control and the repair runs created 29 local history entries with the same backed-up board hash. A mapping recheck does not hand off a fill. The original editable DRC behavior remains. `checks.json` records the history files independently.

I graded `pc-repair6/{initial,listing,approval,mapped}-{light,dark}-{1440,960}.png` at 1440 × 900 and 960 × 640. The first repair, review and summary are A. The list now shows R1, R2 and R3 in order, with long footprint IDs shortened in the middle and the full name on hover. The 800 × 540 approval went from D in `pc-repair2/mini.png` to A in `pc-repair5/mini.png` and `compact-post.png`. Apply and Cancel stay outside the scrolling text. I also inspected `pc-repair5/{drc-apply,drc-twice,small-replace,small-cancel,no-stock-short,short-review}.png` and `pc-repair-live/{reviewer,review-flow}.png`. The overall 960 px canvas still needs the workspace pass. The native file and folder picker on Locate library and a physical keyboard remain unverified.
