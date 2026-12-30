# Off-grid pad exits

OpenRX improved from 127 to 131 of 136 connections. Both RXEN24 gaps closed with no new KiCad errors. Falera kept all 235 connections and identical copper.

## Full runs with 87902e02a3

On kelvin-c-3 the wider probe found opposing bounds 464.5 and 465.5 µm west of U7.6. Their midpoint put the 90 µm track at x = 115.985 mm. Three south and six north exits passed the segment checks. The judged board uses both directions, turning off the line at y = 106.520 and 104.595 mm. Both paths include the same 0.465 mm segment from the pad to the turn, with distinct UUIDs. Deduplication belongs in route assembly, outside this change.

The clean build repeated the traced copper hash on OpenRX (79681e7f3a263ff785ea275597627349282c91316eca4d2f6871fa1f1ab520e5). The five remaining gaps are +3V3, CTRL2, MISO, NSS_A and BOOT. The geometry check found zero overlaps between 89 via drills and 491 pad shapes. Falera matched the baseline hash below. Neither board broke a join or added a KiCad error.

Both ran with --limit 900 --cores 2 --jobs 1 --no-pictures. OpenRX took 161.54 s and Falera 78.96 s. All 10 cargo checks passed. No new tests. The box is paused with 415 MB free on /data. Under /var/tmp/slot-check, final-run holds records.jsonl and judged boards, wide-run holds the trace, and final-gates holds the checks. The tar copy reports the starting revision as dirty. No other boards ran.

## First trial

The first trial on OpenRX still had nine missing connections, including both RXEN24 gaps. The run took 66 seconds longer and added no KiCad errors. I removed the change and kept the evidence on kelvin-c-3.

## Full runs against f3a0507484

Both binaries ran with `router-arena --set open --board NAME --limit 900 --cores 2 --jobs 1 --no-pictures`.

| Board | Base | Candidate | New errors | Wall seconds |
| --- | --- | --- | --- | --- |
| OpenRX | 127/136 | 127/136 | 0 both | 231.70 to 297.74 |
| Falera | 235/235 | 235/235 | 0 both | 80.46 to 82.92 |

Falera had identical copper (SHA-256 c7d4380cc33f4628a7678b988b37d70fe68be7bf2f7dcf38bd374ddf539b79e0). OpenRX copper changed. Both judged KiCad reports still list U6.20 to U7.6 and U7.6 to R12.2. The candidate's judged board contains no vertex at x = 115.985 mm, the sole legal centre line for a 0.090 mm track with 0.090 mm clearance between these pads.

The candidate used opposing obstacle bounds to find a turn on pads without straight stubs. It checked each segment against the router's obstacle shapes. The final board alone cannot tell whether the search generated a legal exit and discarded it. Trace U7.6 through candidate generation, scoring and final acceptance before trying this approach again.

The paused box holds candidate.rs and run-{base,slot}-{openrx,falera} under ~/finish/slots. Each run includes records.jsonl and the board's judged/judged.drc.json. The earlier physical proof remains in ~/finish/openrx/report.md.

## U7.6 trace on 2fd21607a4

The old candidate discards the west turn before scoring. At 45 µm pitch and 90 µm width, U7.6 has zero straight exits. The west ray sees the first wall 465.5 µm away. The candidate keeps only three opposing edges at 184.5 µm, so the 281 µm difference fails its one-pitch test. No slot reaches the search or the final clearance check. The old cutoff for opposing edges was the pad radius plus two pitches, about 449 µm here.

The trace is in /var/tmp/slot-check/trace-run4/openrx/router/log.txt on kelvin-c-3. The next trial keeps opposing edges within the full probe radius and checks every segment as before.
