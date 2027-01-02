# Build and test Kelvin

Kelvin requires Rust 1.98 or later. Run `rustc --version` to check your compiler. If you use rustup, run `rustup update stable` to update it. Cargo builds into `target/` in the repository. Set `CARGO_TARGET_DIR` to build somewhere else.

## Build from source

Run these commands from the repository root in a POSIX shell.

```sh
cargo build --locked --bin kelvin-app --bin kelvin
```

A source build uses the stock libraries from a KiCad 10 installation. Set `KICAD_STOCK_DATA_HOME` to its `share/kicad` directory. For the following examples, set `PROJECT` to the absolute path of a copy of a `.kicad_pro` file.

```sh
"${CARGO_TARGET_DIR:-target}/debug/kelvin-app" "$PROJECT"
```

## Run a design rule check

The installer leaves your `PATH` unchanged, so call the bundled CLI by its full path. Each release ships KiCad's demo projects.

| Platform | CLI | Demo projects |
| --- | --- | --- |
| macOS | `/Applications/Kelvin.app/Contents/MacOS/kelvin` | `/Applications/Kelvin.app/Contents/SharedSupport/demos` |
| Windows | `Kelvin\bin\kelvin.exe` | `Kelvin\share\kicad\demos` |
| Linux | `Kelvin/bin/kelvin` | `Kelvin/share/kicad/demos` |

The app bundle and the Linux folder run from any location. Copy the PIC programmer demo to a writable folder and run the check there. On macOS:

```sh
KELVIN=/Applications/Kelvin.app/Contents/MacOS/kelvin
cp -R /Applications/Kelvin.app/Contents/SharedSupport/demos/pic_programmer .
cd pic_programmer
"$KELVIN" version
"$KELVIN" pcb drc -o report.txt pic_programmer.kicad_pcb
```

`version` prints `0.2.0`. The check prints the following result for the unmodified demo.

```text
Found 0 violations
Found 0 unconnected items
Saved DRC Report to report.txt
```

Kelvin keeps its settings apart from KiCad's: `~/Library/Preferences/kelvin/10.0` on macOS, `%APPDATA%\kelvin\10.0` on Windows and `~/.config/kelvin/10.0` on Linux. Caches go under `~/Library/Caches`, `%LOCALAPPDATA%` or `~/.cache`.

## Capture a window without opening it

```sh
"${CARGO_TARGET_DIR:-target}/debug/kelvin-app" --scene default --size 1440x900 --scale 2 --at 1 \
  --snap board.png "$PROJECT"
```

Use `--script FILE.json` to replay timed input. Use `--strip` to tile the frames of a transition into one image.

## Tests

Set `KELVIN_REF` to the absolute path of the folder containing `kicad/demos` and `kicad/qa/data`. App tests make private copies of the projects they use. Run `sh scripts/test-refs.sh` to check that the PIC programmer demo is present.

```sh
cargo test -p kelvin-app --bin kelvin-app
cargo test -p kelvin-render --lib
cargo xtask comments
```

For the plotting and undo tests, set `KELVIN_REF` to the folder containing `kicad/demos` and `kicad/qa/data`. Run `cargo test --locked -p kelvin-engine -p kelvin-app --test corpus`. Add `plot_unit` or `undo_redo_save` to select one suite.

On Linux and macOS, Cargo starts each test binary through `tools/in-scratch`. It gives the binary a temporary folder under `/var/tmp` and removes it when that run finishes or handles an interrupt. Set `KELVIN_SCRATCH` to choose another parent directory. A forced kill can leave a `kelvin-test.*` folder. Other runs leave it alone.

The round-trip and oracle checks compare Kelvin’s output with KiCad on its demo and test projects. [AGENTS.md](../AGENTS.md) describes the reference data, environment variables and verification rules.

## Code map

| Path | Responsibility |
| --- | --- |
| [crates/engine](../crates/engine) | KiCad files, design model, geometry, commands and checks |
| [crates/render](../crates/render) | wgpu scenes, camera, pipelines and PNG output |
| [crates/app](../crates/app) | Desktop application, canvas, panels and theme |
| [crates/cli](../crates/cli) | Command line, MCP server and sessions |
| [crates/ax](../crates/ax) | Agent tools, code execution and exports |
| [crates/api](../crates/api) | KiCad IPC and Python integration |
| [crates/plugins](../crates/plugins) | JavaScript plugin host and permissions |
| [xtask](../xtask) | Corpus comparisons, benchmarks and packaging |
| [vendor/rune](../vendor/rune) | Rune user interface library |

See the [architecture](plans/2026-11-16-agent-native-eda.md) and [build notes](building.md).
