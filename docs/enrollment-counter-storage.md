# Enrollment counter storage

This document describes the counters the contract keeps for enrollments and
instructor courses, where each one is stored, which entrypoints change it, and
how existing deployments are reconciled with the current layout.

All counters are `u32`. Writes go through the shared persistent write path
(`persist`, or an explicit `set` followed by `extend_ttl`) with the same
persistent TTL policy (`PERSISTENT_TTL_THRESHOLD` / `PERSISTENT_TTL_EXTEND_TO`),
so a counter is never written without renewing its TTL.

## Counter reference

| Counter | Key | Storage | What it counts |
| --- | --- | --- | --- |
| Active paid enrollments | `DataKey::TotalActiveEnrollments` | Persistent, one global entry | Platform-wide active enrollments that paid more than zero. Free enrollments are excluded, so they never consume the platform cap. |
| Student enrollment count | `DataKey2::StudentEnrollmentCount(student)` | Persistent, one entry per student | Lifetime enrollments the student has created, paid or free. Used for the new-customer risk flag. |
| Enrollment reference counter | `DataKey::EnrollmentRefCounter` | Persistent, one global entry | Next value used to generate a unique enrollment reference. Starts at 1. |
| Instructor course count | `DataKey2::InstructorCourseCountPersistent(instructor)` | Persistent, one entry per instructor | Courses counted against `MaxCoursesPerInstructor`. A rejected, archived or transferred-away course gives its slot back. |
| Instructor pending count | `DataKey2::InstructorPendingCountPersistent(instructor)` | Persistent, one entry per instructor | Courses currently in `Pending` status, counted against the pending-course limit. |

Legacy instance-storage keys still exist so older deployments can be read and
migrated: `DataKey::TotalActiveEnrollments` and `DataKey::EnrollmentRefCounter`
(same key, instance storage), `DataKey2::InstructorCourseCountLegacy(instructor)`
and `DataKey2::InstructorPendingCountLegacy(instructor)`. New writes never go to
instance storage.

## Update points

| Counter | Entrypoint | Effect | Condition |
| --- | --- | --- | --- |
| Active paid enrollments | `enroll`, `batch_enroll` | +1 | Only when the amount actually paid is greater than zero |
| | `re_enroll` | +1 | Only when the course price is greater than zero |
| | `re_enroll` | -1 | The replaced enrollment was paid and not completed; applied before the +1 |
| | `mark_completed` | -1 | The enrollment's `amount_paid` is greater than zero |
| | `expire_enrollment` | -1 | The enrollment was paid |
| | `process_refund`, `claim_refund` | -1 | The enrollment was paid (applied when the refund is approved) |
| | `archive_course` (refund of each listed student) | -1 per refunded student | The enrollment was paid |
| Student enrollment count | `enroll`, `batch_enroll`, `re_enroll` | +1 | Always, including free courses. Never decremented. |
| Enrollment reference counter | `enroll`, `batch_enroll`, `re_enroll` | +1 | Each new enrollment consumes one reference. Never decremented. |
| Instructor course count | `register_course` | +1 | Always, after the `MaxCoursesPerInstructor` check |
| | `resubmit_course` | +1 | Course must be `Rejected`; limit is re-checked |
| | `transfer_course` | +1 new instructor, -1 previous instructor | The new instructor's limit is checked first |
| | `reject_course` | -1 | Releases the slot held by the rejected course |
| | `archive_course` | -1 | Releases the slot held by the archived course |
| Instructor pending count | `register_course` | +1 | Always, after the pending-limit check |
| | `resubmit_course` | +1 | Course returns to `Pending`; limit is re-checked |
| | `transfer_course` | +1 new instructor, -1 previous instructor | Only when the course is `Pending` |
| | `approve_course` | -1 | The course leaves `Pending` |
| | `reject_course` | -1 | The course leaves `Pending` |
| | `archive_course` | -1 | Only when the course was `Pending` before archiving |

Overflow and underflow behavior:

- Active paid enrollments: increments use checked addition and fail with
  `ArithmeticOverflow`; decrements saturate at zero.
- Student enrollment count and enrollment reference counter: checked addition;
  the student count fails with `ArithmeticOverflow`, the reference counter
  panics on overflow.
- Instructor course and pending counts: decrements use checked subtraction and
  fail with `CounterUnderflow` instead of wrapping.

Public readers: `get_total_active_enrollments()` and
`get_student_enrollment_count(student)`. The instructor counters are internal
and enforce the registration and pending-course limits.

## Platform enrollment cap

