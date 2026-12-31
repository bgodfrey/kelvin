#!/bin/bash
# Runs in the PC's WSL "Ubuntu" (22.04, so the package needs glibc 2.35 and no later one).
# usage: see docs/release/0.2.0.md
set -euo pipefail
export PATH=$HOME/.cargo/bin:$PATH
work=/dev/shm/kelvin-rel
export CARGO_HOME=$work/cargo-home CARGO_TARGET_DIR=$work/target CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export OPENSSL_STATIC=1 OPENSSL_LIB_DIR=$HOME/kelvin-sysroot/usr/lib/x86_64-linux-gnu OPENSSL_INCLUDE_DIR=$HOME/kelvin-sysroot/usr/include
export RUSTFLAGS="--remap-path-prefix=$HOME=~" CFLAGS="-ffile-prefix-map=$HOME=~" CXXFLAGS="-ffile-prefix-map=$HOME=~"
export KELVIN_OFFLINE=1 KELVIN_REF=/mnt/d/kelvin/ref KELVIN_KICAD_CONFIG=$HOME/kelvin-rel-config
src=$work/src
pkg=$work/pkg
archive=Kelvin-linux-x86_64.tar.xz
ref=${KELVIN_REL_REF:-rel-linux}
flags=(--release)
[ "${KELVIN_REL_PROFILE:-release}" = release ] || flags=()
t() { local name=$1 s; shift; s=$(date +%s); "$@" || return; echo "== $name: $(($(date +%s) - s)) s"; }

