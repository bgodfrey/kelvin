# Ready to order?

`order_check.py` (only Python's standard library) says in one list whether a board and its order files can go to the fab. It works on
the command line and as the tool `order_check` for Backplane's agents.

    order_check.py BOARD.kicad_pcb [--files FOLDER|GERBERS.zip] [--mate J3=other.kicad_pcb:J5 ...] [--system FILE.kicad_mbsch]
                   [--boards N] [--stock] [--json]

| Check | What it compares |
|---|---|
| design rules, schematic | KiCad's DRC with the schematic, and ERC, on the saved files. Messages about libraries are left out |
| fab limits | tracks, gaps, holes, rings and the board edge against the fab's own numbers, first what it makes at all, then what costs more. Checks that the project switches off, and messages accepted there, count here |
| order files | each Gerber and drill file, in a zip or not, shape by shape against a fresh export of the board; which holes are plated; layers that are missing, empty or not the board's. Each zip and the loose files are compared on their own |
| parts list | every list: the same parts, quantities and part numbers as the schematic; parts that are marked as not fitted. A fab number that the schematic does not have is named as not compared |
| placement | every part once, at its place and on its side; equal parts turned alike; measured from the same point as the Gerbers |
| connectors | each pin against the pin of the mating board: supplies on other supplies or on signals, signals on another pin. Supplies whose names do not say the voltage (`VBAT`, `VIN`) are left to a person |
| stock | enough of every part for the boards ordered, and the fab's number stands for the part that is meant. Only with `--stock` |

Messages accepted in KiCad do not count; they are listed with the reason given there. `FAIL` has to be fixed, `LOOK` needs a person's eye, `OPEN` was not checked, `note` and `ok` are for reading.

The first line is `NOT READY` if something failed, `NOT SURE` if nothing failed but something could not be checked, and `READY` only if everything
was checked. Mating boards and stock are checked when asked for and do not count here. The exit code is 0 only for `READY`. Without `--files` it takes the
board's newest set in an `mfg` folder. It writes nothing into the project and orders nothing. `--stock` sends the part numbers of the parts list,
and nothing else, to the parts service.

Backplane's own `design_review` covers much of this. What it leaves out, and this adds: order files in a zip, order files written by another
KiCad (it compares only their outline), drill hits, part numbers and quantities in the parts list that was exported, exact places and angles, and
the boards on the other side of the connectors.

It cannot tell whether the angles in a placement file suit the fab's part drawings, so look at them in the fab's preview. The order of the
layers and the stackup are not compared either.

## Ordering with your own account

`order_files.py` makes everything for one order from JLCPCB, for a person who orders there themselves. Agents have it as the tool
`order_files`, from the same entry as `order_check`.

    order_files.py BOARD.kicad_pcb [--out FOLDER] [--boards N] [--assemble N] [--hand-soldered-too] [--find-parts]
                   [--like EARLIER_FOLDER] [--open] [--json]

It writes a new folder, `mfg/<date>-<board>` unless `--out` names one:

| File | What it is |
|---|---|
| `ORDER.md` | the steps, the settings to choose on the quote form and why, the text for the remarks, the layer stack, parts to choose by hand |
| `CHECK.txt` | what `order_check` says about these files |
| `*-gerbers.zip`, `*-bom.csv`, `*-cpl.csv` | what to upload; the two tables only when boards are assembled |
| `*.png` | pictures of both sides and of every layer |

The files come from `kicad-cli pcb fab --preset jlcpcb` of Kelvin, without filling the zones again, so they are the saved board. Added to that:

- the fab's part number and the maker's in columns of their own. With `--find-parts` the fab's number is looked up. If the schematic names a
  maker, only that maker's part counts; if it does not and several makers use the number, the choice is left to you.
- the kind of HDI board, laser and buried vias, and the published stackup that is the same as the board's, if there is one;
- what the design leaves open (`you decide`), and where board and fab file disagree.

The angles in the placement file come from a table and can be wrong: compare them with the fab's preview. `--like` takes over the part numbers,
angles and small shifts of an earlier order for which that was done:

- the part number only for the same maker's number, or without one for the same value and footprint, and never over a number in the schematic;
- the angle and shift only for parts whose pads are where they were in the earlier Gerbers. The others keep the board's place and are listed.

Without `--like`, parts that differ from the newest earlier order are named.

Nothing is uploaded or ordered and no account is used. `--open` opens the quote page, and only if the check says `READY`.

What Kelvin's own check for the fab finds wrong while it writes the files counts as failed too; silkscreen that is too small is a `LOOK`.

## Tests

`python3 test_order.py` needs no KiCad.

## Setting up

Backplane: Settings > MCP servers > Paste:

    {"mcpServers": {"order": {"command": "python3", "args": ["<folder>/order_check.py", "--mcp"], "env": {
      "ORDER_KICAD_CLI": "<Kelvin runtime>/bin/kicad-cli",
      "ORDER_FAB": "<Backplane's home>/fab/profiles/jlcpcb.json"}}}}

Backplane's own KiCad works too, except for `--system` with boards in the newer format.
