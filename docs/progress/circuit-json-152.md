# Circuit JSON interchange (issue #152)

Branch `t3/implement-circuit-json-interchange-152`, from `0d1240dd7e`.

## Done

- `kelvin circuit-json import|export`: board only, KiCad stays native, an existing destination is never written over.
- `crates/engine/src/circuit_json/`: import, export, and a report of everything not converted, not carried or approximated.
- Upstream references: `circuit-json` 0.0.575 (schema), `circuit-json-to-kicad` (comparison), `circuit-to-svg` (geometry).

## Proof method

On a Linux box with KiCad 10.0.8:

- The 24 board assets of `circuit-json-to-kicad`: import, `kicad-cli pcb drc`, export, import again. The two with no `pcb_` element are refused.
- Pads, nets, tracks and vias of the import against the upstream converter's output, by IPC-D-356.
- Every export parsed with `any_circuit_element` of `circuit-json` 0.0.575.
- The 19 KiCad demo boards: upgrade, export, import, then parts, nets, pads, tracks and vias compared item by item with the original.

## Known gaps

- Schematics are not converted.
- Design rules, net classes, stack-up and zone settings are not carried.
- A zone is exported as its filled copper only. Arc tracks become segments.
- Circuit JSON names copper up to `inner8`. Items on further layers are listed and left out.
- A paste-only pad comes back as a drawing on the paste layer.
- Upstream's `circuit-json-to-kicad` negates the X of a plated hole offset; `circuit-to-svg` does not. Kelvin follows `circuit-to-svg`.
- Not run: Windows, macOS, the full oracle gates.
