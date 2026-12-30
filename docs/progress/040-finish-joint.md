# OpenRX paired exits

The automatic run j4 closed 136/136 on the same input as 4de5c43a0d. KiCad 10.0.8 found zero gaps, zero errors and the same 92 warnings by type, description and item IDs. All 94 drills cleared 491 pad shapes by at least 4.271 µm. The arena found zero broken joins, lost shapes or lost locked copper. Readback found zero unjoined connections and removed no dangling copper.

The arena counted 136 gaps before routing. The command's internal plan lists 135 requests, of which 132 routed directly. Its three failed attempts also appeared in en3. The board reports zero opens after refill, independently confirmed by KiCad.

## Automatic comparison

Both runs used two cores per board, the same five input hashes and a 900 s limit. All five passed full checks, refill, connectivity readback and independent drill and warning comparisons. All ten source checks passed. See /tmp/pockets/summaryj4, joint/checks4, /dev/shm/pockets/j4 and `python3 enverify j4`.

| Board | en3 seconds | j4 seconds | j4 joins | Warnings |
| --- | ---: | ---: | ---: | ---: |
| OpenRX | 266.42 | 293.17 | 136/136 | 92 |
| Falera | 87.59 | 83.43 | 235/235 | 143 |
| PIC | 7.22 | 6.41 | 86/86 | 63 |
| Sonde | 0.84 | 0.72 | 48/48 | 25 |
| Mixer | 6.22 | 5.59 | 173/173 | 120 |

All four control copper hashes matched en3. OpenRX changed from cb2a1f4671 to a67f645f5f8169e4e2069e9b5fd15333a2dbbb0d7d315925a8053ddbe33b856a. OpenRX took 26.75 s longer. A separate set of timing trials began while it was routing.

## Six nets

On kelvin-c-3 in /tmp/pockets, source /tmp/channel040/env and export PYTHONPATH=.:/tmp/rxs:$PYTHONPATH. Run `python3 joint/near.py`, `python3 joint/proof-near`, then `(cd joint && bash check near136)`. Run `sed 's@en136@near136@g' joint/verify | python3` to compare the warnings, project and board expressions outside segments and vias. Keep enbase and the en0 input under /dev/shm/pockets.

The saved joint/near136 has SHA-256 6a7735389dcd36c457e50be01a2793f5c4ff1fbdc1f282f77ae073bf1a77f997. KiCad refill found zero gaps, zero errors and 92 warnings. All warnings matched en0 by type, description and item IDs. All 94 drills cleared 491 pad shapes by at least 4.271 µm. The project bytes and other board expressions matched. This script picks branches and sites by hand.

RX leaves through a 600 µm gap between U3.16 and U1.8. Its hole centre at (106.775, 113.280) is exactly 300 µm from each pad. TX takes the old reset via site. At the far end RX turns towards (110.300, 104.475), which keeps T2.10 on ground without an extra via.

MISO runs on three layers. Its new via at (106.001, 112.458) touches the front trace and shortens the back trace to 0.511 mm. That releases the old MISO site for MOSI. Reset takes the eastern MOSI site. BUSY runs west to a new site beyond the inductor. This leaves the clock, power, ground and CHIP_EN alone.

## Rejected orders

- joint/west moves CHIP_EN to (102.86, 110.91). The first BUSY site at (105.415, 115.030) isolated C20.1 and U3.13 on the front after refill. The second site at (105.100, 116.245) preserved ground. joint/island finds the isolated group in the saved KiCad refill.
- joint/east136 kept CHIP_EN by moving the three-layer MISO via. It passed with 95 drills but left a 33.142 mm MOSI detour on In1. Routing both enable signals and MOSI before BUSY in joint/small.py shortened that link to 11.645 mm on In2. BUSY took 15.046 mm. joint/near.py then removed the extra ground via.
- Removing only the front crystal trace opened an eastern path, but that path cut off the crystal pad. Moving the northern clock via up 35 µm cleared the front path but violated pad clearance.

