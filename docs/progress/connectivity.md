# Stream connectivity

Branch: `t3/pcb-connectivity-port`. Build dir: `CARGO_TARGET_DIR=D:/kelvin/target-connectivity`. Add `-j 4` to every cargo command. Build only `-p kelvin-engine -p xtask`. Run one cargo or kicad-cli process at a time. Set `TMP=D:/kelvin/tmp TEMP=D:/kelvin/tmp` for builds, because drive C fills up.

Goal: Kelvin knows, exactly as KiCad does, which copper items connect, each item's net, and the ratsnest.

## Gates

1. `cargo xtask connectivity-compare [path-filter]` (`xtask/src/connectivity.rs`). It parses each corpus board, runs `build_connectivity` (the load) and `ConnectivityData::build` (the DRC cache generator), takes the first 499 unconnected edges (`EXTENDED_ERROR_LIMIT`), and compares them as multisets with `unconnected_items` of `D:/kelvin/oracle/drc/<path>.json`. Positions decide. At equal positions, a different uuid counts as a tie when KiCad's item has an anchor at the same position in our board (see Decisions); any other uuid change is a difference. Output: `D:/kelvin/connectivity-compare.txt`.
2. `cargo xtask ipc356-compare [path-filter]`, the second, independent oracle. For each corpus board it runs `kicad-cli pcb export ipcd356` once, one board at a time, on a private copy under `D:/kelvin/oracle/connectivity/<path>` (timeout 900 s; the `.d356` output is cached there, a failure in a `.d356.fail` file). It compares every 317/327/307/367 test record (signal name, reference, pin and position, columns 4-32 and 42-57) with the records the port makes for each via and each pad with copper after `build_connectivity`. The signal names follow `write_D356_records` (sanitized upper case, `M` aliases for long or colliding names). Output: `D:/kelvin/ipc356-compare.txt`, one line per board.
3. pcb gate: `cargo xtask pcb-roundtrip <filter>` now runs `build_connectivity` after the parse, as kicad-cli's `LoadBoard` does, so net propagation changes the nets of tracks and vias before the save.
4. `cargo test -p kelvin-engine -p xtask -j 4`.

## State (34f6691)

- connectivity-compare: boards without zone fills: equal 181, different 0 (1426 expected edges, 352 co-located ties). Boards with zone fills: equal 119, different 0 (505 expected edges, 19 co-located ties). No oracle: 6. Errors: 1 (`ZoneFill-4.0.7`: the pcb parser rejects the KiCad 5 dimension format; pcb-io stream). The DRC oracle did not refill zones, so stored fills are what KiCad checked.
- ipc356-compare: equal 303, different 0 (79,439 kicad records). kicad-cli failed on 3 files, which it also rejects in the pcb gate: `qa/data/eeschema/issue24201` and `issue24201_label` (format 20260410, kicad-cli crashes) and `qa/data/pcbnew/plugins/fakeboard` (not a board). Errors: 1 (`ZoneFill-4.0.7`, as above).
- pcb gate at 55e1512: `demos`: 309 identical, 1 identical to the re-save only (`video`), 0 rejected, 4 different, 0 errors, equal to the baseline (the 4 are `complex_hierarchy`, teardrop order, and three render caches). `qa/data/pcbnew`: 241 identical, 41 identical to the re-save only, 1 rejected (`fakeboard`), 3 different (`issue25580` teardrop order, `issue14549` and `issue22475` render caches), 0 errors. Against the baseline (239, 40, 1, 6): `VCU118` is now identical and `issue25670` is now equal to the re-save. `teardrop_spike` was identical in this run, but not because of connectivity: its two F.Cu teardrop zones have no uuid, and both KiCad and the port order them by a random uuid, so its class changes from run to run. The commits after 55e1512 do not change `build_connectivity`. The run used the filter `qa/data`, which also reaches `qa/data/eeschema`, `fuzz`, `libraries` and `cli` boards outside the baseline: 29 differ on the layer-table order of old-format boards (pcb-io stream); connectivity does not touch the layer table. Output: `D:/kelvin/pcb-gate-demos.txt`, `D:/kelvin/pcb-gate-qa.txt`.
- cargo test: 502 passed, 0 failed (engine 479, plus 12, 6, 3 and 2 in the other test targets), no warnings. The connectivity tests: `from_to_cache::tests::from_to_paths_follow_kicad` and five `topo_match` tests ported from KiCad's `qa/tests/pcbnew/test_multichannel.cpp` (`TopologyMatchDottedRefDes`, `TopologyMatchUnannotatedReference`, `TopologyMatchAnnotatedReferencesKeepPrefixCheck`, `TopoMatchBoundarySignalNetNotExcluded`, `TopoMatchTieBreaksIdenticalPartsByValue`).
- History: the first connectivity-compare run had 11 different boards. 10 were ties at a shared anchor whose two items have different `GetPosition` (the tie test now compares anchor positions). `issue5830` was a real bug: a via with `(zone_layer_connections)` is force-no-zone-connection on every copper layer it does not list (fixed in the via model, 3c98dfc). Tried and rejected: descending creation order as the stand-in for KiCad's pointer order (523 ties, 3 different boards).

