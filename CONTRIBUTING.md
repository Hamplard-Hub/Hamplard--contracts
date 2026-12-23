# Contributing

## Storage keys

`DataKey` is frozen. Add new storage-key variants to `DataKey2`, and when
`DataKey2` is full, add a `DataKey3`. Never move or rename a variant in any
storage-key enum: Soroban derives the on-chain key encoding from the enum, so
changing it can orphan existing contract data. The storage-key XDR regression
test must be updated only for intentional, reviewed changes.
# Contributing to Hamplard Contracts

## Running tests

Tests use the toolchain pinned in `rust-toolchain.toml` (currently `1.88.0`):

```bash
cargo test -p hamplard --no-fail-fast
# or, from the contract crate:
cd contracts/hamplard
make test
```

The test suite must leave `git status` clean on a checkout. Do not commit generated
artifacts (`target/`, `*.optimized.wasm`, `.stellar/`, etc.) — they are covered by
`.gitignore`.

## Test snapshots

`contracts/hamplard/test_snapshots/` holds JSON snapshots capturing ledger state and
authorization traces for test scenarios. They are **not committed**:

- The directory is gitignored (`/contracts/hamplard/test_snapshots/`).
- `cargo test -p hamplard --no-fail-fast` / `make test` must never modify tracked files; snapshots are regenerated
  locally only when you explicitly choose to.
- CI fails if `git status` shows snapshot changes after a test run.

### Refreshing snapshots on purpose

When a legitimate change (for example an SDK upgrade) alters snapshot content, regenerate
them intentionally and commit the snapshot changes in a separate commit from logic
changes:

```bash
cd contracts/hamplard
make snapshots      # runs UPDATE_SNAPSHOTS=1 cargo test
```

Review the resulting diff carefully (`git diff --stat contracts/hamplard/test_snapshots`)
to confirm it reflects the intended change only, then commit:

```bash
git add contracts/hamplard/test_snapshots
git commit -m "test: regenerate snapshots for <reason>"
git add -A
git commit -m "<logic change>"
```

## Pull requests

- Keep logic changes and snapshot regeneration in separate commits.
- Run `cargo clippy --all-targets -- -D warnings` (`make lint`) before pushing.
- Run `cargo fmt` (`make fmt`) before pushing.
# Contributing to Hamplard Contracts

Thank you for contributing to Hamplard Contracts!

## Storage Key Rules (`DataKey` / `DataKey2`)

Soroban enforces a per-enum variant limit (50 variants) on `#[contracttype]` enums. To stay under this limit without breaking deployed contract state, storage keys are split across `DataKey` and `DataKey2` in `contracts/hamplard/src/lib.rs`:

1. **`DataKey` is frozen.** Do not add new variants to `DataKey`.
2. **Add all new storage keys to `DataKey2`.** When `DataKey2` approaches the 50-variant limit, create `DataKey3` for subsequent keys.
3. **Never move, rename, or change the payload types of an existing variant.** Soroban encodes `#[contracttype]` enum keys using their variant name and payload in XDR. Moving a key between enums or renaming it silently changes its on-chain XDR encoding and orphans existing data.
4. **Keep the key-encoding regression test passing.** `contracts/hamplard/src/data_key_encoding_tests.rs` asserts the exact XDR encoding of a fixed set of `DataKey` and `DataKey2` variants so accidental encoding changes fail CI.

## Running Tests

```bash
cargo test
```
