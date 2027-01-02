<p align="center">
  <a href="https://trykelvin.app/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset=".github/assets/banner-dark.svg">
      <img alt="Kelvin" src=".github/assets/banner-light.svg" width="52%">
    </picture>
  </a>
</p>

<h3 align="center">PCB design, reimagined.</h3>

<p align="center">An open-source editor for KiCad 10 projects.<br>Six views, one window. Built in Rust.</p>

<p align="center">
  <a href="https://github.com/hridaya423/kelvin/releases/latest"><img alt="Download the latest beta" src="https://img.shields.io/github/v/release/hridaya423/kelvin?style=flat-square&amp;label=beta&amp;labelColor=252525&amp;color=b05420"></a>
  <a href="LICENSE"><img alt="GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-6b665f?style=flat-square&amp;labelColor=252525"></a>
</p>

<p align="center">
  <strong><a href="#download">Download</a></strong> · <a href="#from-schematic-to-assembly">Tour</a> · <a href="#agents">Agents</a> · <a href="#speed">Benchmarks</a>
</p>

<p align="center">
  Sponsored by<br>
  <a href="https://neon.com"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/neon-dark.svg"><img alt="Neon" src=".github/assets/neon-light.svg" height="52"></picture></a>
</p>

<a href=".github/assets/board-and-3d.png">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset=".github/assets/board-and-3d.png">
    <img src=".github/assets/board-and-3d.webp" width="100%" alt="U3, a 7805 voltage regulator, appears first in the schematic and then on the PCB. The view pulls back to show the layout beside the rotating 3D board.">
  </picture>
</a>

<p align="center"><sub>Follow U3 from schematic to board. <a href="https://raw.githubusercontent.com/hridaya423/kelvin/main/.github/assets/board-and-3d.webp">Replay</a> · <a href="https://trykelvin.app/">Website</a></sub></p>

<a id="install"></a>

## Download

