# Agent token use on eight PCB tasks

Claude Sonnet 5.5 passed all eight tasks with both Kelvin 0.2.5 and KiCad 10.0.7. With Kelvin it used **78.4% fewer tokens in total**, finished 6.5 times faster and cost a fifth as much. Kelvin ran on 25 December 2026. The KiCad figures are from our run of the same tasks on 17 December 2026.

| Task | Tokens, Kelvin | Tokens, KiCad | Time, Kelvin | Time, KiCad | Cost, Kelvin | Cost, KiCad |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 01 · Create a library part | 40,695 | 48,855 | 15.9s | 18.5s | $0.08 | $0.09 |
| 02, 04 · Design two boards | 220,291 | 1,708,641 | 55.2s | 9m 56s | $0.16 | $1.42 |
| 03 · Check fabrication files | 33,162 | 16,931 | 5.9s | 6.1s | $0.02 | $0.02 |
| 05 · Run a simulation | 31,241 | 28,354 | 6.7s | 6.5s | $0.02 | $0.04 |
| 06 · Route a board | 32,337 | 214,841 | 6.7s | 1m 46s | $0.02 | $0.24 |
| 07 · Configure a board | 67,864 | 70,070 | 9.0s | 16.1s | $0.05 | $0.10 |
| 08 · Review a design | 78,726 | 246,954 | 23.6s | 53.7s | $0.08 | $0.22 |
| **All eight tasks** | **504,316** | **2,334,646** | **2m 3s** | **13m 23s** | **$0.42** | **$2.12** |

The two designs share a row because the 17 December record does not say which of its two design results belongs to which board. The two board designs account for 81% of the token savings. Kelvin used more tokens on the fabrication check and the simulation. Kelvin 0.2.5 describes its whole script API in the tool list, and the agent pays for that text in every reply. Short tasks gain little from it.

On 17 December a development build of Kelvin used 1,020,715 tokens on the same tasks, took 3m 19s and cost $0.67. That was 56.3% fewer tokens than KiCad.

## How we measured

Seven authors in separate Sonnet 5.5 sessions each prepared five tasks. We drew two design tasks and one from each other workflow at random before the first run. Both tools got the same inputs, their own guides and the same five host tools. Kelvin also exposed its default MCP interface. The agent worked on project files on macOS. This benchmark did not measure editing a live board with `--attach`.

Each task ran in a fresh session with a $6 budget and a 30-minute limit. Both sides met the same grading criteria.

For the 25 December run we rebuilt the eight tasks from the authors' session logs. Their fingerprint equals the one recorded at the draw. The Kelvin program was the released 0.2.5 for macOS. The client was Claude Code 2.1.354, a newer version than on 17 December. We did not run KiCad again.

We planned three rounds and stopped during the second. The table shows the first round, one run per task. Three tasks finished a second time and passed: the library part used 40,520 tokens, one board design 51,090 (52,460 in the first round) and the fabrication check 38,318. A second run of the other board design was cut off and has no result.

The totals include input, cache writes, cache reads and output. Without cache reads, Kelvin used 74,943 tokens and KiCad 350,416. Providers price token types differently, so the change in cost can differ from the change in token count.

This sample covers seven workflows with only one or two tasks each, and token use varies between runs of the same task. The percentage does not predict the savings on a particular board.

The records are [Kelvin's runs of 25 December](../audit/2026-12-25/eight-tasks.json) and [both tools' runs of 17 December](../audit/2026-12-16/round5/README.md). The Kelvin executable's SHA-256 was `0c1e838dd090f86da4b527a89e337e43112b0a98c25fb9401d52237c5bff8a4b`.
