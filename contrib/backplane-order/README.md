# Ready to order?

`order_check.py` (only Python's standard library) says in one list whether a board and its order files can go to the fab. It works on
the command line and as the tool `order_check` for Backplane's agents.

    order_check.py BOARD.kicad_pcb [--files FOLDER|GERBERS.zip] [--mate J3=other.kicad_pcb:J5 ...] [--system FILE.kicad_mbsch]
                   [--boards N] [--stock] [--json]

| Check | What it compares |
|---|---|
| design rules, schematic | KiCad's DRC with the schematic, and ERC, on the saved files. Messages about libraries are left out |
| fab limits | tracks, gaps, holes, rings and the board edge against the fab's own numbers, first what it makes at all, then what costs more |
| order files | each Gerber and drill file, in a zip or not, shape by shape against a fresh export of the board |
| parts list | the same parts, quantities and part numbers as the schematic; parts that are marked as not fitted |
| placement | every part at its place and on its side; equal parts turned alike |
| connectors | each pin against the pin of the mating board: supplies on other supplies or on signals, signals on another pin |
| stock | enough of every part for the boards ordered, and the fab's number stands for the part that is meant. Only with `--stock` |

Messages accepted in KiCad do not count; they are listed with the reason given there. `FAIL` has to be fixed, `LOOK` needs a person's eye, `OPEN` was not checked, `note` and `ok` are for reading. Without `--files` it takes the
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
angles and small shifts of an earlier order for which that was done. Without it, parts that differ from the newest earlier order are named.

Nothing is uploaded or ordered and no account is used. `--open` opens the quote page, and only if nothing failed.

## Setting up

Backplane: Settings > MCP servers > Paste:

    {"mcpServers": {"order": {"command": "python3", "args": ["<folder>/order_check.py", "--mcp"], "env": {
      "ORDER_KICAD_CLI": "<Kelvin runtime>/bin/kicad-cli",
      "ORDER_FAB": "<Backplane's home>/fab/profiles/jlcpcb.json"}}}}

Backplane's own KiCad works too, except for `--system` with boards in the newer format.
