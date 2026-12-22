#!/bin/sh
# Random behaviours at bounds that exhaustive search cannot reach: 9 cells, 3 item slots, 8 edits. Each deliberate break must still be found; the clean model must not fail.
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/drc-formal/tlc}
n=${TRACES:-5000}
: > "$out/simulate-summary.txt"
for plan in FALSE TRUE; do
  for b in none nets zones spread rules renets carry ranreach copperskip anchor; do
    name="sim-$b-plan$plan"
    r=$(SIMULATE=$n DEPTH=${DEPTH:-24} WORKERS=${WORKERS:-4} "$here/run.sh" "$name" "Break=\"$b\"" "Plan2=$plan" AlwaysTwo=TRUE W=9 NSlots=3 MaxEdits=8 | grep -E "violated|Finished|traces" | tr '\n' ' ')
    echo "$name: $r" >> "$out/simulate-summary.txt"
  done
done
cat "$out/simulate-summary.txt"