## Release timing

Release build, `pcb-roundtrip` (parse, `build_connectivity`, write): `jetson-agx-thor-baseboard` connectivity 14.2 s (parse 1.9 s, write 2.9 s); `demos/vme-wren` 19.3 to 31.5 s depending on machine load (parse 0.7 to 1.0 s); `qa/data/pcbnew/vme-wren`, which has no zone fills, 0.37 s; `VCU118` 1.7 s.

On `demos/vme-wren`, zone triangulation (`cache_triangulation( true, false )`, geometry code) takes 21.8 s; fill polygons 0.01 s, `ZoneLayer::new` 0.39 s, search, clusters and ratsnest 0.3 s. Six fills of one outline with 123k to 167k points take 2.6 to 6.3 s each. For comparison, `kicad-cli pcb export ipcd356` on a private copy of `demos/vme-wren` takes 31.3 s for load and export on this machine (32 logical CPUs, other streams running); the port takes 23.6 s for parse and connectivity on one thread. KiCad triangulates on a thread pool (`BOARD::CacheTriangulation`, one task per zone). Decision: no threads for now, because the port is already faster than kicad-cli. If a later stream needs more speed, triangulate the (zone, layer) fills on scoped threads and keep their order; the result does not depend on the thread count.

## Public API (`kelvin_engine::pcb`)

- `connectivity::build_connectivity(&mut Board) -> ConnectivityData`: `BOARD::BuildConnectivity`, with net propagation.
- `connectivity::ConnectivityData` (`CONNECTIVITY_DATA`): `build`, `local_build`, `add`, `remove`, `update`, `move_by`, `propagate_nets`, `recalculate_ratsnest`, `clear_ratsnest`, `net_count`, `ratsnest_for_net`, `unconnected_count`, `unconnected_edges` (`RunOnUnconnectedEdges`), `ratsnest_for_items`, `ratsnest_for_pads`, `ratsnest_for_component`, `node_count`, `pad_count`, `connected_items`, `net_items`, `connected_tracks`, `connected_pads`, `connected_pads_and_vias`, `zone_island_connections`, `fill_isolated_islands_map`, `is_connected_on_layer`, `flash_layer`, `test_track_endpoint_dangling`, `block_ratsnest_items`, `compute_local_ratsnest`, `clear_local_ratsnest`, `hide_local_ratsnest`, `local_ratsnest`, `mark_item_net_as_dirty`. The field `algo` is the `CN_CONNECTIVITY_ALGO`. Edge results are `UnconnectedEdge` (a resolved `CN_EDGE`); local ratsnest lines are `RnDynamicLine`.
- `connectivity::from_to_cache::FromToCache` (`FROM_TO_CACHE`): `rebuild`, `is_on_from_to_path` (the `fromTo()` rule function), `query_from_to_path`; paths are `FtPath`.
- `connectivity::topo_match::ConnectionGraph` (`TMATCH::CONNECTION_GRAPH`): `build_from_footprint_set`, `find_isomorphism` (returns `ComponentMatches` or the `TopologyMismatchReason` list).
- `board_connected_item`: `ItemRef`; `Board::item`, `item_net`, `set_item_net`, `item_position`, `item_uuid`, `item_hit_test`, `item_is_on_copper`; `Zone::fill_poly_set`, `hit_test_filled_area`.
- Item geometry: `pad_geom.rs`, `track_geom.rs`, `shape_geom.rs` (effective shapes, polygons, boxes, hit tests, flashing, backdrill, tenting).
- `Footprint::reference()`, `Footprint::value()`.

## Files

- `pcb/connectivity/`: `delaunator.rs`, `items.rs` (CN_ANCHOR, CN_ITEM, CN_ZONE_LAYER, CN_LIST, CN_CLUSTER), `algo.rs` (CN_CONNECTIVITY_ALGO, CN_VISITOR, jumper pads, islands), `ratsnest.rs` (RN_NET), `mod.rs` (CONNECTIVITY_DATA), `from_to_cache.rs`, `topo_match.rs`.
- `pcb/board_connected_item.rs`, `pcb/pad_geom.rs`, `pcb/track_geom.rs`, `pcb/shape_geom.rs`; small additions in `pcb/track.rs` (via zone layer overrides), `pcb/footprint.rs`, `pcb/mod.rs`.
- `xtask/src/connectivity.rs` (both compares), one line each in `xtask/src/main.rs` and `xtask/src/pcb.rs`.

## Parity rows

