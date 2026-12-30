# Route a board from an agent

Use `do` with the open project. A job ID such as `j1` identifies a running call. A 12-digit hexadecimal `run_id` identifies a routing result. Only a held result accepts Keep or Discard.

| Action | Call |
| --- | --- |
| Inspect | `kelvin.query('board.autoroute_intent', {limit:50})` |
| Start | `kelvin.apply('board.autoroute', {dry_run:true})` |
| Check progress | `do {job:"j1",wait:1}` |
| Stop | `do {job:"j1",stop:true}` |
| Keep | `kelvin.apply('board.autoroute_accept', {run_id:id,mode:'all'})` |

The route report describes one router pass. If a script changes the copper again, for instance when a pour replaces tracks, use `final_copper` for the board at the end of the script. A preview measures the proposed board before undoing the edits. Check `persisted` separately.

## Example with pic_programmer

1. Open a scratch copy of the project with open. Read intent with the query above. Copy its `intent_rev` and inspect the blocking nets.
2. In do, run `kelvin.apply('board.autoroute', {plan_only:true,preset:'fast'})` to check the scope. A zero-argument run routes the board and commits directly.
3. Start a preview with `kelvin.apply('board.autoroute', {intent_rev:rev,preset:'fast',dry_run:true})` and a one-second wait. A changed override requires a new revision. Read intent again with the same overrides.
4. If do returns a job ID, poll it. The design stays busy until the job ends. Stop keeps checked work. Add `drop_copper:true` to abandon it. A repair checkpoint marked unfilled is a preview awaiting verification.
5. Read `kelvin.query('board.autoroute_failed', {run_id:id,limit:50})` and follow `next_cursor` until null. Start at `failed_cursor` instead if you already read the first rows in the digest. Kelvin keeps the last four reports; after a board edit a page says `historical: true`.
6. Keep the preview or use `mode:'discard'`. For a subset pass `mode:'keep_and_reroute',keep_nets:['GND']` and inspect the next call before running it. A shove or repair requires a whole result. One undo restores the board.

On the Windows debug build, the Pic scratch project returned 2,285 bytes of intent, 296 bytes of running status, 8,172 bytes at completion and 1,384 bytes on Keep. The example targets were 1,270 bytes for intent and 1,749 for completion. We measured cancellation separately on One-Air-Max. Its reply used 3,748 bytes against the 697-byte example. Stop took 284 ms, above the 200 ms target.

## Routing options

Scope defaults to the board. A net list, item list or region implies its matching scope. A region includes a connection when either endpoint is inside. Keep takes priority over unlock. Repair takes moved footprint references alone or with keep masks.

| Preset | Final check | Variants | DFM | Search limit |
| --- | --- | --- | --- | --- |
| fast | fast | off | off | 30 s |
| balanced | full | on | on | 120 s |
| thorough | full | on | on | 600 s |

Explicit values win. Omitting the preset preserves the existing unlimited search with balanced settings. The router's max_seconds bounds its whole run: search, checks and zone refill. The do limit bounds the job. Wait controls when do returns a job ID.

## Continue a stopped run

When a stopped run offers `continue_id`, call `kelvin.apply('board.autoroute', {continue_id:id})` on its own. It tries the remaining connections with the original nets, masks, overrides and preview or commit mode. Only `max_seconds` can change. Use the ID once within 30 minutes in the same session. Changing the board, rules or project invalidates it. A moved-part repair has no continuation.

The resumable report shows up to two examples. Use `kelvin.query('board.autoroute_failed', {run_id:id, cursor:failed_cursor})` with the report's `run_id` to read the remaining rows. You can continue routing without paging through them. If the run stopped during a save request, inspect the checked draft and issue a separate save to keep it.

`retry:true` refills board pours on a draft before planning a board or net run. If an open pad points to a pour on the same layer, Kelvin can route it to a pad or via touching that island. A floating island supplies no target. Item and region selections keep their original endpoints.

