# Command line

This page is the reference for `kelvin`, the command-line program bundled with Kelvin. Use it to run DRC, ERC, diffs, simulations, exports, autorouting, plugins, and AI agent sessions from a terminal or CI without opening the desktop app.

`kelvin` accepts KiCad's `kicad-cli` commands (`fp`, `jobset`, `pcb`, `sch`, `sym`, and `version`) with the same arguments, and adds Kelvin's own commands. Run `kelvin --help` to list all commands, and `kelvin COMMAND --help` for the flags of a single command.

The binary is at `/Applications/Kelvin.app/Contents/MacOS/kelvin` on macOS, `Kelvin\kelvin-cli.exe` inside the Windows folder, and `Kelvin/kelvin-cli` on Linux. With the Linux AppImage, run the file itself with a command: `./Kelvin-linux-x86_64.AppImage version`. On a Linux desktop, `kelvin` without a command opens the app. The installer does not add it to your `PATH`. Run `kelvin version` to print the version, or pass `--format commit` or `--format about` for additional build details.

## Run checks and exports without the app

Every command in this section reads and writes files directly without needing the app open.

| Task | Command |
| --- | --- |
| Run DRC | `kelvin pcb drc -o drc.rpt board.kicad_pcb` |
| Run DRC and fail the build on violations | `kelvin pcb drc --exit-code-violations --severity-all -o drc.rpt board.kicad_pcb` |
| Run DRC with the schematic parity check, as JSON | `kelvin pcb drc --schematic-parity --format json -o drc.json board.kicad_pcb` |
| Run ERC and fail on violations | `kelvin sch erc --exit-code-violations -o erc.rpt schematic.kicad_sch` |
| Update the board from its schematic | `kelvin pcb update board.kicad_pcb` |
| Upgrade a file to the current format | `kelvin pcb upgrade board.kicad_pcb`, `kelvin sch upgrade`, `kelvin sym upgrade`, `kelvin fp upgrade` |
| Run a jobset | `kelvin jobset run -f outputs.kicad_jobset project.kicad_pro` |
| Import a board from another tool | `kelvin pcb import --format altium -o board.kicad_pcb input.PcbDoc` |

- **DRC and ERC options:** Both `kelvin pcb drc` and `kelvin sch erc` accept `--severity-error`, `--severity-warning`, `--severity-exclusions`, `--severity-all`, `--units in|mm|mils`, and `-D KEY=VALUE` (to override a project variable). Pass `--refill-zones` to refill zones before checking, and add `--save-board` to write the refilled board back.
- **Updating a board:** `kelvin pcb update` refuses to save when a row of its report is an error or when Kelvin's checks hold the change back. Pass `--dry-run` to report without saving, or `--force` to save anyway. Other flags: `--relink-footprints`, `--no-replace-footprints`, `--delete-extra-footprints`, `--override-locks`, `--no-update-fields`, `--remove-extra-fields`, and `--transfer-groups`.
- **Importing a board:** `kelvin pcb import --format` accepts `auto`, `pads`, `altium`, `eagle`, `cadstar`, `fabmaster`, `pcad`, and `solidworks`. Pass `--report-format json|text` to write an import report.

### Compare two versions

```text
kelvin pcb diff board.kicad_pcb
kelvin pcb diff main board.kicad_pcb --format markdown
kelvin sch diff v1.0 v1.1 schematic.kicad_sch -o changes.png
```

Pass `FILE` alone to compare `HEAD` with the saved file, `REV FILE` to compare a commit, branch, or tag with the saved file, or `REV1 REV2 FILE` to compare two revisions. Pass `-o OUT.png` to draw the document along with before-and-after crops of each changed area. Set `--format` to `text`, `markdown` (for pull request comments), or `json`. Pass `--exit-code` to exit with `1` when the versions differ.

### Pictures on pull requests

This GitHub Action draws what a pull request changes on boards and schematics and keeps one comment up to date. Save it as `.github/workflows/board-diff.yml`:

```yaml
name: Board pictures
on: pull_request
permissions:
  contents: write
  pull-requests: write
concurrency:
  group: board-pictures-${{ github.event.pull_request.number }}
  cancel-in-progress: true
jobs:
  pictures:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          fetch-depth: 0
          persist-credentials: false
      - uses: hridaya423/kelvin/.github/actions/board-diff@board-diff-v1
```

