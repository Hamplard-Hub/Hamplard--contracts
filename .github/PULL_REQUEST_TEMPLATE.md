## Summary

<!-- What does this PR change and why? -->

## Related issue

Closes #

## Type of change

- [ ] Bug fix
- [ ] New feature
- [ ] Refactor
- [ ] Documentation
- [ ] Tests only

## Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --all-targets -- -D warnings` passes
- [ ] `cargo test` passes
- [ ] Tests added or updated for the change (including regression tests for bug fixes)
- [ ] Snapshot changes are intentional and scoped; no unrelated snapshot churn
- [ ] Storage keys are stable: no existing `DataKey`/`DataKey2` variants were
      reordered, renamed, or reused; new keys were appended in the correct enum
- [ ] Error codes are stable: no existing codes were renumbered or reused; new
      codes are appended and added to the README error-code table
- [ ] Any event or public-interface changes follow `docs/event-conventions.md`
      and are reflected in the README
- [ ] Toolchain/SDK files were only changed together if this is a dependency upgrade
- [ ] Documentation (`README.md`, `CHANGELOG.md`, docs) updated where needed
- [ ] No secrets, private keys, or unrelated generated files committed

## Notes for reviewers

<!-- Anything reviewers should pay special attention to, migration considerations, breaking changes, etc. -->
