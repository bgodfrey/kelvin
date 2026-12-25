# 024-speed-app

State on 2026-12-24: done. Branch `024-speed-app`, box kelvin-c-4 (Linux, software rendering), `--profile perf`, headless 1440x900. Baseline: `d17c5eb54e`.

## Kept

1. Menu conditions look up the selected board items once per selection and board (`shell/palette/menu/picked.rs`).
2. X-ray: one symbolic factorisation per matrix pattern (kept across the thermal rounds); mesh seeds skip copper rings whose box cannot hold them.
3. Selection of a box or of everything no longer scans every pad and every picked item once per picked item.

## Numbers (old -> new, median of 5 alternating runs)

Frame-thread CPU p95 in ms. coldfire is the held-out board.

| Job | jetson | vme-wren | video | interf_u | coldfire (held out) |
|---|---|---|---|---|---|
| pan | 306 -> 5.1 | 117 -> 6.2 | 7.7 -> 4.4 | 3.1 -> 3.0 | 5.8 -> 4.2 |
| click | 291 -> 4.3 | 128 -> 4.5 | 7.2 -> 3.4 | 4.1 -> 3.2 | 4.3 -> 3.1 |
| hover | 288 -> 8.9 | 193 -> 6.4 | 5.9 -> 2.8 | 2.7 -> 2.6 | 4.5 -> 3.5 |
| drag | 836 -> 6.7 | 616 -> 9.2 | 20 -> 5.0 | 5.7 -> 4.6 | 11.5 -> 5.0 |
| after select all | 1035 -> 16 | 699 -> 20 | 29 -> 5.5 | 7.2 -> 3.7 | 12.4 -> 3.8 |
| launch, useful frame | 2370 -> 1821 | 2318 -> 2088 | 733 -> 704 | n/a | 665 -> 703 (21 runs: 679 -> 678) |

`kelvin pcb xray --json`:

| | jetson | vme-wren | video | interf_u | coldfire |
|---|---|---|---|---|---|
| wall s | 13.34 -> 11.38 | 20.97 -> 16.89 | 3.77 -> 3.26 | 0.89 -> 0.85 | 1.95 -> 1.81 |
| CPU s | 16.38 -> 13.82 | 24.65 -> 19.99 | 4.48 -> 3.64 | 0.92 -> 0.85 | 2.12 -> 1.95 |
| peak MB | 2400 -> 2405 | 3232 -> 3449 | 691 -> 734 | 321 -> 326 | 605 -> 613 |

App peak memory is 6 to 9 MB higher on every job; cause not found.

The menu refresh that made drag, pan, hover, click and launch slow runs every 0.25 s in the macOS app and in headless runs. On Windows and Linux the real app returns early there, so those users get the menu gain only where the same conditions serve context menus and the palette. The select-all scans and the X-ray change apply to all platforms.

## Same results

- 1388 scenes, old against new binary: no difference beyond scenes that differ between runs of one binary. Three print-board scenes show only the temporary folder name, which holds the process id.
- X-ray JSON with `--mesh` on the five boards: identical except four `.seconds.*` timing fields.
- `cargo check --workspace --all-targets`; `cargo xtask comments file-size dup-fn dead-pub swallow test-bar words`; kelvin-app tests matching select, cell, menu, lock, mirror, xray; engine `xray::` tests. All pass. No test covers the area-selection change in `shell/tools/board/areas.rs`.

## Measured and left

- Zoom, keys, place: p95 2 to 8 ms. Idle: no frame animates, also with X-ray open.
- Routing: jetson route tool p95 101 ms, max 346 ms. The time is the router's walkaround (`Router::move_to`): for 024-speed-route.
- X-ray open adds 0.8 to 2 GB of RSS on Linux, but the heap peak is 705 MB; the rest is the software GPU and allocator. Needs a Windows measurement.
- Checks row labels cost O(footprints x pads) per row (`shell/checks/list.rs`): too small to matter in the profile.
- Checks panel with many findings: not measured, ERC was still running in the scene.