- `pull-requests: write` posts the comment.
- `contents: write` shows the pictures inside the comment: they go to a branch of their own, `kelvin-board-pictures`, never to your other branches. You can delete that branch at any time; old comments then lose their pictures. With `contents: read`, the comment links to the pictures in the run instead.
- A pull request from a fork gets a read-only token, so the result goes to the job summary and the pictures stay with the run. Do not switch to `pull_request_target` to change that.
- It runs on Linux x86_64 runners, installs a software renderer (`mesa-vulkan-drivers`) if there is none, and downloads the latest Kelvin release, checked against the release's checksum. Set `with: version: 0.2.6` to stay on one release.

### Simulate

```text
kelvin sch sim schematic.kicad_sch --signal 'V(/out)' --brief
kelvin sim netlist filter.cir --signal 'V(out)' --analysis '.ac dec 100 10 1Meg' --brief
```

`kelvin sch sim` runs a schematic's simulation with ngspice. Pass `--command` to replace the analysis, `--tune R1=4.7k` to change a value for the run, `--multi-run R1=1k:10k:4` to sweep a value, `--fourier 'V(/out)' 1k` to add a Fourier analysis, and `--at` or `--cross` to read values at a point or threshold. Pass `--brief` to print min, max, and final values (or peak and half-power points for an AC sweep), or `--json` for one JSON object. Passing `--signal` alone writes the plot as CSV; omitting `--signal` runs each analysis tab in the project's workbook.

`kelvin sim netlist` measures a standalone SPICE file made of `R`, `C`, `L`, `V`, and `I` elements without writing any files. Its `--help` output lists the lines it accepts.

## Fabrication files

Every board command takes the board path as its last argument. See [Fabrication output](fabrication.md) for what each file is for.

| Output | Command |
| --- | --- |
| Gerbers | `kelvin pcb export gerbers -o DIR BOARD` |
| Drill files | `kelvin pcb export drill -o DIR BOARD`, or `kelvin pcb drill` with `--drill-offset X,Y` |
| Placement file | `kelvin pcb export pos` or `kelvin pcb place` |
| Gerber job file | `kelvin pcb jobfile --gerber LAYER=FILE --output FILE BOARD` |
| IPC-2581, ODB++, IPC-D-356 | `kelvin pcb export ipc2581`, `odb`, `ipcd356` |
| Statistics report | `kelvin pcb export stats` |
| PDF, SVG, DXF, PostScript | `kelvin pcb export pdf`, `svg`, `dxf`, `ps` |
| One image of several layers | `kelvin pcb plot --output FILE --layers F.Cu,Edge.Cuts BOARD` |
| 3D | `kelvin pcb export step`, `glb`, `brep`, `xao`, `ply`, `stl`, `stpz`, `u3d`, `3dpdf`, `vrml`, `pcb3d` |
| 3D picture | `kelvin pcb render BOARD`, `kelvin pcb render --studio BOARD` (see [3D view](3d.md)) |
| Board house package | `kelvin pcb fab BOARD --preset jlcpcb\|pcbway\|oshpark` |
| Interactive HTML BOM | `kelvin pcb ibom BOARD` |
| Check a fab folder | `kelvin fab check PROJECT FOLDER` |
| Stack-ups and impedance widths | `kelvin pcb stackup --list` |
| 3D models | `kelvin pcb models BOARD --fetch` |
| Schematic BOM, netlist, PDF, SVG | `kelvin sch export bom`, `netlist`, `pdf`, `svg`, `dxf`, `ps` |
| Symbol or footprint picture | `kelvin render --symbol LIB_ID --snap out.png`, `kelvin render --footprint LIB_ID --snap out.png` |

`kelvin pcb export hpgl` is listed for compatibility only; KiCad 10 no longer supports HPGL for boards.

## Edit a board from the shell

```text
kelvin pcb autoroute board.kicad_pcb --require-complete
kelvin pcb stitch board.kicad_pcb --net GND --along edge --spacing 2
```

