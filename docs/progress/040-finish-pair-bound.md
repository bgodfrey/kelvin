# Can Thor and VME reach 95% paired routing?

**No geometric impossibility is established. VME must close at least 33 more pairs.** Thor can afford its one open pair if the closed pairs average 95.66%. Keeping the same open pairs caps Thor at 143/144 (99.31%) and VME at 7/42 (16.67%). VME needs 40 closed pairs averaging 99.75%, 41 averaging 97.32%, or all 42 averaging 95%. Its 35 open pairs comprise 34 with both legs open and one with a single open leg. Even choosing the cheapest 33 requires closing 65 legs. A leg may need several connections.

## What counts

In xtask/src/router_bench/arena/pairs.rs, compared gives every wanted pair equal weight and an open pair zero. Within each pair, coupled pools both legs by planar length. lines.rs samples each chord at equal interval midpoints at most 0.1 mm apart. A sample needs any opposite centreline within reach on its own layer. Parallelism and equal progress are unnecessary. Vias are absent from this denominator. Skew uses a different calculation.

Reach is 1.3 times the largest qualifying layer median of original positive-to-negative distances. Distances above 1.5 mm drop out before the 20% layer test. Thus reach cannot exceed 1.95 mm, but the records omit its individual values. The original share is neither a limit nor a way to recover those medians. I used the recorded wanted names and open counts, no original routing geometry. Both records show zero retained track length and zero retained vias. Pads and pours still matter.

## Terminal geometry

I transformed pad coordinates using the footprint position and negative board angle. Within each pair I matched opposite pads one-to-one by minimum summed centre distance, without imposing layer or reference. The inventory below gives every pitch in mm. F and B mean front and back, * means all copper layers. Order follows the smaller pad list, positive first on ties. VME WR_CLK.HELPER has an extra positive R65 back pad. This matching describes placement, not required routing topology.

| Board | Two pads per leg | Other pairs | Matched sites | Pitch above 0.8 / 1 / 1.5 mm | Both legs span front and back |
| --- | ---: | ---: | ---: | ---: | ---: |
| Thor | 118 | 26 | 343 | 208 / 43 / 1 | 61 |
| VME | 30 | 12 | 100 | 63 / 29 / 20 | 2 |

Thor has 496 front and 190 back terminals. Only DP0.AUX+ matches across faces, twice. Forcing same-face matches changes the three pitches from 0.402, 1.000, 1.00504 to 0.402, 1.005, 1.00004 mm. Neither mismatch is compulsory. All 122 mixed-face Thor legs need an interlayer connection. Both traces can change together.

VME has 172 front, five back and 24 through terminals. No matched site crosses faces. DDR4-PS.CK and user_interface/USB_D span both faces on both legs. USB_D can use its through pads. WR_CLK.HELPER spans faces only on the positive leg. All 12 pairs with through terminals are open, so at least ten must close for 95%. The widest pitches are VME BCLK_B2_DBG at 5.080 and Thor USBC1_SBU at 2.725. Even those pitches do not force a particular length apart because an opposite trace can pass nearer than its own endpoint.

## A conditional lower bound on separation

Assume each pad launches a continuous outer-layer trace from its centre, with no via before leaving the local disk. Let r be half the smaller pad dimension, c = 0.100 mm clearance, h the opposite trace half-width (Thor 0.04845, VME 0.0575 mm), R the assumed arena reach, and d the nearest other same-leg pad centre distance. The opposite centreline must stay at least r+c+h from this centre. By the triangle inequality a sample inside radius r+c+h−R cannot couple. Cap the radius at d/2 so disks on the same leg cannot overlap. An exit must travel at least that radius regardless of rounding. Discount 0.05 mm for midpoint sampling. Sum max(0, min(d/2, r+c+h−R)−0.05) over terminals. This assumes centred pad shapes, normal clearance, and no neck-down below the stated widths. The copies contain no offsets or custom shapes on the measured pads.

| Assumed R, mm | Thor affected pairs / minimum alone, mm | VME affected pairs / minimum alone, mm |
| --- | ---: | ---: |
| 0.28 | 133 / 41.107 | 42 / 28.758 |
| 0.40 | 25 / 1.403 | 34 / 10.990 |
| 0.50 | 2 / 0.155 | 15 / 6.305 |

