# Backplane compatibility

This branch (`backplane-compat`) makes Kelvin a backend for [Backplane](https://github.com/BackplaneWorks/Backplane), which
otherwise runs its own KiCad fork, [Backplane_KiCad](https://github.com/BackplaneWorks/Backplane_KiCad) (KiCad 10.99).
Upstream Kelvin ports KiCad 10.0.8; where Backplane's KiCad behaves differently, this branch follows it when the
environment variable `KELVIN_BACKPLANE=1` is set. Without it Kelvin behaves exactly as upstream, so upstream's oracle
gates against `kicad-cli` 10.0 still apply.

Reference build: `10.99.0-bp.17.3` (source commit `b4f6375116`, upstream KiCad `261e1b10f3`); until 21 December 2026 it was
`10.99.0-bp.13.5` (`df21887f51`, `f4c75f2513`), which the port lines name. Branch base: upstream
`5baeb1454` (0.3.4, merged 31 December 2026). Rust 1.99.1.

With the switch on Kelvin sends no usage data (`usage.rs`, `counts`), whatever its settings say: not the counts that upstream shares by
default, and not the daily count that has no setting. The windows inside Backplane also skip Kelvin's own start-up notices and update check.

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
| DRC `line_width`: graphic and text box border widths; text thickness is reported under it. Settings `min_silk_line_width` and severity `line_width` win over the old `min_text_thickness` and `text_thickness` | `drc_test_provider_line_width.cpp`, `drc_test_provider_text_dims.cpp`, `board_design_settings.cpp` | `pcb/drc/line_width.rs`, `code.rs`, `pcb/design_settings.rs` |
| DRC `copper_outside_board` | `drc_test_provider_edge_clearance.cpp`, `testCopperOutsideBoard` | `pcb/drc/copper_outside_board.rs` |
| DRC `microvia_stack_not_filled`, `microvia_crosses_core`, `microvia_spans_dielectrics` | `drc_test_provider_via_stack.cpp`, `pcb_track.cpp` `CollectMicroviaColumns` | `pcb/drc/via_stack.rs` |
| Custom rules `microvia_stack_depth` (hops of stacked microvias) and `hole_aspect_ratio` (depth to diameter of every plated hole, kept to three decimals) with their DRC checks | `drc_rule_parser.cpp`, `drc_test_provider_via_stack.cpp` | `libeval/drc_rules_parser.rs`, `pcb/drc/via_stack.rs` |
| `pcb drc` with a rules file that cannot be read or compiled stops with "DRC incomplete" and exit code 3 instead of checking without the rules | `pcbnew_jobs_handler.cpp`, `JobExportDrc` | `pcb/drc/job.rs` |
| The microvia diameter minimum is the board's microvia minimum, not the net class's preferred diameter; new names of net class rules | `drc_engine.cpp`, `loadImplicitRules` | `pcb/drc/engine.rs` |
| Two zones on one net are never compared, whatever their priorities | `drc_test_provider_copper_clearance.cpp`, `testZonesToZones` | `pcb/drc/copper_clearance.rs` |
| An oblong non-plated hole is not a board edge; silkscreen that crosses a corner names the edge with the lowest UUID | `drc_test_provider_edge_clearance.cpp` | `pcb/drc/edge_clearance.rs` |
| A clearance that comes from a net class names that class also on boards without custom clearance rules | `drc_engine.cpp`, `EvalRules` | `pcb/drc/engine.rs` |
| `Layer` of a zone has no value in rules, but for thieving zones | `zone.cpp`, `ZONE_DESC` | `pcb/expr/resolver.rs` |

Upstream's DRC after an edit (`pcb/drc/incremental/`) checks only what the edit can change and keeps the other findings. The
checks above take part in it: line widths, microvia construction and copper outside the outline are checked again for the
changed items, microvia stacks for the whole board. Upstream's sweep test, run with the switch on, gave the same findings as
the full check after each of 298 edits on a copy of a project and on a small board that breaks each of these rules.

Not ported, because no board seen uses them: DRC `malformed_microvia_stack_span` (via stack objects,
which Kelvin refuses to open), hole distances of slots, and the flex, net chain and via stitch checks.

The switch is read once per process (`engine/src/backplane.rs`).

## Reading the fork's files

With the switch, Kelvin reads the formats bp.17.3 writes: board and footprint files up to 20261031, schematics and symbol
libraries up to 20261130.

| Change in the fork's format | Source (`pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp` unless named) | Kelvin code |
|---|---|---|
| Footprint `(transform (translate x y) (rotate a) (scale sx sy))` replaces `(at x y a)` | `T_transform` in `parseFOOTPRINT_unchecked` | `pcb/footprint_transform.rs`; a scale other than 1 1 is refused |
| Footprint `point` positions are in the footprint's frame from 20260616 (`FIRST_FP_AFFINE_TRANSFORM`) | `T_point` in `parseFOOTPRINT_unchecked`, `PCB_POINT::recomputePosition` | `pcb/footprint_transform.rs`, `point_in_board_frame` |
| Footprint files wrap the footprint in `(kicad_footprint_lib (version) (generator) (generator_version) (footprint …))` | `T_kicad_footprint_lib` in `ParseFootprintLib` | `pcb/footprint_transform.rs`, `parse_footprint_lib_header` |

Upstream reads KiCad 11 files in its own way since 23 December 2026 (`crates/engine/src/kicad11/`): it shows a KiCad 10 view, merges edits
back into the original text, and refuses outputs that an unread item would change. With the switch on that view is not made
(`kicad11::View::of`), because this branch reads and writes the new format itself; its limits are those listed here. Without the switch
upstream's way applies unchanged.
Upstream also refuses to put ellipses, line end shapes, thieving zones and turned images into a KiCad 10 file; with the switch
on the file is written in the fork's format, which holds them, so nothing is refused. Pin maps are not read with the switch on.

## Writing the fork's files

With the switch, Kelvin saves in bp.17.3's formats: boards and footprints 20261031, schematics and symbol libraries 20261130,
`generator_version` 10.99. Without it, it saves 10.0 files as upstream does.

| Rule | Source | Kelvin code |
|---|---|---|
| Footprint `transform`, footprint files in `kicad_footprint_lib`, points and zone outlines in the footprint's frame | `pcb_io_kicad_sexpr.cpp` | `pcb/footprint_transform.rs`, `pcb/mod.rs` `write_footprint_lib` |
| Footprint drawings are sorted by their positions in the footprint; arcs by their mid point | `FOOTPRINT::cmp_drawings`, `EDA_SHAPE::Compare` | `cmp_drawings` |
| Board text style goes only to new fields without an `effects` list | `parsePCB_TEXT_effects` | `pcb/footprint.rs`, `style_from_settings` |
| A hidden `fp_text user` that becomes a field keeps its UUID | `parsePCB_TEXT` | `pcb/text.rs` |
| Stackup `spec_frequency`, `dielectric_model`; plot `pngdpi`, `pngantialias` | `board_stackup.cpp`, `pcb_plot_params.cpp` | `pcb/setup.rs`, `pcb/plot/params.rs` |
| Every unit and body style of a symbol is written, also an empty one | `sch_io_kicad_sexpr_lib_cache.cpp` | `sch/lib_symbol.rs`, `unit_draw_items` |
| Bold stroke text: explicit thickness is a base width from 20260826; older files are divided by 1.6 on load, the pen is multiplied | `EDA_TEXT` | `backplane.rs`, `migrated_text_thickness`, `bold_pen_width` |
| Reference images: PPI with its fraction from 20260623; older files are rescaled on load | `parsePCB_REFERENCE_IMAGE`, `parseImage` | `backplane.rs`, `drawing_sheet/png.rs` |
| Negative line widths become 0; a footprint polygon drops a last point equal to its first; a filled symbol polyline whose last two points are equal is closed | `PCB_SHAPE`, `parseSymbolPolyLine` | `pcb/shape.rs`, `backplane.rs` |
| Accepted DRC and ERC violations are objects in the project file (`marker`, `comment`), not texts; entries of checks Kelvin does not have are kept, and KiCad 10's `text_thickness` texts become `line_width`. ERC ones stay texts while the file's `erc` version is 0, which the fork then converts | `drc_exclusion.cpp`, `erc_exclusion.cpp` | `backplane/{exclusion,erc_exclusion}.rs` |
| The T-junction entry of `teardrop_options` and `teardrop_parameters`; `min_silk_line_width` for `min_text_thickness` | `teardrop_parameters.cpp`, `board_design_settings.cpp` | `core/setup/board_rules.rs`, `core/setup.rs`, `project/project_file/defaults.rs` |
| Checksums of embedded files use the corrected hash; the old one is accepted | `mmh3_hash.h`, `embedded_files.cpp` | `geom/mmh3_hash.rs`, `import/common/embedded_files.rs` |

Refused on load, so never lost in a save: `custom_property`, ellipses, line endings (`start_shape`, `end_shape`),
`drill_symbol_profile`, a footprint scale other than 1 1, rule-area `instances` with variants, pin `number_display` and
`stack_icon_on_name`. Unknown stackup and plot items are dropped, as bp.17.3 drops them.

Differences left, on KiCad's demo projects only: hidden fields of rotated footprints are up to 1 nm off when a 10.0 file is
converted (StickHub), and the stored outlines (`render_cache`) of one text differ (RoyalBlue54L-Feather, cause not looked into).

## Backplane's API

With the switch, `kelvin api serve` speaks the API of bp.17.3 that Backplane's board editing (`kicad_edit`) uses, and
`kelvin api describe` prints the version and capabilities for a runtime's `manifest.json`. A capability is listed only when
Kelvin has it. The schemas (`crates/api/proto`) take in the fork's messages for what is listed here; a field Kelvin does not
read is left out of them, so a client sees an unknown field and not a silent loss.

The server waits for `OpenDocument`, as the fork does. One started with `--keep-nets`, as the `pcbnew` module does for scripts, opens the named
file at once, unless another Kelvin has the project open. In the app `OpenDocument`, `CloseDocument` and `Shutdown` are refused, as in the fork: the window belongs to the person.

| Request | Kelvin code (`crates/api/src`) |
|---|---|
| `GetVersion`, open, close, save state, lock files, idle exit, orphaned sockets | `backplane.rs`, `nng.rs`, `server.rs` |
| `UpdateItems` with part of a footprint (`footprint-partial-update`): what is not sent is kept. Texts already in the footprint turn with it; the angle sent for them counts only when it was changed | `board/footprint_update.rs` |
| `GetCustomDesignRules`, `SetCustomDesignRules`, `EditCustomRules` (`rules-insert-position`): the rules file is edited in place, with its comments | `backplane/{rules,rule_edit,rule_text}.rs` |
| `Get`/`SetBoardDesignRules`: one undo step, checked with the fork's limits before anything changes | `backplane/{design_rules,set_design_rules}.rs` |
| `Get`/`SetNetClassAssignments`, the `project` of net class requests, schematic widths in nm | `backplane/{net_class_assignments,project}.rs`, `net_classes.rs` |
| `Get`/`SetPageSettings` | `backplane/page.rs` |
| `PlaceFootprintFromLibrary`, `OptimizeTracks` (`optimize-tracks`), `RefillZones` with a zone list, `ImportNetlist` | `pcb/backplane.rs` |
| `GetLibraryStatuses`, `ReloadLibrary`, `LoadAllLibraries`, `GetLibraryTable`, `AddLibraryTableEntry`, `GetLibraryItems`, `GetItemsFromLibrary`, for symbols and footprints | `backplane/libraries.rs` |
| `SaveFootprintToLibrary` (`footprint-library`): a footprint of the board, without its nets, place, side and sheet, as a library file | `pcb/save_footprint.rs`, `core/footprint_edit/from_board.rs` `library_copy` |

Schematics (`headless-sch`, `symbol-from-libid`, `api-field-fixes`), in `crates/api/src/sch` and `crates/engine/src/core`:

| Request | Kelvin code |
|---|---|
| Opening a schematic: junctions older files imply, the clean-up of wires, the shown sheet references, the root sheet's id | `core/sch_headless.rs` |
| `GetSchematicHierarchy`, `GetItems`, `GetItemsById`, `GetSchematicNetlist`, `GetDocumentModifiedState` | `sch/{backplane,pack,pack_symbol,document}.rs` |
| `CreateItems`, `UpdateItems`, `DeleteItems`, `PlaceSymbolFromLibrary`, `BeginCommit`, `EndCommit`: symbols, wires, buses, lines, junctions, no-connects, bus entries, labels, sheets with their pins, texts, text boxes, shapes | `sch/{edit,unpack,unpack_symbol}.rs`, `core/sch_typed.rs` |
| `SaveDocument` (every sheet of the hierarchy, and the project file with its sheet list, net classes set by directive labels and the title block's revision), `RevertDocument` | `sch/document.rs`, `core/board_save_as.rs` |
| `Get`/`SetPageSettings`, `Get`/`SetTitleBlockInfo` of a sheet | `sch/document.rs` |

ERC checks the annotation in every run, as bp.17.3 does, not only from the dialog. The pin of a power flag names no net. A finding about a symbol's library
names the sheet it is on, once for each sheet that uses the file; the sheet is also part of an accepted violation's key.

Netlists list the symbol libraries of the user's table too, and give a pin no pad when its footprint has none with that number
(`sch/netlist/footprint_pads.rs`, from `resolvePadNumbers`; pin maps are not read). Entries that compare equal come in the order GCC's
`std::sort` leaves them (`sch/std_sort_gnu.rs`), as bp.17.3 runs on Linux; without the switch Kelvin sorts as KiCad on Windows.
All netlist formats of the 7 projects with schematics are equal to bp.17.3 but for the rows in the table of open points.

With the switch, `KICAD_CONFIG_HOME/10.99` is read when it exists, not `10.0`: the fork keeps its library tables there.

Not there yet: `OptimizeTracks` with `require_obtuse_angles` (refused), severities of DRC
checks Kelvin does not have (left out of `GetBoardDesignRules`, and `SetBoardDesignRules` leaves the stored ones alone), the messages for custom properties, ellipses, line endings
and copper thieving, countersink sizes as `Distance`, sheet reference suffixes, pin maps and pass-through of symbols. Images, tables, groups and rule areas of a schematic can be read, not changed. Changing design variants or the file of an existing sheet through the
schematic API is refused with a message.

A rectangle in a footprint turned to an angle that is no multiple of 90 degrees becomes a polygon, as in KiCad 10.0; the fork
keeps the rectangle. Saving the project adds KiCad 10.0's default settings and keeps `design_settings` at version 3; the fork
writes version 4.

`SetBoardDesignRules` with all five groups of settings replaces all severities and accepted violations, as in the fork, also when the
request has none. The fork then has no severities until the project is read again, and Kelvin goes back to the defaults at once. A request
without one of the groups leaves severities and accepted violations alone unless it names some. The fork clears them there too, and
Backplane's fab profiles send the limits only.

A violation accepted in Kelvin because of a pin conflict is saved both as a warning and as an error: Kelvin's own key does not tell
them apart. One on a field's text is saved without the id the fork gives that field anew at each start.

Custom rules on net chains (`net_chain_length`, `stub_length`, `return_path`) are refused with the parser's error and the rules file is left as it was; Kelvin has no DRC for them. Track angles are read
with `deg`, as the fork writes them.

Library table entries have `plugin_type` (field 100), which Backplane 0.17.3 sends and bp.17.3 does not know: there, adding or
making a library with `lib_table` fails, and with Kelvin it works.

Libraries: bp.17.3 has no handler for `UpdateLibraryTableEntry` and `DeleteLibraryTableEntry` (Backplane then edits the table file
and sends `ReloadLibrary`), and no `ImportLibraryItems` or `SaveLibraryItems`, so Kelvin answers those as unhandled too. Requests
for design block libraries are unhandled.

Not copied from bp.17.3:

- `FOOTPRINT::DeserializeDefinition` removes fields from the list it loops over, so a footprint sent back whole gets some of its
  own fields twice.
- It also gives the footprint's texts the angle 0 in the footprint, whatever they had.
- `FormatRuleFromProto` writes `min_resolved_spokes` and its number without a space, so bp.17.3 refuses its own rule.
- `SaveFootprintToLibrary` asks the footprint for its footprint field, which adds an empty field `Field0` on the silkscreen to
  every saved file.
- It answers the path of a name such as `a*b` as `a*b.kicad_mod`, but writes `a_b.kicad_mod`. Kelvin answers the path it wrote.
- After `AddLibraryTableEntry` it reports the project's other libraries as not loaded and not writable until they are used.

- A footprint of which only the layer changes gets the other layer, while its pads and texts stay on the old side. Kelvin flips it from
  left to right about its position, as the properties panel does. A new position
  or angle may come with it, without the definition. A footprint sent whole is taken when nothing but the layer differs, or when
  all its parts are given for the new side; otherwise it is refused, because it is not clear where its parts are meant to be.
- An update that names a few fields of a footprint deletes its variants and units. In Kelvin only a whole footprint without them does.
- `SetCustomDesignRules` ignores a new order of the rules, although the last matching rule counts.
- `SetNetClassAssignments` keeps only the last of several classes for one pattern, and cannot take off a bus such as `D[0..3]`.

Nor these, of its schematic API:

- A symbol sent back unchanged loses the pins of its other body style and those of other units that share a number with one of its own. A
  pin that shows an alternate function gets the type and shape of it for good.
- A sheet created with the name of a file that exists gets an empty screen, and saving empties the file. Kelvin shows the file.
- An update that changes the file name of a sheet keeps the old contents under the new name. Kelvin refuses it.
- A symbol sent back unchanged gets a second, equal copy of its definition in the file (`GND_10_1`), and one whose definition has
  its own name loses the library nickname. In Kelvin neither changes.
- Resizing a sheet moves its first pin to the corner. Kelvin keeps the place that was sent.
- Two power symbols placed one after the other get the same reference (`#PWR01`). Kelvin numbers them on.
- Sending back a large hierarchy unchanged can fail with "Duplicate connectivity source identity".
- Saving writes over a file that another program changed after it was read. Kelvin refuses, as it does for boards.

Inside an open commit Kelvin shows the client its own new items and sheets; bp.17.3 shows them after the commit.

## Before an order

`contrib/backplane-order/order_check.py` lists what stands between a board and its order: rules, schematic, the fab's limits, the exported Gerbers,
drill files, parts list and placement file against the saved board, connector pins against the mating boards, and stock. It is a tool for agents
and a command. Gerbers are compared by what they draw, so settings, number formats and the KiCad that wrote them do not matter.

- Tested with 14 planted mistakes, each found; with one board exported in 14 ways, never taken for another; and with the real order files of six
  boards, which matched the boards they were made from.
- Kelvin and bp.17.3 write the same 29 Gerber and drill files for board G, apart from the version. Filling its copper again gives a slightly
  different result in Kelvin: about 0.7 of 48,000 mm2, nearly all of it two dead ends of 0.14 mm width that bp.17.3 keeps. The rule check is equal.

## Routing plan

Agents and the host read, propose, change, approve and check the board's routing plan (`kiapi.backplane.plan`, `pcb/plan.rs`
of the API, `pcb/plan/` of the engine). `GetPlan`, `ProposePlan`, `UpdatePlan`, `ApprovePlan`, `StopPlanRouting` and
`VerifyPlan` work with and without a window. The plan is saved beside the board as `.kicad_plan`, in the fork's format, and
each change is one undo step. Only the person approves: a client named `agent:...` is refused.

`SketchRoute` routes the unrouted connections of the named items, `RoutePlan` the approved corridors of the plan, a few nets per
call, and then pours the approved planes. Both use the fork's sketch router, ported in `router/sketch/` of the engine, with the
rules of the board. The fork's router takes an inner layer for a plane when it has a pour and under 2 % of the board's tracks, so on a
board without any track it routes signals through the planes. Here such a layer is a plane there too, unless it is the preferred
layer. Tracks between two through-hole pads keep off planes as well, which the fork's shortcut for direct tracks forgets. `layers`
(Kelvin only) names the layers that may carry tracks. `SketchRoute` joins an open commit; each step of `RoutePlan` is an undo step for the copper and one for the
progress. `BACKPLANE_SKETCH_TRACE=1` prints each search, as in the fork; `BACKPLANE_SKETCH_OFF` is not ported.

With the switch the interactive router also takes over two changes of the fork: a via that is still being placed counts as a
drilled hole, and so does a slotted pad hole, so new holes keep the hole-to-hole distance from them, also within one net; and
the rules see the type, layers and size of such a via.

bp.17.3 can route the same request differently from one run to the next: three or more connections between two parts are routed
away from the part whose object has the lower memory address. Kelvin starts at the part that comes first in the board.

The plan view (Ctrl+Shift+R or the View menu; `shell/plan/` of the app) shows and edits the plan in the board editor: corridors,
planes, notes, their problems and progress, and a small picture of each layer. The person accepts, rejects, locks, moves, widens,
reorders, merges, splits, draws and deletes items with the fork's keys and menu, each as one undo step. The "Routing plan" tab
of the bottom panel lists the items, approves a layer and routes what is approved. `SelectPlanItems` opens the view on the asked
items. While the person drags or draws, `ProposePlan`, `UpdatePlan` and `SelectPlanItems` answer that they are busy. Each change
is an `ET_PLAN_CHANGED` event.

Different from the fork: outside the plan view its single-letter keys are not offered for rebinding, as the board uses the same
letters.

Different on purpose:

- A plan file that cannot be read is never written over. bp.17.3 forgets the read error on `UpdatePlan` and then saves over the file.
- An agent can set an item to `routing` only when the person has approved it, and nothing on a rejected layer or in a rejected group is
  routed. A change by an agent to a corridor that is being routed needs a new approval, and so do the corridors of a group that gets
  other nets or is proposed again after it was rejected. bp.17.3 takes `routing` from anyone.
- A note of the person is not replaced by a proposal, and an agent cannot name the person as the author. bp.17.3 looks at the author of the
  new note.
- A plane that is poured again replaces its zone, also with another net or layer. bp.17.3 puts a second one on top. The id of a
  deleted plane that was poured is not given to a new one. Stopping the routing stops planes too.

## Placement

`board.arrange` (`kelvin.layout.arrange`) gives upstream's result with the switch off. With it (`core/pcb_arrange/`):

- up to three times as many attempts on boards with more than 30 parts; crossings of nets with more than 64 pads are not counted,
  which pays for them;
- two of the four starts begin with the placement as it is, if the parts are on the board;
- every start is repaired before the best one is chosen, so one part without room no longer costs the whole placement;
- at least 0.5 mm of room between courtyards, and pads of the two sides keep apart so that a via fits beside them;
- a bypass capacitor goes to a part on its own schematic sheet, first to one that has none on that supply yet, and the closest pairs
  are made first. Upstream takes the capacitors in file order and goes round the pins, so a regulator whose enable pin is on the
  supply too takes two and another one none. On 598 capacitors of five finished boards this names the part the layout has beside the
  capacitor in 90 % of the cases (64 % without the positions), upstream's way in 43 %.

On 20 public test boards the wires are about 5 % shorter than upstream's with a third fewer crossings.
`rules` (script: `fixed`, `areas`, `together`, `nets`) says what a placement has to keep, with the switch on or off: parts that stay,
parts that stay inside a box, groups that stay close, and how much the length of a net counts. Without rules nothing changes.

`tries` (script only) makes several placements with other random starts (`attempt` of `board.arrange`), routes each one briefly on
trial and keeps the one with the fewest open connections. Wire length and crossings do not tell which placement routes: 13 placements
of one dense board with nearly the same score left between 0 and 5 connections open after two minutes of routing. `attempt` 0 is
the placement without it; one calculation gives four numbers (0 to 3, 4 to 7, …) and is remembered while the board stays the same.
All tries share `max_seconds`; a call with `from` goes on with later numbers, and the placement that is there then competes with
the new ones. A route that used up its own time limit does not stop the placement after it.

On both sides of the switch the second search for boards with connectors to place at an edge is skipped where there are none: its
result was always the same.

## Kelvin's own router

`board.autoroute` (`pcb autoroute`, `kelvin.route`) is upstream's with the switch off. With it:

- a new track that would cut a copper pour under or above an existing clock line, differential pair or RF line costs more
  (`pcb_route_auto/planes/shade.rs`): the return current of that line flows in the pour. The strip is 0.5 mm wide on each side; the
  pour's own net is free. `plane_cost: false` turns it off. Upstream only looks at the gaps that exist before the run.
- a pad that leaves no room for the class width gets a thin track only within 2.3 mm of it, down to a quarter of the class width but
  never below the board's minimum (`pcb_route_connect/exits.rs`); the rest keeps the full width. If that finds no way, the whole
  connection is narrowed as upstream does, to half, or to a quarter if it is at most 5 mm long. Without this the supply pins of a part
  with 0.65 mm pitch in a class with 0.8 mm wide tracks stayed open.
- a clock line, differential pair or RF line pays for every stretch without copper on the layer beside it
  (`pcb_route_auto/planes/under.rs`), also where that layer has only small pours. Upstream prices gaps only beside layers whose pours
  cover at least 55 % of the board. In the planner for whole boards such a stretch, and 1 mm next to a pour's edge, costs twice the
  length (`NO_RETURN` in `pcb_route_mesh/setup.rs`), and where there is no copper at all five times (`OVER_A_GAP`).
- if the final check refuses the connections that were added after the planner, only those at fault are taken out and tried again
  (`Search::settled`). Upstream drops all of them.
- nets of a net class named after clocks (`CLK`, `CLOCK_10M`) count as clocks, as if `intent_overrides` said so.
- with `retry` (`--retry`), a connection that is still open after upstream's second attempts, and before upstream starts over in another
  order, takes the place of a net beside it, which then looks for another way or takes the place of the next one (`pcb_route_auto_job/ladder/chain.rs`): at most 40 tries for each of up
  to four nets, shortest chain first. Only tracks of this run, or those the caller opened, give way; nets with a pour, differential
  pairs and nets with a length rule stay. The result has to pass the same check as the other retries: nothing connected is lost and
  no rule is broken. Track ends that the refilled pours no longer reach are removed first. `retry.attempts` names the nets of the chain.
- the step above first tries a shorter way if the open net was refused because it would split a pour: the net is laid as if the pour were
  not there, the pour is filled again around it, and the whole-board planner adds the track that joins its parts (`chain.rs::mended`).
- `via_kinds` (`--via-kind F.Cu,In1.Cu,0.25,0.1`, repeatable; works on both sides of the switch) names the blind, buried and micro vias
  the planner for whole boards may use beside the through via (`pcb_route_mesh/blind.rs`). Without the argument and with the switch on
  the kinds are those already on the board, in the most used size of each pair of layers. Such a via takes room only on its own layers,
  may sit in a pad and may stand on another one; a laser hole costs 30 % of a through via, a drilled one 60 %. A kind the board's rules
  refuse (ring, diameter, hole) leads to no route rather than to an error. Searches for one net, differential pairs laid as pairs and
  the vias that tie a pad to a plane still use through vias only.
  Each laser hole is marked as filled. A hole stands exactly on the one below it or keeps the full distance between holes; KiCad still
  warns about `holes_co_located` where one of the two is drilled.
- the planner saves a round of a large board only once its check finds nothing. What it takes out for that takes everything along that
  then joins nothing (`Mesh::shed`), an island of a pour whose net is still open is no fault, and a pad that a differential pair beside
  it leaves with too few spokes costs the pair its place, not the tracks around (`Judge::blame`). Without this a board with 1215
  connections had a route for each of them, but only 460 were saved.
- `retry` fills the pours before its first search, a run without it starts from the pours as saved, and either can come out better. If a
  connection is still open after the step above, `retry` therefore also routes the whole board once from the pours as saved
  (`ladder/saved.rs`, `"pours": "as_saved"` in `retry.attempts`) and keeps that if it connects more and loses nothing.
- The planner lays all nets at once. A track in a pour under a clock line that is laid in the same run pays the same price as under a
  saved one, and the clock line pays for running beside a track that cuts its pour (`pcb_route_mesh/pours.rs`). Up to
  1.35 mm beside the clock line a track in the pour pays twice its length, since the pour ends before the track does. If a connection stays
  open, `retry` also routes the whole board with less room for clock lines (`"clock_lines": "narrow"`: 1 mm, and gaps cost no more than
  edges), then without any of this (`"clock_lines": "apart"`). In each of these attempts what stays open gets the same quick second tries as
  after the first pass (`ladder.rs::strategies`), then the step in which a net in the way takes its turn.

`board.fanout` gives supply pads their own path to a plane before a board is routed. On both sides of the switch it also takes `via_kinds`,
as `board.autoroute` does (with the switch on the kinds already on the board count without the argument), and `in_pad`. With either of them
(`pcb_fanout/direct.rs`):
- microvias are stacked from the pad's layer down to the layer where the plane of the net lies. Of several stacks the one that takes up the
  fewest layers wins, so a through via comes last. Two pads of a net above each other share the holes they have in common.
- `in_pad` puts the via into the pad where its outermost ring fits, first in the middle, then up to the edge of the pad. What does not fit
  gets a via beside the pad as before. The fab has to fill and cap such vias.
- all pads are placed against the unchanged board and the list of new vias, and the full DRC runs over all of them at once; before, the
  router was built again after each pad. 1110 pads take 20 s.
- `holes_co_located` between two vias that stand on each other and isolated copper of a net that still has open connections cost no via.
- with the switch on, the largest filled area of a net on a layer counts as a plane from 0.5 mm2 (otherwise from 4 mm2), as small supplies
  under a chip have no more than that.

Refill the pours and save before this if the board was stripped of its tracks: the save compares with the pours in the file.

On both sides of the switch `board.stitch_vias` can also follow signals, named by net or net class in `signals`, once a board is
routed: `along: "vias"` puts a via of `net` beside each of their vias that has none within `offset` (1 mm between the edges), and
`along: "tracks"` rows on both sides of their tracks on the outer layers, up to 0.8 mm further out or half a step along where a place
is blocked. With the switch on, a via that cuts the copper under one of the signals (a narrow pour between two tracks, say) is left out
again (`left_out_for_return_paths`). As with the other choices, a place that breaks a rule is
left out and the board is checked with the full DRC. Kelvin's own `along: "trace"` stands beside these two: it fences one trace, and its
vias follow later edits. `follow: true` is refused together with `vias` and `tracks`.

With `make_room: true`, `along: "vias"` also moves other nets (`core/stitch_room.rs`): where a signal via has no room, the stretch of
up to two nets that is in the way is taken off, the via is placed and the nets are routed again. Each move is tried on a copy of the
board and stays only if no connection is left open, no kind of violation grows and the signals do not run further over missing
copper of the layer beside them. With the switch on, one of the signals is not moved if that takes more vias than it had
(`may_move`). Locked tracks and pads stay. Under a time limit it stops early enough to save and counts the vias it did not try.

## Embedded editor

`kelvin-app --embedded [--parent-window N] [--toplevel-window N] --api-socket PATH [--parent-pid PID] [--theme light|dark] PROJECT`
serves `kiapi.backplane.embed` as `BACKPLANE_EMBED.md` of the fork describes it. X11 only (also through XWayland). Backplane
starts it as `kicad` beside `kicad-cli`, with `KELVIN_BACKPLANE=1`.

- Code: `crates/api/src/embed.rs` (state, event queue, answers that need no window), `crates/app/src/embed/` (options and
  sockets, X11 windows, reserved keys, commands), `rune::set_parent_window`.
- Kelvin has one window for all editors, the fork one per editor. So each of `FK_PCB`, `FK_SCH`, `FK_PCB_3D`,
  `FK_SYMBOL_EDITOR` and `FK_FOOTPRINT_EDITOR` gets an empty X11 window inside the holder, and Kelvin's
  drawing window moves into the one that is mapped last. The host may map and unmap them itself, as with the fork.
- A connection of its own, on its own thread, follows the container's size, takes the keyboard on a click, passes the reserved
  keys on, and notices the holder being moved.
- The 3D view leaves out the parts Kelvin makes up where a footprint has no model, as KiCad does (upstream's Studio look shows them).
  "Hide synthesized parts" in its Appearance panel turns them on; the choice is kept.
- `ET_SELECTION_CHANGED` names what the person selected: parts, pins, and the nets of tracks, vias, zones, wires and labels. A
  selection made by the host, a reload or a change of editor is not reported. In the schematic a net is selected on the shown
  sheet, on the board it is highlighted, as in the fork (`crates/app/src/embed/selection.rs`).
- Kelvin fix, also with the switch off: parts of a sheet that is used several times share their symbol's id, so one footprint
  took the footprints of the other copies into the selection. A footprint now brings only its own symbol, and a symbol the
  footprint of the copy on the shown sheet (board F: 8 parts selected instead of 1).
- An embedded Kelvin has no first-run screen, tour, update check, single-instance check or saved window position.

| Served | Not yet |
|---|---|
| `AttachToParent`, `ShowFrame`, `HideFrame`, `GetFrames`, `NextEvents`, `SetReservedKeys`, `Close`, `SetTheme`, `ReloadDocument`, `ResolveConflict`; `SelectItems`; `RunChecks`, `CancelProgress`, `GetMarkers`, `SetHostMarkers`, `ClickMarker`; `CommentSelection`; `OpenGerbers` | openEMS simulator frame |
| Events: frame opened, closed, shown, hidden, drawn; title, document, modified, focus; show requested, editor requested; attached, detached; theme; document reloaded, reload conflict; selection changed; progress and end of a check; marker clicked; comment; routing plan changed | Dialogs, progress of other work, `canvas-idle` |

`SetChrome` and `SetHostGeometry` are answered but change nothing: Kelvin has no such toolbars and draws its dialogs inside
its window. `Close{kind}` with `CM_DISCARD` is refused when the board or the schematic has changes, because Kelvin holds both in one project.

A project whose `.history` ends in an auto-save newer than the last save is opened first and the recovery question is asked over it: a host shows
no window before the editor answers, so asking first would never end. The fork asks before its API answers, in a window of its own. Until the
question is answered agents can only read and no backup goes into the history; closing without an answer keeps the question for the next start.
A save before the answer is written to the project files but not to the history, and the draft stays on offer; the first save then puts its
backup into a zip file. Unsaved work at a close before the answer goes beside the project as `<name>.recovered.<time>.kicad_*`, and the next
question names those files, also in subfolders. With auto-save files instead of the history, Restore over a file that was saved after the copy
was made keeps that saved version beside it, under the same kind of name.

The symbol and footprint editors (`crates/app/src/embed/library.rs`, capability `embed-editor-requested`):

- `ShowFrame` takes the item as "Library:Name", or none. An unknown item leaves the open one and gives a notice.
- "Edit Library Symbol", "Edit Library Footprint" and "Edit Symbol" by the person post `ET_EDITOR_REQUESTED` with `lib_id`; what the
  host shows itself does not.
- `modified` counts the open libraries of that editor only. `Close` can fail, save or discard for each of the two alone; discarding
  reads the library again and drops its undo steps (`Engine::drop_library`).
- The file of the item on screen is watched by itself: a change reloads that library only, or posts `ET_RELOAD_CONFLICT` when that editor
  has unsaved changes. Reloading the board or the schematic keeps the open items.
- A symbol opened from the schematic is reported by its library name, as in the fork. `ShowFrame` with that same name keeps the
  schematic's copy open; the fork loads the library's symbol.

The Gerber viewer (`crates/app/src/gerbview/host.rs`, capability `embed-gerbview`):

- `OpenGerbers` replaces the open files. Each named file is loaded or comes back with a reason; a job file or a zip counts as one. The type of
  a plot or drill file is read from its content. Opening may take 58 s before the host is told that Kelvin is busy; other commands 30 s. The frame has no document and never has unsaved work.
- Tested with `phase0/embed/gerbers.py` on Kelvin and bp.17.3 with the order files of board F: the same files load and fail. After a job file
  the fork's title names another file than its own active layer; Kelvin's names the active layer.

The simulator (`crates/app/src/simulator/host.rs`, capability `sim-frame`, also in the headless manifest):

- The frame is Kelvin's expanded simulator over the whole window. It needs the project's schematic. "Simulator" in Kelvin's own menu, Tune
  and Probe post `ET_SHOW_REQUESTED` for the frame they lead to. There is no docked panel beside the schematic when embedded.
- It opens the workbook the project names, else the one beside the root sheet, else one analysis from the schematic's directive.
  Nothing is run until asked. The fork does not look for a workbook beside the root sheet, and can overwrite one there when it saves.
- `modified` means that the analyses, signals, cursors or measurements differ from the workbook as it was opened or saved. `Close` can fail,
  save or discard for the simulator alone.
- ngspice comes from `KELVIN_NGSPICE`, a file or a folder; a runtime for Backplane sets it to the library folder of its KiCad.
- Tested with `phase0/embed/simulator.py` on Kelvin and bp.17.3 with two of KiCad's demo projects: same titles but for the name of a workbook
  that does not exist yet, same `modified` and `Close` answers.

Simulations by agents (`crates/api/src/sch/sim/`, `kiapi.backplane.sim`; capabilities `sim-run`, `sim-run-points-cap`, `sim-thin-minmax`):

- All requests are answered: models, netlist, set-up, assigning models, run, result, stop. One run at a time, in the background; the design
  can be read and edited meanwhile. The point budget needs both data callbacks of ngspice: without the second it never calls the first.
- With the switch a SPICE netlist lists the symbols of a sheet by UUID, leaves out excluded units before a package is claimed, and
  writes a sheet's own `GND` or `0` as ground.
- Compared with bp.17.3 on 8 of KiCad's simulation demos, 47 requests each, both with the ngspice of the fork: equal but for runs that a
  clock stops, noise sources, and answers in which bp.17.3 keeps something of the request before (a broken pin, a netlist).
  Once ngspice has given up on a circuit, a failed measurement says "no value" where bp.17.3 gives ngspice's text.
- Through the hub's own agent tool `kicad_sim` (0.17.3): Backplane's end-to-end test (`test/kipc_bench/sim_e2e.py`: rc, div, rlc, fail,
  loop, big) passes with Kelvin as with bp.17.3, 89 of 89 checks, and 17 calls on two of KiCad's demos answer the same (runs, sweeps, tunes,
  imports, sources, probes, a saved analysis); the saved schematics and workbooks are equal, the project files but for default settings.
- Not there yet: `show`, which runs in the Simulator window (`shown` is false), an open Simulator window does not follow a changed
  workbook, and `Sim.Decomposition`.

Field simulations by agents (`crates/engine/src/pcb/openems/`, `crates/api/src/pcb/openems.rs`, `kiapi.backplane.openems`; capability
`openems`):

- The fork solves with its own finite-difference (FDTD) code. The port reads the board, builds the same mesh and grid, solves on the CPU, and
  writes the S-parameters, a CSXCAD file for openEMS and a Touchstone file. The settings are the `.kicad_ems` file beside the board.
- Planes are solved side by side with rayon. Every operation stays in the fork's order and precision, so the thread count changes nothing.
- Compared with bp.17.3 on 13 boards (two made for this, three from KiCad, seven real projects, one with no copper), 280 answers and files:
  every number is the same to the last bit. What differs: the wording for a settings file that is not JSON, and `-0.0`, which prost
  leaves out as a zero.
- There is no GPU solver: `auto` falls back to the CPU and says so (`fallback`), `gpu` is refused, the device list has the CPU alone.
- `use_global_solver_settings` gives the defaults: Kelvin has no `openems` settings of the program.
- A run answers when it is done and other requests wait for it, as in the fork.
- Not there yet: the window (`OpenOpenEmsFrame`) and with it curves, waveforms and the field picture.

Routing done on a copy (`crates/api/src/pcb/apply_routing.rs`, `kiapi.backplane.KelvinApplyRouting`; capability `kelvin-apply-routing`; not in the
fork):

- Brings the tracks, vias and zones of a routed copy onto the open board as one change. It takes the board as it was when the copy was made too, and
  refuses when the open board's pads, tracks, vias or zones are no longer the same, or a locked track would go. `keep_zones` leaves the zones alone.
- `contrib/backplane-routers` uses it: an MCP server that gives agents SketchRoute and KiCadRoutingTools on a copy, with a design rule check.

Length and delay matching (`crates/engine/src/core/pcb_lengths`, `crates/api/src/pcb/match_lengths.rs`, `kiapi.backplane.KelvinMatchLengths`;
capability `kelvin-match-lengths`; not in the fork):

- Lengthens the tracks of each group of nets to one length, with pairs kept together. Without a target the longest net sets it, and when a net
  cannot get there the group settles for a shorter target if that brings the lengths closer. `report_only` changes nothing.
- `chip_lengths` adds what each net has inside the chip. `outer_share` matches by delay: tracks on the outer layers count as less, and every
  via stack counts with the height between the copper it joins. The net inspector's length counts a stacked microvia only when the track ends
  exactly on its centre. The board's own length rules are left aside then.
- `contrib/backplane-routers` has it as the tool `match_lengths`, and uses it after routing with `length_groups`.
- A line that runs squeezed between its neighbours cannot be lengthened afterwards. What works then: take off the single lines of that group
  (not its pairs), give each a `length` rule around the target in the rules file, route the board again (the planner lays lines with a length
  rule first), take the rules out and match the group. One group at a time; with two at once connections stayed open. Tried on a copy of
  board G that Kelvin had routed from nothing.

Several boards as one system (`crates/engine/src/multiboard`, `crates/api/src/pcb/multiboard.rs`, `kiapi.backplane.assembly.*`; capability
`kelvin-multiboard`):

- Upstream has had assemblies of its own since 0.3.3 (`crates/engine/src/assembly`, files `.kelvin-assembly`). Both are there and share
  nothing.
- `.kicad_mbsch` lists the boards, their connectors and which pins meet; `.kicad_mbasm` places the boards by their mated connectors. Reading,
  editing, the check across boards, the system's netlist and parts list, the differences to the boards on disk and passing net names to the open
  board are there.
- Tested with `phase0/multiboard/compare_mb.py`: 49 answers on the fork's demo system, equal but for the boxes named below.
- The fork's faults that are not copied. Its reader only knows the older board format: with `(net "GND")` it takes every pin as unconnected and
  finds nothing, and with `(transform ...)` it takes every part as placed at 0, 0. Kelvin reads both. The pads of a connector turned by 90 degrees
  were turned the wrong way, a board mated face to face with such a connector came out half a turn off, and the boxes of the parts were centred on
  the footprint's origin and never turned.
- `accept` (`EditMultiBoard`, kind `connection`) is only in Kelvin: the net names of a pin pair are meant to differ. It is kept as the system net
  `A = B`, so it ends when either name changes, and a supply on ground is always reported.
- `(sideways yes)` in a `connector_mate` is only in Kelvin: two right-angle connectors that plug together along the boards instead of on top of
  each other. It is only written when set, so other files stay as they were; the fork reads such a file but places the board as stacked and drops
  the line when it saves. The mating side is the one where the connector's outline (Fab layer, else courtyard) reaches furthest from its pads; a
  connector without such a side is refused. `standoff` is then the gap between the two faces (0 if left out, negative when one goes into the
  other), `offset` is along the connector and up from the board, `flip` still means that the second board is upside down.
- For such a pair the pins are compared along the connector, and the rows by their order from the mating face: the row nearer the face has to meet
  the row nearer the face when both connectors stand the same way up, the other one if not. The height of the contacts is not in the footprint, so
  it is not checked. The boxes of these connectors include the outline, which reaches over the board's edge.
  Boxes stay parallel to the axes, as in the fork: a first board turned by other than 90 degrees makes them too large and gives false hits.
- A pin with several pads, such as a connector's shell, meets when any two of its pads do. The fork only looks at the first pad.
- `min_clearance_mm` 0 compares the real shapes (`multiboard/solids.rs`): the board with its outline and holes, and every 3D model of a part as in
  the STEP export; above 0 it compares boxes, as the fork does. A fitted part without a model is a box, and its hits carry `from_box`; parts not
  to be placed and fiducials without a model are left out. `clearance_mm` is the overlap of the two bodies along the first board's axes, so it does
  not depend on how the system lies. The bodies of the boards leave out copper and mask, up to 0.1 mm. At 13 spacings of the fork's demo the hits
  are those of the fork (`phase0/multiboard/solids_api.py`).
- `kicad-cli multiboard erc|export-netlist|export-bom|eco|export-step` as in the fork, checked with `phase0/multiboard/cli_compare.py`.
  `export-step` writes the boards as sub-assemblies; gmsh finds the fork's solids at the same places. `--check-collisions` uses the real shapes,
  where the fork's command compares boxes with assumed heights. `eco --direction push --apply` is refused: the fork's own way writes boards that
  cannot be read; use `ApplyMultiBoardEco` on the open board.
- The pins of stacked boards are compared along the first board, not along the axes of the system, so a tilted system gives the same answer.
- Both windows are one window in the app (`crates/app/src/multiboard`), opened with Tools > Multi-board system, from the start page, from the
  project's files, from the command line and by `OpenMultiBoardEditor`:
  - System: the boards with their connectors and the connections between them, a table of the pins that meet, the findings of the check, and the
    differences to the boards on disk to choose from. The check runs by itself after every edit, beside the window.
  - 3D assembly: the boards placed by their mates, in the colours of the STEP export. Colliding parts are red. Mates, shapes, collisions and pins
    are worked out again after every edit, beside the window. `Place the boards of this system` makes an assembly from the direct connections and
    turns each board so that most of its pins meet.
  - Net names go only into the board that is open in the app, as one step that can be undone. The fork's window writes the files of the others.
  - Both have undo and redo, which the fork's windows do not.
- `OpenMultiBoardEditor` answers with the document as shown and is refused, as in the fork, while another document has unsaved edits. A document
  with unsaved edits is what `GetMultiBoard`, `ValidateMultiBoard` and `ApplyMultiBoardEco` read, and `EditMultiBoard` does not save over it. A
  file changed by an agent is loaded again when the window has no unsaved edits, as one step that can be undone.

Checks and markers (`crates/app/src/embed/{checks,markers}.rs`, `shell/checks/host.rs`; capabilities `embed-checks`,
`embed-host-markers`, `click-marker`):

- A check started by the host leaves the view, the panel and the person's own check settings as they are. The results show in Kelvin's
  Checks panel like those of a check started there.
- The electrical check of the editor leaves power symbols out of the annotation test when the switch is on, as the fork does on every run.
- A marker keeps its id while the same finding is found again. The host's markers are rings of a fixed size on screen, on the sheet they
  belong to; one that names only items follows them.
- Without a schematic the fork's design rule check ends with an error when `parity` is asked for, as Backplane always does; Kelvin checks the
  board and leaves parity out.
- Tested with `phase0/embed/marks.py` on Kelvin and bp.17.3, every marker compared by type, severity, text, place, items, layer and sheet:
  board A equal (205), F equal but for the known `silk_overlap` (211 of 212 and 2 of 2), G 256 of 258, the rest in the table at the end.

Comments (`crates/app/src/embed/comment.rs`, `core/sch_edit.rs` `item_boxes`; capability `comment-key-63`):

- `;` on the board or the schematic, and "Comment to Backplane..." at the end of their context menus, hand key 63 to the host, which opens its
  own window and asks with `CommentSelection`. Text fields and dialogs keep the key. It cannot be rebound in Kelvin yet; the fork's can.
- The picture is drawn off screen from a copy of what the canvas holds, so the person's view does not move. A flipped board gives a flipped
  picture. It takes about 0.4 to 2 s in a debug build on a software renderer; the reply waits for it and the editor does not.
- A selection made by the host keeps the order the host gave it.
- Tested with `phase0/embed/comments.py` on Kelvin and bp.17.3: names, nets, pins, layers, values, places, boxes (to 0.01 mm) and sheet paths of
  parts, pads, tracks, vias, zones, shapes, texts, symbols, pins, wires, labels, junctions and sheets are equal on boards A, F and G. The fork adds
  one junction of its own while it loads board F, with a new id each time.

Editing together with agents (`core/coedit.rs`, `crates/api/src/coedit.rs`, `crates/app/src/embed/coedit.rs`),
capability `coedit`:

- Every change has an author: the client name of the request, `api` without one, and the person for the editor itself and for clients named
  `person:...`. Ctrl+Z and Ctrl+Y take the person's own changes only. A later change of an agent on the same items is taken back first, and
  that agent gets the notice `undo_took_back`. A change of an agent elsewhere keeps the person's redo.
- `GetChanges`, `GetNotices`, `SetAgentActivity` and `UndoAgentChange` (one change by its number); the events document edited and agent notice.
- The undo history window still steps through all changes in their order.
- The change list names an agent's updated footprint under `modified`; the fork names it under `deleted`, and under `created` when it is undone.
- Tested with `phase0/embed/coedit.py` on Kelvin and bp.17.3 with two agents and the person on board F: 15 steps equal (places, events,
  notices, change log) but for the point above and Kelvin's own name for a rotation.
- Working at the same time (`crates/api/src/coedit/desk.rs`, `live.rs`, `proto_merge.rs`, `crates/app/src/embed/holds.rs`): while the person
  drags, places or routes, or has a dialog open, an agent's change to those items waits (`IDS_DEFERRED`), as do all its deletions; routing holds
  all copper. Under a dialog that rewrites the document only reads are served. When the person is done, the change is merged field by field with
  theirs. If both changed the same field since the agent last read it, the person's stays and a bar asks: Keep yours, Take agent's, See both
  (both places outlined on the board). `GetHolds` and `ResolveCollision` do the same for the host; an agent may not answer.
- A commit of an agent (`crates/api/src/pcb/merge.rs`, `sch/merge.rs`) is merged with what the person did since, before each further write and at
  its end, also when the person undid something. Pads follow a part that the person moved or turned. A flip, move or rotation of an item that the
  person holds is refused as busy, and so is the end of a commit that contains one. An end that is refused leaves the commit as it was.
- What an agent has seen: a read counts, and so does the answer to a write, unless a change of the person had to be merged into it. After such a
  write Kelvin remembers what the agent sent and what it was answered, so either copy can be sent again with another change and nothing of the
  person's is taken back. In the fork every request counts as a read, so an old copy sent twice overwrites the person's change.
- In its own open board commit an agent reads the items as the commit holds them, and an item that the commit deletes is gone for it. A conflict
  found in an open commit is asked when the commit ends, and not at all when it is dropped. Two conflicts on different fields of an item are both
  asked, and one for each instance of a shared sheet if they are about the reference or the unit.
- `crates/api/src/tests/coedit_random.rs` plays random mixes of a person and two agents and checks after each step that no value of the person
  was replaced by an agent that had not seen it, and that no change of an agent is lost without a notice. `KELVIN_PLAY_COUNT`, `KELVIN_PLAY_STEPS`
  and `KELVIN_PLAY_FIRST` (the first seed) make it longer; a failure is printed with the fewest steps. Between agents the last one wins, as in
  the fork.
- A project that is read again from disk counts as a change by the person of the items that differ.
- An update of an item is refused (`ISC_INVALID_DATA`) if the agent read it so long ago that the version it saw is no longer kept: it has to read
  the item again. A deletion by an agent is not checked against later changes, as in the fork.
- Settings and rules (`core/settings_merge.rs`, `backplane/merge.rs`): a project or rules file that changed on disk is merged into unsaved work,
  per setting, net class and rule, when it is noticed and before each save. On a conflict the open value stays, with the notice
  `settings_conflict` or `rules_conflict`. Undo entries are merged too, so an undo by the person keeps what came from the file. An agent's rule
  request keeps the person's unsaved rules, and `SetCustomDesignRules` no longer removes rules that the client never read.
- Tested with `phase0/embed/coedit_holds.py` and `coedit_side.py` on Kelvin and bp.17.3 (board F, one real drag each on the board and in the
  schematic, both dialogs, routing, both answers, files written beside unsaved work). Kelvin differs in these points: during a drag it applies a
  change to another part at once, where the fork waits for the drop, and a read gives the dragged part's old place, where the fork gives the place
  under the pointer; the fork puts `*` before the title of a changed dialog; and when an agent changes a symbol's value while the person moves the
  symbol, the fork merges and still asks, Kelvin only merges.
- Seeing and controlling the agents (`crates/app/src/embed/agents.rs`): the tab Agents in the bottom dock opens by itself when the first agent
  works. It has each agent's task and how many items it touched in the last ten minutes, Pause / Resume and "Steer..." (`ET_AGENT_CONTROL`), and
  the last 200 changes; a click on one shows and selects its items, and "Undo this change" takes that one back. On the board each change flashes
  for 1.5 s, and a dashed frame with the task surrounds what an agent touched in the last ten minutes, grey while it is paused.
- Tested with `phase0/embed/coedit_panel.py` on Kelvin (board F, every button). In bp.17.3 only the look of the panel was compared: its buttons
  were outside the test window, so its events were read in its source. Kelvin differs in these points: the tab is also in the schematic, one
  click shows a change where the fork needs two, the time of a change reads "5 minutes ago", and the first change is marked at once.
- "See both", the flashes and the frames are on the board only.

When a file of the project changes on disk (looked at twice a second; taken once it is quiet for 0.3 s and complete):

- With nothing unsaved the project is read on a thread and swapped in; view, sheet, layers and selection stay. A file that does not
  load is left alone, with a notice.
- The project and rules files are merged instead (see above) when there is unsaved work or nothing else changed.
- With unsaved work no other file is loaded. Kelvin asks, and posts `ET_RELOAD_CONFLICT`; the first answer, here or by
  `ResolveConflict`, counts. After a reload over unsaved work a notice offers the old design back.
- The fork decides per document. Kelvin reads the project as a whole, so unsaved work in the schematic also holds back a changed board.
- As with the fork, no event says that the person kept their copy in the editor itself, so Backplane's own row stays until the next reload.

Fixed on the way, with the switch off too:

- A board that is slow to draw is drawn in parts. A part of sixteen bands or more lost two of them, and the picture kept two strips of what
  was there before (often black), until the next full draw.
- A box or line drawn before the first text of a sheet put the ground behind the texts on top of them: only slivers of the
  letters showed. That ground was also darkened when a selection dims the rest.
- That ground is four pixels wide at the zoom of the last paint, and a new zoom alone does not paint a sheet without named
  groups again. A sheet painted before it was shown, as after `SetTheme`, or far zoomed out hid its wires, symbols and texts
  once zoomed in. It is now never wider than at the zoom that shows the whole page.
- "Reload", then "Save", in the question about a file that changed on disk asked the same question again without end.
- The first change to a view that was never shown, with a part selected, framed the part for a canvas of size zero (a wild
  zoom; a crash in debug builds).

Checked on a private X server with software Vulkan: a stand-in host that follows the hub's calls (`phase0/embed/host.py`, board F and
one more; on G, which has only schematics, the windows, keys and theme but no edit, selection or closing with changes), the symbol and footprint editors (`library.py`, board A), changes on
disk (`reload.py`, boards E, F and one more; `sheets.py`, sub-sheets of G), and Backplane 0.17.3's own client
(`phase0/trial-edit/client.py`, one more): open, click, Ctrl+K, move a track and save, schematic, back to the board, a change on disk
with and without unsaved work. Not checked: a real graphics card, two editors in one client, macOS and Windows (not built).

## Checked

API, Kelvin against bp.17.3, each on its own project copies:

- Every item read and sent back unchanged leaves the saved board as it was, on boards A to F and one more.
- 34 operations of Backplane's `kicad_edit`, in turn on boards A, E, F and one more: the saved boards are equal but for the
  first two bugs above, which show when a field of a footprint is set; the project files differ in default settings. The answers
  differ only in the order of DRC items, which of several touching items an entry names, the number of raw bytes of a zone
  (no thieving settings) and the known `silk_overlap` on board F.
- 38 requests sent straight to the servers, on board F and one more: the answers are equal except for the severities of checks
  Kelvin does not have, the library load state (bp.17.3 loads on demand), `ReloadLibrary` (bp.17.3's server without windows has
  no handler) and the order of the netlist report. The saved rules file is equal; the saved board differs by the turned rectangles.
- Board design rules on board F: every group set and read back, eight refused requests with the same messages, and the saved project;
  equal but for the checks Kelvin does not have, the default settings and the settings' version.
- Accepted ERC violations on board G's schematic: ten accepted in Kelvin show as accepted in bp.17.3, which saves them unchanged, and
  Kelvin finds the same ten again. DRC entries saved by bp.17.3 stay as they are when Kelvin saves another change.
- Custom rules: 40 of 48 rules, one per constraint type and form, give the same answer and file; the others are the five refused
  types, the `min_resolved_spokes` bug (2) and `layer_mode`, which only Kelvin reports back.
- Library requests (`phase0/lib_check.py`), on boards A to G: tables, lists, about 60 to 130 library items and up to 25 saved
  footprints per board are equal, but for the points above, ids drawn at load, the sign of a zero offset and the lock state of a
  library zone (unknown in bp.17.3, unlocked in Kelvin).
- The same through Backplane's agent tools (`phase0/lib_agents.py`; boards A and F, the latter from its schematic): making,
  adding, changing and removing a library, listing it, saving footprints to it and placing one again. `lib_import`, and
  `lib_save` with `from` or `definition`, need `ImportLibraryItems` and `SaveLibraryItems`, which neither program has. The hub
  shortens a long library list by size, so it shows a few global libraries fewer with Kelvin, whose rows carry `plugin_type`.
- Routing plan (`phase0/plan_check.py`), 49 steps each on boards A, C, F and G: the answers are equal but for the wording of JSON
  errors and, on G, two roundings.
- `SketchRoute` (`phase0/route_check.py`), 16 requests each on boards A to G, the tracks of one to 24 nets taken off and routed again:
  tracks and vias are equal, and so is the length of each search. With rounded corners the reported total length differs by a few nm.
  On board B 24 nets gave two results in bp.17.3, one per direction (above); Kelvin, started from either end, gives the same two. On
  board G 4 nets gave two results in bp.17.3; Kelvin always gives one of them.
- `RoutePlan` (`phase0/route_plan_check.py`), step by step with stops, planes and an open commit, on boards A, C and F: equal but
  for the thieving and lock settings of zones.
- Unit tests: the same tests pass and fail as before the API was added, with the switch off and on.

Schematic API, on the 7 projects with schematics:

- Every answer to a read is equal, apart from ids bp.17.3 draws anew on each load.
- Every symbol, wire, label, sheet, text and shape sent back unchanged leaves all saved files as they were.
- Seven groups of edits (`phase0/sch_edit.py`): answers, netlists and saved files are equal but for the list above, the symbol body
  style that bp.17.3 saves as 0 after placing, and default settings in the project file.
- Operations of `kicad_edit`, in turn on three projects: the answers are equal on two of them, but for two fields only the fork
  has; on the third (board F, where the added parts repeat references that exist) they differ in which of the
  repeated parts an ERC entry names, and by the loose power symbol below. The saved files are equal but for
  bp.17.3's extra copies of definitions.
- ERC (by rule) and net names are equal on all 7, also with duplicate references.
- Board and schematic open together (`phase0/sch_safety.py`): saving one leaves the other's files alone, a revert brings back the
  saved state, and a file changed outside is not written over.

A Backplane hub keeps two KiCad servers. A third project stops one of them, at times during an edit, which then fails with
`AS_UNHANDLED`; bp.17.3 does the same.

Netlist (pin-to-net partition and net names), ERC (item by item) and DRC schematic parity, Kelvin with the switch against
the fork, on 6 Backplane projects converted to 10.0 by the fork's `project downgrade`: equal on all 6. The same projects
with the switch off give the upstream (10.0) results: 41 extra ERC items, 70 parity errors, up to 640 pins on another net.
On the 9 KiCad demo projects the switch changes nothing.

Reading the fork's files: 22 of Backplane's commands (all but `glb-full`) on the 7 projects, Kelvin with the switch on the
fork's own files against Kelvin on the converted files (with the project's other files, such as 3D models, copied
alongside, since `project downgrade` writes only KiCad files): 145 equal, 7 IPC-2581 exports produced but not compared, 7
not applicable (board B has no schematic), 2 differ: DRC and DRC for editing on board A, one extra
`lib_footprint_mismatch` (SW1). That one is a rule, not the reader: the downgrade also rewrites the project's footprint
library, and with the original library stock KiCad 10.0 reports the same item; see the next table. Against the fork, the
other differences (DRC, ODB++, S-expression netlist, Gerbers of board C) are the same whichever file Kelvin reads.
`phase0/native.py` runs the check.

