# 024-git-appimage (done, not pushed)

## A. Pull first
- `Repo::replaceable` / `Repo::push(replace)` in `crates/engine/src/vcs/remote.rs`; `vcs.push` takes `replace`, not `force`.
- Scenes `vcs-pull-first`, `vcs-force-push`; both pictures judged.
- Box: `cargo te vcs` 126 passed, app vcs 2 passed, `cargo xtask vcs` 21/21.

## B. AppImage
- `xtask/src/package/appimage.rs`, `assets/linux/`, updater message and agent registration in `crates/engine/src/update/`.
- Release build in ubuntu:22.04: 140,339,704 bytes, newest symbol GLIBC_2.35.
- Ran in clean ubuntu:22.04 and debian:12: version, gerber and PDF export, mcp with stock libraries and ngspice, `update` exit 3, window snapshot (with xvfb, Mesa and xkbcommon installed; FUSE mount with fusermount3, no libfuse2).
- `cargo te update` 134 passed, launcher 27 passed, app update 22 passed. A wrong pinned hash fails the package step.
- Source checks: all 0 except theme-check, 1 in `viewer3d/studio.rs`, untouched here.

## Not verified
- A real Linux desktop: double click, menu entry, icon, file associations, Wayland, a real GPU, the update card.
- `tools/release/linux.sh` with the new lines (runs on the PC).
- `cargo check` on macOS and Windows.

## For the orchestrator
- For 0.2.4's release documents: add the AppImage to `PACKAGES` in `xtask/src/readme_claims.rs` if `SHA256SUMS` shall list it.
- `ai_switch.rs` looks up agent registrations by the raw program path, not `stable_cli`, so switching AI off may not offer to remove them in an installed package or an AppImage (seen in the code, not run).
