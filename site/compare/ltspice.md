# Kelvin vs LTspice

Kelvin imports an LTspice `.asc` schematic so you can design a PCB from the circuit. Keep LTspice for the original simulation and reference waveforms.

If you're choosing a resistor value by sweeping a load, stay in [LTspice](https://www.analog.com/en/resources/design-tools-and-calculators/ltspice-simulator.html). Once you know the circuit works and need to choose packages, place parts and route tracks, bring a copy into Kelvin.

## What moves from a simulation to a PCB?

| Task | LTspice | Kelvin |
| --- | --- | --- |
| Open a circuit | Use the schematic with its models and symbols. | Import the `.asc` drawing into the schematic editor. |
| Check behaviour | Keep the simulation settings and reference traces. | Check component values, connections and pin assignments against the circuit. |
| Build hardware | Record the parts and electrical requirements. | Assign footprints, lay out the board and generate manufacturing files. |
| Software cost | Analog Devices offers LTspice free of charge. | [Free for PCB design](/pricing/). |

## Try a voltage divider

Start with two 10 kΩ resistors in series between 3.3 V and ground. Label the midpoint `OUT`. With no load and ideal resistors, the expected DC voltage is **1.65 V**. Save a copy of the schematic and the simulation result.

1. In an empty Kelvin project, [import the schematic](/manual/from-kicad-and-altium/#import-a-board-or-schematic). Choose the LTspice `.asc`. A [PADS board](/compare/pads/) can have the same suffix.
2. Locate `OUT` and check that it joins one pin from each resistor. Confirm the values against the simulated circuit.
3. Assign the resistor footprints. Provide physical connections for supply, ground and the output test point. Run an [electrical rule check](/manual/checks/) before laying out the board.

## What about custom models?

Keep the [symbol and model files](https://www.analog.com/en/resources/technical-articles/ltspice-how-to-import-third-party-models.html) with the original simulation. A drawing alone does not establish which transistor model or parameters produced a waveform. Verify the model's pin order against the package datasheet before assigning a footprint.

*Kelvin project · 24 December 2026 · Based on the linked documentation. [Compare all editors](/compare/).*
