GO ?= go
GO_PACKAGES ?= ./...

VERSION := $(shell date +%Y-%m-%d)-$(shell git rev-parse --short HEAD 2>/dev/null || echo "unknown")
LDFLAGS := -ldflags "-s -w -X main.version=$(VERSION)"

GOOS := $(shell go env GOOS)
GOARCH := $(shell go env GOARCH)

# 标准检查/测试/构建入口（对齐 project-standards assets/go/go.mk）。
# check、test 为保留的旧入口别名，CI 与文档继续使用。
go-check:
	$(GO) mod verify
	$(GO) vet $(GO_PACKAGES)

go-test:
	$(GO) test $(GO_PACKAGES)

go-build:
	$(GO) build $(GO_PACKAGES)

# gofmt 随 Go 工具链分发，与 go.mod 锁定的版本一致，不引入额外格式化依赖。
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
	go build $(LDFLAGS) -o itb .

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

build-full: bins verify-bins
	go build $(LDFLAGS) -o itb .

check: go-check

test: go-test

test-unit:
	go test ./... -skip '^TestMinIO(Integration|CLIE2E)$$'

serve: build
	./itb serve

clean:
	rm -f itb

.PHONY: go-check go-test go-build fmt fmt-check build bins verify-bins build-full check test test-unit serve clean
