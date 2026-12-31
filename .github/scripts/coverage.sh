#!/usr/bin/env bash
# Instrument only the debug checks. Release archives use separate jobs.
set -euo pipefail
host="$(rustc -vV | sed -n 's/^host: //p')"
tools="$(rustc --print sysroot)/lib/rustlib/$host/bin"
profiles="$(mktemp -d)"
trap 'rm -rf "$profiles"' EXIT
export RUSTFLAGS="-C instrument-coverage"
export LLVM_PROFILE_FILE="$profiles/%m-%p.profraw"
tests=(--locked --target "$host" --tests)
cargo test "${tests[@]}"

# Cargo may place test executables under build/ rather than deps/.
cargo test "${tests[@]}" --no-run --message-format=json-render-diagnostics \
    | jq -r 'select(.profile.test and .executable) | .executable' > "$profiles/paths"
test -s "$profiles/paths"
objects=()
while IFS= read -r binary; do
    objects+=(-object "$binary")
done < "$profiles/paths"
"$tools/llvm-profdata" merge -sparse "$profiles"/*.profraw -o "$profiles/tests.profdata"
"$tools/llvm-cov" export -format=lcov -instr-profile="$profiles/tests.profdata" \
    -ignore-filename-regex='/(\.cargo|registry/src|rustc|target|tests)/' \
    "target/$host/debug/itb" "${objects[@]}" > coverage.lcov
grep -q '^SF:.*src/' coverage.lcov
