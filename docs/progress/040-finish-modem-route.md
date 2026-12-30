# Sisu modem escape

Sisu stays at 394/396. The trial searched for a shared inner path before trying either half separately and reused the obstacle tiles between offsets. It preserved the copper but did not reliably save time. I removed the change. With fixed copper the modem exits cannot meet at the target pitch within 3 mm on the outer layers. LS1 has the separate ring obstruction in [the earlier work](040-finish-sisu.md).

The original whole-board replay reached 394/396 in 229.58 s wall on c4 cores 14 and 15 during shared builds. KiCad found no errors and 215 warnings. LS1.1 and J5.6 stayed open. The input was the direct result with the original fill polygons, from /var/tmp/sisu040/pre4/judged.*. The replay starts with four opens and measures recovery alone.

## Where the time goes

The 74.447 s difference between base and repeatpaired-open includes the entire run. A temporary timing build on the same replay restricted to the two RP nets took 25.58 s wall. It entered the escape pass for selected nets for this measurement only. The pass took 8.41 s including 2.29 s before the first search, 1.59 s in four failed single searches and 4.52 s on the pair. The last successful check and refill accounted for 3.56 s. KiCad again found only the original 215 warnings and two opens.

On the unrestricted four-open replay at 16029c929a with timing prints, the original order spent 11.950 s in escapes out of 190.874 s wall. The first refill and setup took 3.034 s, the four RP attempts 1.851 s, the two modem attempts 1.675 s and the paired search through final acceptance 5.390 s. The first 1.122 s of that last interval included all five offset searches and one rejected candidate. Reusing tiles and avoiding single attempts can only save a small part of the run here. This replay cannot measure the cost of checking hundreds of generated routes in the full arena log.

Without a concurrent build the paired-open binary replayed in 198.471 s. The trial took 175.201 and 211.500 s. Every replay produced the same 4,750 tracks and vias after sorting and stripping UUIDs, SHA-256 c3080803ae328ebdcd02e040648f3b7c43f951ab5b3e97caf35125e7edc9da52. The first trial refill also had 215 warnings, two opens and no errors.

## What a paired modem route needs

On the paired-open geometry, remove both modem tracks and vias from the obstacle model. Keep the pads. Expand foreign copper by the track radius plus 0.15 mm clearance with 0.0023 mm slack, and allow changes wherever the two reachable outer polygons meet a legal drill region. For each pad take the union of all reachable first via sites. At U14 the two sets are 4.568 mm apart, beyond the 4.23 mm available with 2 mm of uncoupled track per side and 0.23 mm pitch. J5.6 and U14.3 require at least 48.959 mm between first via sites. One extra outer change at each end still leaves 41.985 mm, beyond the 29.6117 mm class window for the inner run. With two changes the bound falls to 2.232 mm. It says nothing about a route with more changes.

I also tried an outer trunk 0.31 mm wide, with 0.003 mm clearance slack, 2 mm leads at each pad and unrestricted layer changes wherever the front and back free regions overlap. The two reachable regions stop 4.650 mm apart. Removing MODEM_V_INT tracks and vias reduces that to 0.398 mm. Removing VBATT tracks and vias instead connects the regions. Removing only front VBATT segments leaves 1.093 mm. Removing only back segments or only vias leaves 4.650 mm. None of the 12 individual VBATT items intersecting the 80 to 110 mm band connects the regions alone. These are bounds for a continuous outer trunk. The model ignores return paths and does not prove a legal replacement for the battery feed.

On c4 run reach.py, trunk.py, via.py, cuts.py, leads.py, localize.py and items.py in /dev/shm/modemroute040 with /var/tmp/sisu040/proof-paired as the argument and /var/tmp/kelvin-040-sisu-evidence on PYTHONPATH. The logs use the script names. Do not use the manual 395 result as a signal-quality target.

## Modem pad access

Clipping each reachable region to a 3 mm radius around its pad still leaves 0.4615 mm between the U14 exits on the back and 0.8954 mm on the front. At 2 mm the P side cannot reach a via. The nearest modeled site is 2.1181 mm from its pad centre. These are limits on a short approach for signal quality. The KiCad uncoupled length rule itself applies only to inner layers.

The localize.py probe clips the obstacles to those within 3.5 mm of either pad and reproduces both distances. It removes one generated net at a time. Only removing I_MIC_N, GND or VBATT lets the 2 mm regions overlap on either face. The items.py probe then removes one item at a time from those three nets. Only two of the eleven items allow overlap, the long back microphone trace and a diagonal front battery trace. The nearest ground segment alone still leaves 0.308 mm. At a 0.23 mm maximum pitch this excludes a single ground move in that model. Neither overlap demonstrates simultaneous paths or a replacement for the displaced trace.

The microphone pair already runs together for 90.29% of its length. Moving its negative half alone risks losing that. The next experiment should try moving the diagonal battery feed while keeping its width and every branch connected. A local move at U14 would still need a separate crossing of the central barrier. The reference modem pair runs together for 95.01% with 0.1431 mm skew. The manual witness in [the earlier experiment](040-finish-sisu-modem.md) differs by over 57 mm on the outer layers.

## Arena

The pair-first trial on c4 cores 14 and 15 finished in 869.238 s wall, 1175.860 s CPU and 879.1 MB peak, within 900 s. It reached 394/396. The paired-open record differed only in timing, identity and cause counts. Copper SHA-256 152d19facf35e6fd203d8b8b8411fca3f0c09e75f75b841ff2081696c45095e5, quality, warnings and openings all matched. No errors, broken joins, lost shapes or lost locked items. Independent KiCad refill found 199 library warnings, 12 off-centre tracks and four width warnings. All 784 drills cleared the pads. The inherited ground drawing overlap remains at (60.087, 94.975).

Both completed controls matched every record field except cost and identity. Koppar closed 171/171 in 42.165 s versus 41.890 s. Radian closed 496/496 in 13.745 s versus 13.438 s. Both had zero new errors and kept the same copper.

The two earlier runs took 895.343 s with a limit flag and 872.630 s without. The new run saved 3.392 s against the faster one but used 15.512 s more CPU. The run alone does not establish a speed gain.

## Reproduce

Use the private directory /dev/shm/modemroute040 on c4. The arena directory links only open and prepared. judge.py reserves cores 0 through 13 with private locks so the worker gets 14 and 15. The judge SHA-256 starts with 520d2b89ed54. The original path was archived during the run. The control run used /tmp/040-freeroute/judge2. Run from the box-sh environment.

```sh
taskset -pc 14,15 $$
cd /dev/shm/modemroute040
export TMPDIR=$PWD
python3 judge.py first sisu-sse-9 first-open
bash verify first
python3 judge.py first koppar-lte-modem,radian first-open-controls
python3 compare.py
bash whole first
bash check first
python3 equal.py
```

The trial patch against 16029c929a is first.patch in scratch. The old and repeat binaries are paired-open. The first and second binaries are the trial. Use fresh output directories on repeat runs. The inactive debug directory is back in place. All 522 SHA-256 checks and diff -qr passed.
