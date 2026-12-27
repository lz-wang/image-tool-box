#!/usr/bin/env bash
set -euo pipefail

# Build the bundled macOS native tools (pngquant, oxipng, libjpeg-turbo static
# tools and the ZXing reader) for one architecture. Shared by the
# build-binaries and release workflows so both build byte-equivalent inputs
# for embedding.
#
# Dependency policy: macOS system libraries (/usr/lib, /System/Library) may
# stay dynamically linked; third-party libraries (lcms2, libpng, zlib) must
# be statically linked so released binaries never depend on Homebrew dylibs
# like /usr/local/opt/little-cms2 or /opt/homebrew/opt/libpng.
# scripts/verify-macos-deps.sh enforces this after every build.

if [[ $# -ne 2 ]]; then
    echo "usage: $0 <amd64|arm64> <bins-dir>" >&2
    exit 2
fi

arch="$1"

case "$arch" in
    amd64) cmake_arch="x86_64" ;;
    arm64) cmake_arch="arm64" ;;
    *) echo "unsupported architecture: $arch" >&2; exit 2 ;;
esac

# Resolve the repo root and an absolute output dir before changing directory:
# everything afterwards runs from the neutral work_dir, so cargo's upward
# `.cargo/config` discovery (CWD chain) cannot pick up a developer's global
# registry mirror while building the release artifacts.
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mkdir -p "$2"
bins_dir="$(cd "$2" && pwd)"

work_dir="$(mktemp -d)"
trap 'rm -rf "$work_dir"' EXIT
cd "$work_dir"

echo "Building macOS ($arch) native binaries into: $bins_dir"

# pngquant: `static` = static lcms2 + static libpng, `z-static` = static zlib.
# LCMS2_STATIC=1 additionally forces lcms2-sys to build its bundled Little
# CMS from source even if pkg-config finds a Homebrew copy on the build host.
export LCMS2_STATIC=1
git clone --depth 1 --branch 3.0.3 --recursive \
    https://github.com/kornelski/pngquant.git "$work_dir/pngquant"
[[ "$(git -C "$work_dir/pngquant" rev-parse HEAD)" == "53a332a58f44357b6b41842a54d74aa1e245913d" ]]
pngquant_lock=()
if [[ -f "$work_dir/pngquant/Cargo.lock" ]]; then
    pngquant_lock+=(--locked)
fi
cargo build --manifest-path "$work_dir/pngquant/Cargo.toml" --release \
    ${pngquant_lock[@]+"${pngquant_lock[@]}"} --features static,z-static
install -m 0755 "$work_dir/pngquant/target/release/pngquant" "$bins_dir/pngquant"

# oxipng is pure Rust and only links macOS system libraries.
git clone --depth 1 --branch v10.1.0 https://github.com/oxipng/oxipng.git "$work_dir/oxipng"
[[ "$(git -C "$work_dir/oxipng" rev-parse HEAD)" == "d54e7c04ea58170167d95d9b2b2ec07571602fe2" ]]
oxipng_lock=()
if [[ -f "$work_dir/oxipng/Cargo.lock" ]]; then
    oxipng_lock+=(--locked)
fi
cargo build --manifest-path "$work_dir/oxipng/Cargo.toml" --release ${oxipng_lock[@]+"${oxipng_lock[@]}"}
install -m 0755 "$work_dir/oxipng/target/release/oxipng" "$bins_dir/oxipng"

# libjpeg-turbo static tools: no shared libjpeg is produced or consumed.
git clone --depth 1 --branch 3.1.3 https://github.com/libjpeg-turbo/libjpeg-turbo.git "$work_dir/libjpeg-turbo"
[[ "$(git -C "$work_dir/libjpeg-turbo" rev-parse HEAD)" == "af9c1c268520a29adf98cad5138dafe612b3d318" ]]
cmake -S "$work_dir/libjpeg-turbo" -B "$work_dir/libjpeg-turbo/build" \
    -DENABLE_SHARED=FALSE \
    -DENABLE_STATIC=TRUE \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_OSX_ARCHITECTURES="$cmake_arch"
cmake --build "$work_dir/libjpeg-turbo/build" --parallel
install -m 0755 "$work_dir/libjpeg-turbo/build/cjpeg-static" "$bins_dir/cjpeg-static"
install -m 0755 "$work_dir/libjpeg-turbo/build/djpeg-static" "$bins_dir/djpeg-static"

# ZXing reader from the in-repo sources.
cmake -S "$repo_root/native/zxing-reader" -B "$work_dir/zxing-reader" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_OSX_ARCHITECTURES="$cmake_arch"
cmake --build "$work_dir/zxing-reader" --config Release --parallel
cmake --install "$work_dir/zxing-reader" --component ITBReader --config Release \
    --prefix "$bins_dir"
