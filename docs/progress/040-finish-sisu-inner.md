# Sisu modem recovery

A scratch route closes 395 of 396 connections with 23 new vias in place of the [earlier witness](040-finish-sisu-modem.md)'s 37. Only LS1 remains open. The automatic score is still 394/396. The new result uses the earlier witness's inner trunk and three of its four approaches.

## What blocks the shorter route

The input is the small two-core judged copy for sisu-sse-9 on kelvin-c-2. Its PCB SHA-256 starts with 1978d76ba352796e, identical to the earlier witness input. Work under /tmp/inner040 with PYTHONPATH=lib and OPENBLAS_NUM_THREADS=1. Use the private box-sh environment and a separate project copy for each refill.

At y = 96.1 mm on B.Cu, the 0.3 mm MODEM_V_INT segment at x = 60.687 and the 0.4 mm MODEM_RFCTRL1 via at x = 61.587 leave 0.150 mm between extreme legal track centres. Subtract 0.15 mm clearance and a 0.05 mm trace radius on each side. The two USB centres need 0.22 mm. This second narrow section survives removal of the MODEM_V_INT via at y = 95.8. On the 0.05 mm grid, cutting either section alone disconnects the same 118,186 connector-side and 28,246 device-side through sites. This is a grid result with fixed surrounding copper.

I reserved both exits at each end, then searched in both signal orders, charging 3 mm per layer change. The lowest count across 24 spatially separated combinations was 28 signal vias before checking the inner trunk. At the earlier witness exits a single back trace around (29.45, 79.1) or front trace around (30.5, 85.4) raised the second connector approach from four to 17 vias. The front passage lies between two pads 0.5 mm apart edge to edge. The scan approximates the outline, pads and hole clearances, and omitted the back track restriction under U11. Only the KiCad checks below establish actual clearance.

## Move the backlight between existing vias

The old backlight run starts at (32.337, 83.2) and ends at (25.212, 111.775). Moving it to either In1.Cu or In4.Cu opens a seven-via route from J5.6. The two backlight replacements use 0.15 mm tracks over 31.805 and 31.629 mm. Both keep the original vias. Each copy removes 14 modem vias and adds nine N, twelve P and two ground vias. Both private KiCad refills found zero errors, 199 library warnings, 12 off-centre warnings, four width warnings and one open at LS1. No dangling tracks or vias. The drill scan against 1,089 pads including custom primitives found zero hits among 793 vias and a minimum gap of 0.002461 mm. It excludes drawings.

Run python3 proof.py then bash verify. The inputs are b, orig, replay.py and the unchanged project and rule files. The route rows in lines replace the 21 connector-side P rows of orig with seven. The two PCB hashes start with e3092a46f9ee and f8dfa59f4985. Run python3 ~/finish/limited/drills.py proof on the copies in run-proof. The grid probes are geo.py, probe.py, path.cpp, run.py, scan.py, neck.py and relax.py. Compile path.cpp with g++ -shared -fPIC -O3 path.cpp -o path.so. The later outer-only search adds the U11 back restriction in outer.py.

## Keep the original N trace

A second scratch result also reaches 395/396. This one leaves N in place, adds 12 P vias and needs no ground via. Its PCB hash is f24a6263003ee1c3b36f7aa5f47d155a38659d2438ea13835155b8f3086c6889. KiCad counted the same 215 warnings, zero errors and one missing LS1 connection. The drill check found zero hits across 796 vias and 1,089 pads with the same minimum gap.

I grouped outer tracks into runs between through vias. I removed long runs temporarily, searched on both outer faces with the other modem trace fixed, then restored runs one at a time and searched again. The remaining six runs could move to inner copper between the same vias. On In1.Cu these were MODEM_RESET, SIM_IO, HEADSET_BUTTON and MODEM_RXD. On In4.Cu they were SIM_CLK and BACKLIGHT. A 0.05 mm grid with a 3.5 mm penalty per change supplied the P route. The diagnostic selected runs manually from the reduction output. It does not establish the quality of either signal pair or check reference planes.

Reproduce with python3 strict.py and bash v4 under /tmp/inner040. The earlier six and five attempts missed the U11 restriction on B.Cu and one broke SYS_INT_N. The long attempt had three clearance findings because it used the smaller partner clearance against a different USB net. The short attempt split ground. The corrected strict attempt keeps 0.15 mm from the other USB nets. The engine trial starts from generated copper only and uses the router's existing checks for the proposed transaction.

## Replace both modem traces with 15 vias

