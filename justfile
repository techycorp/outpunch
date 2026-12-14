
default:
	@just --list | lolcat

build:
	cargo build

test:
	cargo test

test-core:
	cargo test -p outpunch

test-axum:
	cargo test -p outpunch-axum

test-client:
	cargo test -p outpunch-client

check: vendor-claims test-scripts
	cargo check

# Tests of the repo's own scripts (the CI path mapping)
test-scripts:
	python scripts/ci_paths_tests.py

vendor-claims:
	@command -v vending-machine >/dev/null || { echo "vending-machine not installed: clone techycorp/vending-machine and run just install" >&2; exit 1; }
	vending-machine check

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

# The real tier: the network group's claims (vendor-claims.toml) run against the real subject.
# Local only, never in CI or `just check`
real: real-rust real-ruby

# Needs badssl.com, and Heroku's OUTPUNCH_HEROKU_WS_URL.
# Rust: outpunch-client's rustls and Heroku claims
[script("bash")]
real-rust:
	set -euo pipefail
	cargo test -p outpunch-client --test claims -- --ignored --skip claim_heroku
	# The legacy Heroku test reports a pass when its URL is unset, so it runs only when the URL is set.
	if [ -n "${OUTPUNCH_HEROKU_WS_URL:-}" ]; then
		cargo test -p outpunch-client --test claims -- --ignored claim_heroku
	else
		echo "real: claim_heroku NOT RUN: OUTPUNCH_HEROKU_WS_URL is unset" >&2
	fi

# Ruby: bindings/ruby's ruby-builder spec (tag :real; needs the network), the extension compiled first
real-ruby:
	cd bindings/ruby && mise exec -- bundle exec rake compile && mise exec -- bundle exec rspec --tag real

fmt:
	cargo fmt

fmt-check:
	cargo fmt --check

clippy:
	cargo clippy -- -D warnings

lint: fmt-check clippy

test-all: test test-python test-node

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