These are sensitivity cases. At 0.28 mm, Thor C2_CLK needs at least 0.764 mm alone under this model, hence 15.28 mm combined to reach 95% individually despite just 2.77 mm combined direct span. VME PCIE.PER and PCIE.PET each need 0.550 mm alone, implying 11 mm against 2 mm direct. At 0.40 mm that drops to 0.070 mm alone for each PCIe pair. Actual edge launches, through-pad entry or immediate vias can remove the assumed loss. With the universal 1.95 mm reach ceiling the disk argument forces zero here. No fixed upper bound on the denominator follows from direct span. Additional coupled routing can dilute short exits. These facts prevent converting the table to an unconditional score ceiling.

Thor’s supplied custom rules specify preferred pitches of 0.370/0.275 mm outer/inner for 85 ohm and 0.350/0.225 for 90 ohm, without a length window. VME specifies 0.115/0.100 mm widths and a 0.1–1 mm gap, with 5 mm maximum uncoupled under a separate DRC calculation. DDR4 DQS0–3 have per-leg maxima 30.5, 32, 40 and 34 mm. At R = 0.28 the disk sum is 0.160 mm per pair, below even 5% of each pair’s direct centre span. CK has 43.5 and 17.5 mm maxima on separate chip paths. Its termination branch makes those unsuitable as a total pair cap. See 040-finish-bound.md.

## Where to work first

Thor has only one closed pair already at 95% or above. Start with closed, near-zero-scoring front-only two-terminal pairs USB2.D+, USBSS1.RX+, USBSS2.TX+ and SFI.TX+. Their combined direct spans are 240, 216, 234 and 211 mm respectively. They allow long common runs without a mandatory layer change. Fixing a zero to perfect earns 0.694 percentage points regardless of length. C2_CLK is the only open pair.

On VME, start with FPGA-PL_CLKSYS, WR_CLK.AUX, WR_CLK.SFP and SFP0 TX/RX. Each has two front pads per leg, pitches at most 1 mm and combined spans of 165–219 mm. Each full recovery earns 2.381 points. Also prioritize the through-terminal group and the five DDR pairs, since leaving either group open misses the target. These are candidates, not proven clearance paths.

## Pitch inventory

Reproduce with the two base record.json files and router/board.kicad_pcb copies. For each quality.pairs.pairs row, collect pads by exact p and n net name, rotate each local centre as above, and enumerate permutations of the longer list up to the shorter list size (at most six factorial). Minimize sum of Euclidean distances. Compare pitches after rounding to six decimals for the counts. Values below round to three.

### Thor

