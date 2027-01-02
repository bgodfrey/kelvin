# Manufacturer SPICE models

Lane `t3/manufacturer-spice-model-compatibility`, started 1 January 2027 from 4db2c9336d. Row "Manufacturer models" of the roadmap: 100 public models from at least five makers, picked before the work starts. Each one runs and matches the maker's own example, or Kelvin says that it is locked.

## The corpus

[manifest.tsv](../../xtask/data/spice-models/manifest.tsv) holds 100 models from 8 makers: 48 Texas Instruments, 27 Vishay, 7 onsemi, 5 PANJIT, 5 Würth Elektronik, 3 Taiwan Semiconductor, 3 Central Semiconductor, 2 Diodes Incorporated. Each line has the maker's own address, the SHA-256 and the size of the file. The repository holds no model, data sheet or waveform of a maker.

I picked the models and wrote the expected values and the limits below before the first simulation.

- **Texas Instruments, 44 open:** every archive on the 120 product pages I read that ships a netlist, a PSpice profile and PSpice's own waveform file. Left out: `sbombx7` and `sbomcd9` (no netlist), `slvmdg0` (its netlist needs models that the archive does not hold), `slvmdh0` (the same model as `slvmdd6`).
- **Vishay, 27 open:** the first 27 MOSFETs of the maker's design tools page whose model has the pins D, G, S. Their "SPICE Device Model" sheets print the maker's own simulation results.
- **Others, 20 open:** models with a direct public address and a data sheet with typical values or limits.
- **Locked, 9:** PSpice encryption (Texas Instruments 4, onsemi 2, Würth 1) and LTspice encryption (Würth 2).

Only files that the maker serves without a login, a form, a licence click or a bot check are used, with curl's own user agent. Analog Devices, STMicroelectronics, Nexperia, Microchip, EPC, Infineon and Littelfuse refused or did not answer the plain client. ROHM, Sanken and Toshiba ask for a licence click. None of them is in the corpus.

## What counts as a match

- **Waveform:** Kelvin runs the maker's netlist and analysis. Each node that no source holds is compared with PSpice's trace. At most 2 % of the sweep may lie further away than 5 % of the trace's range (of its size when the trace is flat). The three AC files hold only the real part of each voltage, so an AC sweep compares real parts over the logarithm of the frequency.
- **Points:** every value must lie inside its limits in [points.tsv](../../xtask/data/spice-models/points.tsv). Limits are the maker's simulated value ±10 %, a typical data sheet value ±20 %, both plus half of the last printed digit, or the data sheet's own minimum and maximum. Temperature 25 °C.
- **Locked:** Kelvin names the program that the model is locked to, before a simulation starts.

A model that runs and misses a value is a mismatch, not a pass.

## 2 January, integration checks

On Windows, 40 models matched, 44 differed, 9 reported the program required for a locked model and 7 failed. Two Diodes Incorporated files had a standalone separator after the source header and a closing .ENDS directive attached to a model line. The in-memory include reader now handles both. The model comparison uses that same include reader. The unmodified files produced 11.994 V and 3.2915 V at 5 mA. The complete repeat gave 42 matches, 44 differences, 9 locked and 5 failures. The five remaining failures were TLV1701, OPA2310, LM311, TLV3604 and TLV3603. No reference tolerance changed.

The separate common-model check uses the stock Device:Q_NPN with value TIP31C. The previously named Transistor_BJT:TIP31C symbol is absent from KiCad 10. All 97 measurements passed on Windows. The two gains were 59.46 at 1 A and 37.97 at 3 A.

Linux ran 18 of 18 KiCad demo analyses against ngspice using a separately exported reference deck. The LM317 and all_devices reference libraries needed round delimiters around nested expressions for KiCad 10. On Windows the console produced ASCII vectors, which the original reader rejected. After the reader fix, amplifier-ac and a-multi passed, covering 501 and 10,008 points. The original Windows comparison stopped on hv_converter after the reference file passed 3 GB.

I inspected 1536 × 1024 simulator captures on Linux and Windows. On Windows, simwin/op.png shows the initial operating point on the schematic. The zoom, zoom-live and zoom-off captures show manual readings, a live voltage overlay after a pointer tap and no labels after the second tap. Run shows the AC response. Guide shows the first-run controls. Changes to the schematic and automatic repair still need separate checks.

I inspected the 1536 × 1024 Linux captures in simedit3 and ground6. A pointer tap enabled live voltages on amplifier-ac. Selecting R9 and pressing Delete changed the reading from 3.65 V to 4.74 V and marked the earlier output as a previous run. Undo restored 3.65 V. The original project stayed untouched.

Removing the eight ground symbols reproduced a singular matrix with numeric output. Kelvin initially displayed those values. In ground6, missing.png shows the ground diagnosis. Show wire selected V1 on the schematic in wire.png. Add ground placed a symbol, then the rerun identified the remaining floating group in repaired.png. The resistor action added the second connection in tie.png. Two capacitor pins remained open. Undo of Add ground in reverted.png removed the symbol and cleared the diagnosis. This tests the edits and the reruns. It does not establish that a bias resistor is appropriate for this amplifier.

A clean temporary KiCad profile lost another tool’s marker file on a simulation with no IBIS parts. A second profile had no usable cache directory and Kelvin returned a plot with no circuit voltages. The patched run preserved the marker. On Linux the IBIS demo matched all 63 voltages over 5,680 samples against KiCad’s exported netlist. All 97 common-model measurements passed again.

On 2 January I ran the original files for 27 Vishay MOSFETs directly in standalone ngspice 47 on macOS, bypassing Kelvin. At 25 °C I measured 27 thresholds with the gate tied to the drain and the specified drain current. I measured 25 sets of three capacitances from the imaginary part of the small-signal current at 1 MHz, with a 1 V AC source on the gate for input capacitance and on the drain for output and reverse transfer capacitance. All 102 readings agreed with the Windows Kelvin results within 0.01%. Of those, 78 missed the reference ranges. For Si3460DDV both programs gave 2.934 mV at 250 µA against a 0.4 to 0.6 V range. The same result appeared in native, PSpice and LTspice compatibility modes. Keep the mismatches visible. Agreement between two installations of ngspice does not establish agreement with a device.

## Manufacturer examples, 2 January

The Windows run on the original 100 archives from eight makers gave 46 matches, 44 differences, nine locked models and one failed transient. Only four verdicts changed. TLV1701, LM311, TLV3604 and OPA2310 moved from failed to matching. The first three use second-order Gear integration with the maximum step in the manifest. TI's OPA2310 example lists its nets in a different order from the model terminals. The archived waveform aliases identify the connections, including the feedback from OUT to IN-. The test permutes those five connections and leaves the model alone. These are test setups for those examples. They do not change how Kelvin runs a user's circuit.

TLV3603 now uses the library referenced by the example. It still stops at 0.72 ps of 200 ns with the requested initial conditions. Removing SKIPBP finishes but puts 2.09% of the sweep outside the 5% band, above the 2% limit. Keep the initial conditions and the limit.

On Windows all 18 KiCad demo analyses matched a separate ngspice run on KiCad's netlists, including the high-voltage converter. The 97 common-model measurements passed on Linux. One Linux run of the combined set terminated after royer1. Repeating royer1 and Q17ng twice and then running the full set under the debugger finished normally. The cause of that exit remains open.
