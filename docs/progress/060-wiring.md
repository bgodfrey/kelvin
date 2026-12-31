# Assembly wiring

Relay example committed at b3e67562a7. Kelvin wrote and reopened two 40 × 30 mm boards, each with four mounting holes. KiCad 10 DRC found 0 errors and 0 unconnected pads on each. The four socket jumpers follow bridge.csv. Relay uses a TPS2051C power switch and two bypass capacitors on the USB-C board.

The hand map and both proposals match all four links. Thirteen isolated changes produced the expected categories and cleared on repair. Five additional differential naming forms, unused pins, the cable table and a three-board 5 V to 3.3 V path passed. StickHub J2 and RoyalBlue54L Feather J5 share 153 ground pins. The first run blamed two Feather outputs already on ground. The check now compares drivers on distinct original nets. The same map passed and moving J2.4 to J2.1 identified +5V against J5.1 GND.

Review facts survive save and reopen. A 3 × 4 mm translation reported 5 mm on H1 and J2. A separate 0.5 mm drill shift and a slot change were identified. Changing width from 40 to 42 mm, thickness from 1.6 to 2 mm, USB_D+ to SDA and adding an overlap produced the expected six changes with the two translations. Removing all tracks and board text produced none. Accepting again cleared the changes.

Product BOM uses fab assembly fields. Relay has 11 rows and 23 pieces per unit. Seven units total 161 pieces, dropping to 147 with one DNP and one omitted resistor. A shared maker number joined two different footprints into a single row of 14.

The final example labels all eight header pins. The output project carries the shortened JST silk in Relay.pretty. KiCad 10 DRC including warnings, with the stock footprint directory set, returned 0 violations and 0 unconnected items on both. I inspected main.png and output.png in ~/kelvin-build/060/wiring. Replaying the wiring and review checks on the final files passed. Clearing pad data in both KiCad demos recovered Pin_4 and Pin_1 and their passive types from the schematics.

Adding C2 exposed a diagnostic bug in the three-board example. Kelvin named the bypass capacitor instead of the header. It now examines the linked pins first and reports main:J1.4 and third:J1.4. The same probe passed.

The full engine library run returned 2076 passed, 101 ignored, 1 failed. Reproduce with `cargo test -p kelvin-engine --lib no_query_or_command_panics_on_a_project_without_a_board_issue_17`. The unchanged command board_layers.set_track_direction calls design().pcb() on a schematic alone and ecc83 without its board (core/track_direction.rs line 58). This is outside the assembly lane.

A duplicate link from main:J1.1 to missing output:J1.99 panicked during voltage lookup. Only complete pairs enter the electrical map now. The same input reported PinMissing and the rest of the probe passed. The final hand map traces 12 ground, 5 D−, 5 D+ and 5 supply pins across both boards. Probe results and DRC reports are in ~/kelvin-build/060/wiring/proof.txt.

Final Rust head c8f7f2b240 passed cargo check --workspace --all-targets, 11 of 11 source checks and 8 of 8 fab assembly tests. No permanent tests added. The full suite above preceded the last two diagnostics fixes. Scratch files removed and assigned box kelvin-w60 paused. Nothing remains in this lane.
