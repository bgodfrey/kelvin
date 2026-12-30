#!/bin/sh
set -eu
: "${KELVIN_REF:?KELVIN_REF names the KiCad reference directory}"
demo="$KELVIN_REF/kicad/demos/pic_programmer"
if [ ! -d "$demo" ]; then
    echo "Missing test project in $demo" >&2
    exit 1
fi
