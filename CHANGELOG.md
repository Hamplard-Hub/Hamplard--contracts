# Changelog

All notable changes to this project will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).
This project does not yet use Semantic Versioning; entries below are grouped by
approximate merge date until a versioned release is tagged.

### Added

- Automated instructor payouts (#969): `set_payout_config(instructor, token, payout_address, threshold)` registers an indexed payout configuration; changing the payout destination creates a delayed pending change (`PAYOUT_ADDRESS_CHANGE_DELAY_LEDGERS = 17_280`) to be finalized permissionlessly or lazily during batch processing; `process_payouts(offset, limit)` processes a page capped at 50 configurations, skips balances below threshold, transfers the full balance, and restores balances while emitting `payout_failed` when a transfer fails. Adds `PayoutConfig`, `PendingPayoutAddressChange`, `PayoutBatchResult`, `DataKey3`, errors 93–97, and payout events.
- Organisation revenue sharing (#970): `set_course_organization(caller, course_id, organization, share_bps)` assigns an organisation share that counts toward the 10,000 bps cap with co-instructors and pending invitations, participates in enrollment credit and refund debits, and is withdrawable by the organisation without granting any co-instructor listing or course permissions. Removes with `share_bps = 0`.
- Third-party completion verifiers (#972): `add_course_verifier`, `remove_course_verifier`, `get_course_verifiers`, and `is_course_verifier` manage a bounded (20) per-course verifier list; registered verifiers may call `mark_completed`, and the existing `course_completed` event identifies the verifier in its actor field. Adds errors 98–101 and `verifier_added`/`verifier_removed` events.
- Platform-wide announcements (#973): primary-admin `post_announcement(hash, severity, expires_at)` validates input, retains the latest `MAX_ANNOUNCEMENTS` (5) entries in bounded storage, and emits `announcement_posted`. Getters: `get_announcements`, `get_active_announcements`, `get_latest_announcements`, `get_announcement`. Adds error 102.
- New `DataKey3` overflow storage enum keeps existing `DataKey`/`DataKey2` encodings unchanged.

- Add optional lead-managed co-instructor content, completion and certificate permissions in separate persistent entries; revenue shares retain zero permissions by default (#984).

### Added

- `register_instructor(instructor, profile_hash)` lets instructors register an updatable profile hash and appear in the indexed instructor registry before publishing a course; emits `instructor_registered`. `get_instructor_profile(instructor)` reads the stored hash. (#997)

### Added

- `get_student_overview(student, offset, limit)` (#996): paginated student dashboard getter returning `StudentOverviewEntry` rows (course ID, derived `EnrollmentStatus`, binary `progress_bps`, certificate ID, enrolled/completed ledgers) in first-enrollment order, backed by a new append-only per-student enrollment index (`DataKey2::StudentCourseIndex`/`StudentCourseCount`/`StudentCourseIndexed`) maintained on enroll/re-enroll without duplicates. `limit` is clamped to 50; refunded/expired enrollments report from their archived history record. Enrollments made before the index existed are not backfilled.

### Fixed

- Pause-blocked state-changing entry points now reject calls while the platform is paused; unpausing remains available.
- **#888** — All string `panic!("...")` calls in the course lookup path (and across the full contract) have been replaced with `panic_with_error!(&env, Error::...)`. Every failure now surfaces as a typed `Error(Contract, #N)` code instead of a generic `WasmVm` / `InvalidAction` host error. Tests updated from `expected = "..."` to `expected = "Error(Contract, #N)"`. `Error::CourseNotFound` (#7) covers all course-not-found paths; other failures reuse existing codes or use the closest matching variant.

- Add two-admin timelocked treasury splits for platform-fee sweeps, with exact-total rounding and legacy single-recipient fallback (#993).

### Instructor verification (#963)

- Add primary-admin `verify_instructor(instructor, level)` with event and revocation via level zero. Badge storage is separate from legacy counters.
- **Client/event ABI change:** `get_instructor_stats` returns `InstructorStatsView` with `verification_level`; `course_registered` appends this level as its seventh data field. Regenerate bindings and update indexer tuple decoders. Existing stored stats remain readable.

### Added

- Instructor reputation scoring (#978). Completions, refunds, lost arbitration disputes, and course ratings are stored incrementally per instructor. `get_instructor_reputation` is a read-only getter that returns those counters and a deterministic integer score in basis points. Completed students can submit a 1–5 star rating with `rate_course`. The formula is documented in `README.md` and on `compute_instructor_reputation_score`.

### Added

- `get_liability_breakdown(token)` returns the `LiabilityBreakdown` contract type — `instructor_earnings`, `arbitration_fees_held`, `refund_reserve`, `total` — so an admin blocked from sweeping funds can see exactly which liability holds them back. `get_total_arbitration_fees(token)` now reads the same `ArbitrationFeesHeld` counter as the breakdown, so the getters can never disagree. (#919)
- `contracts/hamplard/src/events.rs::EVENT_TOPIC_NAMES` lists every emitted event topic, mirroring the full catalogue (topic, topics tuple, data tuple) now documented in `docs/event-conventions.md`, together with the naming and payload conventions. `make check-events` (script `contracts/hamplard/scripts/check_event_catalogue.py`) and the `test_event_catalogue_matches_code` test verify that the publish call sites, the topic list and the catalogue stay in sync. (#913)

### Changed

- `withdraw_tokens` now reports a liability-blocked sweep with the dedicated `Error::InsufficientWithdrawalSurplus` (79) instead of the generic `InvalidWithdrawal` (40), which remains the code for malformed amounts such as `amount <= 0`. (#919)
- Event topics are aligned to one convention (#913): the legacy duplicate `FeeUpdated` publish is removed so `update_default_fee` emits only `default_fee_updated`, whose data tuple is now the canonical `(admin, ledger_seq, old_fee, new_fee)`; `waitlist_ready` is renamed `waitlist_promoted`; `moderator_set`, `moderator_revoked`, `fee_config_removed` and `risk_config_toggled` now publish a data tuple `(actor, subject, ledger_seq)` instead of a bare scalar; and `risk_fee_applied` topics carry the payment token as their primary key (`(topic, token)`), keeping the `RiskFeeApplied` struct payload.
- Stale module declarations left behind by the earlier lib.rs module-split rollback (`mod types; storage; errors; fees; enrollment; certificate; admin;` and `pub use types::*;`) are removed; the crate had no such files, so it could not compile.

### Added

- On-chain course ratings (#962): `rate_course(student, course_id, stars, review_hash)` lets a student with a completed, non-refunded enrollment rate the course 1–5 stars (other values fail with `Error::InvalidRating`, 79). One rating per enrollment — re-rating updates the stored stars/review hash and adjusts the aggregate sum without increasing the count. `get_course_rating(course_id)` returns the `CourseRating { count, sum }` aggregate (`{0, 0}` when unrated), and each rating emits a `course_rated` event.
- Also restored compilation of `lib.rs` on this branch: removed declarations of non-existent modules (`types`, `storage`, `errors`, `fees`, `enrollment`, `certificate`, `admin`), a duplicate `EnrollmentStatus` definition, duplicated nested conditions and a duplicated function signature, and added the missing `DataKey2` variants the code already referenced (`ApprovedTokenDecimals`, `PendingCoInstructor`, `PendingCoInstructorList`, `PlatformFeesAccumulated`, `PendingAdminExpiresAt`, `ArbitrationCaseCounter`, `CourseStats`).

- Add revocation reason catalogue and optional note commitments. `get_certificate_status` now returns a structured status/metadata view; enum-only callers can migrate to `get_certificate_state`. Stored Certificate encoding is unchanged (#988).

### Changed

- `get_course_certificates(course_id)` now returns at most `MAX_PAGE_SIZE` (50)
  certificate IDs instead of the full unbounded list. Callers that need the
  complete list must switch to `get_course_certificates_page(course_id, offset,
  limit)` and iterate until the page is empty, and may use
  `get_course_certificate_count(course_id)` to know the total ahead of time.
  The function is marked deprecated in its doc comment. Closes #921.

### Added

- `CONTRACT_SPEC.md` — a committed, human-readable record of every public
  function signature. Added alongside `scripts/extract_spec.py` (a Python
  helper that extracts and normalises signatures from `lib.rs`) and
  `.github/workflows/spec-drift.yml` (a CI workflow that diffs the committed
  spec against the source on every PR and blocks merge when they diverge
  without an accompanying CHANGELOG entry). Closes #922.

### Storage layout change

---

## [Unreleased]

### Added

- **#979** — Generic timelocked admin action queue: `queue_admin_action`, `execute_admin_action`, `cancel_admin_action`, `list_queued_admin_actions`, `get_queued_admin_action`, plus shared timelock setters/getters. Covers fee changes, treasury updates, limits, and time window settings; execution is allowed only after the timelock and either admin may cancel.
- **#968** — Multi-token course pricing: `set_course_token_price`, `enroll_with_token`, per-token price/earnings getters. Prices are validated against approved tokens, earnings are tracked per token, and refunds are paid in the enrollment payment token.
- **#964** — Optional certificate `metadata_hash` and `metadata_uri` (256-byte limit) at issuance, `update_certificate_metadata` for issuers with event emission, and metadata exposure through `get_certificate_metadata` / `verify_certificate_with_metadata`.
- **#965** — Permissionless paginated `emit_expiring_certificates(course_id, within_ledgers, offset, limit)` that emits `certificate_expiring` events for unrevoked, expiring certificates without changing state.

### Breaking change

- The `admin_transferred` event data is now `(previous_admin, new_admin, previous_secondary_admin, new_secondary_admin, ledger_seq)` (was `(previous_admin, new_admin, ledger_seq)`), so the event fully describes the admin key rotation. Indexers decoding the old 3-tuple must be updated. (#429)
- `Enrollment.evidence_hash` and `mark_completed(..., evidence_hash)` now use `Option<BytesN<32>>` instead of `Option<String>`. Evidence is stored as a fixed 32-byte hash to reduce on-chain storage cost and keep verification deterministic.
- `set_arbitration_fee_config` now takes a `token` argument, and `get_arbitration_fee_config` is keyed by token. Arbitration fees are stored under `DataKey2::ArbitrationFeeConfig(token)`.
- Contract failures now return stable `Error` codes instead of string panic messages. Clients should match on `HostError: Error(Contract, #N)` and the code table in `README.md`.
- `get_approved_tokens`, `get_all_instructors`, `get_platform_fee`, and `get_instructor_count` are now consistently permissionless: the ignored `admin` argument was removed from all four, and `get_instructor_count` no longer requires admin authorization. Callers that passed an `admin` address must drop it.

### Added
- `enroll()` and `re_enroll()` now write `DataKey::EnrollmentByRef(ref) -> (student, course_id)`, and `get_enrollment_by_ref(enrollment_ref)` resolves a reference back to its enrollment (an archived attempt is returned from history after a re-enrollment). Enrollments created before this change were never indexed and cannot be backfilled on-chain, so only new enrollments resolve. (#949)
- Per-token arbitration fee reserve via `DataKey2::ArbitrationFeesHeld(token)` and `get_arbitration_fees_held()`.
- Escalation credits the reserve; resolution debits it before payout.
- `withdraw_tokens()` now excludes reserved arbitration fees from the withdrawable contract balance.
- Per-token committed refund reserve via `DataKey2::CommittedRefundReserve(token)` and `get_committed_refund_reserve(token)`. The platform-fee share of each enrollment with a pending refund request is committed on `request_refund` and released when the request is resolved (approve, reject, cancel, or archive), so `get_total_liabilities` accounts for it and `withdraw_tokens` cannot withdraw funds a pending refund will need.
- Documentation for the actual revenue split, co-instructor limitation, security model, error codes, and current test suite.

### Changed
- `admin_proposed` event data is now
  `(new_admin, new_secondary_admin, admin1, admin2, ledger_seq)`. It previously
  omitted the proposed secondary admin, so monitors could not see half of the
  proposed key rotation. Indexers decoding the old 4-tuple must be updated.
- `update_treasury` now panics with an error if a treasury update is already
  pending instead of silently replacing it and restarting the timer. Call
  `cancel_treasury_update` first. A matured update is applied
  (`treasury_activated`) before the new proposal is scheduled.
- `set_risk_fee_config` now panics if any surcharge exceeds 10 000 bps, or if
  the platform default fee plus all three surcharges exceeds 10 000 bps.
  Previously such values were accepted and silently capped at payment time.
- Token precision is validated once in `add_approved_token()` and cached under
  `DataKey2::ApprovedTokenDecimals(token)`. Unsupported precision now fails with
  the dedicated `Error::InvalidTokenDecimals` (52) instead of
  `CourseNotAvailable` (34). `register_course()` and enrollment no longer call
  `token.decimals()` (#705).
- `set_course_expiry()` rejects an expiry at or before the current ledger, or
  one that is not strictly after `enrollment_start_ledger` (#698).
- `set_prerequisite_courses()` now bounds the list to 10 entries, removes
  duplicates, requires every prerequisite to be `Active`, and rejects direct
  cycles between courses (#699).

### Fixed
- Courses are restored to `Active` when an instructor is unfrozen.
- Course pause now enforces correct authorization (#842).
- `pause_course()` now fails if the course is already paused, preventing wasted
  ledger fees (#117).
- Course IDs are no longer lowercased on registration; the casing provided at
  registration is preserved throughout (#842).
- Fee configuration entries for a token are cleaned up when the token is removed
  from the approved list.
- Refund reserve token validation and TTL renewal on debit (#669).

---

## [2026-11-30] — Arbitration, waitlist, and permissioned-getter wave

### Breaking Changes
- `admin_transferred` event data is now
  `(previous_admin, new_admin, previous_secondary_admin, new_secondary_admin, ledger_seq)`
  (was `(previous_admin, new_admin, ledger_seq)`). The event now fully describes
  the admin key rotation. Indexers decoding the old 3-tuple must be updated
  (#429).
- `Enrollment.evidence_hash` and `mark_completed(..., evidence_hash)` now use
  `Option<BytesN<32>>` instead of `Option<String>`. Evidence is stored as a
  fixed 32-byte hash to reduce on-chain storage cost and keep verification
  deterministic.
- `set_arbitration_fee_config` now takes a `token` argument, and
  `get_arbitration_fee_config` is keyed by token. Arbitration fees are stored
  under `DataKey2::ArbitrationFeeConfig(token)`.
- `get_instructor_total_earnings(instructor)` is removed because it mixed
  balances denominated in different tokens. Use
  `get_instructor_lifetime_earnings(instructor, token)` instead.
- `enroll`, `batch_enroll`, and `re_enroll` each now require a `max_price`
  argument and revert when the course's current price exceeds it, preventing a
  price change between quote and execution from charging more than the student
  approved (#361).

### Storage Migration Required
- `Course` gains two fields — `total_refunded: i128` and `refund_count: u32` —
  updated by both refund paths (`process_refund` and `archive_course`) so admins
  can read per-course refund rates on-chain via `get_course`. `Course` is a
  `#[contracttype]` struct; courses stored before this change lack the new keys
  and will not deserialize against the new type. Redeploy fresh, or run the
  provided legacy course storage migration before upgrading a live contract.
- Existing `InstructorTotalEarnings` entries are no longer read. Historic
  cross-token totals cannot be decomposed into per-token amounts, so per-token
  lifetime counters start from zero after upgrade. Refunds use saturating
  subtraction so pre-upgrade enrollments remain refundable.
- Arbitration dispute IDs are now assigned correctly after the storage key fix;
  previously created disputes retain their old IDs.

### Added
- Per-token arbitration fee reserve via `DataKey2::ArbitrationFeesHeld(token)`
  and `get_arbitration_fees_held()`. Escalation credits the reserve; resolution
  debits it before payout.
- `get_enrollment_status(student, course_id)` returns `None`, `Active`,
  `Expired`, `Completed`, or `Refunded`, including refunds recovered from
  enrollment history.
- `get_instructor_freeze_reason(instructor)` and
  `get_student_block_reason(student)` expose stored moderation reasons.
- Legacy course storage migration helper for upgrading contracts with pre-field
  `Course` entries.
- Selected getters (`get_course`, `get_enrollment`, `get_certificate`, and
  related read-only views) are now permissionless (#712).

### Changed
- `withdraw_tokens()` now excludes reserved arbitration fees from the
  withdrawable contract balance.
- `freeze_instructor` and `block_student` now require a non-empty reason of at
  most 256 bytes; their events include the reason.
- Waitlist is promoted on enrollment expiry: when an enrollment expires the next
  waitlisted student is automatically offered the slot.
- Enrollment counter updates now use shared `inc_total_active` /
  `dec_total_active` helpers.

### Fixed
- Free-course enrollments no longer consume the platform-wide paid-enrollment
  cap or decrement its counter on completion or refund.
- Instructor lifetime net earnings are tracked per token; withdrawals do not
  change them and refunds debit only the refunded token.
- `InstructorTotalEarnings` — now defined as lifetime net earnings: refunds
  reduce it, withdrawals do not, and the getter documents the distinction from
  the withdrawable per-token balance (#344).
- Frozen instructors can no longer withdraw earnings until an admin unfreezes
  them (#342).
- `re_enroll()` can now replace an expired enrollment, archiving the expired
  record to `EnrollmentHistory` (#338).

### Tests
- Added targeted `mock_auths` coverage for every privileged and fund-moving
  entry point, asserting exactly which signers each operation requires rather
  than relying on `mock_all_auths()`.

---

## [2026-10-27] — Fee validation, refund resubmission, and concurrent capacity

### Added
- `list_courses_by_status` for paginated, per-status course listing.
- Concurrent enrollment capacity reservation prevents double-spending capacity
  slots during simultaneous enrollment calls (#364).

### Changed
- Material course changes after approval (e.g. price) trigger re-review.
- `register_course` now validates that the token is on the approved whitelist
  (#392).
- Fee bps values are validated against 10 000 on input (#497).

### Fixed
- Refund resubmission after rejection now works correctly (#320).
- `require_multi_admin` failure message is now descriptive (#454).

---

## [2026-09-30] — Arbitration foundation and withdraw validation

### Added
- `Dispute` struct and `DataKey` for on-chain arbitration case records.
- Archived refunded enrollments (`EnrollmentHistory`) for audit trails.
- `get_audit_log` query for all state-changing operations (#158).
- Approval delegation support.

### Changed
- `withdraw_tokens` now validates the requested amount against the available
  surplus (#312).
- Arbitration case records include resolution fields.

### Fixed
- Certificate issuance is rejected for refunded enrollments (#156).
- Persistent TTL is extended in `revoke_certificate`, `process_refund`, and
  `withdraw_earnings`.

---

## [2026-08-31] — Certificate integrity and audit

### Added
- Certificate `course_id` integrity check: a certificate is rejected if the
  `course_id` it references was not the one active at issuance.
- Certificate revocation challenge period.

### Fixed
- Certificate course-ID integrity on revocation (#8998ac7).

---

## [2026-07-31] — Instructor earnings report, re-review, and admin controls

### Added
- `get_instructor_revenue_report` function for per-instructor earnings
  breakdown.
- `batch_enroll` for enrolling a student in multiple courses in one call.
- Admin expiry and platform enrollment cap controls.
- Course rejection, certificate issuance limits, and refund tracking.
- Grace period for course enrollment.

### Changed
- Certificate revocation flag can be cleared (set back to `false`) by an admin.
- `pause_course` is idempotent — double-pause no longer wastes ledger fees
  (#117).

### Fixed
- Enrollment count overflow and certificate linkage.
- `get_enrollment` now distinguishes non-existent from expired enrollments.
- Instructor self-enrollment prevented in `enroll()`.
- Overflow-safe fee math; zero-price enrollments handled correctly.
- Platform security hardening and admin functionality.

---

## [2026-06-29] — Initial public contract (v0.1.0 baseline)

Initial working contract with the following capabilities:

### Added
- Core enrollment lifecycle: `register_course`, `enroll`, `re_enroll`,
  `mark_completed`, `archive_course`.
- Payment processing with configurable platform fee and instructor earnings
  ledger; instructor pull-withdrawal via `withdraw_earnings` and
  `withdraw_all_earnings`.
- Certificate issuance and revocation with metadata and revocation reason.
- Admin key management: dual-admin multi-sig for sensitive operations, deferred
  treasury update with `TREASURY_UPDATE_DELAY_LEDGERS` timelock.
- Moderation roles: moderator address, `freeze_instructor`, `block_student`
  with reason storage.
- Refund lifecycle: `request_refund`, `process_refund`, `claim_refund`.
- Waitlist support with capacity modes.
- Prerequisite-course enforcement.
- Event emission for every state-changing operation via `events.rs`.
- Persistent TTL management (minimum 100 000 ledgers) for all storage entries.
- Contract metadata via `contractmeta!` recording version and repository URL.
- Deployment scripts and `Makefile` targets for testnet.
- Comprehensive test suite with snapshot-based authorization assertions.

[Unreleased]: https://github.com/Hamplard/contracts/compare/HEAD...HEAD
