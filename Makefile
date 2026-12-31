.DEFAULT_GOAL := help

GO ?= go
GO_PACKAGES ?= ./...
VERSION ?= $(shell date +%Y-%m-%d)-$(shell git rev-parse --short HEAD 2>/dev/null || echo "unknown")
OUTPUT ?= itb
COVERAGE_OUT ?= coverage.out
LDFLAGS = -ldflags "-s -w $(if $(VERSION),-X main.version=$(VERSION))"
GOOS ?= $(shell $(GO) env GOOS)
GOARCH ?= $(shell $(GO) env GOARCH)
UNIT_FLAGS = -skip '^TestMinIO(Integration|CLIE2E)$$'

.PHONY: help setup ci-install version ci fmt fmt-check check go-check test go-test test-unit test-race
.PHONY: test-minio test-minio-cli test-native coverage go-coverage go-build build bins verify-bins build-full serve clean

help:
	@echo "make help             List available targets"
	@echo "setup / ci-install    Resolve Go dependencies without updating go.mod or go.sum"
	@echo "fmt / fmt-check       Format Go code / report formatting differences"
	@echo "check / go-check      Verify modules and run go vet"
	@echo "test / go-test        Run all tests (use an isolated MinIO endpoint)"
	@echo "test-unit / coverage  Exclude MinIO tests, optionally write coverage.out"
	@echo "test-race             Check concurrent code with the race detector"
	@echo "test-minio / test-minio-cli  Require an isolated MinIO service"
	@echo "test-native           Require a ZXing reader and test writer"
	@echo "go-build / build      Compile packages / build itb"
	@echo "bins / verify-bins / build-full  Build, verify or embed Linux native tools"
	@echo "ci                    Install, check, run test-unit and build itb"
	@echo "version / serve / clean  Show version / run HTTP server / remove generated files"

version:
	@echo "$(VERSION)"

setup: ci-install

ci-install:
	$(GO) list -mod=readonly -deps -test $(GO_PACKAGES) > /dev/null

ci:
	$(MAKE) ci-install
	$(MAKE) check
	$(MAKE) test-unit
	$(MAKE) build

check: go-check
go-check:
	$(GO) mod verify
	$(GO) vet $(GO_PACKAGES)

test: go-test
go-test:
	$(GO) test -count=1 $(GO_PACKAGES)

test-unit:
	$(GO) test -count=1 $(GO_PACKAGES) $(UNIT_FLAGS)

coverage: go-coverage
go-coverage:
	@mkdir -p "$(dir $(COVERAGE_OUT))"
	$(GO) test -count=1 $(GO_PACKAGES) $(UNIT_FLAGS) -covermode=atomic -coverprofile="$(COVERAGE_OUT)"
	@test -s "$(COVERAGE_OUT)"

test-race:
	$(GO) test -count=1 -race ./internal/compress ./internal/httpapi ./internal/nativebin ./internal/barcode

test-minio:
	ITB_REQUIRE_MINIO=1 $(GO) test ./internal/s3 -run '^TestMinIOIntegration$$' -v -count=1

test-minio-cli:
	ITB_REQUIRE_MINIO=1 $(GO) test ./internal/s3 -run '^TestMinIOCLIE2E$$' -v -count=1

test-native:
	ITB_REQUIRE_BARCODE_NATIVE=1 CGO_ENABLED=0 $(GO) test ./internal/barcode ./internal/cmd ./internal/httpapi -run '^(TestNative|TestBarcode|TestAtomicGeneration|TestConcurrentNoClobber|TestGenerateCreatesParentDirectories|TestGeneratedFileMode|TestGenerationCommitFailure|TestCode128)' -v -count=1

go-build:
	CGO_ENABLED=0 $(GO) build $(GO_PACKAGES)

fmt:
	gofmt -l -w .

fmt-check:
	@files="$$(gofmt -l .)"; \
	if [ -n "$$files" ]; then \
		echo "gofmt changes needed in:"; \
		echo "$$files"; \
		exit 1; \
	fi

build:
	CGO_ENABLED=0 $(GO) build -trimpath $(LDFLAGS) -o "$(OUTPUT)" .

bins:
ifeq ($(GOOS),linux)
	./scripts/build-linux-bins-container.sh $(GOARCH) bins/linux-$(GOARCH)
else
	@echo "bins target currently supports Linux only"
	@exit 1
endif

verify-bins:
ifeq ($(GOOS),linux)
	./scripts/verify-linux-abi.sh $(GOARCH) bins/linux-$(GOARCH)
else
	@echo "verify-bins target currently supports Linux only"
	@exit 1
endif

build-full: bins
	$(MAKE) verify-bins
	$(MAKE) build

serve: build
	./itb serve

clean:
	rm -f itb coverage.out
