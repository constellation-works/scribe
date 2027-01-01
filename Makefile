.PHONY: help build test goldens fmt fmt-check clippy check-bin deny structure doc-updated-date readme-links docs-index-check docs-index feature-board-check feature-board standards-check ci-fast ci-lint ci install update-plugins validate-plugin clean cleanup-branches

CARGO ?= cargo
# Every build uses the committed Cargo.lock as is; a stale lock fails instead
# of being rewritten (STD-05 R23).
LOCKED := --locked
BINARY := scribe
INSTALL_BIN_DIR ?= $(HOME)/.cargo/bin
# The plugin as both local marketplace manifests name it.
PLUGIN_ID := scribe@scribe-local
# `make goldens UPDATE=1` rewrites the golden files instead of comparing.
UPDATE ?=
# `STANDARDS_STRICT=1` makes a missing docs/standards/ a failure (CI sets it).
STANDARDS_STRICT ?=
# GitHub Actions sets CI=true. There a missing gate tool fails the gate;
# locally it warns and skips or falls back (STD-04 R10, decision in
# docs/design/0-scribe/4_decisions.md).
CI ?=
# `make cleanup-branches CONFIRM=1` passes `--confirm` to remove selected
# worktrees and branches; default is a dry run.
CONFIRM ?=

# The script formatters (STD-12 R3): ruff format for Python, shfmt for shell.
# CI pins both (.github/workflows/ci.yml); set RUFF or SHFMT to another command.
RUFF ?= ruff
SHFMT ?= shfmt
# The Python or shell sources, NUL-separated: tracked or untracked and not
# ignored, outside docs/standards/ (scripts/check-script-style.py --list).
SCRIPT_SOURCES = python3 scripts/check-script-style.py --list

# $(call missing_tool,<tool>,<what it provides>[,<install command>]): fail
# under CI, else warn.
define missing_tool
	if [ "$(CI)" = "true" ]; then \
		echo "error: $(1) is not installed; CI requires it for $(2)." >&2; exit 1; \
	fi; \
	echo "warning: $(1) not installed; continuing without $(2) (CI requires it)." >&2; \
	echo "         install: $(if $(3),$(3),cargo install $(1) --locked)" >&2
endef

help:
	@echo "scribe make targets"
	@echo ""
	@echo "  make ci-fast          Pre-handoff gate: fmt (Rust, Python, shell), structure, readme-links, docs-index, feature-board, standards-check (no Scribe product crate build; compiles Clippy and rustc fixtures, needs clippy)"
	@echo "  make ci-lint          clippy -D warnings (required) + cargo-deny (skipped locally if not installed)"
	@echo "  make check-bin        cargo check -p scribe --bin scribe (production features only; no test-support)"
	@echo "  make test             All tests (nextest when installed, else cargo test) + doctests"
	@echo "  make goldens          Compare --help and output goldens with the built binary"
	@echo "  make goldens UPDATE=1 Regenerate goldens after an intended surface change"
	@echo "  make standards-check  Run the vendored standards check (docs/standards/check.sh)"
	@echo "  make docs-index       Regenerate docs/INDEX.md"
	@echo "  make feature-board    Regenerate docs/design/FEATURES.md"
	@echo "  make ci               Everything above; what CI runs"
	@echo "  make update-plugins   Refresh the installed Claude Code, Codex and Antigravity plugins from this checkout"
	@echo "  make validate-plugin  Run claude plugin validate on plugin/claude-code (local release step; needs the claude program on PATH)"
	@echo "  make cleanup-branches  Dry run: list every linked worktree and local branch except the primary and invoking checkouts, main, agent-main and their checked-out branches, mark what --confirm would keep or lose, and change nothing"
	@echo "                         CONFIRM=1 (DESTRUCTIVE): save uncommitted changes (.staged.patch/.patch) and ignored files (.ignored.tar, skipping CACHEDIR.TAG build output; CLEANUP_BRANCHES_IGNORED_MAX_BYTES defaults to 268435456 and refuses 0) outside removed worktrees, pin unmerged tips (missing worktrees included) under refs/cleanup-backups/, recheck each worktree and its pinned HEAD commit before removal, keep locked and damaged worktrees, hidden edits (skip-worktree/assume-unchanged), unsaved submodule work, worktrees that cannot be backed up, worktrees containing a kept or protected checkout and the branches kept worktrees hold, then remove the rest; do not run during an Orbit drain"
	@echo "  make build | fmt | install | clean"

build:
	$(CARGO) build --workspace $(LOCKED)

# ---------------------------------------------------------------------------
# Gates
# ---------------------------------------------------------------------------

