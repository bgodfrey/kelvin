#!/bin/bash
# Builds Kelvin-linux-x86_64.flatpak from the committed sources of this checkout. It publishes nothing.
# usage: tools/release/flatpak.sh <work folder> [more flatpak-builder arguments]
# Needs: flatpak, flatpak-builder, git, and python3 with aiohttp, tomlkit and yaml. About 25 GB in the work folder.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "${1:?usage: flatpak.sh <work folder> [flatpak-builder arguments]}"
work=$(cd "$1" && pwd)
shift
app=dev.kelvin.Kelvin
generator=https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/9d86d336a39b9af38b86f114b6ce5820fe260f91/cargo/flatpak-cargo-generator.py
generator_sha256=0a2db6be87d75910facef28ab46d4d6460802e8419ab850d0caa6a364d26b380

repository=$(git -C "$here" rev-parse --show-toplevel)
commit=$(git -C "$repository" rev-parse HEAD)
SOURCE_DATE_EPOCH=$(git -C "$repository" log -1 --format=%ct)
export SOURCE_DATE_EPOCH
stage=$(mktemp -d "$work/sources.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
mkdir "$stage/kelvin"
git -C "$repository" archive "$commit" | tar -x -C "$stage/kelvin"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$stage/kelvin/Cargo.toml" | head -1)
cp "$stage/kelvin/tools/release/flatpak/$app.yml" "$stage/"

curl -fsSL --proto '=https' -o "$stage/generator.py" "$generator"
echo "$generator_sha256  $stage/generator.py" | sha256sum -c -
(cd "$stage" && python3 generator.py kelvin/Cargo.lock -o cargo-sources.json && python3 kelvin/tools/release/flatpak/split-sources.py)

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
FLATPAK_GL_DRIVERS="${FLATPAK_GL_DRIVERS:-host}" flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse \
  --override-source-date-epoch="$SOURCE_DATE_EPOCH" --state-dir="$work/state" --repo="$work/repo" \
  --default-branch=stable --subject="Kelvin $version" --body="$commit" "$@" "$stage/app" "$stage/$app.yml"
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  "$work/repo" "$work/Kelvin-linux-x86_64.flatpak" "$app" stable
ls -l "$work/Kelvin-linux-x86_64.flatpak"
sha256sum "$work/Kelvin-linux-x86_64.flatpak"
echo "Kelvin $version, commit $commit"
