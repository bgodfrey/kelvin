# Public arena comparison, 27 December

Kelvin finished 17 of 20 open boards with no new errors. Freerouting 2.6.0 finished two cleanly. Kelvin had fewer missing connections on 16 boards and tied on four. Both completed Mochi and OpenAirScope without new errors. The other two tied on connections, but Freerouting added three errors on BLDC and 29 on Neo. No router can finish more than every connection.

## Open boards at two cores, 900 seconds

Kelvin used the same `turn` binary as the Thor and VME checks, SHA-256 prefix f66af9a37821. The Freerouting run used Java 25. The input hashes, layers, benchmark options, limits and core counts matched on every row. The second count supplied the gaps. Kelvin added zero errors, broke zero connected pad groups and lost no locked copper or shapes on all 20 boards. The times include the time taken to stop. KiCad can cap individual findings, so the error and warning counts are minimum counts where a cap was reached.

| Board | Layers | Initial gaps | Kelvin gaps | Warnings | Seconds | Freerouting gaps | Errors | Groups broken | Warnings | Seconds | Kelvin copper |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| apple-iie-mmu-3v3 | 4 | 200 | 0 | 0 | 14 | 44 | 0 | 0 | 12 | 904 | cea120d82a |
| argos-demo-board | 4 | 133 | 0 | 1 | 10 | 1 | 0 | 1 | 0 | 34 | 6f24ff1ea2 |
| bldc-motor | 4 | 152 | 0 | 0 | 12 | 0 | 3 | 0 | 0 | 120 | 76af0fdfde |
| echoguard-8 | 4 | 331 | 0 | 0 | 10 | 1 | 1 | 0 | 0 | 103 | 72da197941 |
| falera | 4 | 235 | 0 | 0 | 84 | 2 | 0 | 1 | 0 | 262 | c7d4380cc3 |
| koppar-lte-modem | 4 | 171 | 0 | 0 | 37 | 2 | 0 | 0 | 0 | 59 | da4cae612c |
| maxi030 | 6 | 1413 | 0 | 0 | 303 | 248 | 0 | 0 | 199 | 907 | a3840f212e |
| meshsat-fieldkit | 6 | 900 | 0 | 0 | 394 | 359 | 0 | 3 | 0 | 906 | 08690945c4 |
| mochi | 6 | 673 | 0 | 0 | 41 | 0 | 0 | 0 | 0 | 764 | 84976df5d4 |
| neo-81 | 6 | 400 | 0 | 0 | 524 | 0 | 29 | 0 | 0 | 907 | 6271787e0a |
| ocellus | 6 | 661 | 0 | 0 | 35 | 15 | 0 | 0 | 4 | 907 | 48c2197868 |
| openairscope | 4 | 418 | 0 | 0 | 120 | 0 | 0 | 0 | 0 | 352 | 3a91fa6142 |
| openrx | 6 | 136 | 8 | 0 | 196 | 23 | 0 | 2 | 3 | 905 | d3737b26fc |
| pcb-designs | 4 | 263 | 0 | 0 | 11 | 1 | 0 | 0 | 0 | 105 | 3b832c67cd |
| radian | 6 | 496 | 0 | 0 | 13 | 2 | 0 | 0 | 20 | 906 | d5816e7c62 |
| raidens01 | 4 | 91 | 0 | 0 | 11 | 6 | 0 | 1 | 0 | 905 | b636d29c5b |
| sc14cvmdect-devboa | 4 | 106 | 0 | 0 | 15 | 1 | 0 | 0 | 6 | 216 | d1ba37e652 |
| scan2000 | 4 | 301 | 0 | 0 | 28 | 4 | 0 | 0 | 9 | 233 | 1a20c0a90b |
| sisu-sse-9 | 6 | 396 | 2 | 16 | 696 | 82 | 59 | 3 | 75 | 906 | 152d19facf |
| zynq7035-hardware | 8 | 1243 | 463 | 1 | 918 | 992 | 310 | 4 | 368 | 1416 | 614accbad6 |

The benchmark keeps the OpenRX failure. A separate diagnostic disabling the new choice of which through hole to remove gave zero gaps in 204.61 s on c-1. The inferred cause and the production repair are tracked in [the progress log](040-finish.md).

On c-4, `cd ~/finish && python3 judgeSummary.py free/turn-open.jsonl free/records.jsonl` reports the two runs side by side. The raw projects are in `/dev/shm/free040/turn-open`. Each command runs through the box environment with Kelvin's private KiCad wrapper. The core comparison runs on four cores with 1,200 seconds per board.

## Core boards at four cores, 1,200 seconds

