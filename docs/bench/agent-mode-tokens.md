# Agent mode token and time comparison: Kelvin vs Backplane

Six completed runs per tool across three board briefs (two runs each) using Opus 5.6 Low: a DC electronic load (`dc_electronic_load`), an 8-channel isolated input board (`isolated_input_8ch`), and an ATmega32U4 macropad (`macropad_32u4`).

All four token buckets (uncached input, cache reads, cache writes, and output) are counted once each from the usage logs. Raw per-run data is in [agent-mode-tokens.csv](agent-mode-tokens.csv).

## Summary (6-run mean per completed task)

| Metric | Backplane | Kelvin | Difference |
| --- | ---: | ---: | ---: |
| Total tokens / task | 7,090,668 | **1,078,507** | **84.8% fewer (6.6x)** |
| Elapsed time / task | 12m 09s (729.2s) | **5m 59s (359.5s)** | **50.7% less time (2.0x)** |

## Breakdown by token bucket (6-run totals)

| Bucket | Backplane | Kelvin | Ratio |
| --- | ---: | ---: | ---: |
| Uncached input | 464 | 164 | 2.8x |
| Cache reads | 40,293,901 | 5,628,651 | 7.2x |
| Cache writes | 1,817,169 | 608,394 | 3.0x |
| Output | 432,475 | 233,833 | 1.8x |
| **Total (6 runs)** | **42,544,009** | **6,471,042** | **6.6x** |

## Breakdown by board (2-run means)

| Board brief | Backplane tokens | Kelvin tokens | Token ratio | Backplane time | Kelvin time |
| --- | ---: | ---: | ---: | ---: | ---: |
| `dc_electronic_load` | 8,992,779 | **1,064,353** | **8.4x** | 14m 19s | **6m 05s** |
| `macropad_32u4` | 7,373,562 | **944,694** | **7.8x** | 12m 23s | **5m 34s** |
| `isolated_input_8ch` | 4,905,665 | **1,226,475** | **4.0x** | 9m 46s | **6m 19s** |

## Method notes

- All 12 runs used Opus 5.6 Low across the same three briefs.
- Kelvin runs executed on Windows; Backplane runs executed on macOS.
- This dataset measures total token usage and elapsed wall time across completed runs, not API cost or board quality.
