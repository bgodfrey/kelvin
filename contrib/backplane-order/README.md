# Ready to order?

`order_check.py` (one file, only Python's standard library) says in one list whether a board and its order files can go to the fab. It works on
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

## Setting up

Backplane: Settings > MCP servers > Paste:

    {"mcpServers": {"order": {"command": "python3", "args": ["<folder>/order_check.py", "--mcp"], "env": {
      "ORDER_KICAD_CLI": "<Kelvin runtime>/bin/kicad-cli",
      "ORDER_FAB": "<Backplane's home>/fab/profiles/jlcpcb.json"}}}}

Backplane's own KiCad works too, except for `--system` with boards in the newer format.