## Grid replay

In the same environment, `python3 joint/astar.py` uses the 45 µm face and 90 µm inner steps from pocket.rs on the six-net proof. It selects the via sites by hand. The regular grid places MISO at (106.000, 112.455) and RX at (106.775, 113.275). All fifteen legs found paths. `cd joint && bash check astar` found zero gaps, zero errors, 92 warnings and 94 clear drills. See astar.routes and astar.log.

The MISO junction has short loops on the front and In4. Walking each leg until the next fork stops 45 µm from the via. Instead, cut the local connected segments up to the first outgoing end on each layer, retaining the original width. The remaining front and In4 ends are (106.000, 112.330) and (106.675, 112.645). The back ends of both MOSI branches are 20.6 µm apart on the same pad.

The first destination on the 22.5 µm grid is (110.2775, 104.475). With that site, joint/order1.py sent BUSY through the inner layer first. MOSI ran out of points at 4,500 and KiCad saw one gap and a dangling via. joint/order2.py routes BUSY last with the same sites. KiCad saw zero gaps, zero errors and the original warning counts. Both runs kept the 4.271 µm minimum drill clearance.

## Engine trials

Run `bash /tmp/pockets/enbuild NAME` at the synced root. It uses the perf build under /dev/shm/pockets/target. Do not build under ~/target on c-3. The data disk had 357 MB free and the RAM disk had 6.8 GB free before j2.

j1 found the MISO junction and three nearby sites for its new via. It took (106.000, 112.450), shifted BUSY to (105.100, 116.245), found 111 local exits and 283 remote sites and chose the same exits as order2. It ran BUSY first, as in order1. The inner MOSI link failed. See /dev/shm/pockets/j1/open/openrx/router/log.txt. Replaying those exact sites with BUSY last in joint/order3.py gave zero gaps and the 92 original warnings.

j1 reproduced en3 copper on all five inputs. OpenRX 135/136 in 280.86 s, Falera 235/235 in 87.49 s, PIC 86/86 in 5.84 s, mixer 173/173 in 5.59 s and sonde 48/48 in 1.06 s. All five passed full verification, refill, readback, drill audit and warning comparison. Sonde took 0.22 s longer than en3. See /tmp/pockets/summaryj1 and `python3 enverify j1`.

j2 puts BUSY last, checks every transferred via against its new net and shares the site search with the existing chain. All ten source checks passed on c-3 in /tmp/pockets/joint/checks2.

j2 and the diagnostic j3 still gave en3 copper, in 285.01 and 285.98 s respectively. The j2 run overlapped a baseline build. The j3 router/log.txt reports that the drill check passed but the router found copper at the old MISO site. In enbase, one In4 segment from (103.975, 112.465) to (104.020, 112.465) sits inside the via without sharing an endpoint with any of its In4 legs. The graph walk missed it. j4 includes eligible generated segments with both ends inside the old via on a layer being rerouted. It tries a reverse search if an inner connection fails in the forward direction.

## Paired control runs

On c-3, /tmp/pockets/joint/matched ran each control three times per version, two cores each, reversing launch order on the second pass. See matched4.log and m4.results. The baseline was a fresh perf build from `git archive 4de5c43a0d`. Its binary hash starts 405b6cd2, different from the saved en3 binary 32a26ccf. The trial used the j4 binary 70274fe5. All 24 runs matched the en3 input and copper hashes and passed the arena checks. The first round overlapped the end of the j4 OpenRX run.

Median wall seconds, baseline then j4, were 96.512 and 94.536 for Falera, 5.569 and 5.304 for PIC, 0.745 and 0.736 for sonde, and 3.685 and 3.688 for mixer. Mixer took 3 ms longer by median, within a range of 3.149 to 5.700 s. Its median CPU time fell from 5.293 to 5.233 s. The measurements show no consistent slowdown. They cannot establish an exact zero difference.

The perf target was 1.9 GB. The box is paused.
