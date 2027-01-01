CARGO ?= cargo
PYTHON ?= python3
CARGO_TARGET_DIR ?= target
export CARGO_TARGET_DIR
ITB_RUST := $(CURDIR)/itb
export ITB_RUST

# Cargo ends a package ID with #version or #name@version.
define read_version
id=$$($(CARGO) pkgid --locked) && version=$${id##*[@#]}
endef

.PHONY: help setup ci-install build version fmt fmt-check check test test-scripts test-release
.PHONY: test-integration test-contracts coverage ci serve clean package

help:
	@echo 'make help | setup | ci-install | build | version | fmt | fmt-check | check'
	@echo 'make test | test-scripts | test-release | test-integration | test-contracts | coverage | ci'
	@echo 'make serve | package | clean'

setup: ci-install
	$(CARGO) fmt --version
	$(CARGO) clippy --version

ci-install:
	$(CARGO) fetch --locked

build:
	$(CARGO) build --locked --release
	cp "$(CARGO_TARGET_DIR)/release/itb" ./itb.tmp
	mv -f ./itb.tmp ./itb

version:
	@$(read_version) && printf 'v%s\n' "$$version"

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all --check

check: fmt-check
	$(CARGO) clippy --locked --all-targets -- -D warnings

test-scripts:
	$(PYTHON) -B -m unittest discover -s .github/scripts

test: test-scripts
	$(CARGO) test --locked

test-release:
	$(CARGO) test --locked --release

test-integration: build
	$(MAKE) test-contracts

# The platform matrix passes its own release binary without rebuilding it.
test-contracts:
	@set -e; for test in accept static animation release http_api storage; do $(PYTHON) "tests/$$test.py"; done
	$(read_version) && $(PYTHON) scripts/verify-skill.py --offline --tag "v$$version" --binary "$(ITB_RUST)"

coverage: test-scripts
	bash .github/scripts/coverage.sh

# Keep the stages ordered even under make -j. Integration builds the release binary.
ci:
	$(MAKE) ci-install
	$(MAKE) check
	$(MAKE) test
	$(MAKE) test-integration

serve: build
	./itb serve

package:
	bash tools/cross.sh
	$(PYTHON) tools/package.py
	$(PYTHON) tools/audit.py
	$(read_version) && $(PYTHON) .github/scripts/release_assets.py target/dist "$$version"

clean:
	$(CARGO) clean
	rm -f ./itb ./itb.tmp ./coverage.lcov