Against bp.17.3, on the 7 projects and board G (schematics only): 123 of 154 compared results equal, 31 differ, 7 IPC-2581
exports produced but not compared. ERC is equal item by item on all 7 projects with schematics and every connected pin is on
the same net. The differences are in the next table. Between bp.13.5 and bp.17.3 only the fork's DRC changed on these boards. These counts are from before the DRC checks were ported.

DRC after the port, item by item against bp.17.3 (`phase0/drc_check.py`): equal on 3 of 7 boards; the other 4 differ only as
listed in the next table. KiCad stops at 199 items per check, so where both reach the limit the lists hold different items; a
build without the limit contained every item bp.17.3 reports of the new checks. With the switch off, all 7 boards give what
they gave before.

Custom rules on stack depth and hole aspect ratio (`phase0/via_rules_check.py`): nine sets of rules on copies of 8 boards, among them
fractions, expressions, conditions, ignored rules and a value with a unit. Kelvin and bp.17.3 gave the same findings of both checks,
message by message, and both refused the value with a unit.

Saving (`phase0/save_check.py`, `save_edge.py`, `save_project.py`): the 57 board, schematic, symbol and footprint files of the 8 projects are
saved with the same text as bp.17.3 saves them, apart from random UUIDs; saving again changes nothing, and bp.17.3 saves
Kelvin's files without a change. Of 26 small files with features the projects don't use, 18 are equal and 8 refused. An
edit and save adds only the edit, and the project file keeps every key (Kelvin adds a few 10.0 defaults).

