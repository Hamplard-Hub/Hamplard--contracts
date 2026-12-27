# Stellar Wave admin and course privacy verification

This document records the acceptance checks for issues #980, #981, #982,
and #983. Implementations must preserve existing primary/secondary-admin
behavior unless an explicit migration is included.

## M-of-N council (#980)

- A council change requires M approvals.
- Sensitive actions require M distinct council approvals.
- Council configuration changes require M approvals.
- Migration from primary/secondary setup must be explicit and reversible.
- Existing two-admin operations must remain valid during the migration window.

## Guardian pause (#981)

- A guardian may pause the platform or an individual course.
- A guardian may not unpause.
- An admin may revoke guardian authority.
- Guardian pause must emit an auditable event.

## Per-group course seat cap (#982)

- Enrollment proof must verify against the configured Merkle root.
- Allocations must be enforced independently per allow-list group.
- Root updates must not invalidate unrelated groups.

## Course allow-list (#983)

- Public courses remain unaffected.
- Private courses require a valid proof.
- The instructor can update the root.
- Invalid, replayed, or expired proofs must fail closed.

Run the relevant contract test suite and storage-key checks before merge:

```sh
cargo test -p hamplard --no-fail-fast
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```
