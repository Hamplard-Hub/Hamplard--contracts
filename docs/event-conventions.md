# Hamplard Contract — Event Conventions

This document is the authoritative reference for how events are structured in
the Hamplard Soroban contract. All current events comply with the convention
described below. New events must also comply.

---

## Canonical Schema

Every event is published as:

```rust
env.events().publish(topics, data);
```

### Topics tuple

```
topics = (event_name: Symbol, primary_id: T, schema_version: u32)
```

| Slot | Type | Description |
|---|---|---|
| `topics.0` / slot 0 | `Symbol` | The event name, e.g. `Symbol::new(&env, "course_registered")`. |
| `topics.1` / slot 1 | `T` | The **primary resource key** scoping this event to one resource (course ID, certificate ID, student address, admin address, etc.). Used by indexers for filtered subscriptions. |
| `topics.2` / slot 2 | `u32` | **Schema version** — starts at `1u32` and is bumped whenever the data tuple shape changes (fields added, removed, or reordered). Indexers must check this field and reject or route events with an unexpected version rather than silently misparse the payload. |

**Current schema version: `1u32`** (all events).

### Data tuple

```
data = (primary_id: T, actor: Address, ledger_seq: u32, ...extra_fields)
```

| Slot | Type | Description |
|---|---|---|
| `data.0` / slot 0 | `T` | **Repeat of `topics.1`** — the primary resource key. Makes the data tuple self-contained: a consumer reading only `data` can identify the resource without also parsing `topics`. |
| `data.1` / slot 1 | `Address` | **Actor** — the address that authorized and triggered the state change. Must always be an `Address`; never a `Symbol` or other type. |
| `data.2` / slot 2 | `u32` | **`ledger_seq`** — `env.ledger().sequence()` at call time. Enables indexers to sort or filter any event stream by ledger without a separate ledger query. |
| `data.3+` / slot 3+ | varies | Additional context fields in **stable, documented order**. See the reference table below. |

---

## Reference Table: Corrected and Feature Events

The table shows the exact `data` tuple for every event that was brought into
compliance. The slot layout follows the canonical schema above.

| # | Event | `data` tuple |
|---|---|---|
| 1 | `course_registered` | `(course_id, instructor, price, token, fee_pct, ledger_seq)` |
| 2 | `course_archived` | `(course_id, admin1, admin2, ledger_seq)` |
| 3 | `batch_enrolled` | `(student, course_ids, total_paid, ledger_seq)` |
| 4 | `course_completed` | `(course_id, student, admin, completion_ledger)` |
| 5 | `certificate_issued` | `(certificate_id, student, course_id, admin, issued_at_ledger, instructor, expires_at_ledger)` |
| 6 | `platform_paused` | `(admin, ledger_seq)` |
| 7 | `platform_unpaused` | `(admin, ledger_seq)` |
| 8 | `tokens_withdrawn` | `(admin1, admin2, token, amount, destination, ledger_seq)` |
| 9 | `admin_proposed` | `(new_admin, new_secondary_admin, admin1, admin2, ledger_seq)` |
| 10 | `default_fee_updated` | `(admin, ledger_seq, new_fee_pct)` |
| 11 | `token_whitelisted` | `(admin, token, ledger_seq)` |
| 12 | `token_removed_from_whitelist` | `(admin, token, ledger_seq)` |
| 13 | `student_blocked` | `(student, admin, ledger_seq)` |
| 14 | `student_unblocked` | `(student, admin, ledger_seq)` |