# Cargo fmt follows module declarations. Topic files included in an integration
# target keep its public libtest names and need a separate rustfmt invocation.
TEST_CASES := $(filter-out crates/scribe/tests/support/%,$(wildcard crates/scribe/tests/*/*.rs crates/scribe/tests/*/*/*.rs))

fmt:
	$(CARGO) fmt --all
	rustfmt $(TEST_CASES)
	@if command -v $(firstword $(RUFF)) >/dev/null 2>&1; then \
		sources=$$(mktemp) || exit $$?; \
		trap 'rm -f "$$sources"' EXIT; \
		$(SCRIPT_SOURCES) python >"$$sources" || exit $$?; \
		xargs -0 $(RUFF) format <"$$sources"; \
	else $(call missing_tool,ruff,the Python formatter,uv tool install ruff@0.17.6); fi
	@if command -v $(firstword $(SHFMT)) >/dev/null 2>&1; then \
		sources=$$(mktemp) || exit $$?; \
		trap 'rm -f "$$sources"' EXIT; \
		$(SCRIPT_SOURCES) shell >"$$sources" || exit $$?; \
		xargs -0 $(SHFMT) -w <"$$sources"; \
	else $(call missing_tool,shfmt,the shell formatter,go install mvdan.cc/sh/v3/cmd/shfmt@v3.15.0); fi

# Rust, Python (ruff.toml) and shell (.editorconfig) formatting (STD-12 R3).
fmt-check:
	$(CARGO) fmt --all -- --check
	rustfmt --check $(TEST_CASES)
	@if command -v $(firstword $(RUFF)) >/dev/null 2>&1; then \
		sources=$$(mktemp) || exit $$?; \
		trap 'rm -f "$$sources"' EXIT; \
		$(SCRIPT_SOURCES) python >"$$sources" || exit $$?; \
		xargs -0 $(RUFF) format --check <"$$sources"; \
	else $(call missing_tool,ruff,the Python format check,uv tool install ruff@0.17.6); fi
	@if command -v $(firstword $(SHFMT)) >/dev/null 2>&1; then \
		sources=$$(mktemp) || exit $$?; \
		trap 'rm -f "$$sources"' EXIT; \
		$(SCRIPT_SOURCES) shell >"$$sources" || exit $$?; \
		xargs -0 $(SHFMT) -d <"$$sources"; \
	else $(call missing_tool,shfmt,the shell format check,go install mvdan.cc/sh/v3/cmd/shfmt@v3.15.0); fi

# STD-09 R29: changed root and docs/ Markdown must keep updated_date
# current. Standalone and non-compiling so the DOCS_ONLY CI leg
# (.github/workflows/ci.yml) can run it without the Rust fixtures that
# structure compiles.
doc-updated-date:
	python3 -I scripts/check-doc-updated-date.py

# Structure checks: the architecture map (STD-02 R43), the footprint
# companions map, dependency direction (STD-02 R1-R6), unit-test module
# reachability (STD-02 R19),
# terminal/stream ownership (STD-01 R17), one-level parent paths (STD-12 R26),
# Python and shell names, blank lines and line width (STD-12 R2, R4, R5),
# current-format claims in the store spec against FORMAT, stable error
# codes in the output contract against `fn code(`, shipped version
# parity (RELEASING.md step 3), and the cases that test those gates themselves
# (STD-04 R2, R12). The fixture groups in check-gate.sh are Clippy boundary
# checks and terminal-guard alias-scoping checks. The Clippy fixtures use cargo
# clippy and need the clippy component; the rustc fixtures use Rust 2024
# metadata compilation and need only rustc. Neither group builds the Scribe
# crate. See scripts/tests/check-gate.sh for individual cases. The install
# target checks (scripts/tests/check-make-install.sh) also compile a one-file
# fixture crate named scribe, not the Scribe crate.
structure: doc-updated-date
	python3 -I .github/test_ci_docs.py
	./scripts/check-architecture-map.sh
	./scripts/check-footprint-companion.sh
	python3 scripts/sync-skill.py --check
	python3 scripts/sync-orbit-package.py --check
	./scripts/check-dependency-direction.sh
	./scripts/check-test-module.sh
	./scripts/check-terminal-guard.sh
	./scripts/check-source-style.sh
	python3 scripts/check-script-style.py
	python3 scripts/check-store-format-claim.py
	python3 scripts/check-error-codes-doc.py
	python3 scripts/check-session-id-outcome.py
	python3 scripts/check-release-version.py
	python3 -I scripts/tests/test_direction_lex.py
	python3 -I scripts/tests/test_shell_lex.py
	python3 -I scripts/tests/test_check_script_style.py
	python3 -I scripts/tests/test_check_source_style.py
	python3 -I scripts/tests/test_check_error_codes_doc.py
	./scripts/tests/check-gate.sh
	./scripts/tests/check-release-promotion.sh
	python3 scripts/tests/check-release-workflow.py
	./scripts/tests/check-release-version.sh
	./scripts/tests/check-make-install.sh
	./scripts/tests/check-cleanup-branches.sh
	./scripts/tests/check-timer-real-load.sh

# STD-09 R12, R17: every relative link, heading anchor and image path in README.md
# and covered root and docs/ Markdown files resolves, in Markdown and in HTML
# href, src and srcset. External URLs are not checked: the gate needs no network.
readme-links:
	python3 scripts/check-readme-link.py

docs-index-check:
	python3 scripts/generate-docs-index.py --check

docs-index:
	python3 scripts/generate-docs-index.py

feature-board-check:
	python3 scripts/generate-feature-board.py --check

feature-board:
	python3 scripts/generate-feature-board.py

clippy:
	$(CARGO) clippy --workspace --all-targets $(LOCKED) -- -D warnings

# The binary alone, production features only. The gates that compile scribe
# (ci-lint, test and goldens) also build test targets, where the
# dev-dependencies turn on scribe-core/test-support; feature unification lends
# it to the binary too: code in the binary that names something public only
# under that feature passes those gates and fails first at a release or
# cargo install. Checking only the bin target of the one package keeps
# dev-dependencies (and their features) out of the build.
check-bin:
	$(CARGO) check $(LOCKED) -p $(BINARY) --bin $(BINARY)

# Supply chain (STD-02 R23, STD-05 R23/R24): advisories, licenses, sources.
deny:
	@if $(CARGO) deny --version >/dev/null 2>&1; then \
		cargo_home="$${CARGO_HOME:-$$HOME/.cargo}"; \
		deny_db="$$cargo_home/advisory-dbs"; \
		writable_parent="$$deny_db"; \
		while [ ! -d "$$writable_parent" ]; do \
			parent=$$(dirname "$$writable_parent"); \
			[ "$$parent" = "$$writable_parent" ] && break; \
			writable_parent="$$parent"; \
		done; \
		if [ ! -w "$$writable_parent" ] || [ ! -x "$$writable_parent" ]; then \
			mkdir -p "$(CURDIR)/target/cargo-deny"; \
			deny_config="$(CURDIR)/target/cargo-deny/deny-$$$$.toml"; \
			sed 's@^db-path = "\$$CARGO_HOME/advisory-dbs"$$@db-path = "$(CURDIR)/target/cargo-deny/advisory-dbs"@' deny.toml > "$$deny_config"; \
			$(CARGO) deny check --config "$$deny_config"; \
		else \
			$(CARGO) deny check; \
		fi; \
	else \
		$(call missing_tool,cargo-deny,the supply-chain check); \
	fi

# nextest enforces per-test timeouts (.config/nextest.toml, STD-03 R21/R22)
# and fails a selection that matches no test (STD-04 R10); plain cargo test
# does neither, so the fallback says so. nextest does not run doctests, so
# they are a second leg; the core crate carries at least one (STD-04 R14).
test:
	@if $(CARGO) nextest --version >/dev/null 2>&1; then \
		$(CARGO) nextest run --workspace --all-targets $(LOCKED) --no-tests=fail; \
	else \
		$(call missing_tool,cargo-nextest,per-test timeouts and the zero-test check); \
		$(CARGO) test --workspace --all-targets $(LOCKED); \
	fi
	$(CARGO) test --workspace --doc $(LOCKED)

# Goldens of the shipped surface (STD-01 R24): captured from the built binary.
goldens:
	@if $(CARGO) nextest --version >/dev/null 2>&1; then \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) nextest run -p $(BINARY) --test goldens $(LOCKED) --no-tests=fail; \
	else \
		$(call missing_tool,cargo-nextest,the zero-test check); \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) test -p $(BINARY) --test goldens $(LOCKED); \
	fi

# The constellation standards this repo adopts are declared in canon.toml and
# vendored under docs/standards/ by `canon sync`, which also writes check.sh.
# Until then this warns and passes, so a fresh copy of the template
# builds; with STANDARDS_STRICT=1 (set in CI) a missing vendor fails.
standards-check:
	@if [ -f docs/standards/check.sh ]; then \
		sh docs/standards/check.sh; \
	elif [ "$(STANDARDS_STRICT)" = "1" ]; then \
		echo "error: standards not vendored yet (no docs/standards/check.sh)." >&2; \
		echo "       canon adopt <STD-nn>... --canon-url https://github.com/constellation-works/constellation.git, then canon sync" >&2; \
		exit 1; \
	else \
		echo "warning: standards not vendored yet (no docs/standards/check.sh); skipping." >&2; \
		echo "         canon adopt <STD-nn>... --canon-url https://github.com/constellation-works/constellation.git, then canon sync" >&2; \
	fi

# Pre-handoff gate for agents: every parity check CI runs that needs no build
# of scribe (STD-04 R12). It compiles the fixtures that structure runs, not
# the Scribe crates: the Clippy cases need cargo clippy, so the gate needs it,
# and the rustc cases compile fixture files directly. Goldens need the binary, so
# they are their own target.
ci-fast: fmt-check structure readme-links docs-index-check feature-board-check standards-check

ci-lint: clippy deny

# Full pass. Keep aligned with .github/workflows/ci.yml (via test-cost.sh).
ci: ci-fast ci-lint check-bin test goldens

# ---------------------------------------------------------------------------
# Install
# ---------------------------------------------------------------------------

# Cargo's target directory moves with CARGO_TARGET_DIR or build.target-dir, so
# the binary is read from the directory `cargo metadata` reports, not target/.
# Output for an explicit target (build.target, CARGO_BUILD_TARGET) lands under
# the triple, which is not resolved here: install then reads
# <target-dir>/release/$(BINARY), fails when nothing is there, and copies any
# stale binary that is (scripts/tests/check-make-install.sh).
install:
	$(CARGO) build --release --bin $(BINARY) $(LOCKED)
	exe=$$($(CARGO) metadata --format-version 1 --no-deps $(LOCKED) \
		| sed -n 's|.*"target_directory":"\([^"]*\)".*|\1/release/$(BINARY)|p'); \
	if [ -z "$$exe" ] || [ ! -f "$$exe" ]; then \
		echo "error: no built $(BINARY) at $${exe:-<unknown: cargo metadata gave no target directory>}" >&2; \
		exit 1; \
	fi; \
	install -d $(INSTALL_BIN_DIR) && \
	install -m 755 "$$exe" $(INSTALL_BIN_DIR)/$(BINARY)

# Refresh the plugin each harness installed from this checkout's `scribe-local`
# marketplace (docs/guide/claude-code.md). A harness that is not on PATH is skipped; a
# failing command stops the target. Restart the harness afterwards.
update-plugins:
	@if command -v claude >/dev/null 2>&1; then \
		set -ex; \
		claude plugin marketplace update scribe-local; \
		claude plugin update $(PLUGIN_ID); \
	else \
		echo "update-plugins: claude is not on PATH; skipped." >&2; \
	fi
	@if command -v codex >/dev/null 2>&1; then \
		set -ex; \
		codex plugin add $(PLUGIN_ID) --json; \
	else \
		echo "update-plugins: codex is not on PATH; skipped." >&2; \
	fi
	@if command -v agy >/dev/null 2>&1; then \
		set -ex; \
		agy plugin install ./plugin/antigravity; \
	else \
		echo "update-plugins: agy is not on PATH; skipped." >&2; \
	fi

# Release-preparation step (RELEASING.md step 4): validate the Claude Code
# plugin layout. It needs the Claude Code program, so it runs locally before
# a release and is no CI requirement; without the program it fails instead of
# skipping, so a release never silently loses the check.
validate-plugin:
	@if command -v claude >/dev/null 2>&1; then \
		claude plugin validate plugin/claude-code; \
	else \
		echo "error: validate-plugin needs the Claude Code program (claude) on PATH; install Claude Code, then rerun make validate-plugin." >&2; \
		exit 1; \
	fi

clean:
	$(CARGO) clean

# Destructive with CONFIRM=1: saves uncommitted changes (.staged.patch/.patch)
# and ignored files (.ignored.tar, skipping CACHEDIR.TAG build output;
# CLEANUP_BRANCHES_IGNORED_MAX_BYTES refuses 0) outside removed worktrees, pins
# unmerged tips (missing worktrees included) under refs/cleanup-backups/,
# rechecks each worktree and its pinned HEAD commit before removal, then removes
# selected worktrees and branches. It keeps locked and damaged worktrees, hidden
# edits (skip-worktree/assume-unchanged), unsaved submodule work, worktrees that
# cannot be backed up, worktrees containing a kept or protected checkout
# (removable nested ones go first) and the branches kept worktrees hold.
cleanup-branches:
ifeq ($(CONFIRM),1)
	./scripts/cleanup-branches.sh --confirm
else
	./scripts/cleanup-branches.sh
endif
