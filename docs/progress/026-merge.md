# 026-merge: merge two people's work

## Done
- Join engine: `crates/engine/src/vcs/three_way/` (text tree by UUID, untouched items keep their bytes, fills dropped and remade, checks for errors neither side had).
- `vcs.pull` joins design files and takes `take`; clashes change nothing.
- `kelvin merge BASE OURS THEIRS -o OUT`, `kelvin merge --install [--yes]`.
- `kelvin.conflicts` also works on files git left unmerged.
- App: clash view on the compare canvas (`crates/app/src/vcs/clash.rs`), scene `vcs-clash`.

## Decisions
- A list without sublists is one setting, whatever its value says (`layer`, `net`, `descr`); only `property`, `comment`, `alternate` and `class` are told apart by their first word.
- When both sides change how many there are of something matched by position (two outlines of a zone), the parent is one clash.
- A library symbol or 3D model renamed by both sides is kept twice, as two additions.
- Clashes are asked before git writes anything, so cancel needs no restore.
- `pull.rebase=true` keeps the old behaviour (no joining).
- Track, arc and wire geometry is one field; point lists and a symbol's drawing units are taken whole.

## Evidence
- 200 random pairs (`~/kelvin-build/026/merge/prove.py`): 1905 edits, 51/51 clashes reported, KiCad reads 200/200, no edit lost. One video-board pair differs in DRC only by KiCad noise (files equal apart from fills; two runs of one file differ by 72).
- Real git run, older-format board, symbol and footprint library merges.

- 200 random pairs each of a board, schematic, symbol library and footprint (`~/kelvin-build/026/merge/prop.py`, on a box): 800/800 merged files equal the expected tree and report the expected clashes.

## Left
- Windows: git driver not run there.
- Not run: the save-recovery TLA+ models (no save or autosave code changed).
- Picture: `~/kelvin-build/026/merge/clash.png`.
