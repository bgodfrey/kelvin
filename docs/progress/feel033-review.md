# Reviewing a proposed edit

## What went wrong

A double-click on **Review 51 issues** in the pic_programmer board could accept a 3 mm move of U2. The second click landed on Accept. A held Ctrl+Enter produced the same edit. Opening the list from the keyboard sometimes hid it in a panel that the window had no room to display. Esc could leave the list open after keyboard review.

The preview now uses the visible side panel and reserves space if there is no dock. In the narrow layout, the list takes the place of the navigator. Opening or closing it leaves the copper in place. When a check finds new risks or cannot run, the decision moves into the list. Accept and Reject remain separate from inspection. On a clean result, the existing one-step Accept remains.

Choose a row to mark its position with the existing agent ring. The bar advances through the issues. Up, Down, Home and End move through the focused list. Show change restores a hidden preview. Esc closes the details. Auto-repeat cannot accept or reject, and an active input composition has first use of the keyboard.

## Proof

Files are in `~/Honey/kelvin/output/feel-033/implementation`. The Windows runs use the headless application with D3D12 and local copies of the real board. U2 and the local example use Kelvin's scene agent. There is no remote model in this test.

- Before the fix, `pc-risks-base/double-960.png`, `quick-960.png` and `slow-1440.png` showed **Proposal accepted**. `located-960.png` covered the selected pad. `pc-review1/escape-960.png` and `esc-key-960.png` reproduced the Escape problem. The existing runtime test failed in `logs/pc-tour-green.log`, `logs/pc-held-red.log` and `logs/pc-risk-esc-red.log`. The held key and the two clicks now also run inside that test.
- `pc-review2` passed 94 of 94 renders and 11 source checks. `verify_review.py` checked all 102 named rows across both sizes, 196 actions, 28 waiting states, eight deliberate approvals, six refusals, 12 returns from review and eight list navigation cases. No layout warnings. The two stale previews disabled acceptance. The ten comparisons of the drawing area matched pixel for pixel. Hiding the proposal changed the pixels at both sizes.
- `pc-risk-complements` passed 70 of 70 renders. The reversed themes and extra widths included 32 side panels, with 192 controls in bounds. Six View only cases blocked approval. Two returns to editing restored it. The 24 monitored runs retained the hashes and times of 312 source files in total. Two more comparisons kept the drawing unchanged. `verify_setup.py` checked the 24 setup states within that run. No layout warnings.
- I inspected the initial bar, list, original, located issue, held and repeated input outcomes, end of list, confirmation and stale states in both sizes. Representative files are `pc-review2/{nothing,review,located,row-end}-1440.png`, `pc-review2/{double,cycle,row-up,row-end,orig-change,esc-key}-960.png` and `pc-risk-complements/{checks-1120,locked-1440,locked-key-960,lock-after-960,review-960}.png`. Grade A for maintaining review authority and access to each issue. Grade B for the dense labels when Checks is open as well.
- The tour test used to accept as soon as copper appeared. It now waits for the local check and verifies that accepting during checking leaves zero copper. Temporarily allowing early approval added three segments and failed the test in `logs/pc-tour-red.log`. The Windows editor run in `logs/pc-risk-esc-green.log` passed 16 of 16, including scroll to the last violation, stale mouse release and rejection by keyboard. The larger run in `logs/pc-setup-batch.log` passed 78 tests, with three interactive tests ignored.

The comparison includes no production agent session. Full keyboard composition on macOS and a physical trackpad are unverified.