`set_platform_enrollment_cap()` rejects a new cap that is below the
current active paid enrollment count. Allowing such a value would silently
halt all new enrollments while existing enrollments remain active, so the
call panics instead of accepting an impossible cap. A cap equal to the
current total is allowed and effectively blocks further enrollments until
capacity is freed by completion or refund. Free enrollments do not consume
this capacity. To lower the cap below the current total, admins must first
reduce the number of active paid enrollments.

## Migrations and reconciliation

Existing deployments are reconciled in two ways: lazily on read and write, or
through an admin-called migration. Reads never delete legacy data. Where a
persistent entry is missing, every counter falls back to its legacy instance
value (or its default).

### Active paid enrollments

Reads check persistent storage first, then the legacy instance value, then
default to zero. The first mutation (any increment or decrement) writes the
value to persistent storage and removes the legacy instance entry, so no
admin call is needed and the count is carried forward rather than reset.

### Enrollment reference counter

Reads check persistent storage first, then the legacy instance value, then
default to 1. Every generated reference writes the incremented value to
persistent storage. The legacy instance entry is not removed by this path, and
existing references are never reused.

### Student enrollment count

There is no legacy form. The entry is persistent from the start and a missing
entry reads as zero, so no migration is required.

### Instructor course and pending counts

Reads check the persistent entry first, then the legacy instance entry
(`InstructorCourseCountLegacy` / `InstructorPendingCountLegacy`), then default
to zero. Mutations compute the new value from that read and write it to the
persistent key, so the legacy value is carried forward; they do not remove the
legacy instance entry.

`migrate_instructor_counters(admin, instructors)` is the admin-only batch
migration that moves the remaining legacy entries out of instance storage. For
each instructor it:

1. copies the legacy course count to the persistent entry, only if no
   persistent entry exists yet;
2. removes the legacy course-count instance entry;
3. copies the legacy pending count to the persistent entry, only if no
   persistent entry exists yet;
4. removes the legacy pending-count instance entry.

An existing persistent value always wins over a legacy value. The call is
idempotent, so re-running it over migrated instructors is a no-op. Pass the
addresses from `get_all_instructors` in batches until every instructor has
been covered.

The instructor course count is also reconciled with the course index. The first
time `register_course`, `transfer_course` (for the new instructor) or
`get_courses_by_instructor` touches an instructor that still has a legacy
`InstructorCourseList` vector, the contract writes each entry to
`InstructorCourseIndex`, raises the persistent course count to the vector's
length if the stored count is lower (it never lowers it), and removes the
vector.

### Archived entries

An upgrade must restore archived persistent counter entries before using the
contract. If a persistent entry has been archived and is discarded, the read
falls back to the legacy instance value, or to the default once the legacy entry
has been removed, and the counter silently under-counts. Restore the archived
entries instead.

## Before and after budget

The measurements below predate removal of the `EnrollmentByRef` write and
document the earlier counter-storage change; they are not measurements of the
current enrollment path.

Measured with Soroban SGK 22.0.11 native test execution and the same fixture:
two approved courses, one funded student, a platform cap of two, and the default
budget reset immediately before each enrollment. Setup and the storage snapshot
assertion are excluded from the recorded costs.

| Enrollment | CPU before | CPU after | Memory bytes before | Memory bytes after | Instance data changed before / after |
| --- | ---: | ---: | ---: | ---: | --- |
| First course | 1,248,069 | 1,267,570 | 219,351 | 231,270 | yes / no |
| Second course | 1,277,794 | 1,277,634 | 213,176 | 215,924 | yes / no |

These are native host budget measurements, not network fee quotes or complete
WASM instruction costs. The extra persistent accesses have some overhead; the
benefit measured here is removing routine enrollment writes to the contract
instance, rather than claiming a CPU or fee saving.

The global counters remain shared writable keys, so strict platform-wide caps
and globally sequential references still serialize against their own entries.
This change does not claim fully independent course execution. Applying a
separately scheduled treasury update can still mutate instance configuration.

Run the focused regressions with:

```sh
cargo test -p hamplard --test enrollment_counter -- --nocapture
```

They assert unchanged instance data for normal enrollment in different courses,
legacy-count migration, cap enforcement, completion decrement and subsequent
capacity reuse. The existing unit suite on the base branch fails to compile at
eight outdated call sites, including missing `process_refund` arguments; those
unrelated changes are outside this fix.

## Blocklist storage

`TotalActiveEnrollments` and `EnrollmentRefCounter` are not the only keys that
grew instance storage. Both were addressed in the change above. The per-address
blocklists `InstructorBlocked(addr)` and `StudentBlocked(addr)` remain in
instance storage and grow with every blocked address. That is tracked
separately and is not covered by this document.