# VME length bounds on the base run

**No connection is proven impossible.** All 119 rows in router/said.json are time_limit, covering 69 nets. None of these nets appears in failed. The run stopped before searching them, so the evidence establishes neither 119 failed searches nor a positive floor on opens. record.json reports 119 time, 590 no path and 45 pour.

## What has to fit

The six length rules in router/board.kicad_dru describe 94 chip-to-chip paths. Each of 44 byte nets has one path. Each of 25 command nets has two paths and a fourth terminal on a resistor. These account for 75 open rows. Twenty command nets show IC13 to IC5 and IC5 to resistor. Five show IC13 to resistor and resistor to IC5. All 25 also show IC14 to IC13.

Each row below gives the largest distance in its group in mm. Capture subtracts both circular pad radii from the straight line. Octile uses straight and diagonal segments between centres without obstacles. Spare subtracts that octile estimate and two full board thicknesses from the maximum.

| Path | Count | Window | Straight | Capture | Octile | Spare |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| IC14 to IC13 command | 25 | 42.5–43.5 | 33.255 | 32.830 | 34.988 | 4.720 |
| IC13 to IC5 command | 25 | 16.5–17.5 | 10.401 | 10.001 | 10.407 | 3.301 |
| Byte 0 | 11 | 29.5–30.5 | 21.040 | 20.615 | 22.535 | 4.173 |
| Byte 1 | 11 | 31–32 | 17.769 | 17.344 | 19.141 | 9.067 |
| Byte 2 | 11 | 39–40 | 26.719 | 26.294 | 28.805 | 7.403 |
| Byte 3 | 11 | 33–34 | 23.614 | 23.189 | 25.548 | 4.660 |

All chip pads are on F.Cu. IC14 has radius 0.225 mm and the memory chips 0.200 mm. No pad-to-die length appears on these pads. The optimistic model allows zero layer changes and any corner rounding. A continuous centreline between pad discs cannot beat their Euclidean separation. The octile estimate is a sensitivity check, not a lower bound for rounded paths. The project enables height accounting. Two 1.896 mm traversals are an illustrative allowance, not a mandatory cost. In pcb/length_delay/length_delay_calculation.rs, replace_clipped_end reconnects the clipped trace to the centre. Subtracting the radii deliberately gives more freedom than that operation.

Even following the five apparent resistor detours, the two octile legs plus 3.792 mm give CK_P 14.624, CK_N 14.530, A8 17.254, A2 17.322 and A11 16.169 mm. A2 leaves just 0.178 mm under this model. These are distances through the resistor pad on the same net, not through the resistor body. An independent branch can avoid that detour.

## Why no pair contradiction follows

The clock and four strobe pairs have 0.800 mm pitch at every chip endpoint. The outer width of 0.115 mm gives a hypothetical parallel edge gap of 0.685 mm, inside 0.1–1 mm. Clock resistor centres are 1.372 mm apart, so parallel tracks at that spacing would exceed the maximum gap. This does not force 5 mm of separation. The outer and inner rules each cap uncoupled length at 5 mm. In crates/engine/src/pcb/drc/diff_pair_coupling.rs the check subtracts qualifying coupled length from the longer side per rule group. Endpoint distances cannot establish how much parallel overlap survives routing.

The clock legs have distinct windows. Applying both to one total would give a false contradiction. In crates/engine/src/pcb/connectivity/from_to_cache.rs planning assumes connectivity while checking uses the connected path. In pcb/drc/matched_length.rs each item gets the winning length rule and the checker groups by rule and net, counting track, via and pad-to-die lengths. Shared trunks may therefore change attribution. Byte 2 specifies an optimum of 40.5 above its maximum of 40. The checker compares min and max. Both polarities can target the same in-range value. No skew constraint appears in the supplied rules.

No routing or DRC ran. Obstacles, simultaneous fanout, via placement, tuning space to reach the minima and actual coupling remain unproved. The next experiment should check the two command paths separately and inspect the winning rule on any shared copper.

## Reproduction

Set D to the supplied c1/runs/base/vme scratch directory and run this Python 3 snippet. It assumes the indentation of this board export. The rotated R112.1 centre matches the recorded open at (172.314770, 186.301255).

```python
import json,math,re,collections,os
D=os.environ['D']+'/router/'
S=json.load(open(D+'said.json'))
N={a['net']:a for a in S['spec']['nets'] if 'length' in a}
P=collections.defaultdict(dict)
for f in open(D+'board.kicad_pcb').read().split('\n\t(footprint ')[1:]:
 r=re.search(r'\(property "Reference" "([^"]+)"',f)
 if not r or r[1] not in ('IC14','IC13','IC5'):continue
 x,y,*a=map(float,re.search(r'\(at ([^)]+)',f)[1].split());t=math.radians(-a[0] if a else 0)
 for p in f.split('\n\t\t(pad ')[1:]:
  p=p.split('\n\t\t)')[0];m=re.search(r'\(net "([^"]+)"',p)
  if not m or m[1] not in N:continue
  u,v,*_=map(float,re.search(r'\(at ([^)]+)',p)[1].split())
  assert 'smd circle' in p and 'F.Cu' in p and 'die_length' not in p and r[1] not in P[m[1]]
  P[m[1]][r[1]]=(x+u*math.cos(t)-v*math.sin(t),y+u*math.sin(t)+v*math.cos(t),float(re.search(r'\(size (\S+)',p)[1])/2,p.split('"')[1])
R=collections.defaultdict(list)
for n,s in N.items():
 for l in s['length']:
  k=l['rule'];a,b=('IC13','IC5') if 'IC13_To' in k else ('IC14','IC5' if k[-1] in '23' else 'IC13')
  x,y,r,i=P[n][a];u,v,q,j=P[n][b];d=math.hypot(x-u,y-v);h,w=sorted([abs(x-u),abs(y-v)])
  R[k].append((d,d-r-q,w+h*(math.sqrt(2)-1),l['max']/1e6,n,i,j,r,q))
for f in open(D+'board.kicad_pcb').read().split('\n\t(footprint ')[1:]:
 r=re.search(r'\(property "Reference" "(R\d+)"',f)
 if not r:continue
 for p in f.split('\n\t\t(pad ')[1:]:
  p=p.split('\n\t\t)')[0];m=re.search(r'\(net "([^"]+)"',p)
  if not m or m[1] not in N:continue
  x,y,*a=map(float,re.search(r'\(at ([^)]+)',f)[1].split());t=math.radians(-a[0] if a else 0)
  u,v,*_=map(float,re.search(r'\(at ([^)]+)',p)[1].split())
  P[m[1]]['R']=(x+u*math.cos(t)-v*math.sin(t),y+u*math.sin(t)+v*math.cos(t),r[1])
for k,L in R.items():
 print(k,len(L),[round(max(t[i] for t in L),4) for i in range(3)],L[0][3])
def octile(a,b):
 h,w=sorted(abs(i-j) for i,j in zip(a[:2],b[:2]))
 return w+h*(math.sqrt(2)-1)
for n,p in P.items():
 if 'partner' in N[n] and '_N' in n:
  print(n,{k:round(math.dist(v[:2],P[N[n]['partner']][k][:2]),4) for k,v in p.items()})
 if 'R' in p and any(e['net']==n and {e['from_name'].split('.')[0],e['to_name'].split('.')[0]}=={'IC13',p['R'][2]} for e in S['not_tried']):
  print(n,p['R'][2],octile(p['IC13'],p['R'])+octile(p['R'],p['IC5'])+3.792)
```
