#!/usr/bin/env bash
set -euo pipefail

# End-to-end macOS compression check for a compiled itb binary. Exercises the
# real native pipelines (pngquant+oxipng, djpeg+cjpeg) through the complete
# user-visible contract:
#
#   1. first PNG compression succeeds and auto-extracts the native tools
#   2. JPEG compression succeeds and extracts its tools as well
#   3. a second PNG run succeeds through the persistent cache without
#      rewriting it
#   4. a corrupt input makes the native pipeline fail without leaving a
#      partial output file
#   5. a failing compression never damages an existing target file and
#      leaves no .itb-compress-* temporary files behind
#
# HOME is redirected to a scratch directory so os.UserCacheDir() resolves to
# a private cache and extraction is exercised from scratch. Runs natively on
# the matching macOS architecture.

if [[ $# -ne 1 ]]; then
    echo "usage: $0 <itb-binary>" >&2
    exit 2
fi

itb="$1"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ ! -x "$itb" ]]; then
    echo "itb binary is not executable: $itb" >&2
    exit 2
fi
itb="$(cd "$(dirname "$itb")" && pwd)/$(basename "$itb")"

work_dir="$(mktemp -d)"
trap 'rm -rf "$work_dir"' EXIT

home_dir="$work_dir/home"
mkdir -p "$home_dir"
cache_bins="$home_dir/Library/Caches/itb/bins"

fail() {
    echo "ERROR: $*" >&2
    exit 1
}

run_itb() {
    HOME="$home_dir" "$itb" "$@"
}

count_cached() {
    find "$cache_bins" -type f 2>/dev/null | wc -l | tr -d '[:space:]'
}

# Content hashes and modification times: rewriting the cache with identical
# bytes must still count as a violation.
cache_state() {
    [[ -d "$cache_bins" ]] || return 0
    (cd "$cache_bins" && find . -type f -print0 | sort -z | while IFS= read -r -d '' f; do
        printf '%s %s\n' "$(shasum -a 256 "$f" | awk '{print $1}')" "$(stat -f '%m' "$f")"
    done)
}

go run "$repo_root/scripts/generate-compress-fixtures.go" "$work_dir"

# A PNG whose header parses (format detection succeeds) but whose data
# stream is truncated, so the failure must come from the native pipeline.
head -c 45 "$work_dir/sample.png" > "$work_dir/corrupt.png"

# 1) First PNG compression: success, extraction, valid output.
if ! run_itb compress -q 80 "$work_dir/sample.png" "$work_dir/out1.png"; then
    fail "first PNG compression failed"
fi
[[ -s "$work_dir/out1.png" ]] || fail "PNG output is missing or empty"
file "$work_dir/out1.png" | grep -q "PNG image data" || fail "PNG output is not a PNG image"
cached="$(count_cached)"
[[ "$cached" -eq 2 ]] || fail "expected 2 extracted PNG tools after first run, got $cached"

# 2) JPEG compression: success, extraction, valid output.
if ! run_itb compress -q 80 "$work_dir/sample.jpg" "$work_dir/out1.jpg"; then
    fail "JPEG compression failed"
fi
[[ -s "$work_dir/out1.jpg" ]] || fail "JPEG output is missing or empty"
file "$work_dir/out1.jpg" | grep -q "JPEG image data" || fail "JPEG output is not a JPEG image"
cached="$(count_cached)"
[[ "$cached" -eq 4 ]] || fail "expected 4 extracted tools after JPEG run, got $cached"

# 3) Cache hit: second PNG run succeeds and leaves the cache untouched.
cache_before="$(cache_state)"
if ! run_itb compress -q 80 "$work_dir/sample.png" "$work_dir/out2.png"; then
    fail "second PNG compression (cache hit) failed"
fi
[[ -s "$work_dir/out2.png" ]] || fail "second PNG output is missing or empty"
cache_after="$(cache_state)"
[[ "$cache_before" == "$cache_after" ]] || fail "second process rewrote the persistent compression cache"

# 4) Corrupt input: compression fails and no partial output is created.
if run_itb compress -q 80 "$work_dir/corrupt.png" "$work_dir/bad.png" >/dev/null 2>&1; then
    fail "compressing a corrupt PNG unexpectedly succeeded"
fi
[[ ! -e "$work_dir/bad.png" ]] || fail "failed compression created the output file"

# 5) Failing compression preserves an existing target byte-for-byte.
cp "$work_dir/out1.png" "$work_dir/keep.png"
keep_before="$(shasum -a 256 "$work_dir/keep.png" | awk '{print $1}')"
if run_itb compress -q 80 "$work_dir/corrupt.png" "$work_dir/keep.png" >/dev/null 2>&1; then
    fail "compressing a corrupt PNG onto an existing target unexpectedly succeeded"
fi
keep_after="$(shasum -a 256 "$work_dir/keep.png" | awk '{print $1}')"
[[ "$keep_before" == "$keep_after" ]] || fail "failed compression modified the existing target"

leftovers="$(find "$work_dir" -maxdepth 1 -name '.itb-compress-*')"
[[ -z "$leftovers" ]] || fail "failed compression left temporary files: $leftovers"

echo "macOS compress E2E OK: PNG+JPEG pipelines, extraction, cache reuse, failure safety"
