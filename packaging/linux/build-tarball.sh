#!/usr/bin/env bash
# Build the terminal client (chimerairc-tui) as a static Linux program and pack it into dist/.
#
#   packaging/linux/build-tarball.sh            # x86_64, static (musl), needs `musl-gcc` and the musl Rust target
#
# Writes dist/chimerairc-tui-<version>-linux-<arch>.tar.gz and a .sha256 file beside it. The program has no
# dependencies on the system's libraries, so it runs on any distribution. See packaging/README.md.
set -euo pipefail
cd "$(dirname "$0")/../.."

target="${TARGET:-x86_64-unknown-linux-musl}"
arch="${target%%-*}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
target_dir="${CARGO_TARGET_DIR:-target}"

# the C compiler for the musl target (ring, the TLS library, has some C and assembly in it)
export CC_x86_64_unknown_linux_musl="${CC_x86_64_unknown_linux_musl:-musl-gcc}"

cargo build --release --locked --target "$target" -p chimerairc-tui

name="chimerairc-tui-$version-linux-$arch"
rm -rf "dist/$name" "dist/$name.tar.gz" "dist/$name.tar.gz.sha256"
mkdir -p "dist/$name"
cp "$target_dir/$target/release/chimerairc-tui" "dist/$name/"
cp LICENSE "dist/$name/"
cp packaging/linux/README.txt packaging/linux/tui.ini.example "dist/$name/"

# the same bytes in the same order every time (owner and date do not depend on who builds)
tar -C dist --sort=name --owner=0 --group=0 --numeric-owner --mtime='2020-01-01 00:00:00 UTC' -czf "dist/$name.tar.gz" "$name"
(cd dist && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
rm -rf "dist/$name"

echo "dist/$name.tar.gz"
cat "dist/$name.tar.gz.sha256"