Kelvin retries failed connections on copies of the first result. It tries a different order, `plane_cost:false`, shove on copper this run laid, then both options together. It skips attempts that would override a setting you gave or repeat an earlier search. A net whose override, rule or net class forbids a plane split never crosses one. Tracks that were on the board before the call move only if `shove` or an unlock allows it. A stopped or incomplete refill cannot replace a checked result.

When every failed connection crosses a plane split, Kelvin tries the allowed plane alternatives first, starting with the attempt that leaves existing copper in place. Kelvin keeps the attempt that connects the most of the requested connections, loses none and adds no violation. A tie goes to the earlier one. `retry` in the result gives `options`, `connected` and `moved` for the kept attempt, one row per attempt in `attempts`, and `not_run` for attempts that did not fit `max_seconds`. An attempt that moved copper keeps a preview whole.

When connections are still refused after those attempts, and the refusal can come from copper this run laid (a plane split, a starved thermal, a blocked channel, a via that does not fit), Kelvin routes the whole request again from the original board with the refused nets ahead of the rest in their tier. For several open nets, a second attempt gives just the first one priority. If only one is still open, Kelvin can also try giving priority to an earlier refusal that a retry cleared. It tries the net with fewer requested connections first, so less of the original order changes. A pair or length-matched net keeps its place. Refusals by a rule, a missing pad layer or copper that was on the board before the call are not searched again this way. The attempt is kept only when it connects more of the requested connections than the result it replaces, loses none of them or of the connections that were on the board, adds no violation, keeps protected copper and passes the same plane-split and clearance checks as the first run. It needs twice the time of the first pass inside `max_seconds`, otherwise it is listed in `not_run`. `retry.reordered` names up to eight nets that went first and says how many there were. `options.order` is `refused_first` or `first_refused_net`. When recovery copies are kept, the recovery copy is rewritten with the kept result.

Intent pages allow 8192 bytes or 32768 with full. Failure pages allow 16384 bytes and 1 to 200 rows. Each diagnostic fits 420 bytes. A null DRC count means no count was measured.

Failure kinds include `blocked_channel`, `via_too_large`, `plane_split`, `no_plane_site`, `zone_keeps_pad_out`, `length_unsatisfiable`, `time_budget`, `no_pad_layer`, `rule_forbids` and `unknown`. Channel widths are in micrometres. The gap measures the opening centred on the sampled route.

## Command reference

