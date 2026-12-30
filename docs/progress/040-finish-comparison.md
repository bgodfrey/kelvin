# Router controls for 0.4.0

A strict win on all 41 boards is impossible by connection count. Freerouting already has zero open on 13, including seven with no new errors. The best archived Kelvin results on matching inputs beat the lowest recorded Freerouting open count on 26 boards, tie on 12 and trail on three. This compares historical counts, including faulty Freerouting boards. It does not score a new build.

## What to run again

- Run the candidate on all 21 core and 20 open boards. Keep both hashes and the judged files. No run here proves what the 0.2.6 release binary or a new build does.
- For a single historical Kelvin binary, 7f30211e03 covers both sets across the 7a875c475b folders. It closed 19 core and 12 open boards. Repeat vme, pcb-designs, maxi030 and ocellus on the exact inputs below. Repeat zynq7035-hardware because two time-limited attempts left 465 and 1,243 open. For the newer 6375297014 binary, 12 core and 11 open boards have results. Missing core boards are video, qa8909, qa22475, qa5102, qa6039, qa25101, mixer, pic and sonde. Missing open boards are sc14cvmdect-devboa, mochi, scan2000, pcb-designs, maxi030, echoguard-8, bldc-motor, ocellus and openairscope.
- Use the two Freerouting best-u archives as historical controls only. Their error-free rows cover 6 core and 11 open boards. The other 24 demonstrate raw completion only. For a current exporter comparison repeat both sets with the same bridge and judge. The cut-out and physical-clearance update 3d87fb9054 has only two core and six open cut records here. Rejudging an old board cannot correct the input Freerouting received.
- First check koppar-lte-modem and radian, where Freerouting left two open against three. An older 18b7013ac8-open result left one on radian under the older join check. Rejudge it before accepting three as the regression target. On neo-81 Freerouting closed everything with 29 new errors. Kelvin left three. On thor and vme recount the input before publishing percentages. On vme the old 526-open result gained 12 errors on rejudging. The 621-open control is clean.

## Reading the records

On 26 December I read 554 rows from 47 records.jsonl files on kelvin-c-4 under /data/home/arena/runs. I used only directories matching `^(?:[a-f0-9]{10}|f|k)-(core|open)(?:-[a-z0-9]+){0,2}$`. No routing or fresh KiCad checks ran. The ignored local file `target/baseline.tsv` has 41 rows with full remote paths, binary and board hashes, recorded commits, dirty flags, wall times and limits. The local `target/controls.json` holds the reduced source rows. No board files are included.

Use `f-core-best-u/records.jsonl` and `f-open-best-u/records.jsonl` as input anchors. Match identity.set, board, variant all, KiCad 10.0.8, cores, limit_s, input.source_sha256 and input.input_sha256. The first digest covers the source board and available project and rules. The second covers the prepared board. All source digests agree per board. Seven prepared hashes differ. Exclude 7a875c475b on vme, ocellus, pcb-designs and maxi030 and c2e0e61dd7 on vme, royalblue and qa14559. Every board still has an exact match.

Core used 4 cores and 1,200 s. Open used 2 cores and 900 s. Kelvin ran pcb autoroute with the arena limit and no extra router arguments. The judge supplies --not-hv for flagged nets where supported. The arena note records Java 25 and Freerouting 2.6.0, jar SHA-256 `a2929fe37767a71d119f52ac99a1615a9aa2b0538742fa514ddafd72a7785729`. Empty arguments select planes first, stagnation limit 40, patient optimizer and improvement threshold 0.5. Thor and royalblue in best-u explicitly disable fan-out. Eight best-u records report unread rules. The comparison cannot establish that every constraint reached the external router.

The judge writes its own commit even when rejudging. Both best-u files say dca1cc44cd, dirty. Kelvin folder prefixes and binary SHA-256 prefixes pair as 29742f79e1/1df66f2148, 757756ad25/c652e05755, 7a875c475b/7f30211e03, c2e0e61dd7/abbdd68421 and fb4b44ccee/6375297014. Some later records say f16aff1214 for different binaries. These are archive labels, not verified source-to-binary builds.

For K take the fewest exact result opens among matching Kelvin rows with the per-net joins_broken map, no broken joins, no lost locked copper, no router failure and zero new errors. Prefer no time limit hit, then a clean tree, then fb4b44ccee, then lexical run name. This combines binaries. Older scalar join records are excluded. The 29742f79e1 core run and its rejudge failed on qa8909. Four older open runs (18b7013ac8, 28d644b556, 757756ad25 and d33358375e) failed at the limit on zynq7035-hardware. The 757756ad25 rejudge repeats that failure. Their fallback input counts are not routed results.

## Per-board controls

F is best-u. E counts new Freerouting errors, 283 core and 408 open. The earlier best files reported 271 and 391. T marks hit_limit with a usable result, 10 F rows per set and two K rows per set. It does not mean a missing board. ≥ marks a censored open count. KiCad also capped track_width and via_dangling on vme and zynq7035-hardware, and via_dangling on maxi030. Do not treat capped category totals as exhaustive.