- `docs/parity/13-core.md` "Connectivity algorithm (clusters, nets, dangling, ratsnest)": ported; connectivity-compare and ipc356-compare pass.
- `docs/parity/13-core.md` "Ratsnest and local ratsnest": `ratsnest_data.cpp` and the local ratsnest of `connectivity_data.cpp` are ported. `ratsnest_view_item.cpp` (drawing) belongs to the render stream; `ratsnest.cpp` (`PCB_BASE_FRAME::Compile_Ratsnest`) to the app.
- `docs/parity/13-core.md` and `docs/parity/14-unassigned.md` "From-to cache and topology match (multichannel)": ported, with KiCad's unit tests that do not need `MULTICHANNEL_TOOL`. There is no kicad-cli oracle.
- `docs/parity/02-actions-pcb.md` Local Ratsnest, `hideDynamicRatsnest`, `updateLocalRatsnest`: actions of the app. The engine calls they need exist (`block_ratsnest_items`, `local_build`, `move_by`, `compute_local_ratsnest`, `hide_local_ratsnest`, `clear_local_ratsnest`).
- The parity files are shared, so this stream did not change their status cells.

## Remaining

- `length_delay_calculation` is not ported: connectivity does not use it. It belongs to the router-tuning stream. The two connectivity queries it calls exist: `connected_pads` (`GetConnectedPads`) and `is_connected_on_layer` (`IsConnectedOnLayer`).
- KiCad tests not ported: the test_multichannel cases that need `MULTICHANNEL_TOOL` (rule areas, repeat layout, `IsolateDesignBlockAutoNets`) belong with the multichannel tool; `RemovedFootprintChildLeavesConnectivity` (test_board_commit.cpp) needs `BOARD_COMMIT`. KiCad 10.0.8 has no other connectivity, ratsnest or net-tie unit tests.
- Not ported, with the reason: `RefreshNetcodeMap`, `HasNetNameForNetCode`, `GetNetNameForNetCode` (the board's net list gives the name of a code); `GetNetSettings` (net classes are in the project file, which the board model does not hold); `GetLock`, `SetProgressReporter`, `ISOMORPHISM_PARAMS` (threads, progress and cancel; nothing sets them yet); `UpdateRatsnestExclusions` (marker exclusions; `visible` is always true).
- `PropagateNets( BOARD_COMMIT* )` changes the board directly; there is no commit object yet.

## Decisions

- Item identity is `ItemRef` (indices into the board's footprints/pads, tracks, zones, drawings). KiCad orders `std::set<CN_ITEM*>`, `CN_ITEM::m_connected`, deferred via nets, and anchor chains by heap address. The port uses creation order (item id) and cluster creation order (cluster serial). KiCad on Windows allocates from the low-fragmentation heap, which randomizes same-size allocations, so KiCad's own order is not reproducible; it shows up only where anchors share a position.
- Single-threaded: each parallel step of KiCad runs in order; each sort after a parallel step is kept (MSVC `std::sort` through `geom::stl_sort`). `ComputeLocalRatsnest` collects its net lines on a thread pool in no fixed order; the port gives them in net order.
- The 2-D R-tree plus a layer-span filter replaces the 3-D `CN_RTREE`. Removed items stay in the R-tree and are skipped as invalid.
- `ItemRef` indices break if the board removes an item from its vectors. Incremental `remove` works only while the item is still at its index; after a deletion, rebuild.
- A copper `PCB_SHAPE` hit test uses its effective shape, not `EDA_SHAPE::hitTest`. The two differ only on the boundary. Hatched fills are not ported.
- `TestTrackEndpointDangling` tests a zone against its fill, as when DRC has not built its zone R-tree cache.
- The from-to cache is owned by its caller, which rebuilds it before use, as every KiCad caller does; KiCad keeps one in `CONNECTIVITY_DATA` and resets it on each build.
- `topo_match`: the locked pairs are a `BTreeMap` by target component index, where KiCad uses an `unordered_map` keyed by pointer. The order matters only when two locked pairs map one net differently; there KiCad's own order depends on heap addresses. Footprint sets are index-ordered slices, the stand-in for `std::set<FOOTPRINT*>`.
- KiCad's local connectivity also cleans the global data's invalid references (`m_isLocal`); here every query of the global data cleans itself.
- `RN_NET::NearestBicoloredPair` takes the anchor list of each net, because the dynamic net lives in the local data.

## KiCad behaviour kept

- `updateJumperPads` connects each pad with itself (the inner loop starts at 1 for every `i`).
- Tracks with solder mask connect on F.Mask/B.Mask through their mask expansion.
- `OptimizeRNEdges` zone-to-zone keeps the last pair that succeeds among the first three.
- Pad backdrill ordinals: an inner layer is `id / 2 + 1`, so the start of a B.Cu backdrill is 2 and the end of an F.Cu one is 1.
- `FROM_TO_CACHE`: a `to` wildcard that matches both "REF" and "REF-PIN" of one pad counts two matches, so that path is dropped.
- `GetRatsnestForComponent`'s `aSkipInternalConnections` has no effect; the port has no such argument.
