CARGO ?= cargo
PYTHON ?= python3
CARGO_TARGET_DIR ?= target
export CARGO_TARGET_DIR
ITB_RUST := $(CURDIR)/itb
export ITB_RUST

.PHONY: help build version fmt fmt-check check test test-release test-integration ci serve clean package

help:
	@echo 'make build | version | fmt | fmt-check | check | test | test-release | test-integration | ci | serve | package | clean'

build:
	$(CARGO) build --locked --release
	cp "$(CARGO_TARGET_DIR)/release/itb" ./itb.tmp
	mv -f ./itb.tmp ./itb

version:
	@$(CARGO) pkgid | sed 's/^.*@/v/'

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all --check

check: fmt-check
	$(CARGO) clippy --locked --all-targets -- -D warnings
	$(PYTHON) -B -m unittest discover -s .github/scripts

test:
	$(CARGO) test --locked

test-release:
	$(CARGO) test --locked --release

test-integration: build
	@set -e; for test in accept static animation release http_api storage; do $(PYTHON) "tests/$$test.py"; done
	$(PYTHON) scripts/verify-skill.py --offline --tag "$$($(MAKE) -s version)" --binary ./itb

ci: check test test-integration

serve: build
	./itb serve

package:
	bash tools/cross.sh
	$(PYTHON) tools/package.py
	$(PYTHON) tools/audit.py
	$(PYTHON) .github/scripts/release_assets.py target/dist "$$($(MAKE) -s version | sed 's/^v//')"

clean:
	$(CARGO) clean
	rm -f ./itb ./itb.tmp
