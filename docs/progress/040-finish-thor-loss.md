# Thor pair losses, 27 December

Repair incomplete pair routes before the ordinary search replaces them. Then move both bends together on short links. The first change addresses 1,238 mm apart on the saved board. The second addresses a large share of the remaining loss even when the proposed tracks survive.

## What reached the board

On kelvin-c-1, `logs/pad-t-all` offered 192 sections. Two failed preflight. The surviving 190 sections covered 140 of 144 pairs. Of these, 129 had no reported opens and 11 still needed connections. The latter account for 26 sections. Seven sections on six of those pairs had a loose end in the `duo` log. The other five pairs each had at least three sections and still reported an open on both sides. Check the joins between sections as well as the ends at pads.

The separate `proof-t` run removed all 26 incomplete sections before preflight, lost the same two sections there and offered 152 sections at 546.5 s. It saved 141 closed pairs, 73.92% together, 13 open connections and zero added errors. The three in the pair report counts pairs with an open connection. The base run scored 14.24% with 10,649.24 of 11,324.38 mm apart. The pad trial had no saved board at inspection.

| Start in pad log | Pairs | Proposed mm apart | Saved proof mm apart | Proof points lost |
| --- | ---: | ---: | ---: | ---: |
| No proposal | 2 | no tracks | 1.94 | 0.98 |
| Refused at preflight | 2 | no surviving tracks | 390.50 | 1.39 |
| Incomplete | 11 | 86.85 | 1,238.42 | 6.78 |
| Complete, no exact segment in common | 15 | 80.79 | 829.65 | 7.64 |
| Complete, some or all segments in common | 114 | 606.00 | 613.58 | 9.29 |

Of the two missing starts, USBSS1_RX_C had a failed search label. C2_CLK had no label and no saved track. Check eligibility before changing the search. USBSS1.RX and DP0.TX0_C failed preflight. Both ran entirely apart in proof. Retry another legal exit and layer for both legs before releasing their corridors.

The comparison matches net, layer, width and both endpoints in either order. All saved segments matched for 97 pairs and some matched for 17. Splitting a segment can hide a match. These are different runs, so an unmatched segment alone cannot prove removal. The 30 pairs without matches lost 2,460.51 of 2,551.05 mm. Of that loss, 1,860.82 mm lay more than twice the measured reach from a mate outside the pad and layer-change areas. A small spacing adjustment cannot fix that.

## Where the tracks separate

Each row takes the first matching samples. Both legs count. A layer change here means a shared endpoint on two layers of one net. The 1 mm circles locate losses approximately and can include other turns.

| Location | Proposal mm apart | Proposal points lost | Proof mm apart |
| --- | ---: | ---: | ---: |
| Within 1 mm of own pad centre on that layer | 313.82 | 5.72 | 375.77 |
| Within 1 mm of own layer change | 179.92 | 1.91 | 363.97 |
| Middle, no mate on layer | 0 | 0 | 95.38 |
| Middle, at most 0.020 mm beyond reach | 27.96 | 0.31 | 24.47 |
| Middle, remaining up to twice reach | 233.75 | 2.56 | 342.15 |
| Middle, beyond twice reach | 18.19 | 0.37 | 1,872.36 |

The proposed middle lost 197.07 mm where the closest point was an endpoint or on a nonparallel segment, against 82.83 mm beside a parallel segment. The outer layers accounted for 120.93 mm and 1.73 points of the first group. Try shared turns before changing straight spacing. Around layer changes, search both hole positions together and turn back to the preferred pitch immediately after clearing the rings.

On one 5.02 mm link, USBC2_TX1, one leg bends immediately and its mate bends late. Their vertical separation grows from 0.399 to 1.259 mm. Keeping the same contacts and 0.190 mm widths, I shifted the starts of two parallel 45 degree turns 0.125 mm apart along the travel direction. Both rise by 0.714 mm in board coordinates. One last 0.146 mm diagonal offset meets the wider contacts. Diagonal pitch is 0.371 mm. The combined length stays the same and the estimate rises from 7.8% to 98.6%, worth 0.63 points overall. This is a local construction. Check clearance, length mismatch and neighbouring routes before using it. Across 43 proposed links with 10 to 40 mm combined length, pad areas alone cost 2.88 points.

## Can it reach 95%?

The proposal kept 93.02% of 11,083.86 drawn millimetres together. The judge averages each pair equally. Counting four missing pairs as zero gives 86.36%. That estimate credits incomplete copper. Counting all 11 incomplete pairs as open lowers it to 79.48%. The judge gives an open pair zero even if its drawn portion runs together, as happened on USBC1_RX2 at 80.48% in proof.

Even perfect replacements for the four missing pairs would give only 89.13% at the current geometry. The original board scored 91.09%. Taking the better share per pair from the original and the proposal gives 93.83%, or 93.27% excluding incomplete proposals as choices. These combinations ignore conflicts and serve only as diagnostics. There is no demonstrated physical ceiling below 95%, but reaching it requires better geometry than either set provides on some pairs, while preserving connectivity. Recovering every near miss in the middle buys only 0.31 points.

## Reproduction

On kelvin-c-1 under `~/finish/thor-loss`, run `python3 -B loss.py proof-t`, `python3 -B loss.py base`, `python3 -B detail.py proof-t` and `python3 -B sensitivity.py proof-t`. These read the earlier pad parser, the pad log, saved boards and the 144 distances in the gauge record. The judge in `xtask/src/router_bench/arena/pairs.rs` measures same-layer centreline distance at intervals up to 0.1 mm. It counts proximity even at bends and excludes vertical hole length. The largest absolute difference from a recorded share was below 4e-14 on both saved runs. Reducing the proposal interval to 0.02 mm changed total loss from 773.64 to 769.80 mm and the mean by about 0.001 points. Use project rules to generate geometry. The recorded distances belong only to this analysis.
