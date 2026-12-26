# Hamplard Contract — Makefile

NETWORK       = testnet
CONTRACT_NAME = hamplard
WASM_PATH     = target/wasm32v1-none/release/$(CONTRACT_NAME).wasm
WASM_OPT      = target/wasm32v1-none/release/$(CONTRACT_NAME).optimized.wasm

.PHONY: test bench build optimize deploy-testnet deploy-and-init-testnet clean fmt fmt-check check lint check-events deny snapshots

test:		## Run the full test suite (all targets, reports every failure)
	cargo test -p hamplard --no-fail-fast

# Re-run the benchmark_* tests and regenerate the table in docs/BENCHMARKS.md.
bench:
	sh ./scripts/bench.sh

build:
	stellar contract build

optimize: build
	stellar contract optimize --wasm $(WASM_PATH)
	@echo "Optimized: $(WASM_OPT)"

deploy-testnet:
	@: "$${STELLAR_ACCOUNT:?Set STELLAR_ACCOUNT to the funded testnet account used to deploy and sign __constructor}" \
		"$${ADMIN_ADDRESS:?Set ADMIN_ADDRESS}" \
		"$${SECONDARY_ADMIN_ADDRESS:?Set SECONDARY_ADMIN_ADDRESS}" \
		"$${TREASURY_ADDRESS:?Set TREASURY_ADDRESS}" \
		"$${DEFAULT_FEE_PCT:?Set DEFAULT_FEE_PCT (0-100)}" \
		"$${MAX_COURSES_PER_INSTRUCTOR:?Set MAX_COURSES_PER_INSTRUCTOR}" \
		"$${REFUND_WINDOW_LEDGERS:?Set REFUND_WINDOW_LEDGERS}" \
		"$${REVOCATION_CHALLENGE_PERIOD:?Set REVOCATION_CHALLENGE_PERIOD}"
	$(MAKE) optimize
	NETWORK="$(NETWORK)" sh ./scripts/deploy-testnet.sh "$(WASM_OPT)"

deploy-and-init-testnet: deploy-testnet

fmt:
	cargo fmt

fmt-check:
	cargo fmt --check

check:
	cargo check

# Verify that the publish call sites, EVENT_TOPIC_NAMES and
# docs/event-conventions.md list exactly the same event topics (#913).
check-events:
	python3 ./scripts/check_event_catalogue.py

lint:
	cargo clippy --all-targets -- -D warnings

deny:
	cargo deny --manifest-path ../../Cargo.toml --locked check

snapshots:		## Regenerate test snapshots intentionally (never run on CI)
	UPDATE_SNAPSHOTS=1 cargo test

clean:
	cargo clean