| Argument | Default | Meaning |
| --- | --- | --- |
| `scope` | `"board"` | Which connections to route. Omit to infer it from items, nets or region_mm (else board). A given scope must match the argument given: selection needs items, nets needs nets, region needs region_mm. |
| `region_mm` | `none` | One box [x1,y1,x2,y2] in millimetres, such as [10,10,60,40]: route connections with either end inside. Omit for no region limit; give only one of items, nets, region_mm and moved. |
| `preset` | `"balanced"` | Routing effort; omit for balanced. The preset sets check, variants, dfm and max_seconds when you omit them. |
| `moved` | `none` | Footprint references you moved, such as ["U3"]: repair local copper. With retry:true new tracks can also reach existing tracks or vias outside the area. Existing copper outside stays fixed. Cannot be combined with nets, items or unlock arguments (keep masks are allowed). Omit for a normal run. |
| `nets` | `none` | Net names such as ["GND","SDA"]: only connections of these nets are routed; an empty list is refused. Omit for no net filter. |
| `items` | `none` | Ids of pads, footprints, tracks and vias: only connections that touch them are routed; an empty list is refused. Omit for no item filter. |
| `vias` | `true` | Try through vias: to change layers, and to pass under or over an obstacle. |
| `layers` | `none` | Copper layer names such as ["F.Cu","B.Cu"]: new tracks go on these layers only, and a via can still reach a filled zone on another layer. A net with its own layers in intent_overrides uses those instead. A connection to a pad with no copper on the layers stays open. An unknown name, a layer that is not copper, a layer whose type is power and an empty list are refused. Omit for every enabled copper layer whose type is not power. |
| `pairs` | `false` | Route the two nets of a differential pair (names ending in +/-, P/N or _P/_N) as a pair: coupled where it fits, each net alone with its own via at pad escapes, splits and necks, then the shorter net gets a meander until the lengths match. The output lists each pair with its coupled share, lengths, skew and vias. |
| `skew` | `none` | With pairs: the largest difference between the track lengths of a pair's two nets, in nanometres. Omit to use the board's skew rule, else 150000. |
| `explain` | `false` | For each connection that failed, add the step that gave up, the work spent, and whether the pad can be left on any layer and a via placed near either end. |
| `keep_nets` | `none` | Net names whose existing tracks and vias are protected; keep wins over unlock. Omit to protect none by name (locked items stay protected). |
| `keep_regions_mm` | `none` | Protect whole items whose bounding box meets any box, keep wins over unlock, given as [[x1,y1,x2,y2],...] in millimetres, such as [[10,10,30,20]]. Omit for none. |
| `unlock_nets` | `none` | Net names whose tracks may be shoved, except kept or file-locked items. Omit to unlock none. |
| `unlock_regions_mm` | `none` | Allow shove on items meeting any box, except kept or file-locked items, given as [[x1,y1,x2,y2],...] in millimetres, such as [[10,10,30,20]]. Omit for none. |
| `dry_run` | `false` | Run this command alone to hold the result without editing. Use its run_id with board.autoroute_accept. |
| `shove` | `false` | Retry the connections that still fail in shove mode. Shove mode may move, merge or replace tracks and vias that were on the board before the call, of any net. |
| `field` | `true` | Search each connection on a clearance map of the layers for tracks, vias wherever they fit, and lay the found path with the router; false skips this search. |
| `dfm` | `true` | Check proposed manufacturing improvements on newly routed copper. |
| `plane_cost` | `true` | Avoid crossing gaps in the adjacent reference plane. |
| `via_cost` | `none` | The track length in nanometres that one via is worth to the path search: a longer way on one layer is taken up to this much before a via is placed. Omit it to use the project's kelvin.route_costs, else 30 mm, or 10 mm when a layer has a track direction. Differential pairs then count at least 30 mm. |
| `variants` | `true` | After the field search, try the fixed layer and via variants. |
| `timing` | `false` | Add the measured times of the stages and of the connections to the output. They differ from run to run; the rest of the output does not. |
| `max_seconds` | `0` | Time limit in seconds for the whole run: search, checks and zone refill. At the limit it stops, keeps only routes that passed the checks, and reports stopped: time_limit with the rest in not_tried and failed. 0 means no limit. A stopped run is not repeatable: the result then depends on the machine. |
| `check` | `"full"` | full (also when omitted): after the search, run the whole design rule check on the refilled result and list in warnings the new violations of codes the search does not guarantee. fast: skip that run. |
| `intent` | `true` | Use inferred routing priorities and constraints. |
| `confirm_hv` | `none` | Net names that you confirm are high voltage, for this run. Omit to confirm none. |
| `intent_rev` | `none` | The intent_rev returned by board.autoroute_intent; the run is refused if the intent changed since. Omit to skip that check. |
| `intent_overrides` | `none` | Array of per-net overrides such as [{"net":"GND","role":"ground","width_mm":0.5}]. Keys: net (required, must exist, once), role (ground, power, diff_pair, clock, high_speed_bus, reset_strap, signal, analog_sensitive, switch_node, high_voltage or rf_protected), width_mm, min_width_mm (not above width_mm), max_skew_mm (0 allowed), current_a (positive), layers (copper layer names for the new tracks of the net, no power layer), protect, skip, soft. Unknown keys are refused. Omit to use the inferred values. Requires intent true. |
| `plan_only` | `false` | Read the board and the rules and report what a run would route and how, without searching or changing anything. |
| `retry` | `false` | After the requested run, search the failed connections again: in another order and, for shove and plane_cost that you omit, across reference plane gaps, shoving the copper this run laid, and both. When connections stay refused by copper this run laid, route the whole request again from the original board with the refused nets first. Masks and max_seconds still apply. Only an attempt that connects more, loses none and adds no violation is kept; retry lists the attempts. |
| `continue_id` | `none` | The continue_id of a run that stopped early: route the connections it did not try. Only max_seconds may be given with it. Omit for a new run. |
