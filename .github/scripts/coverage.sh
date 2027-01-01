#!/usr/bin/env bash
# Instrument only the debug checks. Release archives use separate jobs.
set -euo pipefail
host="$(rustc -vV | sed -n 's/^host: //p')"
tools="$(rustc --print sysroot)/lib/rustlib/$host/bin"
for tool in llvm-profdata llvm-cov; do
    if [[ ! -x "$tools/$tool" ]]; then
        echo "Missing $tool. Install the Rust component with rustup component add llvm-tools-preview." >&2
        exit 1
    fi
done
command -v jq >/dev/null || { echo "Install jq to read Cargo test artifacts." >&2; exit 1; }
profiles="$(mktemp -d)"
trap 'rm -rf "$profiles"' EXIT
export RUSTFLAGS="-C instrument-coverage"
export LLVM_PROFILE_FILE="$profiles/%m-%p.profraw"
tests=(--locked --target "$host" --tests)
"${CARGO:-cargo}" test "${tests[@]}"

# Cargo may place test executables under build/ rather than deps/.
"${CARGO:-cargo}" test "${tests[@]}" --no-run --message-format=json-render-diagnostics \
    | jq -r 'select(.profile.test and .executable) | .executable' > "$profiles/paths"
test -s "$profiles/paths"
objects=()
while IFS= read -r binary; do
    objects+=(-object "$binary")
done < "$profiles/paths"
"$tools/llvm-profdata" merge -sparse "$profiles"/*.profraw -o "$profiles/tests.profdata"
"$tools/llvm-cov" export -format=lcov -instr-profile="$profiles/tests.profdata" \
    -ignore-filename-regex='/(\.cargo|registry/src|rustc|target|tests)/' \
    "${CARGO_TARGET_DIR:-target}/$host/debug/itb" "${objects[@]}" > "$profiles/coverage.lcov"
grep -q '^SF:.*src/' "$profiles/coverage.lcov"
mv -f "$profiles/coverage.lcov" coverage.lcov
