# Backplane compatibility

This branch (`backplane-compat`) makes Kelvin a backend for [Backplane](https://github.com/BackplaneWorks/Backplane), which
otherwise runs its own KiCad fork, [Backplane_KiCad](https://github.com/BackplaneWorks/Backplane_KiCad) (KiCad 10.99).
Upstream Kelvin ports KiCad 10.0.8; where Backplane's KiCad behaves differently, this branch follows it when the
environment variable `KELVIN_BACKPLANE=1` is set. Without it Kelvin behaves exactly as upstream, so upstream's oracle
gates against `kicad-cli` 10.0 still apply.

Reference build: `10.99.0-bp.13.5` (source commit `df21887f51`, upstream KiCad `f4c75f2513`). Branch base: upstream
`f49b30f`. Rust 1.99.1.

## Why the schematic results differ

KiCad 10.99 has a new schematic connectivity engine (`eeschema/connectivity/`, about 60 files, with its own ERC in
`conn_engine_erc.cpp`). It is upstream KiCad, not Backplane's own code, and it is on by default
(`ADVANCED_CFG::m_ConnectivityEngine`; `SCHEMATIC::RebuildConnectivity` falls back to the 10.0 `CONNECTION_GRAPH` only when
it is off). Since bp.13.5 the headless loader (`eeschema/eeschema_helpers.cpp`) also runs `FixupJunctionsAfterImport`
for files older than the current format and `CleanUpConnections(GLOBAL_CLEANUP)` before connectivity.

## Ported

| Behaviour | Source in Backplane's KiCad | Kelvin code |
|---|---|---|
| A connection point (pin, wire end, sheet pin, bus entry, label, junction, no-connect) inside a wire or bus connects to it, without a junction | `conn_islands.cpp`, the segment search over every point | `sch/connectivity/graph.rs`, `update_item_connectivity` |
| A wire end inside another wire, or a bus end inside another bus, is not dangling | `conn_islands.cpp`, `ClosesDangling` | `sch/connectivity/dangling.rs`, `screen_dangling` |

The switch is read once per process (`engine/src/backplane.rs`).

## Checked

Netlist (pin-to-net partition and net names), ERC (item by item) and DRC schematic parity, Kelvin with the switch against
the fork, on 6 Backplane projects converted to 10.0 by the fork's `project downgrade`: equal on all 6. The same projects
with the switch off give the upstream (10.0) results: 41 extra ERC items, 70 parity errors, up to 640 pins on another net.
On the 9 KiCad demo projects the switch changes nothing.

## Open: the fork differs on the demo projects

| Difference | Where seen | Count |
|---|---|---|
| New ERC check `wired_implicit_power` ("wired hidden power input pin also connects globally by name") | pic_programmer, video, jetson | 18 |
| `bus_to_bus_conflict` reported in more cases | video | 13 |
| `no_connect_connected` reported in more cases | cm5_minima, royalblue54L_feather | 11 |
| `pin_to_pin` reported in more cases | royalblue54L_feather | 2 |
| `multiple_net_names` reported in more cases | jetson | 1 |
| Netlist leaves some pins out (J701 M2, M3, M4 and one GND pin in cm5_minima) | cm5_minima | 4 pins |

Not yet started: reading the fork's file formats directly (board 20261031, schematic 20261025), the 10.99 DRC checks
(copper outside board, microvia checks), the 3D model and `${KIPRJMOD}` bugs that upstream Kelvin has.
