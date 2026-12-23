
default:
	@just --list | lolcat

build:
	cargo build

test:
	cargo test
	just test-host-logging

# The core's host-logging code and tests: no root workspace member turns the feature on (only the
# Ruby extension does, in its own workspace)
test-host-logging:
	cargo test -p outpunch --features host-logging

test-core:
	cargo test -p outpunch

test-axum:
	cargo test -p outpunch-axum

test-client:
	cargo test -p outpunch-client

# The gate, fast tier only (unit and integration tests, lint): what a merge, deploy or install requires.
# Slow tiers are the slow-* recipes; the weekly workflow (.github/workflows/slow.yml) runs them.
check: test-scripts lint test

# Tests of the repo's own scripts (the CI path mapping, the package files check, the import check, the TLA+ mutation check with a fake TLC)
test-scripts:
	python scripts/ci_paths_tests.py
	python scripts/package_files_tests.py
	python scripts/deep_imports_tests.py
	python scripts/version_tests.py
	python scripts/tla/mutants_tests.py

# Build or pack every published package and check it ships the root LICENSE
license-check:
	python scripts/license.py check

# Copy the root LICENSE into every package directory (after editing LICENSE)
license-sync:
	python scripts/license.py sync

# Installed dependencies and tool state (.venv, node_modules, graphify-out, editor dirs) are kept.
# Wipe all build output: Rust targets, TLC runs, built extensions, gems, JS output
clean:
	cargo clean
	rm -rf target/tlc bindings/ruby/target bindings/ruby/tmp bindings/ruby/pkg bindings/ruby/*.gem \
		bindings/ruby/lib/outpunch/*.bundle bindings/ruby/lib/outpunch/*.so \
		bindings/node/dist bindings/node/*.node bindings/node/npm/*/*.node bindings/python/src/outpunch/*.so adapters/ruby/rails/tmp

fmt:
	cargo fmt

fmt-check:
	cargo fmt --check

clippy:
	cargo clippy --all-targets -- -D warnings
	cargo clippy -p outpunch --features host-logging --all-targets -- -D warnings

lint: fmt-check clippy check-imports

# No import climbs more than one level (scripts/deep_imports.py)
check-imports:
	python scripts/deep_imports.py

# Fast tier of every language (unit and integration)
test-all: test test-python test-node

# Slow tiers, one recipe each; run on request (docs/testing.md, "Tiers"). The weekly workflow runs all but slow-ignored (fails until the open findings are fixed) and slow-tla-all (about 5 hours).
slow-system-node:
	just -f bindings/node/justfile test-system
	cd bindings/node && bash scripts/package-smoke-test.sh

# Build or pack every published package and check it ships the root LICENSE
slow-license: license-check

# Mutation and trace checks (about 27 minutes on a GitHub runner); run weekly on GitHub
slow-tla: tla-mutants tla-traces

# Every model (about 5 hours on all cores); local only
slow-tla-all: tla-all slow-tla

# Ignored reproductions of open model findings; they fail until fixed
slow-ignored:
	cargo test -p outpunch -p outpunch-axum -- --ignored

# Platform gem build and smoke test, source gem smoke test (the weekly workflow also boots the Rack and Rails adapters)
slow-ruby-gems:
	bash bindings/ruby/scripts/build-platform-gem.sh 3.3
	bash bindings/ruby/scripts/platform-gem-smoke-test.sh bindings/ruby/pkg/outpunch-ruby-*-x86_64-linux.gem 3.3.5
	bash bindings/ruby/scripts/source-gem-smoke-test.sh

slow-all: slow-tla-all slow-system-node slow-license slow-ruby-gems

coverage:
	cargo tarpaulin -p outpunch -p outpunch-axum -p outpunch-client --out stdout

# Replay a traffic file through a local server and client, keeping every log (crates/outpunch-sim/README.md)
sim file="crates/outpunch-sim/traffic/basic.ndjson" *args="--request-timeout 3 --client-idle-timeout 4 --ping-interval 1 --idle-timeout 3":
	cargo build -q -p outpunch-sim
	cargo build -q -p outpunch-client --bin outpunch-client
	cargo build -q -p outpunch-axum --example server
	target/debug/outpunch-sim {{file}} {{args}}

# TLA+ models (spec/); see spec/README.md
tla cfg="Tunnel" *args:
	scripts/tla/tlc spec/Tunnel.tla spec/{{cfg}}.cfg {{args}}

tla-all:
	scripts/tla/check-all spec/models.txt

# Check the TLA+ properties catch known bugs (spec/mutations.txt)
tla-mutants:
	scripts/tla/mutants spec/mutations.txt

# Check that executions of the core's tests are behaviors of the model (trace validation)
tla-traces:
	python spec/trace/check_traces.py

# Python bindings
build-python:
	just -f bindings/python/justfile build

dev-python:
	just -f bindings/python/justfile dev

test-python:
	just -f bindings/python/justfile test

# Node.js bindings
build-node:
	just -f bindings/node/justfile build

test-node:
	just -f bindings/node/justfile test
