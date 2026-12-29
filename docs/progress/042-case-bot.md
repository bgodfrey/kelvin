# 042: the Case bot

Branch `042-case-bot`, from main at 0.2.8. Roadmap item: "0.6.0: the case around the board".

## What it does

- `kelvin.case.measure`, `.build` and `.check` in the script API. A bot describes a case as data; the fixed `crates/plugins/src/enclosure/recipe.py` makes the solids with build123d from the pinned text-to-cad bundle. No bot runs its own Python.
- The plain case is finished work: corners in proportion to the board, a 2.2 mm rounded lid edge, a shadow line at the seam, softened rims on openings, Inter SemiBold lettering, hidden screws.
- Free designs use `shell: false`. Pieces are made from hull, loft, path, spin, ball, curve and mirrored shapes, then cut, hollowed and rounded. `place` repeats a piece, `bought` draws a part to buy, `apart` sets how the open view separates.
- `materials` and `process` are set per piece: home print, resin, nylon, CNC, metal print, silicone casting or moulding, in plastic, gloss, clear, frosted, rubber, aluminium, steel, brass or copper finishes. `kelvin.d.ts` has the design rules of each process, and the bot chooses. The reply has a `make` line for ordering each piece. Pairs that cannot be made are refused, such as metal on a home printer.
- Machined pieces get a radius in each upright inside corner, because a cutter cannot leave a sharp one.
- Every build checks itself: sound solids, no overlap, free plugs, the board can be lowered in, no part touches the case. `check` also takes a bought case as STEP, and names what moved on the board since the build.
- `view case` is a path-traced studio photo of the front, the back from below and the open case, with the real finish of each piece. The agent, the reply in the app and the Case tab use the same picture. Without a usable GPU the plain raytracer draws it.
- The first case downloads the tools (about 250 MB, 38 s on the PC).

## Measured on the PC, 2026-12-28

Its GPU was at 98 to 100 % with other work during these runs, so the times are indicative.

| Step | Time |
| --- | --- |
| Plain case, build and check | about 14 s with four builds at once |
| Studio photo, first one on a computer (Windows compiles the shader) | 69 s |
| Studio photo after that | 10 to 15 s |
| A bot, metal case or belt sensor | 6 to 7 minutes |
| A bot, 34-piece RC buggy or 14-piece sculpture | 17 to 19 minutes |

`measure` starts the CAD engine and the shader compile, so both are normally ready when the bot has decided its design.

## Faults found on the way

- On Windows with Claude or Codex installed by npm, no bot could start: Rust refuses to pass such arguments to a `.cmd` file. `programs/run.rs` now starts the program that the wrapper names.
- The case tools could not install on Windows, because the installer had no home folder.
- Bots saw parts without 3D models, because the folder variables of KiCad did not reach them.
- The STEP reader made a curved face flat when a cut left its outline ending on an arc. This gave a false "The board edge hits base" and a dent in the picture. On an inner corner the file swaps the two directions of the surface, which needed its own case.
- The fit check called a point inside the case on the word of one ray. Four rays must now agree.
- The recipe grew past the longest command line that Windows takes. It now goes in through the standard input.
- The `kelvin` command never used the shader cache that the app has, so every picture of an agent on Windows compiled its shaders again. A case photo went from 69 to 13 s. All pictures of the command gain from it.
- Free-form faces of a case got up to 250,000 triangles each. They now get a grid with its own step in each direction: a test car went from 1.77 million to 432,000 triangles, and its models load in 1.5 s, not 18 s.

## Not tested

- Nothing was made physically: snap grip, strength, button feel and radio range need a real sample.
- The recipe has not run on macOS or Linux since the free designs were added.

## Final checks on Windows, 2026-12-28

- Tests of plugins, ax, render, cli and app pass. One plugin test, the slow datasheet download, failed once in the full run and passed alone. The case work does not touch it.
- The 52 tests of the 3D model reader, `cargo checks` (0 of 10 failed), `words` and `agent-text` pass.
- Five boards build a case. One has a real finding: on `stickhub`, C38 sits where the wall must be.
- A case moved 6 mm sideways or 3 mm up is reported, a board fully inside a block or a ball is reported, and a correct case and a block far away give no finding.
- The scene `desk-case` was looked at by eye.

## Review of pull request 203

Greptile found seven faults, all real, all fixed and rebuilt on the PC:

- "Look" on a result that has only files wrote them into the project. It is now offered only when the design changes, and never writes.
- The `outline` shape always failed. It now builds a plate in the shape of the board.
- The fit check saw only the rim of the board. It now uses the whole plate with its drilled holes: a post through the middle is reported, a peg in a mounting hole is not.
- Given heights and parts without a 3D model now count in the fit check, for `build` and `check`. Bare test pads, jumpers and fiducials do not.
- A case of more than 16 pieces can be checked again.
- A file that the user deleted stays deleted (test `a_bot_never_brings_back_a_file...` in `crew/copy/made.rs`; the count of kelvin-ax goes from 119 to 120 for it).
- The 3D view offers the case at once after its files are put in.

"Look" and the refresh of the 3D view were checked by reading and compiling, not by clicking.
