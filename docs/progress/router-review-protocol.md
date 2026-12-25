# Router review protocol

How a human judges routed boards blind, and what counts as a pass. This file is the protocol of spec 10.1 as implemented by `cargo xtask router-arena blind`. The pack is regenerated from the current tree at every stage sign-off, not per merge.

## What a judge sees

For each board in the pack there is one folder, `board01`, `board02` and so on, in random order. Inside it, each variant (the designer's board and one result of each router on the same stripped board) appears under a letter. The letters are drawn anew for each board from a random seed. The seed and the mapping are written beside the pack folder, to `<pack>.key.json`. A judge who sees that file has seen the labels, and that judge's sheets do not count.

Each letter has three pictures of every copper layer, the inner ones included: `layer1-whole.png`, and `layer1-close1.png` and `layer1-close2.png` on the two places with the most pads. The frames come from the designer's board and are the same for all letters. `index.html` shows the letters side by side; `questions.md` asks for one line a board. No numbers are shown.

Every variant goes through the same renderer and the same zone refill. Teardrops and lock flags are removed from the copy that is drawn, because only one variant has them. Nothing in a file name, a folder name or the sheet says which variant a letter is.

## What a judge writes

One verdict per image (per packet):

- `Keep`: fab as is, or 5 minutes of polish.
- `Fix`: 10 to 30 minutes of hand work.
- `Redo`: start this routing over.

Every `Fix` and every `Redo` carries at least one tag from this fixed list, and one sentence saying what is wrong:

`diagonal_slashes`, `swiss_cheese_vias`, `split_return_plane`, `thin_power_or_decap`, `bad_diff_pair_or_skew`, `acid_trap_or_pad_entry`, `tight_dfm_hugging`, `bga_choke`, `crosstalk_or_analog`, `weird_detour`, `other`

Once per board, the judge also writes in the sheet:

- `start_from`: which of the three letters they would start from.
- `hand_routed`: which of the three looks hand-routed.

The designer's board is in every pack as one of the letters. It is the human original: a judge who marks more than 40 percent of the human originals `Redo` is investigated before the votes are counted, because the judge is probably marking the board, not the routing.

## The two sizes of the pack

Stage B sign-off (the 0.2.0 release): the two counted boards are `sonde xilinx` and `pic_programmer`, three variants each, at least three judges (the owner and two engineers who have not seen the labels), 6 packets per judge. `StickHub` and `One-Air-Max` ride along as shown boards; they are marked `counted: no` in the sheet and do not enter the pass rule, so the judges see what stage B does not claim.

Stage B pass rule: Kelvin gets `Keep` or `Fix` on every one of the 6 ratings (2 boards by a majority of the judges each), `Keep` on at least one of the two boards by a majority, no `Redo` by a majority on either board, and Kelvin at least equal to Freerouting's median verdict on both boards.

Stage C sign-off (later version): all eight boards (`sonde xilinx`, `pic_programmer`, `StickHub`, `multichannel_mixer`, `One-Air-Max`, `CM5_MINIMA_3`, `RoyalBlue54L-Feather`, and `vme-wren` DDR4 Byte0+1), five judges (three of them with shipped 4-layer boards), 24 packets each. Pass: `Keep + Fix` at least 80 percent, `Keep` at least 50 percent, `Redo` at most 15 percent, no board with a majority `Redo`, and a higher median verdict than Freerouting on 7 of the 8 boards.

The reduced stage B pack is a proposal (owner decision 2 of R1-S2d); spec 10.1 defines only the stage C gate. Until the owner settles it, a stage B sign-off says who judged.

## After the judging

A tag that two judges cite on two boards, or that is attached to a `Redo`, becomes a computed metric in the router benchmark and a ledger row before the next milestone. The mapping already known:

| Tag | Metric |
| --- | --- |
| `diagonal_slashes` | `courtyard_diagonal_crossing_mm` |
| `swiss_cheese_vias` | `via_density_peak_per_cm2` |
| `weird_detour` | `open_space_detour_ratio` |
| `bad_diff_pair_or_skew` | `breakout_asymmetry_mm` |

The other tags get a metric only when a tag asks for one.

Completed sheets are stored under `docs/progress/router-review/<date>/`, one folder per judging round, with the pack's `key.json` copied in only after the votes are counted. A reviewer's name is stored as a letter, not a name: the coordinator keeps the letter-to-person list outside the repository.

## Running it

```
cargo xtask router-arena --set core --out KELVIN
cargo xtask router-arena --set core --router freerouting --out FREEROUTING
cargo xtask router-arena blind PACK KELVIN FREEROUTING
```

The pack holds the boards for which every run has a result.
