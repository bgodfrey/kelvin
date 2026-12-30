# Sisu modem pair

A private edit of the e6812258fa paired result closes 395 of 396 connections with zero KiCad errors. Only LS1.1 to FB5.2 stays open. No other net needs to move. This is a connectivity witness, not an arena run or a recommended USB layout.

## What changed

The arena router input has zero segments and vias. The source board in the corpus still has modem tracks, so use only the judged copy below. Remove the 69 segments and 14 vias of MODEM_USB_N. MODEM_USB_P has no tracks. Keep everything else and add 33 N segments, 65 P segments, nine N vias, 26 P vias and two ground vias.

The earlier dprobe/J5.5.final and J5.6.final cuts explain why removing N alone cannot fit two outer tracks. Without either modem route the B.Cu interval at y = 95.6 spans 0.1053 mm. Even with 2 µm more slack it spans 0.1100 mm, below the 0.22 mm required pitch. Cutting that interval disconnects each path in the outer model. An inner route avoids moving either MODEM_V_INT or VBATT.

I searched the two outer layers on a 50 µm grid with a 2 mm cost per layer change. I reserved the other via at each end, routed N first and then treated it as an obstacle for P. A 0.298 mm track center distance to the mate's via failed hole clearance at (35.75, 97.6). I used 0.330 mm and required both adjacent grid cells to be free on diagonal moves. The connector end uses sites 0.4 mm apart around (35.55, 97.6). The other end uses the same pitch around (58.85, 109). Offsetting the In4.Cu centerline by 0.111 mm each way gives 28.9904 and 28.9112 mm including the short approaches. Both fit the RP pair's class skew window. The 78.14 and 135.70 mm outer runs differ sharply. KiCad applies the pair rule only on In1.Cu and In4.Cu.

With both modem paths present the refill left three gaps. The two new ones were ground islands containing J5.4 and U14.2. I intersected their B.Cu fills with free drill space and placed ground vias at (25.35, 82.33) and (54.9, 129.97). Both gaps disappeared.

## Independent checks

The baseline and replay had 0 errors, 199 library warnings, 12 off-center warnings and 4 width warnings each. The replay adds one isolated +3.8V fill warning on B.Cu near (41.12, 67.81), beside the P transition and LCD wiring. I left it unresolved. The drill scan found no pad hits among 784 then 807 vias and 1,097 pad or drawing shapes. Both runs found the same ground drill crossing an exposed ground rectangle at (60.087, 94.975). The project and rule files matched byte for byte.

Input PCB SHA-256 `1978d76ba352796e8fc10c7912cd0cfa4d933c3257a180b6205e172f90bbb87f`. Replay PCB SHA-256 `3a870b4b61d78bf5b058c6a4ee178835ed17c46b5ff6c12b3c922ea7034a9bcd`. These hash the files before refill, unlike the arena copper hash.

## Kelvin implementation

In `pcb_route_auto/escapes/pair.rs`, `recover` currently expects opposite outer layers and unrouted mates. Both ends here are B.Cu. Try a transaction that removes only the mate's generated log entries and retains the old result until acceptance. Extend `escapes::search` to collect reachable through sites away from the pads. Bucket nearby site pairs by orientation and separation, then rank combinations by outer cost and distance to the existing class length window. Keep several candidates per region. The cheapest end sites in this probe could not accommodate both approaches.

Reuse `Pair::trunk` and `offset` with variable straight lead lengths to hit the window. Check both outer paths with ViaBan and RouterTool, refill and run `rejoin::stitch` on split nets before the final Joins check. Reject lost connections, disallowed copper and failed plane checks. Bound the search by the remaining job time. Kelvin's plane checks, runtime and automatic site ranking remain untested. Do not feed these coordinates to the router.

## Replay on kelvin-c-4

Use `~/kelvin-build/box-sh kelvin-c-4 --peek`. The existing scratch directory contains replay.py, lines, drc, before.json, test/full.json and the exploratory scripts. For a fresh replay, put the next two blocks in replay.py and lines inside the private directory. Each outer row ends at a through via. The 4 rows use the existing end vias.

```sh
taskset -pc 14,15 $$
cd /dev/shm/sisu-modem040
export TMPDIR=$PWD PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1
export PYTHONPATH=/var/tmp/kelvin-040-sisu-evidence
d=/var/tmp/sisu040
mkdir -p p test
cp "$d"/proof-paired/judged.kicad_{pcb,pro,dru} p/
cp p/judged.kicad_{pro,dru} test/
sha256sum p/judged.kicad_pcb
python3 replay.py
sha256sum test/judged.kicad_pcb
for dir in p test; do
  (cd "$dir" && timeout 90 "$KICAD_CLI" pcb drc --refill-zones --format json -o full.json judged.kicad_pcb && python3 "$d/drills.py")
done
```

