# cherrust: common tasks. `make` or `make help` lists them.

# Installs for the current user by default. For everyone:
#   make build && sudo make install PREFIX=/usr/local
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

# Under sudo, HOME is root's: the default PREFIX would install into /root/.local.
define not_root_home
	@if [ "$$(id -u)" = 0 ] && [ "$(origin PREFIX)" = file ]; then \
		echo "as root, give PREFIX: sudo make $@ PREFIX=/usr/local (or run make $@ without sudo)"; exit 1; fi
endef

# Builds first, but never as root: that would leave root-owned files in target/.
define build_unless_root
	@if [ "$$(id -u)" != 0 ]; then $(MAKE) --no-print-directory build; \
	elif [ ! -x $(BIN) ]; then echo "$(BIN) not found: run 'make build' first, without sudo"; exit 1; fi
endef

# Tells the desktop about the change. Skipped for staged installs. An icon cache
# is only updated if there is one: a new one would hide icons added later.
define refresh
	@if [ -z "$(DESTDIR)" ]; then \
		update-mime-database "$(MIMEDIR)"; \
		update-desktop-database -q "$(APPDIR)" 2>/dev/null; \
		if [ -f "$(ICONDIR)/icon-theme.cache" ]; then gtk-update-icon-cache -qtf "$(ICONDIR)"; fi; \
		touch "$(ICONDIR)" 2>/dev/null; \
	fi; true
endef

.DEFAULT_GOAL := help
.PHONY: help build debug run test lint fmt check bench install uninstall clean

help: ## List targets
	@grep -E '^[a-z]+:.*##' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  make %-10s %s\n", $$1, $$2}'

build: ## Optimised build
	$(CARGO) build --release --locked

debug: ## Unoptimised build
	$(CARGO) build

run: ## Build and start; open a document with FILE=notes.crb
	$(CARGO) run --release -- $(if $(FILE),"$(FILE)")

test: ## Run the tests
	$(CARGO) test --locked
	python3 tools/test_ctb2crb.py

lint: ## Check formatting and common mistakes, as CI does
	$(CARGO) fmt --check
	$(CARGO) clippy --all-targets --locked -- -D warnings

fmt: ## Format the sources
	$(CARGO) fmt

check: lint test ## Lint and test

bench: ## Time the storage and search on a generated 60 MB document
	@dir=$$(mktemp -d) && $(CARGO) run --release --example bench -- "$$dir/bench.crb"; \
	status=$$?; rm -rf "$$dir"; exit $$status

install: ## Build and install app, icon, menu entry and .crb file type
	$(not_root_home)
	$(build_unless_root)
	install -Dm755 $(BIN) "$(BINDIR)/cherrust"
	install -Dm644 data/$(APPID).svg "$(ICONDIR)/scalable/apps/$(APPID).svg"
	install -Dm644 data/$(APPID).xml "$(MIMEDIR)/packages/$(APPID).xml"
	install -Dm644 data/$(APPID).desktop "$(APPDIR)/$(APPID).desktop"
	sed -i 's|^Exec=cherrust|Exec=$(PREFIX)/bin/cherrust|' "$(APPDIR)/$(APPID).desktop"
	$(refresh)

uninstall: ## Remove the installed files (settings are kept)
	$(not_root_home)
	rm -f "$(BINDIR)/cherrust" "$(APPDIR)/$(APPID).desktop" \
	      "$(ICONDIR)/scalable/apps/$(APPID).svg" "$(MIMEDIR)/packages/$(APPID).xml"
	$(refresh)

clean: ## Delete build output
	$(CARGO) clean
