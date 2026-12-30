# Equal lengths through series resistors

The shipped command already follows a signal through a resistor. On a routed SRAM byte it left one line 2.32 mm short when two neighbours boxed it in. Commit `1f9d7a225e` lets the selected neighbours move if the whole group then meets its target and passes the board checks.

## Scope

The command is still `board.match_lengths`. The change starts from the saved experiment on c-2 and the abandoned branch tip `b7d6686e3d`. It excludes open signals, differential pairs and rule windows from the neighbour search. It checks locks, interior contacts, width and solder mask, rejects stale tracks during recursive moves and retries the original plan intact if a slide fails validation. The command still stages a single edit. No test, allowance or shared router file changed.

## Reproduction on kelvin-c-2

Work in `/var/tmp/bus-t3`. The scripts `make.py` and `tight.py` made a board-level SRAM fixture, with the data pins of a 28-pin AS6C62256, two controller headers, eight 33 ohm resistors, a locked DQ1 segment and an unrelated locked guard. It is a constructed routing test without a schematic or power circuit. The demo and QA scan in `scan` found no complete memory byte with eight series resistors. The loose version already matched 8/8. In `tight`, DQ0 and DQ2 run 0.44 mm either side of the short DQ1 trace.

The input to Kelvin is the KiCad 10 project. `do.js` selects only DQ0 through DQ7 with no target override. For the KiCad 11 RC1 check, `direct` appends eight named chains with the two terminal pad IDs to separate copies and writes a native `net_chain_length` rule for `SRAM_DQ*` at 43.64 to 43.84 mm. The range is the longest original signal, 43.7397 mm rounded to 43.74 mm, plus or minus the command's default 0.1 mm. `audit.py` checks that all board bytes before the closing parenthesis are untouched.

KiCad 11 found seven length errors before tuning and one after the prior `~/finish/bin/corridor` build. DQ1 went from 35 to 41.4155 mm. Both checks found zero unconnected items and 12 warnings for the fixture library missing from the library table.

## Result

KiCad 11 RC1 measured all eight saved signals at 43.7397 mm. The native rule found zero errors and zero unconnected items. A second copy with a deliberately failing 100 mm minimum printed all eight measurements. See `audit.log`, `final-direct/report.json` and `measure/measure.json`. Upgrading separate copies with KiCad 11 first gave the same 7, 1 and 0 errors. KiCad 10.0.8 read the saved board and found zero errors and zero unconnected items before and after. The same 12 library warnings remain throughout.

The real MCP session in `undo.py` saved the edit at revision 1, undid it at 2 and redid it at 3. The edit replaced 10 segments with 486. The comparison in `proof` checked every segment including its ID and every other board record. Undo restored all 25 original segments, with different file order. Redo restored all 501 saved segments. Both locked segments stayed identical. The single-worker CLI run and the default 16-core MCP run produced the same geometry. With both neighbours locked, DQ1 stayed short at 41.415 mm and all 12 locked segments stayed identical. See `proof.log`, `undo.log` and `runall.log`.

The optimized CLI built on Linux and `cargo checks` passed 10/10. No whole-corpus or interactive run. For disk space, the finished scratch directories `~/esc/t9` through `t12` were compressed on c-2 into matching `.tar.zst` archives and compared with the originals before reclaiming space. The prior H1 proof and source archives remain in place.

The fresh connector check in `h1fresh` saved 8/8 at 42.132 mm. H1_6 started at 29.665 mm and the earlier matcher stopped at 37.849 mm. Kelvin reported 41 existing errors, none new, and 666 warnings in `h1.json`. The independent KiCad length proof above is on SRAM.
