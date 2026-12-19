# Contributing to Hamplard Contracts

Thanks for helping improve the Hamplard Soroban contracts. This guide covers the
workflow, toolchain, checks, and rules that keep the contract interface and
storage layout stable. Please read it before opening a PR.

## Quick start

1. Fork the repository and create a branch from `main`:

   ```bash
   git checkout -b fix/short-description
   ```

2. Install the pinned toolchain. `rust-toolchain.toml` at the repo root pins
   Rust `1.88.0`, the `wasm32v1-none` target, and `rustfmt`, `clippy`, and
   `rust-src`. `rustup` installs them automatically on the first cargo command.

   ```bash
   rustup show
   cargo --version
   ```

3. Fetch dependencies and verify the baseline builds:

   ```bash
   cargo check
   ```

4. Make your change, add or update tests, and run the checks below.

## Required checks

Run these before opening a pull request:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Shortcuts are also available from `contracts/hamplard/Makefile`:

```bash
make -C contracts/hamplard fmt-check
make -C contracts/hamplard lint
make -C contracts/hamplard test
```

To verify the release Wasm build:

```bash
cargo build --target wasm32v1-none --release
```

CI also runs `cargo deny check` against `deny.toml`; run it locally if you
change dependencies.

### Snapshot tests

Soroban tests write ledger/event snapshots under
`contracts/hamplard/test_snapshots/`. Only regenerate snapshots when your change
intentionally alters the behaviour or event output covered by those tests.

- Do not run `cargo clean` or regenerate the whole snapshot suite for unrelated
  changes.
- Never commit unrelated snapshot churn; keep snapshot diffs scoped to your
  change.
- If a snapshot changes unexpectedly, inspect the diff and understand why before
  updating it.

## Toolchain and dependency rules

- Do not edit `rust-toolchain.toml` or the pinned `soroban-sdk = "=22.0.11"`
  version in isolation. SDK/toolchain upgrades must update both files together
  with `Cargo.lock`.
- Do not add dependencies without a clear need. Any new crate must pass
  `cargo deny check` (license allow-list and advisory database in `deny.toml`).
- Keep changes small and focused; unrelated refactors make review and conflict
  resolution harder.

## Storage-key rules

Storage layout is part of the deployed contract's on-chain state. Corrupting or
reordering keys can make live data unreadable.

- **Never reorder, rename, or change the discriminant of existing `DataKey`
  enum variants.** Storage encodings for deployed keys must stay stable.
- `#[contracttype]` unions are limited to 50 cases. `DataKey` is full; new keys
  go into the overflow enum `DataKey2` (append at the end) unless a documented
  migration plan says otherwise.
- New keys must be appended, never inserted before existing variants.
- Do not reuse or remove a key that may exist in deployed storage. Deprecate it
  in place and document the change instead.
- If a change affects stored data shapes, include a migration path (for example
  via `migrate_course_storage`) and tests that exercise it.
- Update the storage notes in `README.md`
  (for example the `DataKey` / `DataKey2` documentation) when you add keys.

## Error-code rules

Contract errors are surfaced to clients as `Error(Contract, #N)`, and the
numeric values are part of the public interface.

- **Never renumber or reuse an existing error code**, even if the variant is no
  longer used. Reserved codes (such as `#36`) stay reserved.
- Add new errors by appending the next unused code at the end of the `Error`
  enum.
- Document every new or changed error code in the **Error Codes** table in
  `README.md` in the same PR.
- Tests should assert on the numeric code or named variant so clients and
  indexers can rely on it.

## Event and interface rules

- Events are part of the public interface for off-chain indexers. Follow the
  conventions in [`docs/event-conventions.md`](docs/event-conventions.md) and
  update the **Events** table in `README.md` in the same PR whenever an event is
  added or changed.
- Breaking payload changes (for example appending fields to a tuple) must be
  called out explicitly in the PR description and `CHANGELOG.md` where relevant.
- Keep public function signatures and authorization behaviour documented in
  `README.md`.

## Pull requests

- Open one focused PR per issue, and link the issue it resolves (for example
  `Closes #924`).
- Fill out the PR template checklist completely.
- Rebase or merge `main` locally and resolve conflicts before requesting
  review; do not commit merge-conflict artifacts or regenerated lockfiles
  unnecessarily.
- Include tests for new behaviour and regression tests for bug fixes.
- Describe any storage-key, error-code, event, or interface changes explicitly.

## Reporting security issues

Please do not open a public issue for security vulnerabilities. Report them
privately to the maintainers instead.