The best scratch copy is away0.05/judged.kicad_pcb. Its SHA-256 is 43ecdc93ef1eb05315ac038c93fcb18f8732a21acc1953292e33c16623573539. KiCad counted 395/396 connected, zero errors, the same 215 warnings and no dangling copper. The input had 784 vias and the result has 785. All 785 drills clear 1,089 pads, minimum 0.002461 mm. The input and output have no locked tracks or vias. This remains a diagnostic with one manually selected ground stitch. It does not prove coupling, reference planes or the arena result.

Both signal paths stay on the two outer faces. N drops from 135.185 mm to 93.353 mm and eight vias. P uses 86.848 mm and six vias. Trace lengths exclude via barrels. The length difference drops from 53.912 mm in strict to 6.505 mm. Inner copper carries eight displaced runs between existing vias. In1.Cu takes VIN_CHRG_DET, MODEM_RESET, SIM_IO, SIM_CLK, MODEM_TXD and one MODEM_CTS run. In4.Cu takes BACKLIGHT and a second MODEM_CTS run.

Run python3 minpair.py to compare restoration orders. The 8 mm threshold with P first left eight runs after restoration. In clear.py the selected run IDs reproduce that subset. Run python3 clear.py, python3 stitches.py and python3 away, then bash v11. The first copy crossed the FID5 clearance and came too close to a PHY via. Respecting both clearances left a ground split and a 0.0322 mm ground neck on F.Cu. Of the two ground stitches in the earlier witness, only the U14 stitch was needed. Simplifying F.Cu bends directly gave three clearance errors. Retaining bends near holes and moving those bends 0.05 mm away from the holes cleared the warning and all three errors. A second run with 0.08 mm also had one open and the same 215 warnings.

The files and measured copies are in /tmp/inner040/proof.tar.gz on kelvin-c-2. The grid scripts use Python, shapely 2.2.0, scipy 1.18.1 and numpy 2.5.5. Use the supplied m.npy for the original grid. The private KiCad command in verify is timeout 100 "$KICAD_CLI" pcb drc --refill-zones --format json -o full.json judged.kicad_pcb.

## Automatic experiment removed

The full stripped arena run retained **394/396**. The judged file matched the input to the probes byte for byte. Its copper hash is 152d19facf35e6fd203d8b8b8411fca3f0c09e75f75b841ff2081696c45095e5. The judge counted 0 new errors, 0 broken joins, 0 lost locked items, 0 lost shapes, 12 off-centre warnings and four width warnings. Both counts left two opens. It used 743.146 s wall, 1,075.256 s CPU and 872.46 MB peak without timing out. See arena2/records.jsonl and arena2/sisu-sse-9/router/log.txt in /tmp/inner040.

I hooked the experiment at the end of pocket::recover, before escapes. I grouped generated outer tracks by shared endpoints between two through vias, temporarily removed eligible runs longer than a sixth of the pad distance or 80 track widths, whichever was larger, and used the strict field search on both faces. Only runs that conflicted with the new path moved to inner copper. The N attempt considered 62 runs and moved 11. P considered 67 and moved 12. Both found replacement paths, but both failed is_clean with severed net 2. The router discarded both. The first attempt in arena1 ran the usual repair on an RP_USB_PHY_P proposal and panicked in pns_kicad_iface/sizes.rs at line 38 after 655 s. It gave no board. The second attempt rejected a split before repair. Neither trial belongs in the engine. No changed path remains for controls.

The best next experiment is a single transaction for both modem traces. Restore unused runs and test the rest one at a time before committing either signal. Prefer the shorter list of displaced runs over a cheaper path through many runs. Check displaced branches and permit only explicit stitching on severed pours before retrying the full check. No global impossibility follows from these failures.

The removed source is trial2.rs in scratch. From 7aa4baa625, apply the lead's Option fix to ordinary/sliver.rs, put trial2.rs in pocket/inner.rs, add mod inner to pocket.rs and use Ok(inner::recover(&mut pass, log, failed)? || changed) as its last expression. The box used the private checkout-line adaptation of box-sh and the commands below. Two previous-generation incremental cache files in /tmp/inner040 are linked from the first build. Leave them there. The second build wrote regular files on the target volume. The target measured 9.3 GiB.

```sh
export TMPDIR=/tmp CARGO_INCREMENTAL=1 CARGO_TARGET_DIR=/dev/shm/limited/target
cargo build --offline --profile perf -p kelvin-cli -p kelvin-app --bin kelvin
KELVIN_ARENA=$HOME/arena ~/finish/bin/judge2 router-arena --set open --board sisu-sse-9 --limit 900 --cores 2 --jobs 1 --no-pictures --kelvin /dev/shm/limited/target/perf/kelvin --out /tmp/inner040/arena2
```
