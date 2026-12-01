#!/usr/bin/env bash
# Lays out xPack OpenOCD in <dest> the way the Linux release archive ships it:
#
#   <dest>/bin/openocd               the program EasyFlash runs (dirs::openocd_program)
#   <dest>/libexec/                  its shared libraries, found through RUNPATH $ORIGIN/../libexec
#   <dest>/scripts/                  the standard OpenOCD scripts (added with -s)
#   <dest>/licenses/xpack-openocd/   the xPack license files
#
# Usage: scripts/bundle-openocd-linux.sh <dest> [--check]
# With --check, the script then runs the bundled OpenOCD without any library
# path and fails if a library does not come from <dest>/libexec.
set -euo pipefail

VERSION="0.12.0-4"
ARCHIVE="xpack-openocd-${VERSION}-linux-x64.tar.gz"
URL="https://github.com/xpack-dev-tools/openocd-xpack/releases/download/v${VERSION}/${ARCHIVE}"

dest="${1:?usage: $0 <dest> [--check]}"
check="${2:-}"

work="$(mktemp -d)"
trap 'rm -rf "${work:?}"' EXIT

curl -fsSL --retry 3 --retry-all-errors -o "$work/$ARCHIVE" "$URL"
tar -xzf "$work/$ARCHIVE" -C "$work"
xpack="$work/xpack-openocd-${VERSION}"

mkdir -p "$dest/bin" "$dest/licenses/xpack-openocd"
cp -a "$xpack/bin/." "$dest/bin/"
cp -a "$xpack/libexec" "$dest/"
cp -a "$xpack/openocd/scripts" "$dest/"
cp -a "$xpack/distro-info/licenses/." "$dest/licenses/xpack-openocd/"

if [ "$check" = "--check" ]; then
  libexec="$(cd "$dest/libexec" && pwd)"
  echo "Libraries of $dest/bin/openocd:"
  env -i "PATH=/usr/bin:/bin" ldd "$dest/bin/openocd" | tee "$work/ldd.txt"
  if grep -q "not found" "$work/ldd.txt"; then
    echo "error: a library of the bundled OpenOCD is missing" >&2
    exit 1
  fi
  # Every library that xPack ships must resolve to the bundled copy.
  for lib in "$libexec"/*.so*; do
    name="$(basename "$lib")"
    if grep -q "^[[:space:]]*${name} " "$work/ldd.txt" &&
      ! grep -q "${name} => ${libexec}/" "$work/ldd.txt"; then
      echo "error: ${name} does not resolve to ${libexec}" >&2
      exit 1
    fi
  done
  grep -q "=> ${libexec}/" "$work/ldd.txt" || {
    echo "error: no library resolves to ${libexec}" >&2
    exit 1
  }
  env -i "PATH=/usr/bin:/bin" "$dest/bin/openocd" --version
fi
