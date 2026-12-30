# VME-WREN timing bounds on storm

**Zero of the 29 gaps is proved unavoidable.** Six short command paths rule out two complete bottom-layer excursions on a continuous measured centreline. BG0 also rules out a series detour through R110. Neither restriction forces a gap. The best observed upper bound here is 29 timed gaps in a board with 127 total. Closing all 29 would leave 98 only if every other connection stayed unchanged.

## Count and endpoints

On kelvin-c-1 under `~/finish`, `runs/storm/vme/record.json` identifies copper b2e8aa882715 and a 1,200 s limit. I intersected the 69 nets with length rules in `router/said.json` with KiCad's 127 entries in `judged/judged.drc.json`. The resulting counts by net exactly match the 29 untried requests. Eleven byte nets have one gap each. Six command nets each have four isolated pads and three gaps. Their two chip paths per net bring the total to 23 constrained paths. No track, arc, via or zone names these 17 nets on either the stripped or judged board.

All names below start with `/DDR4-PS.`. Lengths are mm, rounded for display. The first pad is on IC14. The command rows end at IC13, then continue to the same pin number on IC5. The last column names pad 1 of the termination resistor. No rule sets delay in ps, skew or resistor branch length. Byte 2's optimum of 40.5 exceeds its hard maximum of 40.

| Net | IC14 | Destination | Allowed | Disc gap | 45° centre route | Resistor |
|---|---|---|---:|---:|---:|---|
| DQ0 | AH21 | IC13.G2 | 29.5–30.5 | 14.167 | 15.610 | |
| DQS_N0 | AG21 | IC13.F3 | 29.5–30.5 | 14.856 | 16.410 | |
| DQS_P0 | AF21 | IC13.G3 | 29.5–30.5 | 15.709 | 17.072 | |
| DQ8 | AG24 | IC13.A3 | 31–32 | 11.020 | 12.353 | |
| DQS_N1 | AG23 | IC13.A7 | 31–32 | 14.871 | 16.353 | |
| DQS_P1 | AF23 | IC13.B7 | 31–32 | 15.322 | 17.016 | |
| DQ16 | AH26 | IC5.G2 | 39–40 | 19.917 | 22.017 | |
| DQS_N2 | AF26 | IC5.F3 | 39–40 | 20.963 | 23.148 | |
| DQS_P2 | AF25 | IC5.G3 | 39–40 | 22.016 | 24.280 | |
| DQS_N3 | AF27 | IC5.A7 | 33–34 | 22.081 | 23.892 | |
| DQS_P3 | AE27 | IC5.B7 | 33–34 | 22.447 | 24.554 | |
| A11 | AA26 | IC13.T2 | 42.5–43.5 | 21.638 | 23.881 | R81 |
| A6 | Y22 | IC13.P2 | 42.5–43.5 | 22.363 | 24.406 | R76 |
| A8 | AA22 | IC13.R2 | 42.5–43.5 | 22.363 | 24.406 | R78 |
| BG0 | W24 | IC13.M2 | 42.5–43.5 | 20.878 | 22.944 | R110 |
| CK_N | W26 | IC13.K8 | 42.5–43.5 | 21.278 | 22.669 | R112 |
| CK_P | W25 | IC13.K7 | 42.5–43.5 | 21.278 | 22.669 | R111 |

All six IC13 to IC5 paths allow **16.5–17.5**. Each displacement is (+0.016520, −10.400500). The disc gap is 10.000513 and the 45° route is 10.407343. IC14 pads have radius 0.225 and both memories 0.200, all on F.Cu. No pad-to-die length was present. The disc gap subtracts both radii from Euclidean distance. It bounds continuous planar travel even with arbitrary angles and arcs. The project has no explicit angle constraint. For absolute offsets u ≤ v, the axis and diagonal construction costs v + (√2 − 1)u. It gives an obstacle-free example only. Every path still falls below its minimum with that construction and one full return trip through the board.

## Layer budgets

Height accounting is on. Each rule applies across all twelve signal layers. For a single trip from F.Cu to one layer and back, subtract the following from **both** ends of the window to get the planar range. F.Cu costs zero. In1 through In10 cost 0.292, 0.734, 1.008, 1.450, 1.741, 2.011, 2.302, 2.744, 3.018 and 3.460. B.Cu costs 3.752. For other paths sum the absolute changes in depth, using half these return costs as depths.

The stack has 1.626 dielectric and 0.250 copper. The nominal 1.896 includes two 0.010 masks. Kelvin's KiCad port in `pcb/board_stackup.rs` counts outer copper in full, half the destination inner foil and no mask. The matched-length calculator optimises via spans to contacted layers. A drilled through hole alone does not imply a 1.876 charge.

A short command path using In2 and returning needs 15.766–16.766 planar. Using B.Cu instead needs 12.748–13.748. Four full crossings leave at most 9.996, **0.004513 below even the disc gap**. This narrow exclusion assumes continuous planar travel charged to one rule and four fully counted spans. It is a geometric inequality, not a guarantee about KiCad rounding, overlapping copper, free motion inside intermediate pads or shared items assigned to another rule.

## Where to route