Unit tests: the tests of the fork's own features (among them `crates/api/src/tests/coedit*.rs`, `tests/plan.rs` and
`crates/engine/src/core/save_beside_tests.rs`) return at once when the switch is off and then show as passed without checking
anything. Run the suites of `kelvin-engine`, `kelvin-api` and `kelvin-app` a second time with `KELVIN_BACKPLANE=1`.

Backplane learns a runtime's features from `manifest.json` in its root folder, not from `api-server --describe`. With
`{"version": "10.0.8", "capabilities": ["drc-zone-guard"]}` its zone-fill warning is gone.

## Open: where the fork still differs

| Difference from bp.17.3 | Where seen |
|---|---|
| DRC `holes_co_located`: the board has 685 pairs; bp.13.5 reports 199 (the limit), bp.17.3 1, Kelvin 68. A KiCad bug, not copied: `testHoleAgainstHole` returns false for a via that shares no layer, which ends the search, so the count depends on the search tree's order | board B |
| DRC `unconnected_items`, 24 of 499 (the limit) are other items | board D |
| DRC `silk_overlap`, one more in the fork | board F |
| DRC `silk_over_copper`: two markers sit 0.2 and 0.4 mm further along the same pad | board G |
| ODB++: everything in a folder named after the board, plus stackup, metadata, tenting and rout files | all boards |
| Netlist: the UUIDs of a multi-unit symbol come in another order, and so do the lines of a SPICE netlist. The fork keeps schematic items in a new search tree (`DYNAMIC_RTREE`), which is not ported. The first UUID is the symbol link that Update PCB gives a footprint, so either tool may relink such a footprint to another unit of the same symbol | boards F, G; SPICE: all |
| Allegro netlist: a stacked pin is written as one name, and pins of a net come in another order | board G |
| ERC `pin_not_connected` for a power symbol whose only connection is a loose wire: Kelvin reports it beside `wire_dangling`, as KiCad 10.0 does; bp.17.3 reports only the wire | board F, after deleting a part |

Found with bp.13.5, on the demo projects and board A:


| Difference | Where seen | Count |
|---|---|---|
| New ERC check `wired_implicit_power` ("wired hidden power input pin also connects globally by name") | pic_programmer, video, jetson | 18 |
| `bus_to_bus_conflict` reported in more cases | video | 13 |
| `no_connect_connected` reported in more cases | cm5_minima, royalblue54L_feather | 11 |
| `pin_to_pin` reported in more cases | royalblue54L_feather | 2 |
| `multiple_net_names` reported in more cases | jetson | 1 |
| Netlist leaves some pins out (J701 M2, M3, M4 and one GND pin in cm5_minima) | cm5_minima | 4 pins |
| Library parity accepts a library polygon whose last point repeats its first against the board copy without it; 10.0 reports `lib_footprint_mismatch`. The fork drops the point when it loads a footprint; ported for the switch | board A, one switch | 1 |

Not yet started: the 3D model bugs that upstream Kelvin has.
