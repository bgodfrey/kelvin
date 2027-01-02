# Kelvin manual

Kelvin is a desktop PCB editor for KiCad 10 projects. It opens and saves `.kicad_pro`, `.kicad_sch`, and `.kicad_pcb` files in the same format KiCad 10 writes, and puts the schematic, board, Gerber, 3D, footprint, and symbol editors in one window.

This manual covers both the desktop app and the `kelvin` command-line program for the version in this repository. Use it to start a project, learn the editing workflow, set up an AI agent, or look up a shortcut or flag. Every shortcut, menu name, command, and flag on these pages matches the code in this repository. If something behaves differently, [open an issue](https://github.com/hridaya423/kelvin/issues/new?template=bug.yml).

Using Linux? See [Build and install Kelvin with Flatpak](flatpak.md) for a local build and project folder access.

## Start a project from scratch

A new board follows the same path as in KiCad, inside one window:

1. Start Kelvin and choose **New project** on the start screen (or press `Ctrl+N`) to create a `.kicad_pro` file. See [The window](window.md).
2. Switch to the **Schematic** view. Place symbols (`A`), add power symbols (`P`), connect pins with wires (`W`), number references, and run ERC in the **Checks** panel. See [Schematic editing](schematic.md).
3. Run **Update PCB from Schematic...** (`F8`) to send footprints and nets to the **Board** view. Place the footprints, route tracks (`X`), fill copper zones (`B`), and run DRC. See [Board layout and routing](board.md) and [Checks](checks.md).
4. Export Gerbers, drill files, and assembly files from **File > Fabrication Outputs**, or generate a board-house folder with **Fab Bundle**. See [Fabrication output](fabrication.md).

## Using an AI agent with Kelvin

AI is optional. You can design, check, and export a board without an agent, an account, or an internet connection. Kelvin has no built-in model and no built-in terminal. If you want an agent to help, pick one of three workflows:

- **Inside Kelvin (the agent bar):** Press `Ctrl+J` to open the agent bar at the bottom of the canvas. Kelvin runs an agent already installed on your computer (`claude`, `codex`, `droid`, or `opencode`) against the open design and shows each proposed edit on the canvas for you to accept or reject. See [The agent bar inside Kelvin](ai.md#the-agent-bar-inside-kelvin).
- **From your own terminal or editor (MCP):** Run Claude Code, Codex, Cursor, or another MCP client where you already work. Connect it to project files on disk with `kelvin mcp`, or connect it to the open window with `kelvin mcp --attach` so edits appear in Kelvin for review. See [An outside agent over MCP](ai.md#an-outside-agent-over-mcp).
- **From a shell or CI (headless command line):** Run scripts, checks, diffs, and exports with `kelvin do`, `kelvin ax`, and KiCad-compatible commands without opening the app. See [The headless command line](ai.md#the-headless-command-line) and [Command line](command-line.md).

## Pages

| Page | What it covers |
| --- | --- |
| [The window](window.md) | Projects and tabs, views, split view, the tool strip, panels, the command palette, menus, and view controls |
| [Schematic editing](schematic.md) | Placing symbols, wiring, labels, power, sheets, libraries, annotation, ERC, simulation, and updating the board |
| [Board layout and routing](board.md) | Placing footprints, moving and rotating, routing, vias, length tuning, the autorouter, zones, layers, and board setup |
| [Several boards in one product](assembly.md) | Placing boards together, wiring and fit checks, screws and cases, the parts list, the assembly guide and the box-build package |
| [3D view](3d.md) | Studio, Product and Hero stills, lighting, mask finish and glow |
| [Checks](checks.md) | DRC, ERC, and schematic parity in the Checks panel, markers, exclusions, and reports |
| [Fabrication output](fabrication.md) | Gerbers, drill files, placement, BOM, the fab bundle for JLCPCB, PCBWay, and OSH Park, 3D exports, and the Gerber viewer |
| [Working with AI](ai.md) | The agent bar inside Kelvin, outside agents over MCP, the headless command line, and review, accept, reject, and undo |
| [Coming from KiCad and Altium](from-kicad-and-altium.md) | Where KiCad features live in Kelvin, shortcut differences, importing settings, and Altium terms and keys |
| [Keyboard shortcuts](keyboard-shortcuts.md) | Every default shortcut across all editors, generated from the keymap |
| [Command line](command-line.md) | `kelvin` commands, flags, exit codes, and the MCP server |

## Find it fast

| Task | Where to go |
| --- | --- |
| Rotate a part by 90 degrees | Select it and press `R` (counterclockwise) or `Shift+R` (clockwise). See [Board layout and routing](board.md#move-rotate-and-flip) |
| Rotate by an exact angle | Select the part, press `Ctrl+R` (`Cmd+R` on macOS), type the angle and press `Enter`. See [Board layout and routing](board.md#move-rotate-and-flip) |
| Shorten and straighten tracks | [Board layout and routing](board.md#optimize-tracks) |
| Switch the active layer | [Board layout and routing](board.md#layers) |
| Fill or unfill zones | Press `B` to fill all zones, or `Ctrl+B` to unfill them. See [Zones](board.md#zones) |
| Run design rule checks | [Checks](checks.md#run-a-check) |
| Find an item, net, or command | [The window](window.md#search-and-the-command-palette) |
| Show the schematic and the board side by side | [The window](window.md#split-view) |
| Send schematic changes to the board | [Schematic editing](schematic.md#send-the-schematic-to-the-board) |
| Connect Claude Code, Codex, or Cursor | [Working with AI](ai.md#an-outside-agent-over-mcp) |
| Ask an agent from inside Kelvin | [Working with AI](ai.md#the-agent-bar-inside-kelvin) |
| Review, accept, or undo what an agent did | [Working with AI](ai.md#review-accept-reject-and-undo) |
| Turn AI off | [Working with AI](ai.md#turn-ai-on-or-off) |
| Export Gerbers and drill files | [Fabrication output](fabrication.md#gerbers-and-drill-files) |
| Make one zip for JLCPCB, PCBWay, or OSH Park | [Fabrication output](fabrication.md#the-fab-bundle) |
| Run checks and exports in CI | [Command line](command-line.md#run-checks-and-exports-without-the-app) |
| Use KiCad's shortcuts | [Coming from KiCad and Altium](from-kicad-and-altium.md#use-kicads-shortcuts) |
| See every shortcut | [Keyboard shortcuts](keyboard-shortcuts.md) |
| See what changed in this version | [The window](window.md#whats-new), or **Help > What's new** |
| Update Kelvin, or turn automatic updates off | [The window](window.md#updates) |

## Conventions

- `Ctrl` on Windows and Linux maps to `Cmd` on macOS, and `Alt` maps to `Option`. The [shortcut list](keyboard-shortcuts.md) shows both.
- Menu paths use `>`, for example **File > Fabrication Outputs > Gerbers (.gbr)...**. On macOS, menus appear in the system menu bar. On Windows and Linux, open them from the **Menu** button in the title bar.
- Commands in the command palette appear in bold by their exact name, for example **Fill All Zones**.
