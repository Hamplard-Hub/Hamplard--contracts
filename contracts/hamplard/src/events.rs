//! Event topic catalogue — single source of truth for event names (#913).
//!
//! Every `env.events().publish(...)` call site in `lib.rs` uses exactly one of
//! the names in [`EVENT_TOPIC_NAMES`]. The human-readable catalogue — topic
//! name, topics tuple and data tuple for every event — lives in
//! `docs/event-conventions.md`.
//!
//! Two checks keep the three artefacts in sync:
//!
//! - `test_event_catalogue_matches_code` in `src/test.rs` compares this list
//!   against the catalogue table in `docs/event-conventions.md`.
//! - `scripts/check_event_catalogue.py` (Makefile target `check-events`)
//!   extracts the topic symbol of every publish call site in `src/lib.rs`
//!   and compares that set against both this list and the catalogue.
//!
//! When adding an event: pick a name following the documented naming
//! convention, add it here, add the catalogue row in the doc, and emit it
//! from exactly one code path family.

/// Every event topic emitted by the contract, sorted alphabetically.
///
/// Names follow the convention in `docs/event-conventions.md`: lower-case
/// snake_case, subject first, past-tense verb for completed state changes
/// (`course_registered`), and `_set` / `_updated` for configuration writes.
#[allow(dead_code)]
pub const EVENT_TOPIC_NAMES: &[&str] = &[
    "admin_expiry_set",
    "admin_proposed",
    "admin_transferred",
    "approver_added",
    "approver_removed",
    "arbitration_fee_config_updated",
    "arbitration_resolved",
    "batch_enrolled",
    "certificate_issued",
    "certificate_renewed",
    "certificate_revoked",
    "co_instructor_accepted",
    "co_instructors_proposed",
    "content_hash_updated",
    "course_approved",
    "course_archived",
    "course_certificates_revoked",
    "course_circuit_breaker_tripped",
    "course_completed",
    "course_expiry_set",
    "course_paused",
    "course_registered",
    "course_rejected",
    "course_resubmitted",
    "course_transferred",
    "course_unpaused",
    "course_updated",
    "default_fee_updated",
    "dispute_escalated",
    "earnings_withdrawn",
    "enrollment_expired",
    "enrollment_expiry_set",
    "enrollment_failed",
    "enrollment_rejected",
    "enrollment_start_set",
    "fee_config_removed",
    "fee_config_updated",
    "high_value_threshold_set",
    "initialized",
    "instructor_frozen",
    "instructor_unfrozen",
    "max_certificates_set",
    "max_courses_limit_updated",
    "max_pending_limit_updated",
    "min_completion_ledgers_updated",
    "min_review_delay_updated",
    "moderator_revoked",
    "moderator_set",
    "platform_enrollment_cap_set",
    "platform_fee_accrued",
    "platform_fees_swept",
    "platform_paused",
    "platform_unpaused",
    "prerequisite_courses_set",
    "refund_claimed",
    "refund_issued",
    "refund_processed",
    "refund_processing_deadline_set",
    "refund_request_cancelled",
    "refund_requested",
    "refund_reserve_funded",
    "refund_window_updated",
    "revocation_challenge_resolved",
    "revocation_challenged",
    "revocation_period_updated",
    "risk_config_toggled",
    "risk_fee_applied",
    "risk_fee_config_updated",
    "student_blocked",
    "student_enrolled",
    "student_re_enrolled",
    "student_unblocked",
    "token_btc_eth_updated",
    "token_removed_from_whitelist",
    "token_whitelisted",
    "tokens_withdrawn",
    "treasury_activated",
    "treasury_update_cancelled",
    "treasury_updated",
    "upgrade_cancelled",
    "upgrade_executed",
    "upgrade_proposed",
    "upgrade_timelock_updated",
    "waitlist_joined",
    "waitlist_left",
    "waitlist_promoted",
];