```
/SoM_IO2/C2_REFCLK+ FF0.920 FF0.974 FF0.980
/SoM_IO2/USBSS1.TX+ FF1.000 FF0.900
/Expansion connector/DP2.TX1+ FF1.000 BB1.270
/SoM_IO2/DP2.TX1_C+ FF1.000 FF0.900
/USB Hub/USBC3_TX_{2}+ FF1.000 FF0.401
/Recovery USB/USBSS_TX_P FF0.975 FF0.399
/SoM_IO2/PCIe_{C2x1}R_CLK+ FF0.974 FF0.900 BB1.040
/SoM_IO2/USBSS2.RX+ FF0.980 FF0.900
/USB Hub/USBSS_TX_P FF0.980 FF0.401
/Expansion connector/PCIe_{C2x1}.RX0+ FF1.000 FF0.900
/Recovery USB/USBC2_RX1_P FF0.500 FF0.500 FF0.500 FF0.401
/Recovery USB/USBC2_CONN_TX1_P FF0.500 FF0.500 FF0.500 FF0.975
/Recovery USB/USBC2_RX2_P FF0.500 FF0.500 FF0.500 FF0.400
/Recovery USB/USBC2_CONN_TX2_P FF0.500 FF0.500 FF0.500 FF0.995
/Expansion connector/PER0_C2_P FF1.000 BB1.270
/USB DP Alt mode/USBC1_TX2_P FF1.000 FF0.400
/USB DP Alt mode/USBC1_CONN_TX2_P FF1.000 FF0.500 FF0.500 FF0.500
/SoM_IO2/USB2.D+ FF0.900 FF0.401
/SoM_IO2/DP2.TX0_C+ FF0.900 FF0.950
/SoM_IO2/USBSS1.RX+ FF0.900 FF0.970
/M.2/PCIe_{C5x4}.RX3+ FF0.900 BB0.501
/SoM_IO2/DP3.TX2_C+ FF0.900 FF1.000
/CSI/CAM0.CSI2_D0+ FF0.900 BB0.500
/CSI/CAM3.CSI7_D0+ FF0.900 BB0.500
/SoM_IO2/DP0.TX2_C+ FF0.900 FF1.000
/Expansion connector/PCIe_{C3x2}.RX0+ FF0.900 BB1.270
/M.2/PCIe_{C5x4}.RX1+ FF0.900 BB0.499
/M.2/PCIe_{C1x1}.RX0+ FF0.900 BB0.500
/CSI/CAM0.CSI2_CLK+ FF0.900 BB0.500
/SoM_IO2/DP0.TX1_C+ FF0.900 FF1.000
/SoM_IO2/USB1.D+ FF0.900 FF0.500 FF0.500 FF0.500 FF0.500
/SoM_IO2/DP2.TX2_C+ FF0.900 FF1.000
/M.2/PCIe_{C5x4}.RX2+ FF0.900 BB0.500
/Recovery USB/USBSS0.RX+ FF0.900 FF0.975
/CSI/CAM0.CSI2_D1+ FF0.900 BB0.500
/CSI/CAM3.CSI7_D1+ FF0.900 BB0.500
/SoM_IO2/DP0.TX3_C+ FF0.900 FF1.000
/Expansion connector/PCIe_{C3x2}.RX1+ FF0.900 BB1.270
/SoM_IO2/DP1.AUX_C+ FF0.900 BB1.000
/M.2/PCIe_{C5x4}.RX0+ FF0.900 BB0.501
/SFP/SFI.RX+ FF0.900 FF1.000
/SoM_IO2/DP3.TX0_C+ FF0.900 FF1.000
/CSI/CAM2.CSI5_D0+ FF0.900 BB0.500
/CSI/CAM2.CSI5_D1+ FF0.900 BB0.500
/M.2/PCIe_{C1x1}.CLK+ FF0.900 BB0.500
/SoM_IO2/DP0.TX0_C+ FF0.900 FF1.000
/SoM_IO2/DP2.AUX_C+ FF0.900 FF1.000
/Expansion connector/PCIe_{C3x2}.CLK+ FF0.900 BB1.270
/CSI/CAM1.CSI0_D1+ FF0.900 BB0.500
/CSI/CAM1.CSI0_D0+ FF0.900 BB0.498
/CSI/CAM0.CSI3_D0+ FF0.900 BB0.500
/CSI/CAM2.CSI4_D1+ FF0.900 BB0.500
/Recovery USB/USB0.D+ FF0.900 FF0.500 FF0.500 FF0.500 FF0.500
/SoM_IO2/DP3.AUX_C+ FF0.900 FF1.000
/SoM_IO2/SFI_REFCLK+ FF0.900 BB0.980 BB0.930
/M.2/PCIe_{C5x4}.CLK+ FF0.900 BB0.499
/CSI/CAM1.CSI0_CLK+ FF0.900 BB0.500
/CSI/CAM2.CSI4_CLK+ FF0.900 BB0.500
/M.2/USB3.D+ FF0.900 BB1.010
/SoM_IO2/DP2.TX3_C+ FF0.900 FF1.000
/SoM_IO2/USBSS2.TX+ FF0.900 FF0.980
/M.2/PCIe_{C5x4}.TX2+ FF0.900 BB0.999
/M.2/PCIe_{C1x1}.TX0+ FF0.900 FF1.000
/CSI/CAM1.CSI1_D0+ FF0.900 BB0.500
/CSI/CAM0.CSI3_D1+ FF0.900 BB0.500
/CSI/CAM2.CSI4_D0+ FF0.900 BB0.500
/SoM_IO2/DP1.TX1_C+ FF0.900 BB0.980
/SoM_IO2/DP0.AUX_C+ FF0.900 BB1.000
/Expansion connector/PCIe_{C3x2}.TX1+ FF0.900 BB0.995
/M.2/PCIe_{C5x4}.TX0+ FF0.900 BB1.000
/SFP/SFI.TX+ FF0.900 FF1.000
/SoM_IO2/DP3.TX3_C+ FF0.900 FF1.000
/CSI/CAM3.CSI6_D1+ FF0.900 BB0.500
/SoM_IO2/DP1.TX0_C+ FF0.900 BB1.000
/M.2/PCIe_{C5x4}.TX3+ FF0.900 BB1.000
/SoM_IO2/DP3.TX1_C+ FF0.900 FF1.000
/CSI/CAM1.CSI1_D1+ FF0.900 BB0.500
/CSI/CAM3.CSI6_CLK+ FF0.900 BB0.500
/SoM_IO2/DP1.TX2_C+ FF0.900 BB1.000
/Expansion connector/PCIe_{C3x2}.TX0+ FF0.900 BB0.970
/Expansion connector/PCIe_{C2x1}.TX0+ FF0.900 BB1.020
/M.2/PCIe_{C5x4}.TX1+ FF0.900 BB1.000
/Recovery USB/USBSS0.TX+ FF0.900 FF0.975
/CSI/CAM3.CSI6_D0+ FF0.900 BB0.498
/SoM_IO2/DP1.TX3_C+ FF0.900 BB1.000
/USB DP Alt mode/USBSS1_RX_C_P FF0.970 FF0.402
/M.2/M2_E_PET0_P FF1.000 BB0.500
/USB DP Alt mode/USBSS1_TX_C_P FF0.400 FF1.000
/SoM_IO2/DP0.TX0+ FF0.401 FF1.000
/SoM_IO2/DP0.TX1+ FF0.400 FF1.000
/SoM_IO2/DP0.TX2+ FF0.398 FF1.000
/SoM_IO2/DP0.TX3+ FF0.402 FF1.000
/SoM_IO2/DP0.AUX+ FF0.402 FB1.000 BF1.005
/USB DP Alt mode/USBC1_SBU_P FF0.400 FF0.500 FF0.500 FF2.725 BB1.018
/USB DP Alt mode/USBC1_RX1_P FF0.402 FF0.500 FF0.500 FF0.500
/USB DP Alt mode/USBC1_TX1_P FF0.398 FF0.977
/USB DP Alt mode/USBC1_RX2_P FF0.401 FF0.500 FF0.500 FF0.500
/USB Hub/USBC4_CONN_TX2_P FF0.500 FF0.500 FF0.500 FF1.025
/USB Hub/USBC4_RX_{2}+ FF0.500 FF0.500 FF0.400 FF0.500
/USB Hub/USBC4_CONN_TX1_P FF1.025 FF0.500 FF0.500 FF0.500
/USB Hub/USBC4_TX_{1}+ FF1.025 FF0.399
/USB Hub/USBC3_D+ FF0.500 FF0.500 FF0.400 FF0.500 FF0.500
/USB Hub/USBC4_RX_{1}+ FF0.500 FF0.500 FF0.398 FF0.500
/Expansion connector/DP3.AUX+ FF1.000 BB1.270
/USB Debug, PD/USBC0_D_P FF0.500 FF0.500 FF0.998 FF0.998 BB0.965 BB1.015
/USB Hub/USBC3_TX_{1}+ FF1.000 FF0.401
/USB Hub/USBC3_CONN_TX2_P FF1.000 FF0.500 FF0.500 FF0.500
/USB Hub/USBC3_RX_{2}+ FF0.500 FF0.500 FF0.399 FF0.500
/Expansion connector/DP2.AUX+ FF1.000 BB1.270
/Expansion connector/DP3.TX3+ FF1.000 BB1.270
/Expansion connector/DP2.TX2+ FF1.000 BB1.270
/SoM_IO2/C2_CLK+ FF0.980 FF1.199
/USB Hub/USBC4_D+ FF0.500 FF0.500 FF0.400 FF0.500 FF0.500
/Expansion connector/DP3.TX2+ FF1.000 BB1.270
/SFP/SFI_CONN_RX_P FF1.000 FF0.800
/Recovery USB/USBSS_RX_P FF0.400 FF0.975
/Recovery USB/USBC2_TX1_P FF0.400 FF0.975
/Recovery USB/USBC2_TX2_P FF0.401 FF0.995
/USB Hub/USBC4_TX_{2}+ FF0.399 FF1.025
/USB Hub/USBC3_RX_{1}+ FF0.401 FF0.500 FF0.500 FF0.500
/USB Hub/USBSS_RX_P FF0.401 FF0.980
/Expansion connector/DP2.TX3+ FF1.000 BB1.270
/USB Hub/USBC3_CONN_TX1_P FF0.500 FF0.500 FF1.000 FF0.500
/USB DP Alt mode/USBC1_CONN_TX1_P FF0.500 FF0.500 FF0.977 FF0.500
/Expansion connector/DP2.TX0+ FF0.950 BB1.270
/Expansion connector/DP3.TX1+ FF1.000 BB1.270
/Expansion connector/DP3.TX0+ FF1.000 BB1.270
/SFP/SFI_CONN_TX_P FF0.800 FF1.000
/Expansion connector/PCIe_{C2x1}.CLK+ BB1.040 BB1.270
/SoM_IO2/SFI_CLK+ BB0.980 BB1.290
/M.2/M2_M_PET2_P BB0.999 BB0.500
/Expansion connector/DP1.AUX+ BB1.000 BB1.270
/Expansion connector/PET0_C2_P BB1.020 BB1.270
/Expansion connector/DP1.TX0+ BB1.270 BB1.000
/Expansion connector/DP1.TX1+ BB1.270 BB0.980
/Expansion connector/PET0_C3_P BB1.270 BB0.970
/Expansion connector/PET1_C3_P BB1.270 BB0.995
/Expansion connector/DP1.TX2+ BB1.270 BB1.000
/Expansion connector/DP1.TX3+ BB1.270 BB1.000
/USB Debug, PD/USB_FTDI_P BB0.650 BB1.015
/M.2/M2_M_PET0_P BB1.000 BB0.500
/M.2/M2_M_PET1_P BB1.000 BB0.500
/M.2/M2_M_PET3_P BB1.000 BB0.500
/M.2/WIFI_BT_USB_D_P BB0.500 BB1.010

```

