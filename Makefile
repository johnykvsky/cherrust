# cherrust: common tasks. `make` or `make help` lists them.

PREFIX ?= $(HOME)/.local
CARGO  ?= cargo
FILE   ?=

BIN     = target/release/cherrust
BINDIR  = $(DESTDIR)$(PREFIX)/bin
DATADIR = $(DESTDIR)$(PREFIX)/share
APPID   = io.github.cherrust
APPDIR  = $(DATADIR)/applications
MIMEDIR = $(DATADIR)/mime
ICONDIR = $(DATADIR)/icons/hicolor

.DEFAULT_GOAL := help
.PHONY: help build debug run test lint fmt check bench packages install uninstall clean

help: ## List targets
	@grep -E '^[a-z]+:.*##' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  make %-10s %s\n", $$1, $$2}'

build: ## Optimised build
	$(CARGO) build --release

debug: ## Unoptimised build
	$(CARGO) build

run: ## Build and start; open a document with FILE=notes.crb
	$(CARGO) run --release -- $(if $(FILE),"$(FILE)")

test: ## Run the tests
	$(CARGO) test
	python3 tools/test_ctb2crb.py

lint: ## Run clippy
	$(CARGO) clippy --all-targets

fmt: ## Format the sources
	$(CARGO) fmt

check: lint test ## Lint and test

bench: ## Time the storage and search on a generated 60 MB document
	@dir=$$(mktemp -d) && $(CARGO) run --release --example bench -- "$$dir/bench.crb"; \
	status=$$?; rm -rf "$$dir"; exit $$status

packages: ## List newer versions of our dependencies (changes nothing)
	@sh scripts/packages.sh

install: build ## Install app, icon, menu entry and .crb file type (PREFIX=~/.local)
	install -Dm755 $(BIN) "$(BINDIR)/cherrust"
	install -Dm644 data/$(APPID).svg "$(ICONDIR)/scalable/apps/$(APPID).svg"
	install -Dm644 data/$(APPID).xml "$(MIMEDIR)/packages/$(APPID).xml"
	install -d "$(APPDIR)"
	sed 's|^Exec=cherrust|Exec=$(PREFIX)/bin/cherrust|' data/$(APPID).desktop > "$(APPDIR)/$(APPID).desktop"
	$(refresh)

uninstall: ## Remove the installed files (settings are kept)
	rm -f "$(BINDIR)/cherrust" "$(APPDIR)/$(APPID).desktop" \
	      "$(ICONDIR)/scalable/apps/$(APPID).svg" "$(MIMEDIR)/packages/$(APPID).xml"
	$(refresh)

# Tell the desktop about new or removed files. Skipped for staged installs.
define refresh
	@if [ -z "$(DESTDIR)" ]; then \
		update-mime-database "$(MIMEDIR)"; \
		update-desktop-database "$(APPDIR)"; \
		touch "$(ICONDIR)"; \
	fi
endef

clean: ## Delete build output
	$(CARGO) clean
