# Short pair branches, 27 December 2026

On the Edge board, five front tracks already crossed their own via rings. Joining them there removed eight return segments. The three gains add 0.4343 percentage points across 42 pairs if the other routes hold.

| Pair | Side by side before | After | P / N before, mm | P / N after, mm |
| --- | ---: | ---: | ---: | ---: |
| GTH_BCLK_B1 | 85.6679% | 92.2750% | 24.238340 / 24.607096 | 22.486369 / 22.861607 |
| SansDAC_BCLK_B2 | 88.6804% | 95.2654% | 34.485212 / 35.850349 | 33.837710 / 35.217614 |
| SansDAC_BCLK_B1 | 83.0865% | 88.1368% | 28.638685 / 28.237041 | 28.638685 / 28.379945 |

Lengths sum straight copper on all layers, excluding barrels. The replay used the midpoint method in [VME legs](040-finish-vme-legs.md) at a reach of 0.338 mm. All three starting shares matched Edge within 1e-12.

## Changes in mm

- GTH B1 lost both returns from the vias to the pads at y = 226.17. Split the verticals at (177.666667, 227.871095) and (177.983333, 227.871095).
- SansDAC B2 lost both returns to y = 225.26. Between y = 223.5 and 225.26 each end bends inward by 0.09225. The verticals at x = 181.51975 and 181.83025 split at y = 224.591095.
- SansDAC B1 kept P. N bends from (178.0725, 223.5) through (177.9, 223.6725), (177.9, 224.2245) and (177.9, 225.0975) to (178.0725, 225.27).

## Proof and limits

On kelvin-c-1, /tmp/branches040 holds a standalone Rust replay of 64cc4f2e1e against ~/finish/runs/edge-full-v/vme/judged. It uses Kelvin's vectors and trail walker, with a small board adapter for the actual rectangular pads, through vias and tracks. Swapping axes and reversing item order produced equivalent paths with either orientation of the negative tracks. Stopping at the first point inside the pad left a stub on each return. Taking the farther contact cleared all four stubs.

The lead owns integration. Pass only the two nets' proposed items, skip pairs with timing rules, reassign track IDs and screen the whole proposal. The replay does not prove the integrated arena counts.

KiCad checked the private copy with zones refilled and all track errors enabled. Both reports show 12 errors (seven padstack, five isolated copper), 254 warnings and 143 missing connections. No count changed by type, severity or net. One width warning on /VMEF.D3 and two missing connections on /VMEF.D_OE_N named different items. None involved the edited nets. Compare old and new in /tmp/branches040.
