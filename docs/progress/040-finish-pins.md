# Chip pin swaps

The command is `pin.swap_functions`. The palette takes the chip reference and two pin numbers. In AX or `kelvin do`, use `return kelvin.apply("pin.swap_functions", {reference:"U1", first:"A2", second:"B3"}).output[0]`.

The command requires a single placed unit, one linked footprint, one pad per pin and two different nets. It checks both selected functions against the destination library pins. It swaps the schematic pin positions and active functions, then compares the exported netlist before changing the board. Both changes belong to one engine commit.

The scratch project in `~/pins040` on kelvin-c-4 embeds KiCad’s stock MCU_ST_STM32C0 STM32C011D6Yx symbol. A2 and B3 both list TIM3_CH2 and USART1_TX. The two-pad board is a fixture. KiCad exports TIM3_CH2_A2 and USART1_TX_B3. The first build refused that valid pair because it compared the full exported string with the bare function. The revised command verifies the physical pin suffix separately.

## Evidence on kelvin-c-4

- The app and CLI built. The first relink ran out of space. Removing this run’s engine incremental cache freed 2 GB and the relink passed. The box is paused and has little free disk.
- The CLI saved both files in `~/pins040/checked`. KiCad exported SIG1 with TIM3_CH2 on A2 before and B3 after, and SIG2 with USART1_TX on B3 before and A2 after. The board recorded the same functions. KiCad reported 0 DRC errors and 0 unconnected items both times. ERC reported 12 errors both times on the partial fixture. Kelvin reported none new.
- MCP applied one edit. One undo reported U1’s footprint and symbol changed back. The queried netlist returned to TIM3_CH2_A2 and USART1_TX_B3.
- Four refused CLI saves left SHA-256 sums unchanged. B3 cannot take PB6 even though both pins are bidirectional. A locked footprint, an attached segment and a locked attached segment each blocked the swap.
- Inspected `/tmp/pins040-proof.png` and `/tmp/pins040-denied.png` from the app. A temporary box-only scene filled the palette form. Both firmware moves were visible before Apply. The refused form named B3 and PB6 and disabled Apply. No mouse or keyboard replay, full production board, filled-zone fixture or whole-corpus run.

## Refill regression

I added a pad on SIG1 connected to U1 solely through a filled copper area. With the cached fill, the original command refused the change. Removing just the cached polygon let it save the same swap. KiCad 10 with refill reported zero open connections before, one after. The command now checks the original and proposed board with the router's guard, which refills both and compares connected pad groups and rule violations.

On c-1, `python3 ~/finish/pinproof.py reuse` reruns the original failing case, a filled version, a missing pin function, a wired pad, a locked chip and a valid swap. All five refusals left the schematic and board byte-identical. KiCad 10 with refill found zero errors and zero open connections on all six inputs and outputs. The valid export and board agree on TIM3_CH2_B3 and USART1_TX_A2. One MCP undo changed both documents and restored TIM3_CH2_A2 and USART1_TX_B3. The 12 pre-existing electrical check errors on the partial schematic remain.

Inspected the earlier app build in `~/finish/screens` on c-4. The two normal or narrow light or dark previews `pins-good-light-1440x900.png`, `pins-good-dark-960x640.png` and refusals `pins-reject-dark-1440x900.png`, `pins-reject-light-960x640.png` show both assignments or the unsupported function. The controls fit and the reason for refusal stays visible. The refill fix also reworded the firmware assignment. Recheck the new wording and actual input in the integrated build.