# libngspice0, ngspice (the code models) and libgomp1 (libngspice needs it, and a minimal Ubuntu lacks it) come from the Ubuntu packages, unpacked into ~/kelvin-sysroot/ngspice (apt-get download with a private package list, and dpkg -x: no root, no system change). The WSL image has no libngspice of its own.
ngspice=$HOME/kelvin-sysroot/ngspice
if [ ! -f "$ngspice/usr/lib/x86_64-linux-gnu/ngspice/spice2poly.cm" ] || [ ! -f "$ngspice/usr/lib/x86_64-linux-gnu/libgomp.so.1" ]; then
  rm -rf "$ngspice"
  mkdir -p "$ngspice/debs" "$ngspice/apt/lists/partial" "$ngspice/apt/cache/archives/partial"
  apt=(-o Dir::State::Lists="$ngspice/apt/lists" -o Dir::Cache="$ngspice/apt/cache" -o Debug::NoLocking=1)
  apt-get "${apt[@]}" update -q
  (cd "$ngspice/debs" && apt-get "${apt[@]}" download libngspice0 ngspice libgomp1)
  for deb in "$ngspice"/debs/*.deb; do dpkg -x "$deb" "$ngspice"; done
fi
ls -l "$ngspice"/debs "$ngspice/usr/lib/x86_64-linux-gnu"
xkb=$HOME/kelvin-sysroot/xkb
export KELVIN_X11_PREFIX=$xkb/usr
if [ ! -f "$xkb/usr/lib/x86_64-linux-gnu/libxkbcommon-x11.so.0" ] || [ ! -f "$xkb/usr/lib/x86_64-linux-gnu/libxcb-xkb.so.1" ]; then
  mkdir -p "$xkb/debs" "$xkb/apt/lists/partial" "$xkb/apt/cache/archives/partial"
  apt=(-o Dir::State::Lists="$xkb/apt/lists" -o Dir::Cache="$xkb/apt/cache" -o Debug::NoLocking=1)
  apt-get "${apt[@]}" update -q
  (cd "$xkb/debs" && apt-get "${apt[@]}" download libxkbcommon-x11-0 libxcb-xkb1)
  for deb in "$xkb"/debs/*.deb; do dpkg -x "$deb" "$xkb"; done
fi

mkdir -p "$work"
df -h /dev/shm | tail -1
[ -d "$src/.git" ] || git init -q "$src"
cd "$src"
t source git -c safe.directory='*' fetch -q --depth 1 file:///mnt/c/kelvin-build/v02.git refs/snap/$ref
git checkout -q -f FETCH_HEAD
git clean -fdq
git log --oneline -1
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
out=${KELVIN_RELEASE_OUT:-/mnt/c/kelvin-build/release-$version}
mkdir -p "$out"
rm -f "$out/$archive" "$out"/*.AppImage "$out"/linux-*.png
image=Kelvin-linux-x86_64.AppImage
t fetch cargo fetch --locked --target host-tuple -q
t build cargo build "${flags[@]}" --locked --bin kelvin-app --bin kelvin --bin kelvin-launcher --bin kelvin-cli-launcher --bin xtask

rm -rf "$pkg"
mkdir -p "$pkg" "$out"
t package cargo run -q "${flags[@]}" --locked --bin xtask -- package "$pkg/Kelvin" --stock-from /mnt/c/kelvin-build/kicad-stock/share/kicad --ngspice-from "$ngspice/usr/lib/x86_64-linux-gnu"
cd "$pkg"
t archive tar -I "xz -T0 -6" -cf "$archive" Kelvin
mkdir shots
t unpack-check tar -xf "$archive" -C shots
t package-check bash -c 'cd "$1" && cargo run -q "${@:3}" --locked --bin xtask -- package-check "$2"' _ "$src" "$pkg/shots/Kelvin" "${flags[@]}" | tee "$pkg/check.log"

rm -f "shots/Kelvin/state/running-$version"
t same-files diff -qr --no-dereference Kelvin shots/Kelvin
unit=$(echo shots/Kelvin/app-*)
libraries=$(ldd "$unit/bin/kelvin-app" "$unit/bin/kelvin")
for lib in libxcb-xkb.so.1 libxkbcommon-x11.so.0; do test -s "$unit/lib/x11/$lib"; done
readelf -d "$unit/bin/kelvin-app" | grep -F '(RPATH)' | grep -F '$ORIGIN/../lib/x11'
printf '%s\n' "$libraries"
if [[ "$libraries" == *"not found"* ]]; then exit 1; fi
newest=$(objdump -T "$unit/bin/kelvin-app" "$unit/bin/kelvin" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sort -uV | tail -1)
echo "newest glibc symbol: $newest"
if [[ $(printf '%s\n' "$newest" GLIBC_2.35 | sort -V | tail -1) != GLIBC_2.35 ]]; then exit 1; fi

shots/Kelvin/kelvin-cli version
APPIMAGE_EXTRACT_AND_RUN=1 "$pkg/$image" --version
cp -r "$KELVIN_REF/kicad/demos/pic_programmer" project
mkdir home
ack() {
  local marks="$pkg/shots/Kelvin/state/marks" seen=0
  env -i PATH=/usr/bin:/bin HOME="$pkg/home" KELVIN_OFFLINE=1 KELVIN_UPDATE_LAUNCH="$version" timeout 120 xvfb-run -a "$unit/bin/kelvin-app" > "$pkg/ack.log" 2>&1 &
  local pid=$!
  for _ in $(seq 1 90); do [ -f "$marks/$version.ok" ] && { seen=1; break; }; sleep 1; done
  pkill -f "$unit/bin/kelvin-app" || true
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [ "$seen" = 1 ] && [ -f "$marks/$version.window" ] || { tail -20 "$pkg/ack.log"; return 1; }
}
t ack-production ack
plain() {
  env -i PATH=/usr/bin:/bin HOME="$pkg/home" KELVIN_OFFLINE=1 timeout 60 xvfb-run -a script -qec "$unit/bin/kelvin; for i in \$(seq 40); do pgrep -x kelvin-app && exit 0; sleep 0.25; done; exit 1" /dev/null
  local opened=$?
  pkill -f "$unit/bin/kelvin-app" || true
  [ "$opened" = 0 ] || return 1
  env -i PATH=/usr/bin:/bin HOME="$pkg/home" DISPLAY=:9 "$unit/bin/kelvin" > "$pkg/plain.log"
  grep -q Usage "$pkg/plain.log"
}
t plain-kelvin-opens-the-app plain
snap() { local name=$1; shift; env -i PATH=/usr/bin:/bin HOME="$pkg/home" KELVIN_REF="$KELVIN_REF" KELVIN_OFFLINE=1 timeout 600 xvfb-run -a "$unit/bin/kelvin-app" "$@" --size 1440x900 --scale 1 --snap "$pkg/linux-$name.png" > "$name.log" 2>&1 || { tail -20 "$name.log"; return 1; }; }
t snap-wizard snap wizard --scene first-run-1 --at 1
t snap-board snap board --at 3 "$pkg/project/pic_programmer.kicad_pro"

t snap-after-terminal-close env -i PATH=/usr/bin:/bin HOME="$pkg/home" KELVIN_REF="$KELVIN_REF" KELVIN_OFFLINE=1 \
  timeout 600 xvfb-run -a python3 - "$unit/bin/kelvin-app" --at 3 --snap "$pkg/after-close.png" "$pkg/project/pic_programmer.kicad_pro" <<'PYTHON'
import os
import sys

master, slave = os.openpty()
os.dup2(slave, 2)
os.close(master)
os.execv(sys.argv[1], sys.argv[1:])
PYTHON
test -s "$pkg/after-close.png"

cp "$archive" "$image" linux-wizard.png linux-board.png "$out/"
du -sm Kelvin
ls -l "$archive" "$image"
sha256sum "$archive" "$image"
du -sm "$CARGO_TARGET_DIR" "$CARGO_HOME"