- `kelvin pcb autoroute BOARD` routes open connections and saves the board in place, or to `-o FILE`. Pass `--net NAME` (repeatable) to restrict nets, `--layers F.Cu,B.Cu` to put new tracks on those copper layers only, `--dry-run` to write nothing, `--max-seconds N` to limit the whole run (opening, search, checks, zone refill and save), `--retry` to try checked alternatives within that limit, and `--json` to print the full result. When the time limit runs out, the routes that passed the checks are saved, the output lists what is not routed, and the exit code is `2`. With `--require-complete`, it exits with `2` if any connection stays open or time ran out, and writes nothing. Pressing Ctrl-C ends the run and leaves the file untouched.
- `kelvin pcb optimize-tracks BOARD` shortens and straightens routed copper with the router's optimizer. Pass `--net NAME` (repeatable) or `--track UUID` (repeatable) to choose the tracks. With neither, every track is a target, and you cannot give both. `--effort low|medium|full` sets how much it does, `--remove-loops` also removes other lines between the same two points, `-o FILE.kicad_pcb` writes another file, and `--dry-run` only reports. Differential pairs, lines with arcs and locked tracks stay as they are.
- `kelvin pcb stitch BOARD --net NAME` places stitching vias along the board edge, along a zone outline or in a grid over the filled copper of a zone (`--along edge|zone|area`), spaced 2 mm apart by default (`--spacing MM`). Any via that would break a design rule is skipped. `--keep-away NET=MM` (repeatable) keeps the vias at least that far from the copper of a net on every layer, for example from an antenna feed.

These commands exit with `1` without saving if Kelvin's checks hold the change back (new DRC or ERC errors, changed rules, or pads off their nets). Pass `--force` to save anyway.

## Circuit JSON

```text
kelvin circuit-json import design.circuit.json --to board.kicad_pcb
kelvin circuit-json export board.kicad_pcb --to design.circuit.json
```

