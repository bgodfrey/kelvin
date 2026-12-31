# Relay USB breakout

Open `relay.kelvin-assembly` with the KiCad 10 libraries installed. The USB-C board uses a TPS2051C power switch to limit current to the output board. The output board carries the four lines to a right-angle JST PH socket. This fixture demonstrates wiring and mechanical fit. It has no firmware.

Connect the two J1 headers straight across, starting at the square pads. Pins 1 through 4 carry GND, D−, D+ and 5 V. The cable table is in `bridge.csv`. The boards sit 6 mm apart and each takes four M2.5 screws.

The footprints come from the [KiCad library contributors](https://gitlab.com/kicad/libraries/kicad-footprints). The copy of JST PH S4B-PH-K in `output/Relay.pretty` shortens the silkscreen at the board edge by 1.26 mm. It retains the library’s [CC BY-SA 4.0 licence](https://creativecommons.org/licenses/by-sa/4.0/) and [KiCad library exception](https://www.kicad.org/libraries/license/).
