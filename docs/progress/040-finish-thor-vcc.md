# Thor VCC, 27 December

The router skipped a connection between two copper fills before it laid any wire. KiCad later named a track and a pad on those same two pieces of copper. The dangling track belongs to a different signal.

## Where the gap came from

In c-1 `runs/alone-full-t/thor/router/said.json`, 2,886 planned connections passed and 60 were skipped, seven on VCC. The skipped F.Cu to F.Cu edge runs from (178.845062, 110.8695) to (177.708992, 123) mm. Those exact vertices occur on input zones `de1e4601` and `12402599` respectively. The first contains both ends of a new six-segment chain, (174.13, 109.25) and (175.43, 110.05). The second contains C43.2 at (174.365, 125.82). I checked point inclusion on both output boards.

The reported segment `e3bc1569-b8b9-5e5a-8d48-7df2f93d657e` sits between `9fce5369` and `1b8451df`. Both endpoints meet another segment exactly. KiCad lists it first and C43.2 (`1f96508c`) second. Its only dangling warning names `b06fb8a0` on /USB Hub/USBC3_D+, In5.Cu.

The input had no tracks or vias. Both outputs have 19,472. The routed and judged files have identical UUID order and identical bytes after removing filled polygon blocks. Routing changed the first VCC zone from one polygon to seven and the second from one to two. KiCad found the same open with the router's saved fills, the judge's saved fills and an independent refill. The judge's refill did not introduce it.

The log shows VCC split across zones before the 711.725 s offer (192 pair sections), VCC removal during salvage, then another zero-job offer at 768.611 s (188 sections). Neither offer reports whole-board opens. The history contains only the input. There is no evidence that the earlier board had zero gaps or that the later offer replaced it.

## Fix path

At `8d5abda389`, `pcb_route_auto.rs` filters zone edges before forming jobs. In `pcb_route_mesh/judge.rs`, `checked` scores only planned connections on meshed or windowed nets. The guard protects existing pad groups and excludes unconnected items from rule errors. In `pcb_route_auto_job.rs`, `land` counts all remaining edges after refill. Its one open agrees with KiCad.

This checkout skips recovery for an unchanged mesh result. The experimental run did enter recovery and logged `fused ... None`. In `pcb_route_auto/planes/islands.rs`, `bridge` requires two zone endpoints and a target fill named by the edge. A track and pad fail both filters. For an eligible skipped plane net with exactly two remaining clusters, look up fills by cluster membership regardless of which items represent the gap. Keep existing via anchors first. If none works, try a legal via inside each fill and a straight segment on a common allowed layer. Keep the existing rules, protection, refill, closure and guard checks. Compare residual board opens on the poured candidate before breaking checkpoint ties by pair count. Keep job counts separate.

## Independent repair

On kelvin-c-4 under `/dev/shm/kelvin-040-loose`, `final/add.py` inserts two 0.45 mm through vias with 0.10 mm drills at (175.15, 108.1) and (175.15, 124.1) mm and a 16 mm vertical In5.Cu track, width 0.10 mm, between them. Removing those three records reproduces the judged file byte for byte. The first trial in `repair` ended at y = 124.5 and left only 0.0573 mm to /SFP/SFP_LEDG where 0.10 mm is required.

In private project copies with the same rules, run `timeout 165 "$KICAD_CLI" pcb drc --format json --refill-zones -o refill.json judged.kicad_pcb`. KiCad 10.0.8 found one open in `control` and zero in `final`, so all joins hold. Both had the same three courtyard errors and 225 warnings. All findings except six width warnings matched by type, severity, description and sorted item IDs. The six matched by net, layer, measured width and limit. KiCad varied the nearby item IDs even between unchanged controls. Against the rejected trial every finding matched by ID except the clearance error, which disappeared. See `compare.py` and `verdict.py`. This proves a manual repair only. The experimental source and earlier checkpoint board were absent from the transfer.