Strict gives the largest open count guaranteed to beat every recorded F count, even one with faults. It uses the lowest reported F count minus one, including older f-core-1200 results for vme (1,735), video (144) and qa22475 (4). Tie only means zero is the best possible count. Closed is the lower bound on connections completed in a clean example, input opens minus the better clean K or best-u count. This demonstrates feasibility, not optimality. It does not certify the function of coils on qa22475.

| Board | Input | F | E | K | Kelvin run | Strict | Closed |
|---|---:|---:|---:|---:|---|---:|---:|
| vme | ≥3745 | 1998T | 204 | 621T | fb4b44ccee-core-vme | 1734 | 3124 |
| thor | ≥2347 | ≥2071T | 2 | 2T | fb4b44ccee-core-thor | 2070 | 2345 |
| video | 1345 | 147T | 2 | 0 | c2e0e61dd7-core-light | 143 | 1345 |
| tinytapeout | 352 | 20T | 1 | 0 | fb4b44ccee-core-light | 19 | 352 |
| coldfire | 478 | 1 | 0 | 0 | fb4b44ccee-core-light | 0 | 478 |
| onair | 316 | 11T | 13 | 0 | fb4b44ccee-core-light | 10 | 316 |
| cm5 | 208 | 0T | 4 | 0 | fb4b44ccee-core-light | tie only | 208 |
| royalblue | 146 | 11T | 0 | 0 | fb4b44ccee-core-light | 10 | 146 |
| qa8909 | 296 | 3 | 14 | 0 | 757756ad25-core-u | 2 | 296 |
| qa22475 | 95 | 6T | 1 | 0 | 29742f79e1-core-u | 3 | 95 |
| qa14559 | 240 | 6T | 22 | 0 | fb4b44ccee-core-light | 5 | 240 |
| qa5102 | 132 | 0 | 1 | 0 | c2e0e61dd7-core-light | tie only | 132 |
| qa11814 | 244 | 0 | 0 | 0 | fb4b44ccee-core-light | tie only | 244 |
| qa22826 | 147 | 27T | 1 | 0 | fb4b44ccee-core-light | 26 | 147 |
| connect | 182 | 0 | 0 | 0 | fb4b44ccee-core-light | tie only | 182 |
| qa6039 | 89 | 1 | 5 | 0 | 29742f79e1-core-u | 0 | 89 |
| qa25101 | 89 | 1 | 1 | 0 | 29742f79e1-core-u | 0 | 89 |
| mixer | 173 | 0 | 1 | 0 | 29742f79e1-core-u | tie only | 173 |
| stickhub | 128 | 0 | 11 | 0 | fb4b44ccee-core-light | tie only | 128 |
| pic | 86 | 0 | 0 | 0 | c2e0e61dd7-core-light | tie only | 86 |
| sonde | 48 | 0 | 0 | 0 | 29742f79e1-core-u | tie only | 48 |
| apple-iie-mmu-3v3 | 200 | 44T | 0 | 16 | fb4b44ccee-open-light | 43 | 184 |
| sc14cvmdect-devboa | 106 | 1 | 0 | 0 | 7a875c475b-open-light | 0 | 106 |
| mochi | 673 | 0 | 0 | 0 | 7a875c475b-open-light | tie only | 673 |
| falera | 235 | 2 | 1 | 0 | fb4b44ccee-open-light | 1 | 235 |
| scan2000 | 301 | 4 | 0 | 0 | 7a875c475b-open-light | 3 | 301 |
| meshsat-fieldkit | 900 | 386T | 4 | 0 | fb4b44ccee-open-light | 385 | 900 |
| raidens01 | 91 | 6T | 1 | 0 | fb4b44ccee-open-light | 5 | 91 |
| neo-81 | 400 | 0T | 29 | 3 | fb4b44ccee-open-light | tie only | 397 |
| pcb-designs | 263 | 1 | 0 | 0 | 29742f79e1-open | 0 | 263 |
| maxi030 | 1413 | 248T | 0 | 0 | 29742f79e1-open | 247 | 1413 |
| openrx | 136 | 23T | 2 | 9 | fb4b44ccee-open-light | 22 | 127 |
| koppar-lte-modem | 171 | 2 | 0 | 3 | fb4b44ccee-open-light | 1 | 169 |
| radian | 496 | 2T | 0 | 3 | fb4b44ccee-open-light | 1 | 494 |
| echoguard-8 | 331 | 0 | 0 | 0 | 7a875c475b-open-light | tie only | 331 |
| bldc-motor | 152 | 0 | 2 | 0 | 7a875c475b-open-light | tie only | 152 |
| argos-demo-board | 133 | 1 | 1 | 0 | fb4b44ccee-open-light | 0 | 133 |
| ocellus | 661 | 17T | 0 | 2 | 29742f79e1-open | 16 | 659 |
| sisu-sse-9 | 396 | 77T | 53 | 18T | 757756ad25-open-u | 76 | 378 |
| zynq7035-hardware | 1243 | 990T | 315 | 465T | 7a875c475b-open-a | 989 | 778 |
| openairscope | 418 | 0 | 0 | 0 | 7a875c475b-open-light | tie only | 418 |