- Join BG0 from IC13.M2 (173.498800, 200.600665) to IC5.M2 (173.515320, 190.200165), then branch to R110 (179.089290, 186.175315). Even allowing free travel inside the resistor pad, the two distances to its centre minus 0.400 and twice its half diagonal √(0.310² + 0.290²) total at least 21.0969. That exceeds 17.5 by 3.5969 before any layer change. This excludes a fully counted series path through the pad. The same lower bounds through R81, R76 and R78 are 10.217, 13.340 and 11.329. None excludes a planar route.
- Keep the clock together between the chips. The bottom pads R112 (172.314770, 186.301255) and R111 (171.385930, 187.310755) can take separate branches. Even a series route through their centres with one bottom return costs only 14.490 and 14.584 respectively in the empty 45° model. Reserve space to add length. Pair widths are 0.115 outer and 0.100 inner, gap 0.1–1 and uncoupled maximum 5 per applicable rule. The 0.800 chip pitch allows a 0.685 outer gap on parallel exits. This proves no coupling percentage.
- Reserve tuning space early for DQ8 from (161.127820, 210.674395) to (164.698800, 199.800665). Even a bottom return on the direct 45° construction needs another 14.895 mm to reach 31. The [earlier tuning run](040-finish-tune.md) cleared the length errors on DQ0, DQ8 and DQ16 among eight selected nets. It did not retain storm's neighbours.

Keep the two command paths distinct at IC13. Check each completed path against its own minimum and maximum. An unfinished branch can still grow. The [path-order proof](040-finish-length-oracle.md) shows why a passing traversal cannot certify shared copper. Prefer a single contact path without shortcuts and remeasure after adding branches. None of these estimates establishes simultaneous escape, clearance, tuning room or a valid routed board.

## Reproduction

On c-1, run `cd ~/finish/vme-bound && (ulimit -v 165000 && python3 verify.py)`. This runs survey.py, checks all 46 pad UUIDs against the stripped input, prints coordinates and distances, and streams the judged board with zstdcat. The base and decompressed storm inputs matched by SHA-256 (a3890732d14e), as did the project (202dbdc998da) and rules (90f428d65948). No router or DRC ran for this analysis.

## Fixed geometry at d0feb808d2

**The whole-board lower bound remains zero.** Every one of the 356 pads on IC14, IC13 and IC5 belonging to nets left open by tide-full-v can reach a through via at the same time. KiCad 10.0.8 found no new error after refill. This rules out a shortage of exits at those pads as a proof of unavoidable gaps. It leaves the paths between exits, including their lengths and interaction with other nets, unresolved.

I used the stripped input above, with the same three hashes. The 150 gaps in both record.json and the judged report span 82 nets. The classmore.py split is 56 on nets with pours, 55 other, 16 paired and 23 timed. Of the 111 distinct chip pads named directly in these gaps, 70 are on IC14, 23 on IC13 and 18 on IC5. The larger set includes every pad on those chips on the same 82 nets, including pads omitted from the gap descriptions. It covers 67 nets and splits 253, 52 and 51.

### What defeats the cut

I tried four diagonal offsets of 0.4 mm in each axis. I filtered out sites within 0.325 mm of a nearby back or through pad's bounding box, then matched pads to distinct sites. Of the 111 named pads, 76 had four choices, 12 had three, 20 had two and three had one. Even the single choices at IC13.T9 and IC5.T9 (P1V2) and IC14.AA14 (P3V3) fit together. All 25 chip pads on the nine timed nets fit too. These are DDR4-PS.CK_P, CK_N, BG0, CASN, BA1, A6, A0, DQ11 and DQ1.

The matching covers 348 of 356. Seven pads have no candidate in that model. One more 0.8 mm straight section reaches a site for each of IC14.B17, N14 and P11 (GND), B22 (MGT_0V85), H20 (P3V3), P4 (MGT_1V2) and IC5.L9 (P1V2). Move M4's site 0.8 mm left for P4. The eighth pad, IC14.R2, can share adjacent R1's ground via. R2's two candidate sites were occupied by SFP0.RX_N and SFP0.RX_P. This preserves both signals.

That layout split an isolated PSADC_AGND fill on L5 into two. Adding exits at IC14.T12 and W20 connected the fill. The final 357 through vias and 365 front tracks reduced isolated copper errors from 28 to 18. The same seven padstack errors remained. Comparing multisets of error type and ordered item UUIDs gave zero additions. Both unconnected reports hit 499. No completion count follows from that cap. The run excluded warnings and did not test pair coupling or the arena guard.

### Other possible cuts

The indexed named pads on the 82 nets showed no different-net centre coincidence within 0.001 mm on a common face, unlike Zynq. The index keeps one pad per reference and number, so it cannot exclude every overlap. Six judged mask bridges involve FTG1 through FTG6, all without a net. Of five keepouts, only the rectangle at x 201–222.5, y 310.5–312.5 forbids both tracks and vias. The rules impose no via count. The [94 path distances](040-finish-bound.md) and layer budgets above leave at least one length-compatible unobstructed construction per path before tuning. Neither establishes simultaneous routes.