> **Single data tuple per event:** `archive_course` (`course_archived`) and `block_student` (`student_blocked`) each publish exactly one data tuple. Previous implementations passed the old and new data tuples side by side as three arguments to `events().publish`; that form is not valid under this convention. Each call now takes exactly two arguments: a topics tuple and one data tuple, matching the canonical schema above.
| 15 | `earnings_withdrawn` | `(instructor, token, withdraw_amount, recipient, ledger_seq)` |
| 16 | `refund_requested` | `(student, course_id, amount_paid, ledger_seq)` |
| 17 | `refund_processed` | `(student, course_id, approved, admin, ledger_seq)` |
| 18 | `enrollment_start_set` | `(course_id, caller, ledger_seq, enrollment_start_ledger)` |
| 19 | `course_paused` *(freeze path)* | `(course_id, instructor, ledger_seq)` |
| 20 | `payout_config_registered` | `(instructor, instructor, ledger_seq, token, payout_address, threshold)` |
| 21 | `payout_config_updated` | `(instructor, instructor, ledger_seq, token, payout_address, threshold)` |
| 22 | `payout_address_change_requested` | `(instructor, instructor, ledger_seq, token, previous_address, new_address, effective_ledger)` |
| 23 | `payout_address_updated` | `(instructor, contract, ledger_seq, token, new_address, effective_ledger)` |
| 24 | `payout_processed` | `(instructor, contract, ledger_seq, token, recipient, amount)` |
| 25 | `payout_failed` | `(instructor, contract, ledger_seq, token, recipient, amount)` |
| 26 | `organization_share_updated` | `(course_id, caller, ledger_seq, organization, share_bps)` |
| 27 | `verifier_added` | `(course_id, caller, ledger_seq, verifier)` |
| 28 | `verifier_removed` | `(course_id, caller, ledger_seq, verifier)` |
| 29 | `announcement_posted` | `(hash, admin, ledger_seq, severity, expires_at)` |

