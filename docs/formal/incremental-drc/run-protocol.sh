#!/bin/sh
# AfterEdit.tla: the clean run must hold, each deliberate break must give a counterexample. Output: $OUT/protocol-<break>.out and one line per run in $OUT/protocol-summary.txt
here=$(cd "$(dirname "$0")" && pwd)
jar=${TLA2TOOLS:-$HOME/kelvin-build/tools/tla2tools.jar}
out=${OUT:-$HOME/kelvin-build/022/drc-formal/tlc}
mkdir -p "$out"
: > "$out/protocol-summary.txt"
for b in none label drop share merge lose flag; do
  cfg="$out/protocol-$b.cfg"
  sed "s|^    Break = .*|    Break = \"$b\"|; s|^    MaxVer = .*|    MaxVer = ${MAXVER:-5}|" "$here/AfterEdit.cfg" > "$cfg"
  mkdir -p "$out/protocol-$b.meta"
  (cd "$here" && java -XX:+UseParallelGC -cp "$jar" tlc2.TLC -workers 2 -metadir "$out/protocol-$b.meta" -config "$cfg" AfterEdit.tla > "$out/protocol-$b.out" 2>&1)
  rm -rf "$out/protocol-$b.meta"
  echo "$b: $(grep -E 'violated|No error|distinct states found' "$out/protocol-$b.out" | head -2 | tr '\n' ' ')" >> "$out/protocol-summary.txt"
done
cat "$out/protocol-summary.txt"