### VME

```
/fpga/fpga-mgts/IC121_O1_P FF0.450 FF1.000
/vme_interface/RS485_DATA0_P FF1.600 **2.540 FF1.270 FF1.900
/fpga/GTH_BCLK_B1_P FF1.000 FF0.940 FF0.800 FF1.000
/user_interface/USB_D_P **2.720 FF0.500 BB2.300
/SFP0.RX_P FF1.000 FF0.800
/SFP0/SFP_RD_C_P FF1.000 FF0.800
/SFP0.TX_P FF1.000 FF0.800
/SFP0/SFP_TD_C_P FF1.000 FF0.800
/SFP1.RX_P FF1.000 FF0.800 FF1.000
/PCIE.PER_P FF1.000 FF1.000
/fpga/GTH_BCLK_B2_P FF1.000 FF0.800 FF0.940 FF1.000
/fpga/fpga-mgts/IC122_O1_P FF1.000 FF0.450
/DDR4-PS.DQS_P1 FF0.800 FF0.800
/DDR4-PS.DQS_P0 FF0.800 FF0.800
/DDR4-PS.CK_P FF0.800 FF0.800 FF0.800 BB1.372
/DDR4-PS.DQS_P3 FF0.800 FF0.800
/DDR4-PS.DQS_P2 FF0.800 FF0.800
/WR_CLK.MAIN_P FF0.800 FF0.500 FF1.000
/clocks/FPGA-PL_CLKSYS_P FF0.800 FF0.500
/WR_CLK.HELPER_P FF0.800 FF0.500
/WR_CLK.AUX_P FF0.800 FF0.500
/SFP1.TX_P FF0.800 FF1.000 FF1.000
/fpga/fpga-mgts/SansDAC_BCLK_B2_P FF0.800 FF1.000 FF1.000
/WR_CLK.SFP_P FF0.800 FF0.854
/fpga/fpga-mgts/SansDAC_BCLK_B1_P FF0.800 FF1.000 FF1.000
/PCIE.REFCLK_P FF0.800 **1.588
/pcie_connector/PCIE_PER_AC_P FF1.000 **1.588
/vme_interface/RS485_DATA1_P FF1.600 FF1.900 FF1.270 **2.540
/clocks/WR_CLK_SFP_AC_P FF0.500 FF0.854
/SFP1/SFP_RD_C_P FF0.800 FF1.000
/SFP1/SFP_TD_C_P FF0.800 FF1.000
/fpga/fpga-mgts/BCLK_B2_DBG_P FF5.080 FF1.000
/pcie_connector/PCIE_PET_AC_P FF1.000 **1.588
/PCIE.PET_P FF1.000 FF1.000
/vme_interface/LVDS_BUNCHCLK1_P **2.000 FF1.270
/vme_interface/LVDS_TURNCLK1_P **2.000 FF1.270
/vme_interface/LVDS_BUNCHCLK2_P **2.000 FF1.270
/vme_interface/LVDS_TURNCLK2_P **2.000 FF1.270
/clocks/TRAFO1_P FF5.080 FF1.000
/vme_interface/TTC_DATA0_P **2.540 FF1.270
/vme_interface/TTC_DATA1_P **2.540 FF1.270
/fpga/fpga-mgts/BCLK_B1_DBG_P FF5.080 FF1.000
```
