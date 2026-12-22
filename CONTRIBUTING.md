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
