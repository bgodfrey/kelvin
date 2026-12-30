# VME memory clock, 27 December

On kelvin-c-3, `/dev/shm/clock040/base` reproduces the lead’s contact fixes with the original stretch planner. Kelvin proposed 58 links. None had a broken length rule, five had a loose end and the full screen kept 39. The two coupling warnings were CK at 7.4815 mm and BCLK_B1_DBG at 5.4082 mm. The screen removed all three CK links. It kept all four DQS links.

KiCad used private copies of the stripped VME board with identical project and rule files. With `--refill-zones`, the stripped board and the 39 retained links each gave 284 reports. The 58 proposed links gave 306, adding 10 isolated copper errors, 10 dangling ends and the same two coupling warnings. All three runs reported 499 unconnected items. This count cannot establish which links joined.

Removing cached polygons without refilling gave 256 reports on the stripped board and 268 on the proposal. The difference was the ten dangling ends and two coupling warnings. Leaving stale fills in place gave 1,006 reports on the proposal, including 698 clearance and hole errors and 12 spurious length errors.

The long CK branch needs 18.8183 mm more wire. The first experiment tries one shared bend before splitting the gain across several. The short branch already meets its length rule, so the planner never calls stretch for it.

## Experiments

The `single` run replaced three bends with one on the first clear straight. Kelvin and KiCad both measured 6.3314 mm. The BCLK warning stayed at 5.4082 mm. Kelvin retained 39 of 58 links with zero broken length rules. KiCad reported 308 violations on the refilled proposal and 286 after screening. Two new dangling DQS1 vias survived screening. Axis-only placement, a narrower top and one less step of height left CK at 6.3314 mm. Skipping the first opening or widening the top by two steps returned to 7.4815 mm.

The lead approved testing the short branch in scratch. The base archive is `turn-src.tgz`, SHA-256 `d15a9561cd3250a175885cf56f13fd5e4c81caba796e59dde7a34097ade73a95`. In `branch`, prioritizing chip exits over resistor pads in the spanning tree removed a via pair. Kelvin then reported 7.2631 mm and four new gap warnings. Moving the stub to the end of the processing order gave the same result. Without the long bend, the same branch gave 8.4132 mm.

KiCad confirmed the four new gap warnings on the refilled branch proposal (312 reports). With the original topology, restricting the long bend to requests larger than two ordinary bends kept DQS2 unchanged. The two dangling DQS1 vias still survived the screen (286 reports on retained copper).

Restricting the shorter links to surface layers broke timing. Both surfaces left a 2.6853 mm deficit and the back alone overshot by 2.3361 mm. Both trials proposed only 55 links. Front alone proposed 58 but put CK over both limits, 5.4825 mm inside and 5.4187 mm outside. None retained more than 39.

## Decision

Leave the planner unchanged. No trial gained a link. The closest result without extra KiCad reports was `half`. For deficits above 6 mm it allowed twice the usual 3 mm of outward travel per bend. Kelvin and KiCad measured CK at 7.3042 mm and BCLK at 5.4082 mm. The same 39 of 58 links survived, with zero broken length rules and five loose links before screening. KiCad reported 306 on the proposal and 284 on retained copper, both with 499 unconnected items. Raising the allowance to three times the usual travel gave the same Kelvin measurements. Changing the chamfer by one grid step gave 6.3314 or 7.4815 mm and no extra links.

The route in `shift/log` explains why extending an existing U did nothing. On the short branch the directions were west, northwest, north and northeast. The two ends do not run in opposite directions. The [manual proof](040-finish-memory-pairs.md) starts east and returns west. A next experiment would have to reconsider the entry directions at both chip exits together with the length target. The current stretch stage receives those directions after the search has chosen them.

All runs used the lead’s isolated pair probe with full checking, four pinned cores, a 1,200 s planner budget and a 480 s process timeout. The probe stops after screening. No whole-board negotiation ran, so ordinary routing impact remains unmeasured. The last scratch binary in the perf target includes diagnostics and exits after the pair screen. Rebuild before using that target for an arena run. The box is suspended.