Of the 15 nets outside this construction, 11 have only front pads in the index. USB_D_P, VMEPX.IACK_N and P12V have through pads. The remaining net, /io_drivers_fp/bank1/EN5, has four front pads and one back pad. It needs a layer change, with no proof that every site is blocked. No search failure with retained trial tracks enters the bound.

### Replay

On kelvin-c-1 use a fresh private directory with one core. Set `v=~/finish/runs/tide-full-v/vme` and copy `"$v"/router/board.kicad_*` there. Run the command below before and after running the Python block once in that directory, changing the output name. The script edits the private copy. Its board SHA-256 starts with `a423ffd4c0767834` on both the initial and replay runs.

```sh
timeout 150 "$KICAD_CLI" pcb drc --refill-zones --format json --severity-error -o test.json board.kicad_pcb
```

```python
import re,math,collections,json,os
b=open('board.kicad_pcb').read()
P={}
S={}
for f in b.split('\n\t(footprint ')[1:]:
 f=f.split('\n\t)')[0]
 def at(t):
  x,y,a,*_=list(map(float,re.search(r'\(at ([^)]+)',t)[1].split()))+[0]
  return complex(x,y),a
 z,a=at(f); r=re.search(r'property "Reference" "([^"]+)',f)[1]
 for p in f.split('\n\t\t(pad ')[1:]:
  p=p.split('\n\t\t)')[0]; n=re.search(r'\(net "([^"]+)',p)
  if not n:continue
  w,d=at(p); t=z+w*complex(0,-1)**(a/90)
  h,j=map(float,re.search(r"\(size ([^)]+)",p)[1].split());S[r+"."+p.split(chr(34))[1]]=(h/2,j/2) if d%180==0 else (j/2,h/2)
  P[r+'.'+p.split('"')[1]]=n[1],t,re.search(r'layers "([^"]+)',p)[1]
v=os.path.expanduser('~/finish/runs/tide-full-v/vme/')
O=json.load(open(v+'record.json'))['open']
N={re.search(r'\[(.*?)\]',i['items'][0]['what'])[1] for i in O}
T={x['net'] for x in json.load(open(v+'router/said.json'))['spec']['nets'] if 'length' in x}&N
a=[]
def xy(z):return '%.6f %.6f'%(z.real,z.imag)
def via(n,t):a.append(f'(via (at {xy(t)}) (size 0.4) (drill 0.2) (layers "F.Cu" "B.Cu") (net "{n}"))')
def line(n,t,u,l='F.Cu'):
 w=.115 if l=='F.Cu' and any(x in n for x in ('.CK_', '.RX_', 'WR_CLK.', 'BCLK_B2_')) else .1
 a.append(f'(segment (start {xy(t)}) (end {xy(u)}) (width {w}) (layer "{l}") (net "{n}"))')
def save():
 print(len(a));open('board.kicad_pcb','w').write(b[:b.rfind(')')]+'\n'.join(a)+')\n')
A={k for k,(n,t,l) in P.items() if n in N and k.split('.')[0] in ('IC14','IC5','IC13')}
D=set()
for i in O:
 for j in i['items']:
  m=re.search(r'Pad (\S+) .* of (IC\d+) on',j['what'])
  if m:D.add(m[2]+'.'+m[1])
def clear(u,k):
 n,t,l=P[k];h,j=S[k]
 return math.hypot(max(0,abs((u-t).real)-h),max(0,abs((u-t).imag)-j))
B=[k for k in P if P[k][2]!='F.Cu']
M={}
for k in sorted(A):
 n,t,l=P[k]
 M[k]=[complex(round(u.real,6),round(u.imag,6)) for d in [.4+.4j,.4-.4j,-.4+.4j,-.4-.4j] for u in [t+d] if min((clear(u,j) for j in B if abs(t-P[j][1])<4),default=9)>.325]
U={}
def aug(k,seen):
 for u in M[k]:
  if u in seen:continue
  seen.add(u)
  if u not in U or aug(U[u],seen):U[u]=k;return True
 return False
for k in sorted(A,key=lambda k:(k not in D,len(M[k]),k)):aug(k,set())
for G in (A,A&D,{k for k in A if P[k][0] in T}):
 print(len(G),collections.Counter(len(M[k]) for k in G),len(G-set(U.values())),sorted(G-set(U.values()))[:30])
U[148.72782+226.274395j]=U.pop(149.52782+226.274395j)
for u,k in U.items():
 n,t,l=P[k];via(n,u);line(n,t,u)
for k,d,e in [('B17',1+1j,1),('B22',1-1j,-1j),('H20',1+1j,1j),('N14',1+1j,1),('P11',1+1j,1),('P4',-1-1j,-1),('L9',1+1j,1j)]:
 n,t,l=P[('IC5.' if k=='L9' else 'IC14.')+k];w=t+.4*d;u=w+.8*e;line(n,t,w);line(n,w,u);via(n,u)
line('GND',P['IC14.R2'][1],P['IC14.R1'][1])
for k,u in [("IC14.T12",152.72782+219.874395j),("IC14.W20",155.12782+214.274395j)]:
 n,t,l=P[k];line(n,t,u);via(n,u)
save()
```
