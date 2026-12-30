# Sisu battery feed at U14

Moving one front VBATT segment lets both modem traces leave U14 with one through via each. The two paths measure 4.506318 and 4.506790 mm from pad centres, excluding equal via barrels. Only the last 0.89 mm runs side by side at 0.222 mm pitch. Both stop there. The arena stays at 394/396.

## Replay

On kelvin-c-4 in /dev/shm/modembattery040, set TMPDIR to the working directory, PYTHONDONTWRITEBYTECODE=1, OPENBLAS_NUM_THREADS=1 and PYTHONPATH=/var/tmp/kelvin-040-sisu-evidence. Run `bash run` and `nice -n 15 python3 bound /var/tmp/sisu040/proof-paired`. The private proof-fresh copy starts at PCB SHA-256 1978d76ba352796e8fc10c7912cd0cfa4d933c3257a180b6205e172f90bbb87f. The project and rule files match byte for byte.

Remove the old MODEM_USB_N tracks and vias. Replace the 0.5 mm front diagonal with the first line below at the same width. Both endpoints and every branch stay in place. Each modem line lists the back path to a 0.25/0.15 mm via, then the front path. All coordinates and widths are in mm. Use 0.1 mm modem traces.

```text
VBATT 52.362 133.525   52.362 133.055   55.55 129.867   56.02 129.867   58.137 127.75
N 55.472623 134.390236   55.472623 134.697377   54.88 135.29   54.78 135.29   54.28 134.79   54.28 133.621   53.93 133.271   53.04 133.271
P 55.472623 132.490236   55.472623 131.902623   54.88 131.31   54.78 131.31   54.28 131.81   54.28 132.699   53.93 133.049   53.04 133.049
```

KiCad refill in test/full.json found zero design violations of error severity and three missing connections, LS1 and both modem nets. The 215 inherited warnings remain, plus two dangling ends. Extending both ends to x = 52.98 left 0.1327 mm between P and VBATT where 0.15 is required (short/full.json).

## Limit and next move

A uniform 0.3 mm decrease in x + y along the diagonal left only 0.0303 mm to a ground via. The replacement shifts the middle by 0.47 mm in x + y and returns before that via. Search for these two bends between fixed branch points while reserving both signal vias.

The front pocket still traps a continuous 0.31 mm wide pair. Expand fixed front copper by 0.305 mm around the pair centre and take the free component at (53.5, 133.16). Even with 0.003 mm clearance slack it spans only x = 52.321 to 54.953 and y = 131.407 to 135.323. This bounds this replacement only. A split or layer change can leave the pocket.

The via separation fell from the [previous lower bound](040-finish-modem-route.md) of 4.568 mm to 3.98 mm. At 0.222 mm pitch, symmetric straight approaches would spend at least 1.879 mm each of the 2 mm inner allowance. Search for the opposite transition within the remaining allowance before routing a shared inner path. No full pair, reference plane check or Kelvin run here.