Kelvin [opens and saves KiCad 10 files directly](https://trykelvin.app/kicad/#compatibility). You can also [import boards and schematics from 14 other tools](https://trykelvin.app/manual/from-kicad-and-altium/#import-a-board-or-schematic). [Find your editor or file extension](https://trykelvin.app/compare/) to see what to export and how to check the result.

| Kelvin 0.3.7 beta | Size |
| --- | ---: |
| **[macOS (DMG)](https://github.com/hridaya423/kelvin/releases/download/v0.3.7/Kelvin-macos-arm64.dmg)** · Notarized<br>11+ · Apple silicon | 169.3 MB |
| **[Windows (EXE)](https://github.com/hridaya423/kelvin/releases/download/v0.3.7/Kelvin-windows-x64.exe)** · Unsigned<br>10 or 11 · x64 | 121.8 MB |
| **[Linux (tar.xz)](https://github.com/hridaya423/kelvin/releases/download/v0.3.7/Kelvin-linux-x86_64.tar.xz)** · Unsigned<br>x86_64 · glibc 2.35+ | 127.2 MB |
| **[Linux (AppImage)](https://github.com/hridaya423/kelvin/releases/download/v0.3.7/Kelvin-linux-x86_64.AppImage)** · Unsigned<br>One file · no automatic updates | 174.0 MB |

On Arch Linux, you can also install [`kelvin-bin` from the AUR](https://aur.archlinux.org/packages/kelvin-bin), a community package of the Linux build.

<details>
<summary><strong>First launch on macOS, Windows and Linux</strong></summary>

- **Mac** · Drag Kelvin to Applications. Apple has notarized both the signed app and disk image.
- **Windows** · Extract the files and run `Kelvin.exe`.
- **Linux** · Extract the archive and run `Kelvin/kelvin`, or make the AppImage executable and run it. Simulation works out of the box: the package carries ngspice.

</details>

From 0.2.1 on, Kelvin [updates itself](https://trykelvin.app/manual/window/#updates). If you have 0.2.0, or if 0.2.1 quits when you open it, download 0.3.7 once.

[Release notes](https://github.com/hridaya423/kelvin/releases/tag/v0.3.7) · [Known limits](docs/release/0.3.7-notes.md) · [SHA-256](https://github.com/hridaya423/kelvin/releases/download/v0.3.7/SHA256SUMS)

> [!WARNING]
> Open a **copy** of your project in the beta. Kelvin reads and writes KiCad files, and the two editors can report different violations. [Check the differences](docs/deviations.md) before fabrication.

## From schematic to assembly

Open **Demo projects** and choose **pic_programmer** to follow along. Select the voltage regulator **U3** in the schematic, then switch to **Board**. Kelvin takes you to the same part on the PCB.

### One search for parts, nets and commands

Press **⌘K** on Mac or **Ctrl+K** on Windows and Linux. Search for a part like `R1`, a net or a command. Try `Via Stitching`, `Panelizer` or `Open in Blender`.

<p align="center">
  <a href=".github/assets/circuit.webp"><img width="49%" src=".github/assets/circuit.webp" alt="Schematic showing PC-DATA-OUT passing through U2B to DATA-RB7"></a>
  <a href=".github/assets/search.webp"><img width="49%" src=".github/assets/search.webp" alt="Kelvin finds R1, a 10K resistor, alongside matching parts and nets"></a>
</p>

### Route with the 3D view open

Split the window to keep the assembled board in sight. As you route, read the length and estimated impedance beside the trace. For a group of nets, [run the autorouter](docs/release/0.2.4-router.md) in the background and choose which routes to keep.

<p align="center">
  <a href=".github/assets/routing.png"><img width="49%" src=".github/assets/trace.png" alt="A live routing readout shows trace length, width, total net length and impedance"></a>
  <a href=".github/assets/model.webp"><img width="49%" src=".github/assets/model.webp" alt="The same PIC programmer in 3D with its sockets, LEDs and power connector"></a>
</p>

### From the fab to your workbench

Run **Checks** and [jump to a problem](.github/assets/checks.png) on the design. Inspect the Gerbers before sending them to the fab. At the bench, open **Assembly** to highlight each part on the board and tick it off as you solder.

<p align="center">
  <a href=".github/assets/gerber.webp"><img width="49%" src=".github/assets/gerber.webp" alt="Top copper from the exported PIC programmer Gerber in Kelvin"></a>
  <a href=".github/assets/assemble.webp"><img width="49%" src=".github/assets/assemble.webp" alt="The interactive assembly list highlights U1 and its eight pads on the PCB"></a>
</p>

<details>
<summary><strong>Libraries, simulation and manufacturing</strong></summary>

- Edit symbols and footprints alongside the schematic, board, Gerber and 3D views. Kelvin includes KiCad symbol and footprint libraries and project templates. Install KiCad’s 3D models separately for exact part shapes.
- Route differential pairs, tune lengths, fill zones and run SPICE simulations.
- Import a part by LCSC number, stitch ground vias, panelize a board, prepare a fab bundle or open the board in Blender with the [built-in plugins](crates/plugins/builtin).
- Import designs from Altium, Allegro, CADSTAR, Eagle, EasyEDA, EasyEDA Pro, Fabmaster, gEDA, LTspice, PADS and P-CAD.

The unmodified PIC programmer has zero design rule violations and zero unconnected items. [Check it from the CLI](docs/development.md#run-a-design-rule-check) or [watch the first-run film](.github/assets/intro.webp).

</details>

## Agents

Press **F9** for agent mode and describe a board to **Chief**. It agrees on a plan with you, then bots draw the schematic, lay out the board and check it, and you review the changes before they reach your project. Ask for a case and the **Case** bot designs one around the board. [Read how agent mode works](https://trykelvin.app/manual/ai/#agent-mode).

Work on the open board with Claude Code, Codex, OpenCode or another agent. Press **⌘J** on Mac or **Ctrl+J** on Windows and Linux. In **Review** mode, you approve each proposed change before Kelvin applies it.

![Review panel showing a proposed change to U1’s Do not populate setting from No to Yes, with Reject and Accept controls.](.github/assets/review.png)

<p align="center"><sub>A sample edit marks U1 as “Do not populate” and keeps its footprint on the PCB.</sub></p>

Run Kelvin as a local [MCP server](docs/ax/mcp.md) to let an agent edit a project, run checks and render the result from your terminal.

<details>
<summary><strong>Connect Claude Code, Codex, Cursor, OpenCode or another MCP client</strong></summary>

Find the bundled CLI. The installer leaves your `PATH` unchanged. Check it with `kelvin version`, which prints `0.3.7`.

| Platform | Executable |
| --- | --- |
| macOS | `/Applications/Kelvin.app/Contents/MacOS/kelvin` |
| Windows | `Kelvin\kelvin-cli.exe` |
| Linux | `Kelvin/kelvin-cli` |

For Claude Code on macOS, run this once.

```sh
/Applications/Kelvin.app/Contents/MacOS/kelvin ax setup --install claude-code
```

For Codex, Cursor, Droid or OpenCode, replace `claude-code` with `codex`, `cursor`, `droid` or `opencode`. Under `approval_policy = "never"`, Codex 0.177 blocks MCP tools that are not marked safe; Kelvin 0.2.1 and later mark `open`, `do` and `render` as non-destructive and closed-world. On 0.2.0, or to approve every Kelvin tool, add `default_tools_approval_mode = "approve"` under `[mcp_servers.kelvin]` in `~/.codex/config.toml`. For a client with a JSON configuration, substitute the executable path below.

```json
{
  "mcpServers": {
    "kelvin": { "command": "/full/path/to/kelvin", "args": ["mcp"] }
  }
}
```

The server speaks MCP 2025-06-18 over stdio, one JSON-RPC message per line. Start it in the project folder: `do {path:"."}` opens that project.

Use `kelvin mcp` for project files. Use `kelvin mcp --attach` for the design open in the app on local port 47913. The default tools are `open`, `search`, `do`, and `render`.

For individual commands in file mode, run `kelvin mcp --full-tools`. The full list has 734 tools. The default page size is 32. Pass each `nextCursor` as `cursor` to the next `tools/list` request until the server omits it.

[MCP setup by client](https://trykelvin.app/mcp/) · [Agent commands](docs/ax/mcp.md) · [Routing example](docs/ax/autoroute.md) · [Long jobs](docs/ax/long-jobs.md)

</details>

Claude Sonnet 5.5 completed the [same eight PCB tasks](docs/ax/agent-tokens.md) with both Kelvin and KiCad. With Kelvin 0.2.5 it used **78.4% fewer tokens in total**, took 2m 3s instead of 13m 23s and cost $0.42 instead of $2.12. Two board designs accounted for 81% of the token savings. KiCad used fewer tokens on two tasks. Each tool ran each task once, KiCad on 17 December and Kelvin on 25 December 2026.

## Speed

Both command-line tools found **578 violations** on the Jetson AGX Thor baseboard. These are median check times over three runs after warm-up on Windows.

![Design rule check on the Jetson AGX Thor baseboard. KiCad 10.0.8 took 29.00 seconds and Kelvin took 1.39 seconds.](.github/assets/jetson-drc.svg)

Across 106 command-line jobs on Windows, Kelvin took a median of **10.7% of KiCad’s time** and used a median of **19% of its peak memory**.

<details>
<summary><strong>Six operations and benchmark method</strong></summary>

Kelvin finished faster in 138 of 138 comparable timings on KiCad demo projects. Of those, 106 measured the entire command-line process and 32 measured individual phases.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/speed-dark.svg">
  <img alt="Jetson AGX Thor baseboard. KiCad and Kelvin took 29.00 and 1.39 seconds for DRC, 11.58 and 0.91 seconds for Gerber export, and 53.20 and 4.80 seconds for DRC with zone refill." src=".github/assets/speed-light.svg" width="100%">
</picture>

We compared a Kelvin performance build with KiCad 10.0.8 on Windows using an Intel Core i9-13900K on 17 December 2026. Each time is the median of three runs after warm-up. KiCad ran first in every whole-job pair, so caching may affect the comparison. Board load and zone fill use internal timers. For editor responsiveness, see the separate [canvas measurements](docs/audit/2026-12-16/sweeps/frame_cpu.json).

</details>

[Compare speed and memory](https://trykelvin.app/speed/) · [All timings](docs/speed/scoreboard.md) · [Raw data](docs/speed/scoreboard.json) · [Method and limits](docs/speed/README.md#how-to-interpret-this-run)

[Report a slowdown](https://github.com/hridaya423/kelvin/issues/new?template=performance.yml). Include the operation, hardware and timings. A public demo or a stripped-down example is enough.

## Development

Kelvin ports KiCad 10.0.8 to Rust and uses wgpu for the canvas. The CLI accepts KiCad's `fp`, `jobset`, `pcb`, `sch`, `sym`, and `version` command families, plus `mcp` for agents and `ax` for read-only inspection.

[Contribute](CONTRIBUTING.md) · [Build and test](docs/development.md) · [Architecture](docs/plans/2026-11-16-agent-native-eda.md) · [Sponsor Kelvin](https://github.com/sponsors/hridaya423)

[Report a bug](https://github.com/hridaya423/kelvin/issues/new?template=bug.yml) · [Request a feature](https://github.com/hridaya423/kelvin/issues/new?template=feature.yml)

## License

Kelvin is [free for personal and commercial use](https://trykelvin.app/pricing/) under the [GPL-3.0-or-later](LICENSE). The screenshots show [KiCad’s PIC programmer demo](https://gitlab.com/kicad/code/kicad/-/tree/10.0.8/demos/pic_programmer) under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).

Kelvin is a working name for an independent project. KiCad® is a registered trademark of LF Projects, LLC. Neither KiCad nor LF Projects endorses Kelvin.
