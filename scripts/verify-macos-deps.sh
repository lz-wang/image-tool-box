#!/usr/bin/env bash
set -euo pipefail

# Dependency contract for the embedded macOS native tools. Every release
# artifact must be self-contained: macOS system libraries may stay
# dynamically linked, everything else must not appear in `otool -L` output.
#
#   /usr/lib/*, /System/Library/*  allowed (OS-provided)
#   /usr/local/*, /opt/homebrew/*  rejected (Homebrew / build-host leftovers)
#   @rpath/*, @executable_path/*   rejected (nothing is bundled next to the
#                                   extracted helper, so such references can
#                                   never resolve on a user machine)
#   any other absolute path        rejected (unknown third-party library)
#
# The check reads the binaries themselves, so it catches wrong linking even
# when the build host has the library installed (GitHub runners install
# little-cms2, which is exactly how broken artifacts slipped through before).

if [[ $# -ne 2 ]]; then
    echo "usage: $0 <amd64|arm64> <bins-dir>" >&2
    exit 2
fi

arch="$1"
bins_dir="$2"
binaries=(pngquant oxipng cjpeg-static djpeg-static zxing-reader)

case "$arch" in
    amd64) expected_arch="x86_64" ;;
    arm64) expected_arch="arm64" ;;
    *) echo "unsupported architecture: $arch" >&2; exit 2 ;;
esac

allowed_dependency() {
    case "$1" in
        /usr/lib/*|/System/Library/*) return 0 ;;
        *) return 1 ;;
    esac
}

check_binary() {
    local binary="$1"
    local name
    name="$(basename "$binary")"

    local lipo_output
    if ! lipo_output="$(lipo -archs "$binary" 2>/dev/null)"; then
        echo "ERROR: not a valid Mach-O binary: $binary" >&2
        exit 1
    fi
    if [[ "$lipo_output" != "$expected_arch" ]]; then
        echo "ERROR: $name has architectures '${lipo_output}'; expected exactly ${expected_arch}" >&2
        exit 1
    fi

    local dependencies
    if ! dependencies="$(otool -L "$binary" 2>/dev/null | tail -n +2)"; then
        echo "ERROR: failed to list dynamic dependencies: $binary" >&2
        exit 1
    fi

    local count=0
    local line dependency
    while IFS= read -r line; do
        [[ -z "$line" ]] && continue
        dependency="$(awk '{print $1}' <<< "$line")"
        if ! allowed_dependency "$dependency"; then
            echo "ERROR: $name links non-system dependency: $dependency" >&2
            echo "       release binaries must statically link third-party libraries" >&2
            echo "       (pngquant: cargo --features static,z-static + LCMS2_STATIC=1)" >&2
            exit 1
        fi
        count=$((count + 1))
    done <<< "$dependencies"

    printf '%-16s Mach-O %s, %d system dependency(s)\n' "$name" "$expected_arch" "$count"
}

for name in "${binaries[@]}"; do
    binary="$bins_dir/$name"
    if [[ ! -x "$binary" ]]; then
        echo "missing binary: $binary" >&2
        exit 1
    fi
    check_binary "$binary"
done
