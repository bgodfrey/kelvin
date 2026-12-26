# 026-prpics: board pictures on pull requests

Done:
- `.github/actions/board-diff/` (composite action + `board_diff.py`), workflow in `docs/manual/command-line.md`.
- No crop footer in `kelvin pcb|sch diff --crops 0` (`crates/render/src/diff/strip.rs`).

Decisions:
- Pictures shown in the comment need a place with a URL. Artifacts and the job summary cannot show them, so they go to an orphan branch `kelvin-board-pictures` through the Git Data API (`contents: write`). Without that permission the comment links to the run's artifact.
- Added and deleted files get the overview only (`--crops 0`).
- A changed sub-sheet is compared through its project's root sheet.
- Linux x86_64 runners only.

Evidence: local repository from KiCad demos plus a fake GitHub API on kelvin-f-5, released 0.2.5 downloaded and checksum-checked; actionlint 1.7.7 on the manual's workflow, 0 errors. Pictures in `~/kelvin-build/026/prpics/`.

Left: a real run on GitHub. The manual names `@v0.2.6`, which exists after that release.
