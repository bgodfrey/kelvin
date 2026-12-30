# Board and schematic setup

When preparing a board, an engineer can paste a measurement from a data sheet, check the result, Tab to the next field and press Enter to apply the page. The form should show the number that the next save will contain. A partial expression should stay editable.

## Failure and fix

On Windows, the original board kept 1 for `1/2` and 0 for `12+1/2` in Dash length. A label offset of `10+2` became 0%. An unfinished solder paste clearance of `0.1+` wrote 0.1 mm. After correcting an invalid field, Tab still left the error on the page.

All setup lengths now use the checked measurement conversion. Percentages and ratios use the result of an expression. Solder paste clearance supports a length and a percentage, including signed terms and parentheses. The preview beside the page title uses the same conversion as Apply on Constraints, Solder Mask/Paste and the two Formatting pages. A correction immediately rechecks the page. The undo message names the changed section.

## Evidence

The replay files below are in `~/Honey/kelvin/output/feel-033/implementation`. The Windows DX12 scenes used copied pic_programmer projects, pointer clicks, Ctrl+A, typing, Enter, Tab, Esc, Ctrl+Z and Ctrl+S. Each index stores the event sequence. `verify_setup_inputs.py` compares the actual board, project and reopened fields against hand-calculated values.

- `pc-setup-red` failed 10 of 43 checks. `pc-settings-keys-red` failed 9 of 17. The existing field test failed with 0 instead of 12.5, then passed. The setup subset passed 7 with 1 ignored rule editor test. All 11 source checks passed.
- On build `407de761`, `pc-setup-first` passed 21 of 21 and `pc-setup-reload` passed 95 of 95. Twelve cases overlap between runs. The latter run checked 39 saves, 26 refusals, 30 states that kept the project unchanged and 19 reopens. Undo restored 12 and 3 for dash and gap after a save and reopen.
- I checked `pc-setup-red/{problem,typed,mask-type,mask-1,sch-0,sch-1}.png` and `pc-settings-keys-red/{form-enter,erase,switch,bad-clear}.png`. On the new build I checked `pc-setup-first/{demo-margin-960,demo-slash-960,demo-pct-960,demo-sum-960,erase,bad-clear,switch,form-enter}.png` and `pc-setup-reload/{mask-0.reopened,mask-4.reopened,sch-1.reopened,limits-4.reopened,undo.reopened,more-16,more-5,paste-invalid,demo-pct-1440,demo-margin-1440,demo-sum-1440,fail-dark}.png`.

`pc-setup-sides` rendered all 14 complementary cases. I inspected both widths for `mask`, `form`, `limits`, `sch`, `fault`, `short` and `fixed` at 960 × 640 in dark at 150% and 1440 × 900 in light at 100%. Both had exact results in the header and full error text in the footer. The old recovery was grade D for incorrect saved values. I grade the changed screens B because the message is still separated from the input in tall forms. The dot on the page, the outlined field and the footer agree. Physical keyboard layouts and a screen reader remain untested.
