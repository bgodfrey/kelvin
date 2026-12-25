# 023-speed: speed of the shipped binary

Measured on the box `kelvin-perf` (16 cores, Linux, rustc 1.99.1), `kelvin` CLI, 49 jobs on jetson-agx-thor-baseboard, vme-wren, video, pic_programmer. 7 alternating runs per variant, median. Outputs compared file by file between variants; the only differences are dates and the random order of teardrop zones in `vme-wren.kicad_pcb`, which two runs of one binary also show.

## Step 1: compiler settings

| Build | Wall (geomean over jobs) | CPU | Peak memory per job | Binary | Build time |
| --- | --- | --- | --- | --- | --- |
| base (16 codegen units) | | | | 117.9 MB | 333 s |
| thin LTO | -1.6 % | -1.3 % | about equal | 117.3 MB | 316 s |
| fat LTO, 1 codegen unit | -3.5 % / -3.7 % (two rounds) | -3.7 % / -2.5 % | 11 to 15 MB less | 92.8 MB | 1037 s |
| fat + x86-64-v3 (information only) | -3.4 % | -3.8 % | as fat | 94.1 MB | 1043 s |
| fat + PGO | -7.9 % | -7.0 % | 12 to 20 MB less | 83.4 MB | 2227 s (instrumented 1197, training 147, final 883) |

PGO was trained on the other twelve demo boards, not on the four measured ones.

Chosen: `lto = "fat"`, `codegen-units = 1`. PGO is not in the profile: it takes two builds and a training run on every release platform, it needs `llvm-tools` and the demo boards there, and a release that forgets the step ships without it. `profile.perf` keeps 16 codegen units.

Not measured: build time and linker memory on Windows and macOS, and `kelvin-app`. The release scripts build five programs, and each is linked with LTO.

## Step 2: hot code (done)

Before and after are both built with the old release settings (16 codegen units), so the gain is the code alone. 9 alternating runs, wall time, median; CPU where it moved more than wall.

| Job | Board | Before | After |
| --- | --- | --- | --- |
| DRC | vme-wren | 2.33 s (CPU 14.9) | 1.60 s (CPU 9.2), -32 % |
| zone fill + DRC | vme-wren | 7.52 s (CPU 33.9) | 6.80 s (CPU 29.2), -10 % |
| DRC | jetson | 1.13 s | 1.10 s (no from-to rules) |
| zone fill + DRC | jetson | 4.19 s | 3.92 s |
| board re-save | jetson | 0.59 s | 0.47 s, -20 % |
| board re-save | vme-wren | 1.09 s | 0.97 s, -11 % |
| board re-save | video | 0.199 s | 0.191 s |
| board re-save | pic_programmer | 0.035 s | 0.032 s |
| schematic SVG | jetson | 0.49 s | 0.41 s, -17 % |
| schematic SVG | vme-wren | 1.00 s (CPU 2.57) | 0.92 s (CPU 1.60), -9 % |
| schematic SVG | video | 0.170 s | 0.130 s, -24 % |
| schematic SVG | pic_programmer | 0.085 s | 0.042 s, -51 % |
| board SVG | jetson | 0.58 s | 0.48 s, -17 % |
| board SVG | vme-wren | 0.85 s | 0.80 s, -6 % |
| board SVG | video | 0.208 s | 0.181 s, -13 % |

Peak memory did not move. Wall times on the large boards spread by 20 % or more between runs; the CPU times are steadier.

Proof:

- Old against new binary over the corpus, 264 boards (SVG, DRC report, re-save) and 193 schematic projects (SVG): 962 outputs, 0 different. 67 re-saved boards differ in line order; the old binary run against itself differs on exactly the same 67.
- `cargo test -p kelvin-engine --lib -- connectivity:: pcb::units pcb::out plot::`: 61 passed, 0 failed, 4 ignored.
- `cargo xtask roundtrip`: 767 byte-identical, 351 legacy format, 1 rejected as expected, 0 failed.
- Source checks comments, test-bar, dead-pub, file-size, dup-fn, swallow: all pass.
- KiCad oracle gates on the box, without a clean result: `drc-compare` had one difference (`zone_refill_convergence_limit`, one pair of pads in the other order). `pcb-roundtrip` had one (`tiny_tapeout`) and 3 `kicad-cli` exit codes that the gate expects in their Windows form. `board-plot-compare` differs on `tiny_tapeout` silkscreen only. Old and new binary give equal outputs on these boards. The full `fab-export-compare` was stopped: `kicad-cli` hits its 900 s limit on jetson in each variant. `plot-compare` and `connectivity-compare` have no oracle on the box and compared nothing.

## Tried and dropped

- x86-64-v3: no gain over fat LTO, and one binary serves old processors.
- A lock held across the from-to path search, to avoid two threads searching the same pair: it went against the deadlock fix `720ab8c716`, whose tests use the unlocked form. Not needed once the search was cheap.
- Changes to union-find, `Vertex` layout in triangulation (ported code, 9 % of zone fill CPU spread over threads), and the zlib or clipper kernels: not tried. No estimate of a 5 % wall gain.
- The after-edit check (`check_after_edit`, about 1.2 s on jetson and 1.45 s on vme-wren after a footprint move) was profiled. The time is in the DRC providers, zone refill and connectivity, with no single cheap spot. Nothing changed.
- `pcb autoroute` on a stripped `interf_u` takes 466 s and exits 1; on a stripped `video` it passes 10 minutes. Not profiled.