```python
import re
from pathlib import Path
f=Path("p/judged.kicad_pcb").read_text()
def strip(m):
    return "" if '(net "MODEM_USB_N")' in m[0] else m[0]
f=re.sub(r'\n\t\((?:via|segment)\n.*?\n\t\)',strip,f,flags=re.S)
c=[]
def via(x,y,n):
    return f'\t(via\n\t\t(at {x} {y})(size 0.25)(drill 0.15)(layers "F.Cu" "B.Cu")(net "{n}")\n\t)'
for row in Path("lines").read_text().splitlines():
    tag,*v=row.split()
    n="MODEM_USB_"+tag[0]
    layer={"B":"B.Cu","F":"F.Cu","4":"In4.Cu"}[tag[1]]
    pts=list(zip(*[iter(map(float,v))]*2))
    for (x,y),(u,w) in zip(pts,pts[1:]):
        c.append(f'\t(segment\n\t\t(start {x:.6f} {y:.6f})(end {u:.6f} {w:.6f})(width 0.1)(layer "{layer}")(net "{n}")\n\t)')
    if tag[1]!="4":c.append(via(f"{u:.6f}",f"{w:.6f}",n))
c.extend([via(25.35,82.33,"GND"),via(54.9,129.97,"GND")])
Path("test/judged.kicad_pcb").write_text(f[:f.rindex(")")]+"\n"+"\n".join(c)+"\n)")
```

```text
NF 35.35 96.3 35.7 97.55 35.75 97.6
NB 31.3 86.65 32.3 88.3 34.1 89.8 33.95 95.3 35.35 96.3
NF 30.95 80.6 28.75 80.8 28.55 81.2 28.5 82.75 28.9 84.15 29.25 84.35 30.35 84.8 30.5 85.15 30.55 86.3 30.9 86.55 31.3 86.65
NB 23.9 74.95 26.25 75.8 30.95 80.6
NF 23.95 84.55 23.9 74.95
NB 23.941244 86.088799 23.95 84.55
N4 35.75 97.6 35.661 97.85 35.661 99.148224 38.713521 101.708404 48.579219 107.289 58.961 107.289 58.961 108.75 59.05 109
PB 37.8 97.5 35.7 97.95 35.45 97.85 35.35 97.6
PF 37.95 96.8 37.8 97.5
PB 43.3 94.5 42.6 95.3 37.95 96.8
PF 46.5 94.15 43.3 94.5
PB 47.45 92.3 46.5 94.15
PF 52.6 93.05 50.9 92.3 47.9 91.1 47.6 91.15 47.45 91.4 47.45 92.3
PB 56 94.75 54.25 93.05 52.6 93.05
PF 56.7 91.4 56.7 93.1 57.2 93.65 57.25 94.55 56.9 94.8 56.05 94.8 56 94.75
PB 56.15 90.85 56.7 91.4
PF 54.75 79.75 55.45 84.45 56.15 90.85
PB 51.1 76.8 54.1 79.45 54.75 79.75
PF 48.85 76.15 51.1 76.8
PB 46.25 76.15 48.85 76.15
PF 45.25 73.35 46.95 75.1 46.9 75.5 46.25 76.15
PB 43.75 69.6 45.25 73.35
PF 41.2 66.9 42.75 67.1 43.5 67.95 43.75 69.6
PB 37.15 64.15 37.55 64.45 41 66.65 41.2 66.9
PF 31.35 64.45 32.2 63.65 34.9 62.8 35.85 62.85 37.15 64.15
PB 28.5 64.65 31.35 64.45
PF 22.6 70.55 28.5 64.65
PB 23.941244 88.628799 23.05 86.2 22.7 76.25 22.6 70.55
P4 35.35 97.6 35.439 97.85 35.439 99.251776 38.586479 101.891596 48.520781 107.511 58.739 107.511 58.739 108.75 58.65 109
NB 58.7 137.05 61 134.5 61.1 119.9 60.55 110.5 59.05 109
NF 57.6 138.05 58.7 137.05
NB 55.472623 134.390236 57.6 138.05
PB 54.8 119.75 56.05 118 57.05 117.25 59.05 114.1 59.15 110.15 58.65 109
PF 50.25 128.55 54.8 119.75
PB 52.5 131.45 50.25 128.55
PF 54.6 130.5 53.55 131.6 52.7 131.65 52.5 131.45
PB 55.472623 132.490236 54.6 130.5
```
