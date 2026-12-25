# 024-docs: manual, release notes, What's new for 0.2.4

State: done, not pushed.

## Done
- Manual pages in `docs/manual/`, `docs/ax/mcp.md`; site copy generated with `node scripts/manual.mjs`.
- `3d.md` was missing from `PAGES` and `searchCopy` in `site/scripts/manual.mjs`, so the generator threw on the README link. Added.
- `docs/release/0.2.4-notes.md`, `docs/release/whats-new/0.2.4.toml`, one line in `RELEASES` (`crates/app/src/shell/whats_new/mod.rs`).

## Checks
- `npm test` in `site/`: 6 passed. `node scripts/compare.mjs && vite build`: built.
- Box: `cargo test -p kelvin-app whats_new`: 2 passed. `cargo xtask comments`: 0 forbidden.
- Box: `kelvin do` preview of parts, value, variants, diff("opened"), measure on a copy of pic_programmer.

## For the orchestrator at release
- Fill download sizes and SHA-256 in the notes (marked TODO); check the four links.
- `TODO router` and `TODO schematic layout` comments in the notes, `board.md` and `schematic.md`.
- Add the AppImage to `PACKAGES` in `xtask/src/readme_claims.rs`.

## Decisions
- AppImage file name in user text follows the code: `Kelvin-linux-x86_64.AppImage`.
- No token-saving claim in the notes: the number comes from an internal benchmark.
- Speed numbers only where a progress file has both sides, with the demo board named.
