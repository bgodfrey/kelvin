# 024-speed-wide

Box `kelvin-tok2`, Linux 16 cores, `--profile perf`. Scripts on the box: `~/speed/{scan.sh,ab.py,lib.sh,libq.py,drc.py,drcf.py,prep.py}`; binaries `~/speed/kelvin.base` (branch start) and one per change.

## Kept

| Job (vme-wren unless said) | Before | After | Commit |
| --- | --- | --- | --- |
| `kelvin.lib.find` symbols, new process | 1.52 s, 2.0 GB (interf_u 1.27 s) | 0.70 s, 761 MB (interf_u 0.20 s) | a04819f585 |
| `kelvin.drc()` from `kelvin do` | 11.1 s | 3.4 s | 59abc733ed |
| `kelvin do` drc() / preview edit | 4.3 s / 1.32 s | 3.1 s / 0.95 s | 467a96092f |
| 50 `kelvin.connections()` calls in one script | 19.85 s (jetson 12.22 s, video 3.20 s) | 2.97 s (1.91 s, 0.50 s) | 7b2f14a0b1 |

Proof: pin rows and connections identical on four boards before and after edits; 185 library queries identical; full `kelvin.drc()` report byte-identical on six boards; `kelvin do` replies identical.

## Held-out board: kit-dev-coldfire-xilinx_5213 (median of 5, alternating)

Part search 1.15 -> 0.19 s, `kelvin.drc()` 0.28 -> 0.22 s, preview value edit 0.19 -> 0.15 s, 50 connection calls 1.21 -> 0.20 s.

## Baseline, not improved (16 cores, one run)

Open 0.8 s, ERC 0.56 s, netlist 0.60 s, BOM 0.67 s, schematic PDF 0.87 s, board update 1.55 s, IPC-2581 1.29 s, Gerbers 1.07 s, STEP 1.2 s, GLB 1.3 s, 3D render 3.2 s (15 CPU s). Smaller boards are under 0.7 s for all of these but render.

## Open

- mimalloc v2 without THP: branch `024-speed-wide-alloc` (decision: peak memory of jetson open +105 MB).
- Routing lanes: `p.x += 1` on R* of vme-wren takes over a minute in `kelvin do` (reroute in `core/pcb_route*`, rule clearance in `router/pns_kicad_iface` not cached, connectivity rebuilt four times).
- Value edit with `--save` on vme-wren takes 12.5 s (no-op save 0.7 to 1.2 s). `do_tool` runs saved DRC, live DRC, saved ERC, live ERC one after another, and each saved check reopens the project; running saved and live side by side is the candidate, at about twice the check's memory. Not changed: it sits on the save path.
- The STEP change 54.95 to 57.31 s: not reproduced (release build takes 1.2 s here); no source of the figure found.
- Not measured: undo/redo, copy/paste (app only), annotation, warm 3D picture, `kelvin ax render`.
- STEP export of video, pic_programmer and kit-dev fails with "Cannot use VRML models when exporting to non-mesh formats", also at the branch start.
- Deleting 100 capacitors in one patch on vme-wren takes 118 s (autoroute, router lanes). `inspect()` takes about 6 s there, not profiled.

## Second round (last speed round)

Box `kelvin-tok2`, median of 5 alternating for the save, single runs for move and delete. The save base is the merged `024-tokens` head; the move and delete base is this branch's start, because a move fails at the merged head.

| Job (`kelvin do`) | Before | After | Commit |
| --- | --- | --- | --- |
| Value edit with `--save`, vme-wren | 20.09 s | 15.10 s (memory 1.1 -> 1.6 GB) | cdc0148202 |
| Same, jetson / video | 11.04 / 2.30 s | 8.87 / 1.86 s | cdc0148202 |
| Same, held out: kit-dev / interf_u | 1.08 / 0.93 s | 0.97 / 0.81 s | cdc0148202 |
| Delete 100 capacitors, vme-wren | 115 s, stopped at the time limit, 3 opens left untried | 74 s, finishes, 0 to 1 open (router time budget) | 92c2278f81 |
| Dangling-track dry run, vme-wren | 16.3 s | 0.67 s | 92c2278f81 |
| Move one resistor, vme-wren | 91 s, 3.1 GB, 2 opens (failed with "memory limit" at the merged head) | 65 s, 1.6 GB, 2 opens | 09e5080422 |
| Move one resistor, jetson | 17.9 s | 17.0 s | 09e5080422 |

Proof: replies, refusals and written files of a saved edit match on six boards (random UUIDs aside). Track cleanup with every option gives the same report, tracks and vias on 18 corpus boards; three corpus paths fail the same way in both builds. Tests of `kelvin-plugins`, `kelvin-ax`, `kelvin-cli`, engine `ax::` and `cleanup` pass, `cargo check --workspace --all-targets` and the seven xtask source checks are clean. Not checked: DRC findings after a move or delete against the base, and the attached-app path beyond its tests.

Fixed on the way, both from the merge: the simulator worker could not start under mimalloc on Linux (its 1 GiB reservation is over the 512 MB limit), and a move ran out of script memory.

## Left open

- Save under 4 s is not reached. Of vme-wren's 15 s, writing the files takes about 2.6 s and recording local history about 2.3 s (save code, order unchanged here). The capped DRC still needs a second full run, about 3 s. Reusing the saved report as an incremental base was not tried.
- Move one resistor under 8 s is not reached. About 43 s is the router: two connections that do not fit (270 um available, 309 um needed) are tried for 30 s and twice more for 15 s. About 6 s is one zone fill. Cutting the retries would change what gets routed; it belongs to the router lanes.
- Delete 100 capacitors under 10 s is not reached. 57 s of the 74 s is the autoroute of GND, P0V85 and P3V3 (four connections), most of it filling zones and building the router's board. Its result depends on a time budget.
- Not started, by the owner's order: undo/redo, copy/paste, annotation, `inspect()`, the warm 3D picture.