> **Note on `completion_ledger` / `issued_at_ledger`:** These named fields carry
> the same value as `ledger_seq` but retain a more specific name because they
> carry additional semantic meaning (the ledger at which completion or issuance
> was recorded). They satisfy the `data.2` ledger-sequence requirement.
>
> **Feature event topics (#969, #970, #972, #973):** `payout_*` events use the
> `instructor` as the primary topic key; `organization_share_updated`,
> `verifier_added`, and `verifier_removed` use `course_id`; and
> `announcement_posted` uses the announcement `hash`. The payout batch events
> record the contract address in the actor slot (`data.1`) because the caller
> is permissionless and the contract is the address executing the transfer.
> `course_completed` emitted through a third-party verifier (#972) keeps its
> existing schema and places that verifier address in the `admin`/actor field.

### Config updates

All admin setters that change contract configuration emit `config_updated`.
The configuration key is included in both the event topics and data tuple:

```rust
env.events().publish(
    (Symbol::new(&env, "config_updated"), key.clone()),
    (key, admin, ledger_seq, old_value, new_value),
);
```

The data tuple is `(key, admin, ledger_seq, old_value, new_value)`, with numeric
values represented as `i128` (or `Option<i128>` when a setting is unset) and
`admin` set to the address that authorized the change. The following keys are
currently emitted:

| Key | Setter |
|---|---|
| `high_value_course_threshold` | `set_high_value_course_threshold` |
| `max_pending_limit` | `update_max_pending_limit` |
| `min_review_delay` | `update_min_review_delay` |
| `min_completion_ledgers` | `update_min_completion_ledgers` |
| `refund_processing_deadline` | `set_refund_processing_deadline` |

---

## Special Case: `freeze_instructor` / `course_paused`

`course_paused` is emitted from two code paths:

1. **`pause_course`** — emitted with `(course_id, CourseStatus::Paused, caller, ledger_seq)`.
2. **`freeze_instructor`** — emitted inside a loop once per Active course
   belonging to the frozen instructor.

**All code paths that emit `course_paused` must produce data where `data.1` is
an `Address`.** The freeze path previously placed
`Symbol::new(&env, "instructor_frozen")` in the actor slot; this is incorrect
and has been fixed.

The corrected freeze-path emission is:

```rust
env.events().publish(
    (Symbol::new(&env, "course_paused"), course_id.clone()),
    (course_id.clone(), instructor.clone(), env.ledger().sequence()),
);
```

`instructor` is the `freeze_instructor` function parameter and is already in
scope inside the loop. The symbol tag is not needed — the context that a freeze
triggered this emission is already communicated by the `instructor_frozen`
event emitted after the loop.

**Invariant:** Deserializing any `course_paused` event as `(String, Address, u32)`
(or as the full pause-path tuple) must never fail. Never place a `Symbol` in
`data.1`.

---

## Error Codes

Contract errors are defined in a single `Error` enum. Each variant has a unique numeric code; no two variants may share a code. `HamplardError` has been merged into `Error`:

- `Error::CourseNotActive` — code reserved in `Error` (replaces `HamplardError::CourseNotActive`).
- `Error::TokenNotApproved` — code reserved in `Error` (replaces `HamplardError::TokenNotApproved`).

Clients must match on the `Error` enum only. Numeric codes previously shared by `HamplardError` (1 and 2) now collide with nothing; consult the `Error` enum in `contracts/hamplard/src/lib.rs` for the authoritative code values.

---

## Guidance for Future Event Authors

Follow these two rules every time you add a new event:

### Rule 1 — Capture ledger sequence into a local before the publish call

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

Capturing into a local makes the value stable, readable, and easy to test. It
also prevents accidental double-calls if you need to reference the sequence
more than once in the same function.

### Rule 2 — Always repeat `topics.1` as `data.0`

```rust
// CORRECT — primary ID appears in both topics and data
env.events().publish(
    (Symbol::new(&env, "my_event"), resource_id.clone()),  // topics.1 = resource_id
    (resource_id.clone(), actor.clone(), ledger_seq),      // data.0   = resource_id
);

// INCORRECT — data starts with actor, primary ID missing from data
env.events().publish(
    (Symbol::new(&env, "my_event"), resource_id.clone()),
    (actor.clone(), ledger_seq),  // ← resource_id absent from data
);
```

A consumer that reads only the `data` tuple must be able to identify the
resource without also deserializing `topics`. Repeating the primary ID in
`data.0` guarantees this.

### Checklist before merging a new event

- [ ] `topics.0` is a `Symbol` with a descriptive, snake_case event name.
- [ ] `topics.1` is the primary resource identifier (course ID, certificate ID, address, …).
- [ ] `topics.2` is `1u32` (the initial schema version for a brand-new event).
- [ ] `data.0` repeats `topics.1` exactly.
- [ ] `data.1` is an `Address` — never a `Symbol`, `String`, or integer.
- [ ] `data.2` is `ledger_seq: u32` (or a semantically equivalent named field like `completion_ledger`).
- [ ] Additional fields (`data.3+`) are in a stable, documented order.
- [ ] The new event is added to this reference table.

### When to bump the schema version

Bump `topics.2` from `N` to `N+1` whenever the **shape** of the data tuple changes:

- A field is added, removed, or reordered.
- A field's type changes (e.g. `u32` → `i128`).

Do **not** bump for purely additive changes where old decoders still work (this
situation does not arise with fixed-arity Soroban tuples, so in practice every
structural change requires a bump). Document the new layout in this file and
in the README events table when you bump.
# Event Conventions

The contract currently publishes events inline in
[`contracts/hamplard/src/lib.rs`](../contracts/hamplard/src/lib.rs). There is no
separate event-helper module. The `publish(topics, data)` call at each emission
is the authoritative definition of that event's schema.

## Event schemas

Event names are the symbols in the first position of the topics tuple. Topics
and data are event-specific: topic tuples may have different lengths, and the
data tuple's field types and order vary by event. Consumers must decode each
event according to its own schema; they must not assume every event repeats a
resource ID, includes an actor address, or includes a ledger sequence.

The existing topics and data are part of the contract's public interface.
Changes to an event name, topic tuple, data tuple, field order, or field type
can break indexers and clients. Preserve existing schemas unless an intentional
breaking change is approved, and update the relevant event assertions or
snapshots when a schema changes.

## Adding or changing an event

- Keep the event name descriptive and stable.
- Make the topics useful for the event's intended filtering needs; do not
  assume there is one universal topic layout.
- Keep the data tuple explicit and stable for that event.
- Add or update a test that verifies the topics and data emitted by the
  affected contract operation.
- Keep this document aligned with the actual publishing behavior in
  `lib.rs`; the call site is the source of truth for the exact tuple.
