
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

check: vendor-claims ratchet test-scripts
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

# The assumption ratchets (nmax): each language's assumption count must equal its nmax-assumptions
ratchet: ratchet-rust ratchet-python ratchet-ts ratchet-ruby

# Python: nmax-ratchet counts bindings/python's ::nmax_assumption tests against its nmax-assumptions
ratchet-python:
	cd bindings/python && uv run nmax-ratchet

# Rust: the nmax CLI pinned to Cargo.lock's nmax counts the workspace's ::nmax_assumption tests
ratchet-rust:
	cli="$({{just_executable()}} nmax-cli)" && "$cli" ratchet

# The claim files import the native addon, so it is built first; without it vitest collects nothing.
# TypeScript: nmax-ratchet counts bindings/node's nmax_assumption tests (Node 24 or later)
ratchet-ts:
	@test -d bindings/node/node_modules || { echo "ratchet-ts: bindings/node has no node_modules: run 'npm ci' there first" >&2; exit 1; }
	{{just_executable()}} -f bindings/node/justfile build-debug
	cd bindings/node && npx --no nmax-ratchet

# Built into target/nmax-cli/<version> on first use.
# Print the path of the nmax CLI (crates.io nullius-maximus) at the version Cargo.lock pins for nmax
[script("bash")]
nmax-cli:
	set -euo pipefail
	version=$(cargo pkgid nmax | sed 's/.*[@#]//')
	root="target/nmax-cli/$version"
	if [ ! -x "$root/bin/nmax" ]; then
		cargo install -q --locked nullius-maximus --version "=$version" --root "$root" --bin nmax >&2
	fi
	echo "$PWD/$root/bin/nmax"

# The real tier: every claim run against the real subject. Local only, never in CI or `just check`
real: real-rust real-python real-ts real-ruby

# Python: bindings/python's claims behind nmax-real-guard
real-python:
	cd bindings/python && uv run nmax-real-guard

# The network ones need badssl.com, and Heroku's OUTPUNCH_HEROKU_WS_URL.
# Rust: each crate's nmax claims behind the empty-run guard (nmax product.md §5), then the old-format ones
[script("bash")]
real-rust:
	set -euo pipefail
	for crate in outpunch outpunch-axum; do
		args=(-p "$crate" --features "$crate/real" --test claims)
		listing=$(cargo test "${args[@]}" -- --list ::nmax_real)
		n=$(grep -c '::nmax_real: test$' <<<"$listing" || true)
		[ "$n" -ge 1 ] || { echo "real: $crate lists no real-tier tests" >&2; exit 1; }
		cargo test "${args[@]}" -- ::nmax_real
	done
	cargo test -p outpunch-client --test claims -- --ignored --skip claim_heroku
	# The legacy Heroku test reports a pass when its URL is unset, so it runs only when the URL is set.
	if [ -n "${OUTPUNCH_HEROKU_WS_URL:-}" ]; then
		cargo test -p outpunch-client --test claims -- --ignored claim_heroku
	else
		echo "real: claim_heroku NOT RUN: OUTPUNCH_HEROKU_WS_URL is unset" >&2
	fi

# TypeScript: bindings/node's claims behind nmax-real-guard (Node 24 or later; the source claim fetches one nodejs.org page)
real-ts:
	cd bindings/node && npx nmax-real-guard -- --project real

# Ruby: each Gemfile dir's nmax-ratchet (rspec --dry-run; the binding's extension compiled first)
ratchet-ruby:
	cd bindings/ruby && mise exec -- bundle exec rake compile && mise exec -- bundle exec nmax-ratchet
	cd adapters/ruby/rack && mise exec -- bundle exec nmax-ratchet

# Ruby: each Gemfile dir's nmax claims behind nmax-real-guard, then the old-format ruby-builder spec (:real)
real-ruby:
	cd bindings/ruby && mise exec -- bundle exec rake compile && mise exec -- bundle exec nmax-real-guard -- spec/claims && mise exec -- bundle exec rspec --tag real
	cd adapters/ruby/rack && mise exec -- bundle exec nmax-real-guard -- spec/claims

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