[Circuit JSON](https://github.com/tscircuit/circuit-json) is the interchange format of tscircuit. KiCad's files stay Kelvin's own format: these commands convert a copy and never write over an existing file.

Only the board is converted, not the schematic. The two formats do not hold the same things, so each run lists what it left out, which fields it did not carry and what it approximated. Pass `--json` for the full list with the ID of each element. Read it before you rely on the result:

- Design rules, net classes, the stack-up and zone settings are not carried. Run DRC with your own rules after an import.
- An export keeps the filled copper of a zone, not its outline and fill rules. Fill the zones first.
- Arc tracks become straight segments. A pad shape that Circuit JSON lacks becomes a polygon, or is listed as not converted.
- Circuit JSON names copper layers up to `inner8`. Items on further layers are left out and listed.

## Update Kelvin

`kelvin update [--check] [--install] [--relaunch] [--launch-arg ARG]...` looks for a newer release on GitHub, downloads it, checks its signature and checksum, and unpacks it next to this install.

- `--check` only looks for a newer release.
- `--install` installs the downloaded version. It opens the next time Kelvin starts.
- `--relaunch` starts the new version after `--install`. `--launch-arg ARG` (repeatable, only with `--relaunch`) passes an argument to it, such as a project to open.

It exits with `0` when Kelvin is up to date or the update is ready or installing, `1` when the update failed, and `3` when Kelvin cannot update this copy by itself. See [Updates](window.md#updates) for what the app does.

## Libraries and parts

- `kelvin parts search KEYWORDS` searches LCSC parts.
- `kelvin parts import C12345` imports a part into the project library `kelvin-parts`. Adjust behavior with `--project DIR`, `--replace`, and `--refresh`.
- `kelvin parts import part.zip` adds the symbol, footprint and 3D model of a part ZIP to the same library. Choose with `--part NAME` and `--footprint NAME`, rename with `--name NEW`, overwrite with `--replace`. In scripts: `kelvin.parts.importZip({file: "part.zip"})`.
- `kelvin parts create-part --spec part.json` builds a part from dimensions.
- `kelvin parts check [LIBRARY.kicad_sym] [FOOTPRINT.kicad_mod]` checks local files and compares pin and pad numbers. It exits with `0` for clean checks, `5` for findings, `3` for unreadable input, and `1` for bad usage.
- `kelvin lib` is a deprecated alias for `kelvin parts`.

`kelvin check parts PROJECT` prints every part and net as the datasheet check reads them, and `kelvin check findings PROJECT` prints what it reported. `kelvin check allow PROJECT` permits datasheet downloads and web search for that project, `kelvin check dismiss PROJECT ID REASON` dismisses a finding, and `kelvin check clear PROJECT` deletes the stored datasheets. See [Checks](checks.md#check-the-design-against-its-datasheets).

### Keep a library of approved parts

A component links a symbol and footprint to a value, manufacturer part numbers and supplier codes. The library lives in a folder of text files. To create a library named Devices and list it for use in any project, run these commands.

```sh
kelvin parts library new ./devices --name Devices --category R:Resistors:Cost
kelvin parts library add ./devices
```

Save the following example as `r10k.json`. The symbol and footprint names refer to the KiCad libraries. Substitute your own supplier code and cost.

```json
{
  "id": "RES-10K",
  "category": "R",
  "value": "10k",
  "description": "10k 1% 0603",
  "symbol": "Device:R",
  "footprint": "Resistor_SMD:R_0603_1608Metric",
  "fields": {"Cost": "0.08"},
  "references": [{
    "manufacturer": "Yageo",
    "mpn": "RC0603FR-0710KL",
    "suppliers": [{"supplier": "Example", "sku": "A-10K"}]
  }]
}
```

```sh
kelvin parts library draft Devices --spec r10k.json
kelvin parts library show Devices RES-10K
kelvin parts library check Devices
kelvin parts library approve Devices RES-10K
```

The `component.place` command accepts an approved component. Set `mpn` to choose an approved alternative. Otherwise Kelvin uses the first reference. The schematic stores the choice in ordinary symbol fields. You can also keep local libraries under `symbols/NAME.kicad_sym` and `footprints/NAME.pretty`. When you place a part that uses them, review the proposed project library table changes. Paths outside the project may be absolute.

To change an approved component, run `kelvin parts library reopen Devices RES-10K`, then `kelvin parts library edit Devices RES-10K --spec fields.json` with a JSON object such as `{"Cost":"0.07"}`. Approve the change after review. Existing projects keep their old fields until you update them.

```sh
kelvin parts library compare board.kicad_pro --json
kelvin parts library bom board.kicad_pro --csv order.csv
kelvin parts library export-kicad Devices ./kicad-export
```

Compare exits with code 5 when it finds differences or unlinked symbols. Review the differences, then use `component.update` with the selected symbol IDs, fields and the reported library revision. If the library changes again, compare it again before updating.

Choose a new file for the BOM. Different manufacturer part numbers receive separate rows. The KiCad export writes a database library and a SQLite file. Open the database library in KiCad with the SQLite3 ODBC driver installed.

## Plugins

```text
kelvin plugin list
kelvin plugin scaffold my-plugin --name "My plugin"
kelvin plugin test fab-bundle --board board.kicad_pcb --png before-after.png
kelvin plugin run via-stitch --board board.kicad_pcb --param net=GND --param spacing_mm=2
```

`kelvin plugin test` runs a plugin on a copy of the board, reports errors and DRC changes, draws a before-and-after image, and exits with `3` if the change adds DRC or ERC errors. `kelvin plugin run` saves only after design checks pass. Run `trust DIR` to allow a project's plugin to run, `untrust DIR` to revoke it, and `kelvin plugin api` to print the scripting API.

## Agents

| Command | What it does |
| --- | --- |
| `kelvin mcp [PROJECT]` | Starts an MCP server over stdio for one project on disk |
| `kelvin mcp --attach [PORT]` | Starts an MCP server connected to the design open in the app |
| `kelvin do PROJECT CODE` | Runs one JavaScript snippet on one project without MCP |
| `kelvin ax` | Prints project state for the project in the current folder |
| `kelvin ax setup --print` | Prints a `SKILL.md` and the MCP registration |
| `kelvin ax setup --install CLIENT` | Writes the MCP registration into an agent's configuration file |
| `kelvin merge BASE OURS THEIRS -o OUT` | Joins two people's changes to a board, schematic, symbol or footprint file. Exits `0` when joined and `1` when both changed the same items; `OUT` then holds your version of those. `--take ours` or `--take theirs` settles them |
| `kelvin merge --install` | Shows how it would make git use this in one repository, and does it with `--yes` |
| `kelvin api serve FILE` | Serves KiCad's IPC API for one project |

`kelvin mcp` accepts `--level read|design|project|all` and `--full-tools`. The stricter of `--level` and the `KELVIN_LEVEL` environment variable wins, and a `.kelvin/agent-level` file in the project can only lower the level. See [An outside agent over MCP](ai.md#an-outside-agent-over-mcp) for setup steps.

`kelvin do PROJECT CODE [--save [--keep-draft]] [--json] [--level LEVEL] [--discard-draft] [--keep-stopped]` runs `CODE` as the body of a JavaScript function with `kelvin.*` available, matching the `do` tool of `kelvin mcp`. Pass `-` as `CODE` to read the script from standard input. Without `--save`, the script runs as a preview and writes nothing. Scripts run for at most 120 seconds. Exit codes are `0` (done), `1` (failed), `2` (bad command line), and `3` (`--save` did not save). Kelvin refuses a save held back by checks, and `kelvin do` cannot accept findings; use `kelvin mcp` for that. When a route stops before it has finished, `--save` writes nothing unless `--keep-stopped` is also given, which saves what the route laid, with the other connections left open; new errors still hold the save. When an earlier session left unsaved work in the project, `kelvin do --save` refuses to write over it. Run it again with `--discard-draft` to drop that work and start from the files on disk, as `open` with `discard: true` does in `kelvin mcp`; the flag needs level `design` or higher and does nothing when there is no draft. To read the draft first, open the project with `kelvin mcp`.

Use `--save --keep-draft` to keep unfinished board or schematic edits if checks block the save. Kelvin still exits with code `3`. Check `draft_kept` in the JSON reply before you quit. When it is true, open the project with `kelvin mcp` and run `do {recover: "load"}` to inspect the edits. Drafts exclude project settings and rule changes. You cannot combine `--keep-draft` with `--discard-draft`.

`kelvin ax` provides the following subcommands, all of which accept `--project PATH` and `--json`:

| Subcommand | What it prints |
| --- | --- |
| `kelvin ax search QUERY` | API calls matching a task, without opening a project |
| `kelvin ax summary` | Board size, layers, counts, unrouted connections, DRC and ERC totals, and sheets |
| `kelvin ax inspect NAME` | Details for one part (`U1`), pad (`U1.3`), net (`GND`), or symbol |
| `kelvin ax find` | Items filtered by kind, field, text, net, or position |
| `kelvin ax query NAME` | Design data, for example `setup --args '{"page":"constraints"}'` |
| `kelvin ax check` | DRC on the board, a box, an area, or named parts, or ERC with `--erc` |
| `kelvin ax review` | Design review of power rails, decoupling, crystals, differential pairs, and thermal reliefs |
| `kelvin ax render` | A PNG of the board or a sheet, written to `--out` |
| `kelvin ax diff [REV[..REV]] [FILE]` | Changes since `HEAD`, or between revisions or files |

`kelvin api serve FILE [--socket PATH]` serves KiCad's IPC API for one project so KiCad-compatible plugins and Python action plugins can connect. Once listening, it prints `KICAD_API_SOCKET=`, `KICAD_API_TOKEN=`, and `KELVIN_API_READY=1`. Save your changes before stopping it.

For long jobs and full tool arguments, see the [MCP reference](https://github.com/hridaya423/kelvin/blob/main/docs/ax/mcp.md) and [long jobs](https://github.com/hridaya423/kelvin/blob/main/docs/ax/long-jobs.md).

### Save a finished crew project

Run `kelvin crew list` to find the crew ID. For a design that Chief started in a private folder, you can save another copy even if the proposal controls are unavailable.

```sh
kelvin crew deliver CREW --to ./projects
kelvin crew deliver CREW --to ./projects --name "Sensor Rev B"
```

Replace `CREW` with the ID. Each command creates a fresh folder, leaving earlier copies intact. Further proposals use the latest copy. The second command also renames the crew’s working project. Use the project name alone, without the extension. The command checks that the crew has finished and that its changes are allowed. A separate assembly cannot be renamed this way.

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | The command finished and found nothing to report |
| `1` | The command failed, was used wrongly, or had its save held back by checks |
| `2` | A bad command line for `kelvin do`, an autoroute that ran out of time, or an incomplete autoroute with `--require-complete` |
| `3` | A project or folder could not be read, `--save` did not save, or `kelvin plugin test` found new DRC or ERC errors |
| `5` | Output was written and problems were found: failed rows in `kelvin pcb fab`, problems in `kelvin fab check`, or findings in `kelvin parts check` |

The exact meaning of `1`, `2`, and `3` depends on the command; check each command's `--help` output. Commands that accept `--exit-code-violations` or `--exit-code` return a nonzero code when they find violations or differences.
