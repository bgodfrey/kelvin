# Automatic length tuning on VME

The scratch run on kelvin-c-3 uses a copy of the stripped arena board. I expanded the DDR4 project patterns against the net names and excluded the clock and strobe pairs. The installed debug CLI routed 14 of 105 connections in the broad run before its time budget expired. I kept those traces, selected DQ0, DQ8, DQ16, DQ24, DQ1, DQ9, DQ17 and DQ25 and routed all eight. Only the six length rules were temporarily absent during proposal generation. I restored the same rules before measurement, tuning and KiCad DRC.

KiCad found eight short paths, 28 isolated copper errors, seven padstack errors and 499 reported unconnected items. The baseline tuner took 74.26 s for those eight in board net order. KiCad found zero remaining length errors and the same other counts. The scratch harness passes each selected net’s proposed tracks to tune and preserves the rest. It uses Spec::read for windows and writes the accumulated board after the run. It is outside the committed code.

## Method

Only straight, unlocked 45-degree or axis-aligned pieces of new copper on a measured path are candidates. A fold has four diagonal corners. In local coordinates, height h and corner step s add 2h − 4(2 − √2)s before scaling for diagonal tracks. This predicts a candidate. The existing length calculator decides whether the candidate actually meets the rule, including via depths, pad clipping and path attribution. The tuner checks other windows, open edges, same-net contacts and placement DRC. A rejected proposal leaves the current copper untouched and the regular pattern search remains available.

The obstacle scan is a cheap filter. It approximates pads with circles and arcs with chords. It is not the acceptance check. The initial pass leaves a track width of space. A failed placement can retry with the project minimum clearance when it is wider. The tuner reuses the initial measurement and computes baseline open counts and placement violations only if the candidate has any to compare.

Scratch data on kelvin-c-3 lives under ~/finish/tune. The temporary probe used Engine::open and RouterInputs::of, collected routed DDR nets, read the project windows, then iterated the DQ net codes in ascending order. It took each net’s tracks off a clone, passed them as BoardChange::Add entries and copied back only Reached results. The original arena input had no retained tracks or vias. The probe ran in the engine test binary and was never added to the checkout. Run the shipped guards with `cargo te core::pcb_route_tune::tests -- --include-ignored`. Use the private KiCad wrapper on copies with the same project and rule file stems.

## Experiments

The first direct proposal used the tallest fold that cleared adjacent copper, up to 4 mm. It cut DQ8 from 27.848 to 3.836 s but DQ1 then failed after 65.476 s. The sequence finished 7/8 in 122.136 s. Reject this version. A pass on one isolated net does not predict how much room remains for later nets.

The second scratch board starts from the same eight routes and adds 18 of the remaining 24 DQ connections before the CLI stops. KiCad reports 24 short, one long and one already in range. In 220 s the old tuner finished ten nets, including seven successes, two short refusals (DQ8 and DQ0) and an overlong refusal (DQ11 at 37.840 mm against a 32 mm maximum). It was still on DQ4 when the harness timed out, before writing a board.

The shallow-first search tried 1, 2 and 4 mm height limits and folded straight and diagonal stretches. All eight succeeded directly in 13.98 s. A repeat on CPUs 8–11 took 98.672 s before and 15.036 s after. Both new outputs had SHA-256 5c54cce05785fa9ce8b60809dfd6e220544c466f2bd32233e66da3d328ac1c17. The 122 pieces outside the eight nets were identical. The speed has a cost. The proposal grew from 186 track and via records to 778, against 569 for the previous tuner. KiCad’s error report lost exactly the eight length findings, with no added finding. All nine existing tuner tests passed including the two release guards.

## Final measurements

The final version retries a rejected placement using the project clearance. The eight-net run took 9.820 s. On CPUs 8–11 it took 13.620 s against 98.672 s for the previous tuner, about 7.2 times faster. The saved board hash still matched the shallow-first run. These are debug timings on one shared-load Linux VM. They measure the loop over proposed tracks and exclude initial routing, loading, saving and external KiCad checks. The first and last runs had different concurrent loads.

The final build passed all nine tests in core::pcb_route_tune::tests, including the release tests for pic_programmer and length agreement across six corpus cases. No test was added. The box-only test harness printed which proposals passed. On the denser board, the 0.125 mm retry accepted DQ0 in 3.551 s including the first attempt. The old tuner spent 56.076 s on it and refused the result. The same retry accepted DQ17. DQ11 was still refused as too long.

The final dense run processed all 26 nets in 168.364 s with a 210 s Job budget. It changed 22 nets, left DQ5 in range and declined three. KiCad removed 22 length errors, added zero findings and still reported 28 isolated copper errors, seven padstack errors and 499 unconnected items. Comparing the error entries including item details confirmed that only those 22 entries disappeared. The board went from 380 to 2,072 segments and vias. The 176 pieces outside the changed nets stayed identical.

DQ8 stayed at 12.2886 mm against a 31 mm minimum. DQ6 stayed at 19.3264 mm against a 29.5 mm minimum after a clearance rejection. DQ11 stayed at 37.8396 mm against a 32 mm maximum. DQ8 and DQ6 spent 51.56 and 34.36 seconds respectively, so unsuccessful searches still dominate runtime. The reported shortfall during a failed search can describe an intermediate pattern. The saved board retains the untouched proposal for each refusal.

These figures measure tuning on the two scratch proposals. They do not establish full-board completion, performance on all 59 nets, or acceptance after the caller removes failed nets and refills zones. The denser baseline timed out before producing a saved result. The comparison there is progress within budget, not a full baseline runtime. Logs and boards remain under ~/finish/tune and ~/finish/tune/dense on kelvin-c-3. The baseline logs are old.log, the final logs v3.log and the checked reports v3.drc. The first board’s before report lives under dq. Disk space on the box was 4.9 GB free at handback.
