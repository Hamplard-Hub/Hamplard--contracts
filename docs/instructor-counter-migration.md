# Instructor counter storage migration runbook

## Canonical storage

The authoritative values are the persistent entries:

- `DataKey2::InstructorCourseCountPersistent(address)`
- `DataKey2::InstructorPendingCountPersistent(address)`

All application reads must use `read_instructor_course_count` and
`read_instructor_pending_course_count`. These helpers check the authoritative
persistent entry first, then the second-generation legacy instance entry
(`DataKey2::InstructorCourseCountLegacy` /
`DataKey2::InstructorPendingCountLegacy`), and finally the original
`DataKey::InstructorCourseCount` /
`DataKey::InstructorPendingCourseCount` entries. New writes must target only
the persistent entries.

When both legacy generations exist and the persistent value is absent, the
second-generation `DataKey2` legacy value takes precedence. An existing
persistent value always wins and is never overwritten by migration.

## Before upgrading

1. Identify the deployed contract address, network, and current Wasm version.
2. Confirm the admin key required by `migrate_instructor_counters` is available.
3. Read and retain the full instructor list using
   `get_all_instructors` (its legacy admin argument is ignored).
4. Record existing values where operational tooling permits, and ensure the
   network's normal contract-state backup / archival process is current.
5. Simulate the upgrade and migration calls on the target network before
   submitting transactions.

## After upgrading

1. Upgrade the contract Wasm while retaining the existing contract instance
   and persistent storage. Do not reset or recreate the contract.
2. Fetch the instructor list again with `get_all_instructors`.
3. Divide the addresses into batches sized to fit the target network's
   transaction resource limits. Simulate each batch; reduce the batch size if
   simulation reports resource exhaustion.
4. For each batch, invoke
   `migrate_instructor_counters(admin, instructors)` with the authorized
   admin. The contract requires admin authorization.
5. Continue until every address in the instructor registry has been included.
   The operation is idempotent, so a batch can safely be repeated.
6. Verify representative instructors with
   `get_instructor_course_count`, and verify pending-count behavior through
   the normal pending-course lifecycle / registration-limit checks. Where
   available, inspect the persistent entries and confirm legacy instance
   entries have been cleared.
7. Keep the legacy enum variants until all deployments have completed this
   migration and the compatibility window has formally ended.

## Safety notes

- Never delete the old instance keys before their values have been copied.
- Never overwrite an existing persistent counter with a legacy value.
- Do not treat a missing legacy entry as an error; a new instructor may have
  no stored counter and therefore correctly reads as zero.
- The migration helper removes both legacy key generations after preserving
  the authoritative value. If a persistent key already exists, that value is
  retained.
- Removal of legacy enum variants is a separate future cleanup. It must happen
  only after operators confirm that every supported deployment has migrated
  and no code path or stored state still depends on those variants.