Kelvin finished 18 of 21 cleanly with the same `turn` binary. Freerouting finished four cleanly. Kelvin had fewer gaps on 13 boards and tied at zero on eight. Freerouting introduced errors on four of those ties. Across both sets the strict count is 29 wins, 12 ties and zero losses for Kelvin. This is one milestone. It includes the OpenRX regression, the one remaining gap on QA14559 and the three missing coils on QA22475. A gap count of zero on QA22475 does not pass the shape check. See [the later repairs and the coil check](040-finish.md).

| Board | Layers | Initial gaps | Kelvin gaps | Warnings | Seconds | Freerouting gaps | Errors | Groups broken | Warnings | Seconds | Kelvin copper |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| cm5 | 6 | 208 | 0 | 0 | 206 | 0 | 4 | 0 | 13 | 1204 | 9925539fa8 |
| coldfire | 4 | 478 | 0 | 27 | 102 | 1 | 0 | 0 | 1 | 493 | a8325a769f |
| connect | 4 | 182 | 0 | 0 | 3 | 0 | 0 | 0 | 0 | 22 | 0831891b75 |
| mixer | 2 | 173 | 0 | 0 | 3 | 0 | 1 | 0 | 1 | 154 | 69b2d93e04 |
| onair | 4 | 316 | 0 | 0 | 53 | 11 | 11 | 2 | 33 | 1204 | 48056d6e3f |
| pic | 2 | 86 | 0 | 0 | 4 | 0 | 0 | 0 | 0 | 8 | 1948740829 |
| qa11814 | 4 | 244 | 0 | 0 | 10 | 0 | 0 | 0 | 0 | 37 | 90884e80a4 |
| qa14559 | 4 | 240 | 1 | 0 | 15 | 6 | 22 | 0 | 0 | 1204 | a633a06b7a |
| qa22475 | 4 | 95 | 0 | 0 | 26 | 6 | 1 | 0 | 1 | 1204 | 74d5b16e67 |
| qa22826 | 6 | 147 | 0 | 0 | 14 | 27 | 1 | 0 | 4 | 1204 | 2fc0f1d07c |
| qa25101 | 4 | 89 | 0 | 0 | 1 | 1 | 1 | 0 | 0 | 69 | d71f39a571 |
| qa5102 | 4 | 132 | 0 | 0 | 9 | 0 | 1 | 0 | 0 | 65 | c39895b607 |
| qa6039 | 4 | 89 | 0 | 0 | 2 | 1 | 4 | 1 | 0 | 10 | 3585798751 |
| qa8909 | 4 | 296 | 0 | 0 | 97 | 3 | 13 | 1 | 0 | 344 | f4b052d51f |
| royalblue | 8 | 146 | 0 | 2 | 47 | 14 | 0 | 1 | 2 | 1206 | 2c63460f56 |
| sonde | 2 | 48 | 0 | 0 | 1 | 0 | 0 | 0 | 0 | 5 | d211098089 |
| stickhub | 2 | 128 | 0 | 0 | 17 | 0 | 11 | 0 | 0 | 139 | a463dbb64c |
| thor | 10 | 2946 | 0 | 6 | 699 | 2826 | 0 | 0 | 155 | 1274 | 380348aa66 |
| tinytapeout | 4 | 352 | 0 | 0 | 164 | 20 | 0 | 1 | 7 | 1205 | 5b13118bf2 |
| video | 4 | 1345 | 0 | 10 | 146 | 155 | 0 | 2 | 62 | 1206 | 15e875a2b3 |
| vme | 12 | 4651 | 154 | 7 | 1209 | 2001 | 201 | 3 | 222 | 1249 | 34518c9f7b |

Use `~/finish/free/fr25-core.jsonl` on c-4 and compare to `free/turn-core.jsonl` plus `free/supplement/runs/turn-full-{t/thor,v/vme}/record.json`. Source hashes and settings match on every board. On 20 the prepared hashes match. VME source d0318e2e781e12 produced prepared hashes a3890732d14e9ece on c-1 and 0dcffdd3fe5f2394 on c-4. On c-1 `cd ~/finish && python3 corecanon.py` compared the two actual 43,945,834-byte input boards. There are 106,850 occurrences of 102,498 distinct identifiers. Exactly 32 identifiers changed. The mapping is one-to-one in both directions and all other bytes match. The saved rule files match after trimming a trailing blank line. The project's class minimums differ in the router directories because the existing Freerouting exporter raises subminimum entries to the board minimum before translating. It raised 0.1 mm to 0.125 mm for clearance on VME. The judge uses the original project.
