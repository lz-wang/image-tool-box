#!/usr/bin/env bash
# Run on an Apple Silicon Mac with the six Rust targets and LLVM-MinGW UCRT.
set -euo pipefail
cd "$(dirname "$0")/.."
binary=itb
export PATH="${LLVM_MINGW:?set LLVM_MINGW to the UCRT toolchain}/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
export CARGO_TARGET_AARCH64_PC_WINDOWS_GNULLVM_LINKER=aarch64-w64-mingw32-clang
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export MACOSX_DEPLOYMENT_TARGET=11.0
export CC=/usr/bin/false CXX=/usr/bin/false
mkdir -p target
rustc --version
cargo --version
llvm-readobj --version | head -n 2
for t in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl aarch64-pc-windows-gnullvm x86_64-pc-windows-gnullvm; do
    echo "$t"
    args=(--locked --offline --target "$t")
    cargo tree "${args[@]}" -e normal,build,features >"target/$t.features"
    cargo tree "${args[@]}" -e normal,build --prefix none |
        awk '{print $1,$2}' | LC_ALL=C sort -u >"target/$t.packages"
    if grep -E '^(cc|cmake|ring|aws-lc(-rs|-sys)|openssl(-sys)?|libdeflater|libdeflate-sys|libwebp-sys|zlib-sys|libz-sys) ' "target/$t.packages"; then
        exit 1
    fi
    wc -l "target/$t.packages"
    cargo build --release "${args[@]}" --message-format=json-render-diagnostics >"target/$t.build.jsonl" 2>"target/$t.log" || { tail -40 "target/$t.log" >&2; exit 1; }
    bin="${CARGO_TARGET_DIR:-target}/$t/release/$binary"
    if [[ $t == *windows* ]]; then bin+=.exe; fi
    file "$bin"
    wc -c "$bin"
    shasum -a 256 "$bin"
    case "$t" in
        *apple*) otool -L "$bin" | tail -n +2 ;;
        *linux*)
            llvm-readelf -d "$bin" >"target/$t.dynamic"
            if grep NEEDED "target/$t.dynamic"; then exit 1; fi
            echo "No NEEDED" ;;
        *windows*) llvm-readobj --coff-imports "$bin" | grep 'Name:' | LC_ALL=C sort -u ;;
    esac
done
