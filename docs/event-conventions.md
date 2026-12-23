# Hamplard Contract — Event Conventions and Catalogue

This document is the authoritative reference for every event published by the
Hamplard Soroban contract. It has two parts:

1. the conventions every event must follow (naming, topics tuple, data tuple);
2. the **catalogue**: one row per emitted topic, listing the exact topics tuple
   and data tuple of that event.

The catalogue is enforced mechanically (see [Catalogue sync](#catalogue-sync)):

- `test_event_catalogue_matches_code` in `contracts/hamplard/src/test.rs`
  compares the catalogue table below against
  `contracts/hamplard/src/events.rs::EVENT_TOPIC_NAMES`;
- `contracts/hamplard/scripts/check_event_catalogue.py` (Makefile target
  `check-events`) extracts the topic symbol of every `env.events().publish(...)`
  call site in `contracts/hamplard/src/lib.rs` and compares that set against
  both the const list and this catalogue.

Any event added, renamed or removed must update all three places in the same
change, otherwise `make check-events` and the catalogue test fail.

---

## Canonical schema

Every event is published as:

```rust
env.events().publish(topics, data);
```

### Topics tuple

```
topics = (event_name: Symbol, primary_id: T)
```

| Slot | Type | Description |
|---|---|---|
| `topics.0` | `Symbol` | The event name, e.g. `Symbol::new(&env, "course_registered")`. |
| `topics.1` | `T` | The **primary resource key** scoping the event to one resource (course ID, certificate ID, student address, admin address, token address…). Used by indexers for filtered subscriptions. |

Additional identifiers beyond `topics.1` are allowed only when the event is
genuinely scoped to several resources (for example `earnings_withdrawn`, which
is scoped to an instructor **and** a token). Keep them stable and documented in
the catalogue row.

### Data tuple

```
data = (primary_id: T, actor: Address, ledger_seq: u32, ...extra_fields)
```

| Slot | Type | Description |
|---|---|---|
| `data.0` | `T` | Repeat of `topics.1`, so a consumer reading only `data` can identify the resource. |
| `data.1` | `Address` | The actor that authorized and triggered the state change. Never a `Symbol`. |
| `data.2` | `u32` | Ledger sequence (`env.ledger().sequence()` captured into a local). |
| `data.3+` | varies | Additional context fields in stable, documented order. |

Every `data` argument must be a **single tuple** (or a single documented
`#[contracttype]` struct). Publishing a bare scalar as the data argument is not
allowed; the events listed below that previously did this
(`moderator_set`, `moderator_revoked`, `fee_config_removed`,
`risk_config_toggled`) now publish a proper tuple.

---

## Naming convention

Topics are lower-case `snake_case` and follow three rules:

1. **Subject first, then the verb**: the resource that changed leads the name
   (`course_registered`, `student_blocked`, `platform_fee_accrued`).
2. **Past tense for completed state changes**: a published event reports
   something that already happened, so the verb is a past participle
   (`course_approved`, `refund_processed`, `waitlist_promoted`). Adjective-style
   topic names such as the former `waitlist_ready` are not allowed; that event
   is now `waitlist_promoted`.
3. **`_set` / `_updated` for configuration writes**: setters and limit changes
   end in `_set` (`max_certificates_set`, `platform_enrollment_cap_set`) or
   `_updated` (`refund_window_updated`, `min_review_delay_updated`), never in
   mixed styles such as `_setted` or an abbreviation like `adm_xfer_cancel`.

Additional rules:

- One topic name maps to one semantic event. Duplicate legacy spellings are
  removed rather than kept as aliases; `update_default_fee` previously emitted
  both `FeeUpdated` (PascalCase) and `default_fee_updated`; it now emits only
  `default_fee_updated`, once, with the canonical payload.
- Struct payloads (`EnrollmentFailed`, `EnrollmentRejected`, `RiskFeeApplied`)
  keep their `#[contracttype]` field order; the catalogue lists the struct name
  in the data column.

---

## Catalogue — every emitted topic

`topic` is `topics.0`. The topics column lists `topics.1` onwards; the data
column lists the data tuple (or struct) in slot order. The schema column marks
whether the data tuple already follows the canonical layout
(`primary_id, actor, ledger_seq, …`).

| Topic | Topics tuple | Data tuple | Schema |
|---|---|---|---|
| `admin_expiry_set` | `admin1` | `admin1, admin2, old_expiry, expires_at` | legacy |
| `admin_proposed` | `new_admin` | `new_admin, new_secondary_admin, admin1, admin2, ledger_seq` | canonical |
| `admin_transferred` | `new_admin` | `previous_admin, new_admin, previous_secondary_admin, new_secondary_admin, ledger_seq` | legacy |
| `approver_added` | `approver` | `approver, admin` | legacy |
| `approver_removed` | `approver` | `approver, admin` | legacy |
| `arbitration_fee_config_updated` | `admin` | `token, fee_per_case` | legacy |
| `arbitration_resolved` | `course_id` | `caller, course_id, for_student, admin` | legacy |
| `batch_enrolled` | `student` | `student, course_ids, total_paid, ledger_seq` | canonical |
| `certificate_issued` | `certificate_id` | `certificate_id, student, course_id, admin, issued_at_ledger, instructor, expires_at_ledger` | canonical |
| `certificate_renewed` | `certificate_id` | `certificate_id, admin, new_expiry, current_ledger` | legacy |
| `certificate_revoked` | `certificate_id` | `admin, certificate_id, student, course_id, reason, current_ledger, deadline` | legacy |
| `co_instructor_accepted` | `course_id` | `co_instructor, course_id, share_bps, ledger_seq` | legacy |
| `co_instructors_proposed` | `course_id` | `course_id, co_instructors, ledger_seq` | canonical |
| `content_hash_updated` | `course_id` | `course_id, caller, content_hash` | legacy |
| `course_approved` | `course_id` | `course_id, instructor, caller, ledger_seq` | canonical |
| `course_archived` | `course_id` | `course_id, admin1, admin2, refund_count, total_refunded` | canonical |
| `course_certificates_revoked` | `course_id` | `admin, course_id, revoked_count, ledger_seq` | legacy |
| `course_circuit_breaker_tripped` | `course_id` | `course_id, new_failure_count, ledger_seq` | canonical |
| `course_completed` | `course_id` | `course_id, student, admin, evidence_hash, completion_ledger` | canonical |
| `course_expiry_set` | `course_id` | `course_id, expires_at_ledger` | legacy |
| `course_paused` | `course_id` | `course_id, actor, ledger_seq` (actor is the pausing caller, or the frozen instructor on the freeze path) | canonical |
| `course_registered` | `course_id` | `course_id, instructor, price, token, fee, ledger_seq` | canonical |
| `course_rejected` | `course_id` | `course_id, instructor, caller, reason, ledger_seq` | canonical |
| `course_resubmitted` | `course_id` | `course_id, instructor, ledger_seq` | canonical |
| `course_transferred` | `course_id` | `course_id, previous_instructor, new_instructor, admin, ledger_seq` | canonical |
| `course_unpaused` | `course_id` | `course_id, actor, ledger_seq` (actor is the unpausing caller or admin) | canonical |
| `course_updated` | `course_id` | `course_id, version, caller, old_price, new_price, old_max_capacity, new_max_capacity` | legacy |
| `default_fee_updated` | `admin` | `admin, ledger_seq, old_fee, new_fee` | canonical |
| `dispute_escalated` | `course_id, case_id` | `caller, course_id, fee_per_case` | legacy |
| `earnings_withdrawn` | `instructor, token` | `token, withdraw_amount, recipient, new_balance, ledger_seq` | legacy |
| `enrollment_expired` | `course_id` | `student, course_id, expired_at_ledger` | legacy |
| `enrollment_expiry_set` | `course_id` | `course_id, expiry_ledgers` | legacy |
| `enrollment_failed` | `course_id` | `EnrollmentFailed` struct: `course_id, student, reason_code, ledger_sequence` | struct |
| `enrollment_rejected` | `course_id` | `EnrollmentRejected` struct: `course_id, student, status, ledger_sequence` | struct |
| `enrollment_start_set` | `course_id` | `course_id, caller, ledger_seq, enrollment_start_ledger` | canonical |
| `fee_config_removed` | `admin` | `admin, token, ledger_seq` | canonical |
| `fee_config_updated` | `admin` | `token, old_fee_bps, new_fee_bps` | legacy |
| `high_value_threshold_set` | `admin` | `admin, threshold, ledger_seq` | canonical |
| `initialized` | `admin` | `admin, secondary_admin, treasury, default_fee_pct, max_courses_per_instructor, refund_window_ledgers` | legacy |
| `instructor_frozen` | `instructor` | `instructor, admin, reason` | legacy |
| `instructor_unfrozen` | `instructor` | `instructor, admin` | legacy |
| `max_certificates_set` | `course_id` | `course_id, caller, max_certs` | legacy |
| `max_courses_limit_updated` | `admin` | `admin, old_max, new_max` | legacy |
| `max_pending_limit_updated` | `admin` | `admin, old_max, new_max, ledger_seq` | canonical |
| `min_completion_ledgers_updated` | `admin` | `admin, old_ledgers, new_ledgers` | legacy |
| `min_review_delay_updated` | `admin` | `admin, old_delay, new_delay` | legacy |
| `moderator_revoked` | `actor` (revoking admin, or the incoming admin during an admin transfer) | `actor, moderator, ledger_seq` | canonical |
| `moderator_set` | `admin` | `admin, moderator, ledger_seq` | canonical |
| `platform_enrollment_cap_set` | `admin` | `admin, old_cap, new_cap, current_total` | legacy |
| `platform_fee_accrued` | `course_id` | `token, platform_amount, new_total, ledger_seq` | legacy |
| `platform_fees_swept` | `token` | `treasury, token, amount, ledger_seq` | legacy |
| `platform_paused` | `admin` | `admin, ledger_seq` | canonical |
| `platform_unpaused` | `admin` | `admin, ledger_seq` | canonical |
| `prerequisite_courses_set` | `course_id` | `course_id, prerequisites` | legacy |
| `refund_claimed` | `course_id` | `student, course_id` | legacy |
| `refund_issued` | `course_id` | `student, course_id, amount, platform_amount, instructor_amount, ledger_seq` | legacy |
| `refund_processed` | `course_id` | `student, course_id, approved, admin, refund_amount, platform_amount, instructor_amount, ledger_seq` | legacy |
| `refund_processing_deadline_set` | `admin` | `admin, ledgers` | legacy |
| `refund_request_cancelled` | `course_id` | `student, course_id` | legacy |
| `refund_requested` | `course_id` | `student, course_id, amount_paid, ledger_seq` | legacy |
| `refund_reserve_funded` | `token` | `funder, amount, new_balance` | legacy |
| `refund_window_updated` | `admin` | `admin, old_window, new_window` | legacy |
| `revocation_challenge_resolved` | `certificate_id` | `admin, uphold_revocation, current_ledger` | legacy |
| `revocation_challenged` | `certificate_id` | `student, certificate_id, current_ledger` | legacy |
| `revocation_period_updated` | `admin` | `admin, period` | legacy |
| `risk_config_toggled` | `admin` | `admin, enabled, ledger_seq` | canonical |
| `risk_fee_applied` | `token` | `RiskFeeApplied` struct (same breakdown returned by `preview_payment_fee`) | struct |
| `risk_fee_config_updated` | `admin` | `large_payment_surcharge_bps, large_payment_threshold, new_customer_surcharge_bps, btc_eth_surcharge_bps` | legacy |
| `student_blocked` | `student` | `student, admin, reason` | legacy |
| `student_enrolled` | `course_id` | `student, course_id, amount_paid, platform_amount, instructor_amount, ledger_seq, treasury, payout_breakdown` | legacy |
| `student_re_enrolled` | `course_id` | `student, course_id, amount_paid, platform_amount, instructor_amount, ledger_seq` | legacy |
| `student_unblocked` | `student` | `student, admin, ledger_seq` | canonical |
| `token_btc_eth_updated` | `admin` | `token, is_btc_eth` | legacy |
| `token_removed_from_whitelist` | `admin` | `admin, token, ledger_seq` | canonical |
| `token_whitelisted` | `admin` | `admin, token, ledger_seq` | canonical |
| `tokens_withdrawn` | `admin1` | `admin1, admin2, token, amount, destination, ledger_seq` | canonical |
| `treasury_activated` | `new_treasury` | `new_treasury, ledger_seq` | canonical |
| `treasury_update_cancelled` | `admin1` | `pending_treasury, pending_effective_ledger, admin1, admin2` | legacy |
| `treasury_updated` | `new_treasury` | `old_treasury, new_treasury, admin1, admin2, ledger_seq, effective_ledger` | legacy |
| `upgrade_cancelled` | `new_wasm_hash` | `new_wasm_hash, admin1, admin2, ledger_seq` | canonical |
| `upgrade_executed` | `new_wasm_hash` | `new_wasm_hash, admin1, admin2, ledger_seq` | canonical |
| `upgrade_proposed` | `new_wasm_hash` | `new_wasm_hash, admin1, admin2, proposed_at_ledger, effective_ledger` | canonical |
| `upgrade_timelock_updated` | `admin1` | `admin1, admin2, ledgers` | canonical |
| `waitlist_joined` | `course_id` | `student, course_id` | legacy |
| `waitlist_left` | `course_id` | `student, course_id` | legacy |
| `waitlist_promoted` | `course_id` | `student, course_id` | legacy |

Multi-site topics (listed once above, emitted from more than one code path):

- `course_paused` — `pause_course` passes the pausing caller and
  `CourseStatus::Paused`; the `freeze_instructor` loop passes the frozen
  instructor once per active course. Both paths publish
  `(course_id, actor: Address, ledger_seq)`; a `Symbol` must never appear in
  the actor slot.
- `course_unpaused` — `unpause_course` (caller) and the instructor-unfreeze
  path (admin) publish the same tuple shape.
- `course_updated` — the two `update_course` overload paths publish identical
  tuples.
- `moderator_revoked` — `revoke_moderator` and the moderator cleanup inside
  `transfer_admin`.
- `enrollment_rejected` — three rejection paths publish the same
  `EnrollmentRejected` struct.
- `student_enrolled` — `enroll`, `batch_enroll` and the re-enrollment helper;
  the middle path reports the course price instead of the actual amount paid.

Rows marked **legacy** predate the canonical layout and are catalogued as
published today. They are safe to consume (names and slot order are frozen),
but new events must not copy them; aligning a legacy row to the canonical
layout is a breaking payload change and must ship with its own issue.

---

## Error codes and liability introspection

Contract errors live in the single `Error` enum in
`contracts/hamplard/src/lib.rs`; every variant has a unique numeric code and
clients must match on the enum, not on message text.

Relevant to emergency sweeps (#919):

- `Error::InvalidWithdrawal` (40) — malformed sweep input, e.g.
  `withdraw_tokens` with `amount <= 0`.
- `Error::InsufficientWithdrawalSurplus` (79) — the amount itself is valid but
  exceeds the surplus (`contract token balance − tracked liabilities`).

When a sweep fails with `InsufficientWithdrawalSurplus`, call
`get_liability_breakdown(token)` to see which component holds the funds back.
It returns the `LiabilityBreakdown` contract type:

- `instructor_earnings` — un-withdrawn instructor earnings owed for the token;
- `arbitration_fees_held` — fees reserved for open arbitration cases;
- `refund_reserve` — reserve backing the platform-fee share of refunds;
- `total` — the sum of the three components, equal to
  `get_total_liabilities(token)` / `get_owed_balance(token)`.

`get_surplus_balance(token)` returns the balance minus that total;
`get_total_arbitration_fees(token)` reads the same `ArbitrationFeesHeld`
counter as the breakdown, so the two getters can never disagree.

---

## Catalogue sync

`contracts/hamplard/src/events.rs::EVENT_TOPIC_NAMES` lists every topic name
alphabetically and is the machine-readable mirror of the table above.

Run `make check-events` (or
`python3 contracts/hamplard/scripts/check_event_catalogue.py`) to verify that:

1. every `publish` call site in `contracts/hamplard/src/lib.rs` uses a topic
   listed in `EVENT_TOPIC_NAMES`;
2. `EVENT_TOPIC_NAMES` contains no name that no call site emits;
3. the catalogue table in this document matches `EVENT_TOPIC_NAMES` exactly,
   with no duplicates.

`test_event_catalogue_matches_code` in `contracts/hamplard/src/test.rs` performs
check 3 inside the Rust test suite so CI catches a stale catalogue even when
the script is not run.

---

## Guidance for future event authors

### Rule 1 — capture the ledger sequence into a local first

```rust
// CORRECT — capture first, then use
let ledger_seq = env.ledger().sequence();
env.events().publish(
    (Symbol::new(&env, "my_event"), resource_id.clone()),
    (resource_id.clone(), actor.clone(), ledger_seq, extra_field),
);

// INCORRECT — do not inline env.ledger().sequence() multiple times
//             or forget it entirely
env.events().publish(
    (Symbol::new(&env, "my_event"), resource_id.clone()),
    (resource_id.clone(), actor.clone()),  // ← missing ledger_seq
);
```

### Rule 2 — always repeat `topics.1` as `data.0`

```rust
// CORRECT — primary ID appears in both topics and data
env.events().publish(
    (Symbol::new(&env, "my_event"), resource_id.clone()),  // topics.1
    (resource_id.clone(), actor.clone(), ledger_seq),        // data.0
);

// INCORRECT — data starts with the actor, primary ID missing from data
env.events().publish(
    (Symbol::new(&env, "my_event"), resource_id.clone()),
    (actor.clone(), ledger_seq),
);
```

### Checklist before merging a new event

- [ ] `topics.0` is a `Symbol` with a descriptive, snake_case, past-tense name
      following the naming convention above.
- [ ] `topics.1` is the primary resource identifier.
- [ ] `data.0` repeats `topics.1` exactly.
- [ ] `data.1` is an `Address` — never a `Symbol`, `String` or integer.
- [ ] `data.2` is `ledger_seq: u32` (or a semantically equivalent named field
      such as `completion_ledger`).
- [ ] Additional fields (`data.3+`) are in a stable, documented order.
- [ ] The data argument is one tuple or one documented `#[contracttype]`
      struct — never a bare scalar.
- [ ] The name was added to `EVENT_TOPIC_NAMES` in
      `contracts/hamplard/src/events.rs`.
- [ ] The catalogue row was added to the table above.
- [ ] `make check-events` passes.
