#!/bin/sh
# Usage: trace.sh <tlc output>   prints the violated rule and the action names of the counterexample, one per line
grep -E "^Error: |^State [0-9]+:" "$1" | sed -E 's/ line [0-9]+, col [0-9]+ to line [0-9]+, col [0-9]+ of module [A-Za-z]+//; s/^State ([0-9]+): <(.*)>$/\1 \2/'
