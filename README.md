# Hamplard — Contract Repo

> **On-chain course enrollment, payments, and certificate issuance on Stellar Soroban**

Hamplard is an online learning platform for practical vocational skills — tailoring, makeup artistry, baking, photography, hairstyling, nail technology, fashion design, and more. This Soroban smart contract handles the trustless financial and credential layer of the platform: course enrollment payments, on-chain instructor earnings, refunds, and verifiable certificates of completion.

## Short version

Hamplard Contracts is the Soroban smart contract layer for the Hamplard platform. It manages course lifecycle state, enrollment payments, pull-based instructor earnings, refunds, dispute fees, certificate issuance, and revocation in a trustless and auditable way.

The contract provides the core rules for:

- registering and approving courses
- pausing and unpausing courses
- archiving courses permanently
- enrolling students and splitting payments automatically
- marking enrollments complete
- issuing and revoking certificates
- emitting events for off-chain indexing and backend synchronization

### Main contract concepts

- Courses move through a lifecycle from Pending to Active, Paused, and Archived.
- Enrollments trigger automatic platform and instructor payment splits.
- Certificates can be issued after completion and later revoked with metadata captured on-chain.

### Missing course behavior

Mutating entrypoints that operate on an existing course raise
`Error::CourseNotFound` (#7) when the course ID is unknown. `register_course`
is the exception because it creates a course. Course-scoped getters return an
`Option`; `None` represents an unknown course or a missing requested record as
described by the getter.

### Key features

- multi-admin authorization for sensitive operations
- course status enforcement and lifecycle rules
- instructor earnings accounting, including co-instructor revenue shares
- refund requests with proportional debits across every revenue recipient
- certificate issuance, revocation challenges, and expiry tracking
- arbitration cases, course waitlists, and platform-level safety controls
- instructor reputation scoring from completions, refunds, lost disputes, and ratings
- Soroban event emission for off-chain systems and indexers
- permissionless paginated instructor payouts with delayed payout-address changes (#969)
- organisation revenue shares alongside co-instructors (#970)
- per-course third-party completion verifiers (#972)
- bounded platform-wide admin announcements (#973)

The detailed documentation below expands on the architecture, data model, contract functions, and deployment flow.

### Automated payouts, organisation shares, verifiers, and announcements

- **Instructor payouts (#969):** `set_payout_config(instructor, token, payout_address, threshold)` registers an indexed payout configuration. Changing the payout address creates a pending change that matures after `PAYOUT_ADDRESS_CHANGE_DELAY_LEDGERS` (17,280 ledgers); `finalize_payout_address_change(instructor, token)` is permissionless, and the next `process_payouts` batch also applies a matured change lazily. `process_payouts(offset, limit)` is permissionless, clamps each page to `MAX_PAGE_SIZE` (50), skips frozen instructors and balances below threshold, transfers the full balance to the configured address, and restores the balance while emitting `payout_failed` when a token transfer fails.
- **Organisation revenue sharing (#970):** `set_course_organization(caller, course_id, organization, share_bps)` assigns an organisation share before the first enrollment. The share counts toward the same 10,000 bps cap as co-instructor shares (including pending invitations), is credited/debited by the same enrollment and refund split helpers, and is withdrawable by the organisation through the normal `withdraw_earnings` path. The organisation is not added to `course.co_instructors` and receives no course permissions. Passing `share_bps = 0` removes the share.
- **Third-party verifiers (#972):** `add_course_verifier(caller, course_id, verifier)` and `remove_course_verifier(...)` are lead-instructor/admin operations bounded by `MAX_COURSE_VERIFIERS` (20). Registered verifiers may call `mark_completed` for that course; the existing `course_completed` event records the verifier in its actor field.
- **Platform announcements (#973):** `post_announcement(admin, hash, severity, expires_at)` is primary-admin-only, validates a non-zero hash and a future expiry, retains the latest `MAX_ANNOUNCEMENTS` (5) entries, and emits `announcement_posted`. Read them with `get_announcements`, `get_active_announcements`, `get_latest_announcements(limit)`, or `get_announcement(hash)`.

This is **Repo 1 of 3** in the Hamplard project:

| Repo                               | Description                           |
| ---------------------------------- | ------------------------------------- |
| `hamplard-contract` ← you are here | Soroban smart contract (Rust)         |
| `hamplard-backend`                 | NestJS REST API + content management  |
| `hamplard-frontend`                | Next.js student and instructor portal |

---

## Table of Contents

- [What the Contract Does](#what-the-contract-does)
- [What Lives Off-Chain](#what-lives-off-chain)
- [Architecture](#architecture)
- [Data Structures](#data-structures)
- [Contract Functions](#contract-functions)
- [Ledger-Based Durations](#ledger-based-durations)
- [Revenue Split Logic](#revenue-split-logic)
- [Refunds](#refunds)
- [Certificate Verification](#certificate-verification)
- [Instructor Reputation](#instructor-reputation)
- [Events](#events)
- [Error Codes](#error-codes)
- [Project Structure](#project-structure)
- [Prerequisites](#prerequisites)
- [Setup & Installation](#setup--installation)
- [Running Tests](#running-tests)
- [Building](#building)
- [Deploying to Testnet](#deploying-to-testnet)
- [Security Considerations](#security-considerations)
- [Contributing](#contributing)
- [Roadmap](#roadmap)

---

## What the Contract Does

The Hamplard contract is the trust layer for the platform. It handles four responsibilities:

**1. Course Registry**
Instructors register courses on-chain with a price and fee structure. Each course starts as `Pending` — an admin must approve it before students can enroll. This gives the platform moderation control while payment rules remain enforced by the contract.

**2. Enrollment Payments**
When a student enrolls, the contract charges the course price after any coupon discount and splits it in a single transaction:
- Platform fee → treasury address immediately
- Instructor share → credited to withdrawable instructor earnings (including co-instructor shares)

The instructor share stays in the contract until each recipient calls `withdraw_earnings()`, which is what lets refunds debit the exact balances that were credited. The contract records the enrollment so no student can enroll twice.

`enroll()`, `batch_enroll()` and `re_enroll()` reject a payment above the student's signed `max_price`. For `enroll()` with a coupon, the limit applies to the discounted price.

**3. On-Chain Certificates**
After a student completes a course (verified off-chain by the backend), the admin issues an on-chain certificate. Each certificate is a permanent record tied to the student's Stellar address and the course. Anyone can verify a certificate by querying `verify_certificate(certificate_id)` — no trusted middleman needed. An admin revocation has a challenge window. A holder's challenge records a dispute but does not cancel the revocation; verification remains false until an admin resolves the dispute by overturning or upholding it.

> **Keeping Certificates Live (TTL):** Certificate entries are stored in Soroban persistent storage with a requested TTL of ~6.3M ledgers (~1 year at 5 seconds per ledger; the network's maximum entry TTL caps it, see [Ledger-Based Durations](#ledger-based-durations)). Read-only RPC simulations of `verify_certificate(certificate_id)` do not persist TTL extensions on-chain. To prevent archival, anyone (verifiers, students, issuers, or keeper bots) can call the permissionless `extend_certificate_ttl(certificate_id)` entrypoint on-chain to renew a certificate's TTL, or submit `verify_certificate(certificate_id)` as an on-chain transaction (which also extends the TTL for valid certificates).

> **Storage key enums:** `#[contracttype]` unions are limited to 50 cases. The original `DataKey` enum (50 variants, in their original order) holds the long-standing keys; the overflow enum `DataKey2` holds arbitration, course-terms, certificate-index and newer keys (`LastAdminTransferLedger`, `CourseFailureCount`, `BtcEthToken`, `ApprovedTokenList`, `StudentEnrollmentCount`, `InstructorCourseCountPersistent`, `InstructorPendingCourseCountPersistent`). A third overflow enum `DataKey3` holds automated payout configuration, pending payout addresses, organisation shares, course verifiers, and platform announcements (#969, #970, #972, #973). Keys are never reordered within an enum, so deployed storage encodings for existing keys are unchanged.

**4. Refunds**
Both admins can jointly issue refunds by archiving a course and specifying which students to refund. Refunds return the full enrollment amount to students with incomplete enrollments. This provides dispute resolution and quality control mechanisms without requiring a time window.

---

## What Lives Off-Chain

The contract intentionally stores only what is necessary for payments and verification. Everything else lives in the backend database:

| Off-chain (backend)    | On-chain (contract)                  |
| ---------------------- | ------------------------------------ |
| Video lessons          | Course ID, price, instructor address |
| Course descriptions    | Total enrollments, total earned      |
| Assignments            | Enrollment records                   |
| Student progress %     | Completion status                    |
| Downloadable resources | Certificate with course title        |
| User profiles          | —                                    |
| Instructor analytics   | —                                    |

This keeps the contract small, cheap to call, and focused on what blockchains are actually good at: verifiable ownership, trustless payments, and permanent records.

---

## Architecture

```
┌──────────────────────────────────────────────────────────────┐
│                Hamplard Contract (Soroban)                    │
│                                                              │
│  ┌──────────────┐   ┌──────────────────┐   ┌─────────────┐  │
│  │   Course     │   │   Enrollment     │   │ Certificate │  │
│  │   Registry   │   │   + Payment      │   │   Issuance  │  │
│  │  (Pending →  │   │  Fee + earnings  │   │  (on-chain  │  │
│  │   Active)    │   │  credit          │   │   NFT-like) │  │
│  └──────────────┘   └──────────────────┘   └─────────────┘  │
└──────────────────────────────────────────────────────────────┘
         ↑                    ↑                    ↑
    Instructor           Student pays         Admin issues
    registers            at enroll           after backend
    course               (fee + credit)      verifies completion
```

### Roles

| Role | Address | Permissions |
|------|---------|-------------|
| **Admin** | Set at `__constructor` | Single-admin configuration and moderation; co-signs every multi-sig operation |
| **Secondary Admin** | Set at `__constructor` | Must co-sign multi-sig operations: archive, treasury update, admin transfer, token sweep, admin expiry, and upgrades |
| **Approver** | Granted by an admin | Approve or reject pending courses |
| **Instructor** | Set per course (`Course.instructor`) | Register courses, manage their own courses, withdraw earnings, co-sign course transfers |
| **Co-instructor** | `Course.co_instructors` | Passive recipient of a configured revenue share; no privileged entrypoints |
| **Student** | Any address | Enroll, request refunds, challenge revocations, escalate arbitration, join waitlists |
| **Treasury** | Set at `__constructor` | Receives the platform fee share (passive recipient only) |

---

## Data Structures

> The listings below mirror the `#[contracttype]` definitions in
> [`contracts/hamplard/src/lib.rs`](contracts/hamplard/src/lib.rs), which is the
> authoritative interface. Regenerate client bindings from that source rather
> than copying these snippets by hand.

### `Course`

```rust
pub struct Course {
    pub id: String,                              // case-sensitive; stored as supplied
    pub instructor: Address,                     // lead instructor
    pub price: i128,                             // enrollment price in token stroops
    pub platform_fee_percent: u32,               // 0-100 snapshot; 0 follows live fee config
    pub token: Address,                          // approved Stellar Asset Contract
    pub total_enrollments: u32,                  // lifetime enrollments
    pub active_enrollments: u32,                 // enrolled but not completed/refunded
    pub total_earned: i128,                      // gross earnings, net of refunds
    pub total_refunded: i128,                    // cumulative amount refunded (process_refund + archive_course)
    pub refund_count: u32,                       // number of refunded enrollments
    pub status: CourseStatus,                    // Pending | Active | Paused | Rejected | Archived
    pub created_at_ledger: u32,
    pub max_capacity: Option<u32>,
    pub enrollment_start_ledger: Option<u32>,
    pub enrollment_expiry_ledgers: Option<u32>,
    pub min_completion_ledgers: u32,
    pub version: u32,                            // incremented on material updates
    pub last_updated_ledger: u32,
    pub expires_at_ledger: Option<u32>,
    pub content_hash: BytesN<32>,                // off-chain content commitment
    pub max_certificates: Option<u32>,
    pub certificates_issued: u32,
    pub prerequisite_course_ids: Vec<String>,
    pub archived_at_ledger: Option<u32>,
    pub categories: Vec<String>,
    pub co_instructors: Vec<CoInstructor>,
}
```

### `CoInstructor`

```rust
pub struct CoInstructor {
    pub address: Address,
    pub share_bps: u32,                          // 0-10_000 bps of the instructor share
}
```

Co-instructor shares are taken from the instructor portion of each enrollment
(after the platform fee). Shares must total at most 10 000 bps; any remainder
accrues to the lead instructor. The split is configured with
`set_co_instructors()` and locked once the course receives its first enrollment.

### `Enrollment`

```rust
pub struct Enrollment {
    pub student: Address,
    pub course_id: String,
    pub amount_paid: i128,
    pub enrolled_at_ledger: u32,
    pub completed: bool,
    pub certificate_issued: bool,
    pub certificate_id: Option<String>,
    pub evidence_hash: Option<BytesN<32>>,       // fixed-size completion evidence
    pub is_refunded: bool,
    pub course_version: u32,                     // course version at enrollment time
    pub platform_amount: i128,                   // platform share actually charged
    pub instructor_amount: i128,                 // instructor share actually credited
    pub enrollment_ref: String,                  // unique on-chain reference
    pub completed_at_ledger: Option<u32>,
}
```

### `Certificate`

```rust
pub struct Certificate {
    pub id: String,                              // unique certificate ID
    pub student: Address,
    pub course_id: String,
    pub course_title: String,
    pub enrollment_reference: String,
    pub instructor: Address,
    pub issued_by: Address,                      // contract deployment that issued it
    pub issued_at_ledger: u32,
    pub revoked: bool,
    pub revoked_by: Option<Address>,
    pub revocation_ledger: Option<u32>,
    pub revocation_reason: Option<String>,
    pub expires_at_ledger: Option<u32>,
    pub instructor_signature: Option<BytesN<64>>,
    pub revocation_deadline: Option<u32>,        // pending revocation is challengeable until this ledger
}
```

### Supporting types

| Type | Purpose |
|---|---|
| `RefundRequest` | Pending/approved/rejected refund request with optional approved amount |
| `FeeConfig` | Per-token platform fee in basis points |
| `RiskFeeConfig` / `RiskScore` | Risk-based surcharge configuration and computed score |
| `ArbitrationCase` | On-chain dispute record with fee, token, and resolution status |
| `TreasuryUpdate` | Pending treasury address plus its effective ledger |
| `PendingUpgrade` | Proposed Wasm hash and upgrade time-lock ledger |
| `EnrollmentStatus` | Enrollment lifecycle view returned by `get_enrollment_status` |
| `InstructorStats` | Aggregate students, completions, and certificates per instructor |
| `InstructorReputationStats` | Incremental completions, refunds, lost disputes, and rating totals per instructor |
| `InstructorReputation` | Read-only reputation view: stored counters plus the computed score |
| `CourseRatingStats` | Aggregate star-rating count and sum for a course |
| `CertificateStatus` | Public verification state: `NotFound`, `Valid`, `Disputed`, `Revoked`, or `Expired` |
| `CertificateProof` | Public certificate ID proof fields returned by `get_certificate_proof` |

### `CourseStatus` state machine

```
Pending ── approve_course() ──→ Active
Pending ── reject_course()  ──→ Rejected
Active  ── pause_course()   ──→ Paused
Paused  ── unpause_course() ──→ Active
Paused  ── archive_course() ──→ Archived (multi-sig, permanent)
Pending ── archive_course() ──→ Archived (no enrollments exist)
Rejected ─ archive_course() ──→ Archived (no enrollments exist)
```

Freezing an instructor automatically pauses their Active courses. Unfreezing restores only courses paused by that freeze; courses that were already paused or were paused by an admin or moderator remain paused. Archiving requires the course to be in `Paused`, `Pending`, or `Rejected` status — an `Active` course cannot be archived directly. The operation also requires both admin addresses (multi-sig). `Archived` is a terminal state; no further transitions are possible.

---

## Contract Functions

See the [complete contract API reference](docs/api.md) for every public declaration, signature, and documented authorization and errors. This section is a quick overview.

The reference is generated from the contract source. Run these commands from the repository root (Python 3.9+; no Rust build required):

```bash
python3 scripts/generate-api-docs.py         # regenerate docs/api.md
python3 scripts/generate-api-docs.py --check # check the committed reference
```

When you add or change a public entry point, update its Rustdoc and regenerate the reference in the same PR.

### `__constructor`

```rust
__constructor(admin, secondary_admin, treasury, default_fee_pct,
              max_courses_per_instructor, refund_window_ledgers,
              revocation_challenge_period)
```

The only initialization path: initializes the contract atomically at deployment time. The admin and secondary admin must sign. There is no post-deployment `init` entrypoint.

### Course management

#### Course ID format

A `course_id` is a **case-sensitive** string of **1–256 bytes** of printable
ASCII (byte range `0x20`–`0x7E`), **excluding** the backtick (`` ` ``) and
tilde (`~`) characters. The ID must not already be in use by an active or
pending course, and must not refer to a course archived within the last
172 800 ledgers (~30 days at 5 s/ledger).

| Property | Rule |
|---|---|
| Character set | Printable ASCII `0x20`–`0x7E`, excluding `` ` `` and `~` |
| Case sensitivity | IDs are stored and matched exactly as supplied; `COURSE-1` and `course-1` are distinct |
| Length | 1–256 bytes |
| Uniqueness | No active or pending course may share the same ID |
| Cooldown | A previously-archived ID cannot be reused for 172 800 ledgers (~30 days) |

Violations return `Error::InvalidCourseInput` (code 11) or
`Error::CourseIdInCooldown` (code 14).

| Function | Signer | Description |
|---|---|---|
| `register_instructor(instructor, profile_hash)` | Instructor | Register/update an instructor profile before publishing; adds the instructor to the indexed registry and emits `instructor_registered` |
| `register_course(instructor, course_id, price, token, platform_fee_pct, max_capacity, content_hash, categories)` | Instructor | Register a course — starts as Pending |
| `create_coupon(instructor, course_id, code_hash, discount_bps, max_uses, expires_at_ledger)` | Lead instructor | Register a SHA-256 coupon code hash with a discount of 1–10,000 bps, a positive use limit, and an exclusive expiry ledger |
| `approve_course(caller, course_id)` / `approve_course_with_note(caller, course_id, review_note_hash)` | Admin or Approver | Move Pending → Active; high-value courses need two distinct approvals |
| `reject_course(caller, course_id, reason)` / `reject_course_with_note(caller, course_id, reason, review_note_hash)` | Admin or Approver | Move Pending → Rejected |
| `pause_course(caller, course_id)` / `unpause_course(caller, course_id)` | Lead instructor, Admin, or Moderator | Move Active ↔ Paused |
| `update_course(caller, course_id, new_price, new_max_capacity, new_capacity_mode)` | Lead instructor or Admin | Update price/capacity/mode and increment the course version. Emits `course_updated` with `(course_id, new_version, caller, old_price, new_price, old_max_capacity, new_max_capacity)`. |
| `set_course_fee_waiver(admin, course_id, waived)` | Admin | Waive the platform fee, including risk surcharges, for future course enrollments. Pass `false` to restore the course's previous fee rules. |
| `set_co_instructors(caller, course_id, addresses, shares_bps)` | Lead instructor or Admin | Configure co-instructors before the first enrollment |
| `set_enrollment_start_ledger` / `set_enrollment_expiry` / `set_course_expiry` | Lead instructor or Admin | Configure enrollment windows |
| `set_course_min_completion_ledgers(caller, course_id, min_completion_ledgers)` | Lead instructor or Admin | Set per-course minimum completion duration (`0..=MAX_MIN_COMPLETION_LEDGERS`) or `None` to reset to platform default |
| `set_prerequisite_courses` / `set_max_certificates` / `update_content_hash` | Lead instructor or Admin | Configure prerequisites, certificate cap, and content commitment |
| `archive_course(admin1, admin2, course_id, students_to_refund)` | Both admins | Permanently archive; optionally refund students |

#### High-value course approval

When an admin sets a price threshold with `set_high_value_course_threshold`,
any course whose price meets or exceeds that threshold requires **two distinct
admins (or approvers) to call `approve_course`** before it becomes Active.

**Sequence:**

1. Admin A calls `approve_course(caller=A, course_id)`. The contract records A's
   address in persistent storage under `HighValueCourseApproval(course_id)` and
   returns without changing the course status.
2. Admin B calls `approve_course(caller=B, course_id)`. Because B ≠ A, the
   contract clears the pending record and proceeds with the normal approval
   flow — the course moves to Active.

**Rules:**
- The same address cannot supply both approvals. If A calls again before B
  approves, the contract panics with `Error::HighValueApprovalConflict` (code 18).
- Either call may use `approve_course` or `approve_course_with_note`
  interchangeably.
- Rejecting the course (via `reject_course`) or re-registering it clears the
  pending first-approval record, so the two-approval sequence starts fresh.
- If no threshold is set, all courses follow the standard single-approval flow.

### Enrollment and payments

### Enrollment, refunds, and earnings

| Function | Signer | Description |
|---|---|---|
| `enroll(student, course_id, max_price, coupon_code) -> bool` | Student | Pass the coupon code bytes for a discount or `None` for the listed price. Returns `true` on success or `false` after a payment failure event. |
| `batch_enroll(student, course_ids, max_price)` | Student | Enroll in up to 50 courses in one transaction |
| `re_enroll(student, course_id, max_price) -> bool` | Student | Re-enroll after a completed or expired course, archiving the previous attempt; same `bool` semantics as `enroll()` |
| `withdraw_earnings(instructor, token, amount, destination)` | Instructor | Withdraw a positive `amount` of accumulated earnings (`amount <= 0` panics) |
| `withdraw_all_earnings(instructor, token, destination)` | Instructor | Withdraw the full accumulated earnings balance |
| `request_refund(student, course_id)` | Student | Open a refund request within the configured window |
| `process_refund(admin, student, course_id, approved, refund_amount)` | Admin | Approve or reject a refund and debit each revenue recipient proportionally |
| `claim_refund(student, course_id)` | Student | Claim a pending refund after its processing deadline; blocked students cannot self-approve |
| `fund_refund_reserve(funder, token, amount)` | Funder | Prefund platform-fee refunds, which are paid from the reserve rather than the treasury |
| `set_course_token_price(instructor, course_id, token, price)` | Lead instructor | Add or update a course price in an approved token (#968) |
| `enroll_with_token(student, course_id, token, max_price, coupon_code, referral)` | Student | Enroll paying with a specific approved token price; refunds return the token paid (#968) |
| `get_course_token_price(course_id, token)` / `get_course_token_prices(course_id)` | Anyone | Read one or all per-token course prices (#968) |
| `get_course_earnings_by_token(course_id, token)` | Anyone | Read course earnings tracked per token (#968) |

Coupon codes are shareable promotions. The instructor registers the hash of the code bytes, and the student supplies those bytes to `enroll`. The code is visible on-chain when redeemed. A coupon applies only to the course it was created for, and each successful redemption uses one slot.

### Completion and certificates

| Function | Signer | Description |
|---|---|---|
| `mark_completed(admin, student, course_id, evidence_hash)` | Admin (+ student when `evidence_hash` is `None`) | Mark an enrollment completed and increment the instructor completion counter |
| `rate_course(student, course_id, stars)` | Student | Rate a completed enrollment from 1 to 5 stars; updates course and instructor rating totals |
| `issue_certificate(admin, student, course_id, certificate_id, course_title, enrollment_reference, expires_at_ledger, instructor_signature)` | Admin | Issue an on-chain certificate after completion |
| `get_certificate_proof(certificate_id)` | None (read-only) | Return issuer deployment address, course, student, issue ledger, and current verification status in one call; returns `None` for an unknown ID |
| `get_certificate_status(certificate_id)` | None (read-only) | Return `NotFound`, `Valid`, `Disputed`, `Revoked`, or `Expired` |
| `revoke_certificate(admin, certificate_id, reason)` | Admin | Start a revocation; an unchallenged revocation becomes permanent after the challenge period |
| `challenge_revocation(student, certificate_id)` | Certificate holder | Record a dispute before the deadline; the certificate remains unverifiable pending admin review |
| `resolve_revocation_challenge(admin, certificate_id, uphold_revocation)` | Admin | Uphold the revocation or overturn it and restore the certificate |
| `bulk_revoke_course_certificates(admin, course_id)` | Admin | Revoke every certificate of a course |
| `issue_certificate_with_metadata(...)` / `update_certificate_metadata(issuer, certificate_id, metadata_hash, metadata_uri)` | Admin / Issuer | Issue or update optional credential metadata (URI limited to 256 bytes) and emit `certificate_metadata_updated` (#964) |
| `get_certificate_metadata(certificate_id)` / `verify_certificate_with_metadata(certificate_id)` | Anyone | Read certificate metadata or verification plus metadata (#964) |
| `emit_expiring_certificates(course_id, within_ledgers, offset, limit) -> u32` | Anyone | Permissionless, paginated read-only scan emitting `certificate_expiring` events for unrevoked certificates nearing expiry (#965) |

Third-party verifiers can call `get_certificate_proof(certificate_id)` in a single Soroban read-only simulation and inspect `issuer`, `course`, `student`, `issued_at_ledger`, and `status`. `issuer` is the contract deployment address recorded when the certificate was issued (not the course instructor). The method returns `None` if the ID is unknown. A pending, unchallenged revocation remains `Valid` during its challenge period; a challenged revocation is `Disputed`, and a permanent revocation is `Revoked`. `Expired` takes precedence once the certificate's expiry ledger is reached.

### Arbitration, waitlists, and risk configuration

| Function | Signer | Description |
|---|---|---|
| `escalate_to_arbitration(caller, course_id)` | Current/historical student or instructor | Open an arbitration case and pay the configured fee for an Active, Paused, or Archived course; its unique ID is included in the escalation event |
| `resolve_arbitration(admin, caller, course_id, for_student)` | Admin | Resolve an open case for the student or instructor |
| `migrate_course_storage(admin, course_id)` | Admin | Migrate an existing active or archived course record to the current storage layout |
| `join_waitlist(student, course_id)` / `leave_waitlist(student, course_id)` | Student | Manage a capacity waitlist |
| `set_fee_config(admin, token, fee_bps)` | Admin | Per-token platform fee |
| `set_arbitration_fee_config(admin, fee_per_case)` | Admin | Arbitration fee |
| `set_risk_config_enabled(admin, enabled)` / `set_risk_fee_config(...)` | Admin | Risk-surcharge pricing |

### Governance, safety, and upgrades

| Function | Caller | Description |
|---|---|---|
| `transfer_admin(admin1, admin2, new_admin, new_secondary_admin)` | Both admins | Propose a new admin pair |
| `accept_admin(new_admin, new_secondary_admin)` | Both new admins | Accept the proposed admin pair |
| `update_treasury(admin1, admin2, new_treasury)` | Both admins | Schedule a treasury update; rejected while another is pending (`cancel_treasury_update` first) |
| `set_admin_expiry(admin1, admin2, expires_at)` | Both admins | Set or clear the admin-role expiry ledger (17,280–1,000,000 ledgers ahead) |
| `withdraw_tokens(admin1, admin2, token, amount, destination)` | Both admins | Emergency token sweep of the surplus above tracked liabilities; rejects `amount <= 0` with `InvalidWithdrawal` and liability-blocked amounts with `InsufficientWithdrawalSurplus` (#919) |
| `pause_platform(admin)` / `unpause_platform(admin)` | Admin | Halt or restore enrollments |
| `update_default_fee`, `update_max_courses_limit`, `update_refund_window` | Admin | Global parameters |
| `block_student` / `unblock_student`, `freeze_instructor` / `unfreeze_instructor` | Admin | Moderation controls |
| `add_approver` / `remove_approver`, `add_approved_token` / `remove_approved_token` | Admin | Manage approvers and accepted tokens; removing a token clears its fee overrides |
| `queue_admin_action(admin, action)` | Admin | Queue a sensitive action (fee, treasury, limits, refund/completion settings) behind the shared action timelock (#979) |
| `execute_admin_action(admin, action_id)` | Admin | Apply a queued action only after its timelock has elapsed (#979) |
| `cancel_admin_action(admin, action_id)` | Either admin | Cancel a queued action before execution (#979) |
| `list_queued_admin_actions()` / `get_queued_admin_action(action_id)` | Anyone | List and inspect queued admin actions (#979) |
| `set_admin_action_timelock(admin, ledgers)` / `get_admin_action_timelock()` | Admin / Anyone | Configure and read the shared action timelock (#979) |

### Read-only queries

| Function | Returns |
|---|---|
| `get_course(course_id)` | Full `Course` struct |
| `get_course_review_note_hash(course_id)` | `Option<BytesN<32>>` — latest approver/admin review note hash |
| `get_enrollment(caller, student, course_id)` | `Enrollment` (permissionless; `caller` is retained for client compatibility and ignored) |
| `get_enrollment_history(caller, student, course_id)` | Archived `Enrollment` records (permissionless; `caller` is retained for client compatibility and ignored) |
| `quote_enrollment(course_id, student)` | `(price, platform_fee, instructor_share)` using the current enrollment fee calculation |
| `get_certificate(caller, certificate_id)` | `Certificate` (permissionless; `caller` is retained for client compatibility and ignored) |
| `get_certificate_status(certificate_id)` | `CertificateStatusView { status, revocation }` — reports whether the certificate is valid, disputed, revoked, expired, or missing |
| `is_enrolled(student, course_id)` | `Option<bool>` |
| `get_enrollment_status(student, course_id)` | `Option<EnrollmentStatus>` |
| `get_student_overview(student, offset, limit)` | `Vec<StudentOverviewEntry>` — paginated dashboard rows (course, status, binary progress bps, certificate ID, ledgers) in first-enrollment order; `limit` clamped to 50, empty page past the end |
| `has_completed(student, course_id)` | `Option<bool>` |
| `get_course_rating(course_id)` | `CourseRating { count, sum }` — aggregate star ratings from completed students (`{0, 0}` when unrated) |
| `verify_certificate(certificate_id)` | `bool` — true only when the certificate is valid, unexpired, and has no unresolved revocation dispute (extends TTL when called on-chain for a valid cert) |
| `extend_certificate_ttl(certificate_id)` | `()` — permissionlessly extends a certificate's persistent storage TTL |
| `get_platform_fee()` | `u32` — current default fee percentage (permissionless) |
| `get_platform_stats()` | `PlatformStats` — all platform totals in one read-only call |
| `get_approved_tokens()` | `Vec<Address>` — current approved-token list (permissionless) |
| `get_all_instructors(offset, limit)` | `Vec<Address>` — page of registered instructors, including profile-only registrations (permissionless; `limit` is clamped to 50) |
| `get_instructor_profile(instructor)` | `Option<BytesN<32>>` — profile hash from `register_instructor`, or `None` |
| `get_instructor_earnings(instructor, token)` | `i128` — withdrawable balance |
| `get_instructor_stats(instructor)` | `InstructorStats` — students, completions, and certificates |
| `get_instructor_reputation(instructor)` | `InstructorReputation` — stored reputation counters and computed score |
| `get_course_rating(course_id)` | `CourseRatingStats` — aggregate star-rating count and sum |
| `get_payout_config(instructor, token)` | `Option<PayoutConfig>` — active automated payout configuration |
| `get_pending_payout_address(instructor, token)` | `Option<PendingPayoutAddressChange>` — un-matured delayed payout address change |
| `get_payout_config_count()` | `u32` — total indexed payout configurations |
| `get_course_organization(course_id)` | `Option<OrganizationShare>` — configured organisation share |
| `get_course_verifiers(course_id)` / `is_course_verifier(course_id, verifier)` | Registered verifier list / membership check |
| `get_announcements()` / `get_active_announcements()` / `get_latest_announcements(limit)` / `get_announcement(hash)` | Retained announcements, filtered by expiry or hash |

The first instructor-registry query or registration after upgrading migrates
the legacy `InstructorRegistry` vector into indexed persistent entries and
removes the legacy key. Later registrations update only the new instructor's
index, membership, and count entries. Read the registry in pages by advancing
`offset`; each page is capped at 50 instructors.
| `get_total_liabilities(token)` / `get_owed_balance(token)` | `i128` — total tracked liabilities for a token |
| `get_liability_breakdown(token)` | `LiabilityBreakdown` — per-component liabilities: `instructor_earnings`, `arbitration_fees_held`, `refund_reserve`, `total` (#919) |
| `get_outstanding_earnings(token)` | `i128` — un-withdrawn instructor earnings for a token |
| `get_total_arbitration_fees(token)` / `get_arbitration_fees_held(token)` | `i128` — arbitration fees held for open cases in a token |
| `get_surplus_balance(token)` | `i128` — contract token balance minus tracked liabilities |

> The full, generated interface includes many more configuration and query
> entrypoints. See the `#[contractimpl]` block in `lib.rs` for the exhaustive
> list and exact argument types.

#### `list_courses` and `list_courses_by_status`

`list_courses(offset, limit)` returns a page of up to `MAX_PAGE_SIZE` course
IDs from the on-chain catalog in registration order. It reads exactly `limit`
index entries — cost is O(`limit`).

`list_courses_by_status(status, offset, limit)` filters the catalog by
`CourseStatus` and returns a page of matching IDs. Because there is no
per-status index, it scans the **entire catalog** from the beginning until it
has collected `offset + limit` matches. For large catalogs with many archived
courses, the read cost can grow proportionally to the total catalog size and
may exceed the per-transaction read limit.

**Recommendation for production use:** maintain a per-status index off-chain
(via the `course_registered`, `course_approved`, `course_archived`, etc.
events) and use `get_course(course_id)` to look up individual records rather
than calling `list_courses_by_status` on a large catalog. Use
`list_courses_by_status` only for small catalogs or low-frequency admin
operations.

### Platform statistics

`get_platform_stats()` is a permissionless, read-only dashboard getter. It
returns the number of courses currently in each lifecycle status (`pending`,
`active`, `paused`, `archived`, and `rejected`), the total active paid
enrollments, the number of currently live certificates, and a list of net
platform fees grouped by token. A live certificate is one that has been issued
and has not been revoked; overturning a challenged revocation restores it to
the count.

The course-status, active-enrollment, and certificate values are maintained
incrementally during successful contract operations, so the getter does not
scan the course catalog. Each `fees_by_token` item contains the token contract
address and `total_fees`, denominated in that token's smallest units. Fee totals
increase when an enrollment fee is collected and decrease when the platform
fee share is refunded. The token list is append-only, so a token remains
represented even if its current net total later reaches zero.

---

## Ledger-Based Durations

The contract measures time in ledgers. Every delay, window, cooldown and expiry is a number of ledgers or a ledger sequence number, and the contract never reads the ledger timestamp.

To convert, use the network's target ledger close time of 5 seconds: **17,280 ledgers ≈ 1 day** (86,400 s ÷ 5 s). Stellar publishes this target as the `ledger_target_close_time_milliseconds` network setting (5,000 ms) in [Resource Limits & Fees](https://developers.stellar.org/docs/networks/resource-limits-fees).

The real-time figures below assume 5 seconds per ledger. They are approximations, not wall-clock guarantees: the target close time is a network setting that can change, and a single ledger can take longer to close.

### Duration constants

| Constant (`lib.rs`) | Ledgers | ≈ Real time | Meaning |
|---|---|---|---|
| `DEFAULT_UPGRADE_TIMELOCK_LEDGERS` | 17,280 | 1 day | Upgrade time-lock used until `set_upgrade_timelock` stores another value |
| `MIN_UPGRADE_TIMELOCK_LEDGERS` | 17,280 | 1 day | Shortest upgrade time-lock `set_upgrade_timelock` accepts |
| `MAX_UPGRADE_TIMELOCK_LEDGERS` | 1,000,000 | 58 days | Longest upgrade time-lock `set_upgrade_timelock` accepts |
| `ARCHIVE_COOLDOWN_LEDGERS` | 172,800 | 10 days | After a course is archived, its ID cannot be registered again for this long |
| `DEFAULT_REVOCATION_CHALLENGE_PERIOD` | 17,280 | 1 day | Revocation challenge period used when none is stored |
| *(literal, no named constant)* | 1,209,600 | 70 days | Longest revocation challenge period `__constructor` and `set_revocation_challenge_period` accept |
| `DEFAULT_REFUND_PROCESSING_DEADLINE` | 17,280 | 1 day | Refund processing deadline used until `set_refund_processing_deadline` stores another value |
| `MIN_REFUND_PROCESSING_DEADLINE` | 10 | 50 seconds | Shortest refund processing deadline `set_refund_processing_deadline` accepts |
| `MAX_REFUND_PROCESSING_DEADLINE` | 1,000,000 | 58 days | Longest refund processing deadline `set_refund_processing_deadline` accepts |
| `MAX_REFUND_WINDOW_LEDGERS` | 172,800 | 10 days | Longest refund window `__constructor` and `update_refund_window` accept |
| `DEFAULT_REFUND_WINDOW_LEDGERS` | 17,280 | 1 day | Refund window `get_refund_window` reports when none is stored |
| *(literal, no named constant)* | 1,000 | 83 minutes | Refund window `request_refund` applies when none is stored |
| `MIN_ADMIN_TRANSFER_COOLDOWN` | 17,280 | 1 day | Minimum gap between two `transfer_admin` calls |
| `ADMIN_PROPOSAL_VALIDITY_LEDGERS` | 17,280 | 1 day | How long a proposed admin pair has to call `accept_admin` |
| `MIN_ADMIN_EXPIRY_DELAY_LEDGERS` | 17,280 | 1 day | Nearest admin expiry `set_admin_expiry` accepts, counted from the current ledger |
| `MAX_ADMIN_EXPIRY_DELAY_LEDGERS` | 1,000,000 | 58 days | Farthest admin expiry `set_admin_expiry` accepts, counted from the current ledger |
| `TREASURY_UPDATE_DELAY_LEDGERS` | 17,280 | 1 day | Delay between `update_treasury` and the new treasury address taking effect |
| `MAX_MIN_COMPLETION_LEDGERS` | 1,000,000 | 58 days | Largest minimum completion duration `update_min_completion_ledgers` accepts |
| `MAX_REVIEW_DELAY_LEDGERS` | 120,960 | 7 days | Largest review delay `update_min_review_delay` accepts |
| `INSTANCE_TTL_THRESHOLD`, `PERSISTENT_TTL_THRESHOLD` | 6,000,000 | 347 days | An `extend_ttl` call extends an entry only when its remaining TTL is at or below this |
| `INSTANCE_TTL_EXTEND_TO`, `PERSISTENT_TTL_EXTEND_TO` | 6,300,000 | 365 days | Storage TTL the contract requests on each extension |
| `INSTANCE_TTL_EXTEND` (module level) | 100,000 | 6 days | Not referenced by any contract code |
| `INSTANCE_TTL_THRESHOLD` (module level) | 50,000 | 3 days | Not referenced by any contract code; the TTL calls use the 6,000,000 constant of the same name |

The table rounds to whole days and whole minutes: 1,000 ledgers is 83.3 minutes, 50,000 is 2.9 days, 100,000 is 5.8 days, 1,000,000 is 57.9 days, 6,000,000 is 347.2 days and 6,300,000 is 364.6 days. The other values are exact at 5 seconds per ledger.

The network caps the TTL of a storage entry at its `max_entry_ttl` setting, which the same Stellar page lists as 3,110,400 ledgers (about 180 days) on Mainnet. The contract uses instance and persistent storage, and an entry of either kind extended past the cap is extended only up to the cap, so while the cap is below 6,300,000 ledgers an extension leaves an entry with less than 6,300,000 ledgers of TTL.

### Duration parameters

A **duration** is a number of ledgers. An **absolute** value is a ledger sequence number: to set a point *N* days ahead, pass the current ledger sequence plus *N* × 17,280.

| Function | Parameter | Unit | Accepted values |
|---|---|---|---|
| `__constructor`, `init` | `refund_window_ledgers` | Duration | 0–172,800 |
| `__constructor`, `init` | `revocation_challenge_period` | Duration | 1–1,209,600 |
| `update_refund_window` | `window` | Duration | 0–172,800 |
| `set_refund_processing_deadline` | `ledgers` | Duration | 10–1,000,000 |
| `set_revocation_challenge_period` | `period` | Duration | 1–1,209,600 |
| `update_min_review_delay` | `delay` | Duration | 0–120,960; 0 is the value used when none is stored |
| `update_min_completion_ledgers` | `ledgers` | Duration | 0–1,000,000; 0 is the value used when none is stored |
| `set_upgrade_timelock` | `ledgers` | Duration | 17,280–1,000,000 |
| `set_enrollment_expiry` | `expiry_ledgers` | Duration, counted from each student's enrollment ledger | Any `u32`, or `None` for no expiry |
| `set_admin_expiry` | `expires_at` | Absolute | 17,280–1,000,000 ledgers after the current ledger, or `None` to clear |
| `set_enrollment_start_ledger` | `enrollment_start_ledger` | Absolute | Any `u32`, or `None` for no start gate |
| `set_course_expiry` | `expires_at_ledger` | Absolute | After the current ledger and after `enrollment_start_ledger` when set, or `None` to clear |
| `issue_certificate` | `expires_at_ledger` | Absolute | After the current ledger, or `None` for no expiry |
| `renew_certificate` | `new_expiry` | Absolute | After the current ledger and, when the certificate already has an expiry, after that expiry |

---

## Revenue Split Logic

When a student calls `enroll()`, the contract charges the course price after any coupon discount, sends
the platform share to the treasury, and credits the instructor share to
withdrawable balances inside the contract:

```
price = 100 USDC
platform fee = 20%

platform_amount   = 100 × 20 / 100 = 20 USDC → treasury
instructor_amount = 100 - 20       = 80 USDC → credited to instructor earnings
```

The instructor share is not pushed to the instructor at enrollment time. It is
recorded in `InstructorEarnings(instructor, token)` and paid out when the
instructor calls `withdraw_earnings()`. This pull-based model lets a later
refund debit the same balance that was credited earlier.

If the course has co-instructors, the instructor share is split by their
configured basis-point shares (configured with `set_co_instructors()` before the
first enrollment). Any remainder goes to the lead instructor:

```
instructor_amount = 80 USDC
co-instructor A = 30% of 80 = 24 USDC
co-instructor B = 20% of 80 = 16 USDC
lead instructor = 80 - 24 - 16 = 40 USDC
```

Refunds debit the lead instructor and every co-instructor in the same
proportions, so no recipient keeps revenue for an enrollment that was refunded.

If the lead instructor or any configured co-instructor is frozen, new
enrollments and re-enrollments for the course are rejected until the frozen
instructor is unfrozen, ensuring frozen co-instructors cannot accrue new
earnings.

The platform fee percentage can be:

- **Global default** (set at `__constructor`, updatable by admin)
- **Per-token configuration** via `set_fee_config(token, fee_bps)`
- **Per-course override** captured at registration as a floor on the live fee

`quote_enrollment(course_id, student)` returns `Some((price, platform_fee,
instructor_share))` using the current fee split, including the course override
and applicable risk settings, or `None` when the course is unknown.

---

## Refunds

Refunds can be issued by an admin through course archival or `process_refund()`. A student may also claim a pending refund after its processing deadline.

### How Refunds Work

When both admins call `archive_course()` with a `students_to_refund` list, or an admin approves a refund request, the contract refunds the enrollment payment:

```
Original enrollment: 100 USDC
platform_fee_percent: 20

Platform fee (from refund reserve): 20 USDC → student
Instructor shares (from earnings): 80 USDC → student
Total refunded:                  100 USDC
```

The platform fee is forwarded to the treasury at enrollment, so its refund must be backed by `fund_refund_reserve()`; refund execution does not debit the treasury. The instructor portion is debited proportionally from the lead instructor and each co-instructor's recorded earnings. Refunds apply only to **incomplete** enrollments (`completed == false`).

### Refund Window

Admins may refund eligible enrollments at any point through course archival:
- During the course (if students want to drop out)
- After the course ends (if issues with content or instruction)
- The course must be **paused first**, then archived with the refund list

Student refund requests are subject to the configured refund window. If a pending request is not processed before its snapshotted deadline, the student can self-approve it unless the student is blocked.

### Multi-Admin Authorization

**Both admins must sign the `archive_course()` transaction.** This is a safety mechanism that prevents a single compromised or rogue admin from unilaterally draining instructor funds through unauthorized refunds.

The two-signature requirement ensures:
- Refunds are intentional, not accidental
- Bad actors cannot act alone
- The platform maintains instructor trust

### Example Refund Scenario

1. Course `COURSE-BAKING-101` has 5 enrolled students, 3 completed
2. Instructor disappears mid-course; students complain
3. Both admins agree to refund the 2 incomplete students
4. Admin calls:
   ```
   pause_course(COURSE-BAKING-101)
   archive_course(admin1, admin2, COURSE-BAKING-101, [student_a, student_b])
   ```
5. Students A and B each receive their full 100 USDC back
6. The 3 completed students keep their certificates (already issued) but their enrollments are deleted

---

## Certificate Verification

Any third party — an employer, a client, a government agency — can verify a Hamplard certificate without trusting the platform:

```bash
stellar contract invoke \
  --id <CONTRACT_ID> \
  --network testnet \
  -- verify_certificate \
  --certificate_id "CERT-12345-TAILORING"
```

Returns `true` only if the certificate exists, has not expired, and has no unresolved revocation dispute. A certificate with a pending, unchallenged revocation remains verifiable until its challenge deadline passes. Once challenged, it is reported as `Disputed` and cannot be verified until an admin resolves it. The `get_certificate()` function returns the full record including the student's Stellar address, course title, instructor, and issuance ledger — all permanently recorded and independently auditable.

---

## Instructor Reputation

Refund rate, dispute outcomes, and ratings are combined into a single on-chain trust signal. Counters are stored per lead instructor under `DataKey2::InstructorReputationStats` and updated incrementally:

| Event | Counter |
|---|---|
| `mark_completed` | `completions += 1` |
| `process_refund`, `claim_refund`, or archive refund | `refunds += 1` |
| `resolve_arbitration(..., for_student = true)` | `disputes_lost += 1` |
| `rate_course` after completion | `rating_sum += stars`, `rating_count += 1` |

Certificate issuance does not increment `completions` again; the completion was already recorded by `mark_completed`. An instructor-win arbitration resolution does not increment `disputes_lost`.

`get_instructor_reputation(instructor)` is read-only. It returns the stored counters and a `score` in basis points on `[0, 10_000]`. Instructors with no history return zeros and a score of `0`. The getter never panics and never divides by zero.

### Formula

Let `C` = completions, `R` = refunds, `D` = disputes lost, `S` = rating sum, and `N` = rating count.

1. If `C = R = D = N = 0`, score = `0`.
2. Completion component:
   - if `C + R = 0`, use `5_000`
   - otherwise `min(10_000, C * 10_000 / (C + R))`
3. Rating component:
   - if `N = 0`, use `5_000`
   - otherwise `min(10_000, S * 10_000 / (N * 5))`
4. Weighted base: `(completion_bps * 60 + rating_bps * 40) / 100`
5. Each lost dispute subtracts `250` bps, floored at `0`.

All arithmetic uses integer `u64` intermediates. Worked examples:

| History | Score |
|---|---:|
| No activity | 0 |
| 1 completion, unrated | 8_000 |
| 1 completion and 1 refund, unrated | 5_000 |
| 1 completion and one 5-star rating | 10_000 |
| 1 completion and one 4-star rating | 9_200 |
| 1 completion and 1 lost dispute, unrated | 7_750 |

`rate_course(student, course_id, stars)` is allowed once per completed `(student, course_id)` enrollment. Stars must be in `1..=5`. The same rating updates `get_course_rating(course_id)`.

---

## Events

### Event schema versioning

Each event's topics tuple includes a **schema version** (`u32`) as the third
element so indexers can detect payload changes without guessing:

```
topics = (event_name: Symbol, primary_id: T, schema_version: u32)
```

The current schema version for all events is **`1u32`**. The version is bumped
only when the shape of the data tuple changes (fields added, removed, or
reordered). Indexers should read `topics.2` and reject or route events whose
version they do not understand, rather than attempting to decode an unknown
layout.

See [`docs/event-conventions.md`](docs/event-conventions.md) for the full
convention reference, including guidance on bumping versions and a complete
per-event payload table.

| Event name                    | Payload                                     | When                                      |
| ----------------------------- | ------------------------------------------- | ----------------------------------------- |
| `platform_fee_accrued` | `(token, amount, accumulated, ledger)`; course ID in topic | Platform fee retained for sweep |
| `completion_rebate_config` | `(admin, threshold_bps, rebate_bps)` | Admin configures completion rebate |
| `completion_fee_rebate` | `(token, attributed_fees, rebate, total_students, total_completions)`; instructor in topic | Rebate paid during fee sweep |
| `platform_fees_swept` | `(treasury, token, treasury_amount, ledger)` | Remaining fees transferred after rebates |
| `instructor_registered`       | `(instructor, instructor, ledger, profile_hash, registry_entry_created)` | Instructor registers or updates their profile |
| `course_registered`           | `(course_id, instructor, price, token, fee_pct, ledger)` | Instructor registers a course |
| `course_approved`             | `(course_id, instructor, caller, ledger)`   | Admin approves a course                   |
| `course_paused`               | `(course_id, actor, ledger)`                | Course paused (also emitted per active course when an instructor is frozen) |
| `course_unpaused`             | `(course_id, actor, ledger)`                | Course unpaused                           |
| `course_archived`             | `(course_id, admin1, admin2, refunds_issued, total_refunded)` | Course archived |
| `student_enrolled` | `(student, course_id, amount_paid, platform_fee, instructor_amount, ledger, treasury, payouts)` | Student enrolls and pays (single canonical enrollment event) |
| `coupon_redeemed` | `(course_id, student, ledger, code_hash, discount_bps, amount_paid, uses)` | Coupon use recorded after successful enrollment |
| `course_completed`            | `(course_id, student, admin, evidence_hash, completion_ledger)` | Completion marked by admin |
| `certificate_template_registered` | `(course_id, version, caller)`          | Instructor/admin registers a new certificate template version |
| `course_rated`                | `(course_id, student, ledger, stars, instructor)` | Completed student rates a course     |
| `certificate_issued`          | `(certificate_id, student, course_id, admin, issued_at_ledger, instructor, expires_at_ledger)` | Certificate issued |
| `certificate_revoked`         | `(admin, certificate_id, student, course_id, reason, ledger, deadline)` | Certificate revoked |
| `revocation_challenged`       | `(student, certificate_id, ledger)`          | Certificate holder disputes a revocation  |
| `revocation_challenge_resolved` | `(admin, uphold_revocation, ledger)`        | Admin resolves a certificate dispute      |
| `course_certificates_revoked` | `(admin, course_id, revoked_count, ledger)` | All certificates of a course bulk-revoked |
| `admin_transferred`           | `(previous_admin, new_admin, previous_secondary_admin, new_secondary_admin, ledger)` | Admin pair rotated |
| `moderator_revoked`           | `(actor, moderator, ledger)`                | Admin revokes or rotates the moderator    |
| `max_pending_limit_updated` | `(admin, old_max, new_max, ledger)` | Admin changes the pending-course limit |
| `refund_processed`            | `(student, course_id, approved, admin, refund_amount, platform_amount, instructor_amount, ledger)` | Refund request approved or rejected by admin |
| `token_removed_from_whitelist` | `(admin, token, ledger)` | Token removed; its fee overrides are cleared, and existing courses using it cannot be enrolled in until it is approved again |
| `default_fee_updated` | `(admin, ledger, old_fee, new_fee)` | Admin changes the platform default fee; the legacy duplicate `FeeUpdated` topic is no longer emitted (#913) |
| `moderator_set` | `(admin, moderator, ledger)` | Admin sets the moderator |
| `fee_config_removed` | `(admin, token, ledger)` | Admin clears a per-token fee override |
| `risk_config_toggled` | `(admin, enabled, ledger)` | Admin toggles risk-surcharge pricing |
| `risk_fee_applied` | `RiskFeeApplied` struct; topics are `(topic, token)` | A risk surcharge was charged at enrollment |
| `waitlist_promoted` | `(student, course_id)` | A waitlisted student is promoted to self-enroll (renamed from `waitlist_ready`, #913) |
| `payout_config_registered` | `(instructor, instructor, ledger, token, payout_address, threshold)`; instructor in topic | Instructor registers automated payout config (#969) |
| `payout_config_updated` | `(instructor, instructor, ledger, token, payout_address, threshold)`; instructor in topic | Instructor updates payout config without changing address (#969) |
| `payout_address_change_requested` | `(instructor, instructor, ledger, token, previous_address, new_address, effective_ledger)`; instructor in topic | Delayed payout address change queued (#969) |
| `payout_address_updated` | `(instructor, contract, ledger, token, new_address, effective_ledger)`; instructor in topic | Matured payout address change applied (#969) |
| `payout_processed` | `(instructor, contract, ledger, token, recipient, amount)`; instructor in topic | Batch payout transfer succeeded (#969) |
| `payout_failed` | `(instructor, contract, ledger, token, recipient, amount)`; instructor in topic | Batch payout transfer failed and balance restored (#969) |
| `organization_share_updated` | `(course_id, caller, ledger, organization, share_bps)`; course ID in topic | Organisation share set, updated, or removed (#970) |
| `verifier_added` | `(course_id, caller, ledger, verifier)`; course ID in topic | Third-party verifier registered (#972) |
| `verifier_removed` | `(course_id, caller, ledger, verifier)`; course ID in topic | Third-party verifier removed (#972) |
| `announcement_posted` | `(hash, admin, ledger, severity, expires_at)`; hash in topic | Admin posts platform announcement (#973) |

### `student_enrolled` is the single enrollment event

`enroll`, `batch_enroll` and `re_enroll` emit exactly one payment event per paid
enrollment. Topics: `("student_enrolled", course_id)`. Data:
`(student, course_id, amount_paid, platform_fee, instructor_amount, ledger, treasury, payouts)`,
where `payouts` is a `Vec<(Address, i128)>` of every instructor recipient
(lead instructor first, then co-instructors) and sums to `instructor_amount`.

**Indexer migration (breaking):** the first six data fields are unchanged and
two fields were appended. `platform_fee_transferred`,
`instructor_payment_transferred` and `co_instructor_paid` are no longer
emitted during enrollment. Read the platform fee and `treasury` from
`student_enrolled`, and per-recipient amounts from `payouts`. Decoders that
expect a 6-field tuple must be updated to 8 fields.
The complete catalogue — every emitted topic with its exact topics tuple and
data tuple — lives in [`docs/event-conventions.md`](docs/event-conventions.md),
along with the naming and payload conventions and the checks that keep the
code and the catalogue in sync (`make check-events` in
`contracts/hamplard` and the `test_event_catalogue_matches_code` test). The
machine-readable topic list is
`contracts/hamplard/src/events.rs::EVENT_TOPIC_NAMES`.

The `token_removed_from_whitelist` event identifies the removed token. To find
existing courses affected by removal, indexers and admins can page through
`list_courses()` and match each course's `token` using `get_course()`. This
avoids making token removal scan the unbounded course catalog on-chain.

---

## Error Codes

Every contract failure is reported as a stable numeric `Error` code. Soroban surfaces these as:

```
HostError: Error(Contract, #N)
```

Clients should match on `N`; the numeric values are part of the public interface and do not change once assigned.

| Code | Name | Meaning |
|---:|---|---|
| 1 | `AlreadyInitialized` | Contract has already been initialized |
| 2 | `Unauthorized` | Caller is missing the required role or authorization |
| 3 | `AdminExpired` | The admin role has reached its configured expiry |
| 4 | `InvalidAdminConfig` | Invalid admin pair, proposal, or transfer state |
| 5 | `InvalidFeeConfig` | Fee rate, bps value, or arbitration fee is invalid |
| 6 | `InvalidTreasury` | Treasury address is invalid or not configured |
| 7 | `CourseNotFound` | No active or archived course exists for the ID |
| 8 | `InstructorFrozen` | The instructor is frozen |
| 9 | `InstructorState` | Invalid freeze/unfreeze state transition |
| 10 | `ArchivedCourseImmutable` | An archived course cannot be modified |
| 11 | `InvalidCourseInput` | Malformed course ID, capacity, categories, or hash |
| 12 | `InvalidPrice` | Price is outside the allowed precision range |
| 13 | `CourseAlreadyRegistered` | Course ID is already in use |
| 14 | `CourseIdInCooldown` | Archived course ID is still in its re-registration cooldown |
| 15 | `InstructorCourseLimitReached` | Instructor has reached the course limit |
| 16 | `GovernanceWindowNotElapsed` | Required approval/review delay has not elapsed |
| 17 | `CourseNotPending` | Operation requires a pending course |
| 18 | `HighValueApprovalConflict` | The same approver cannot provide both high-value approvals |
| 19 | `CounterUnderflow` | A counter would be decremented below zero |
| 20 | `CourseNotActive` | Operation requires an active course |
| 21 | `CourseNotPaused` | Operation requires a paused course |
| 22 | `InvalidCourseTransfer` | Invalid course ownership transfer |
| 23 | `CourseMustBePausedToArchive` | Active courses must be paused before archiving |
| 24 | `TooManyRefundStudents` | Refund list exceeds the maximum size |
| 25 | `ArithmeticOverflow` | Checked arithmetic overflow |
| 26 | `InvalidPrerequisite` | Prerequisite is invalid, missing, or incomplete |
| 27 | `EmptyBatch` | Batch enrollment list is empty |
| 28 | `BatchTooLarge` | Batch or list exceeds the maximum size |
| 29 | `DuplicateCourseInBatch` | Batch contains duplicate course IDs |
| 30 | `PlatformPaused` | Platform enrollment is paused or pause state is invalid |
| 31 | `StudentBlocked` | Student is blocked or block state is invalid |
| 32 | `EntryRestricted` | Address is not allowed to enroll or join a waitlist |
| 33 | `InstructorReferenceInvalid` | Invalid instructor reference |
| 34 | `CourseNotAvailable` | Course is not enrollable (status, timing, capacity, token, or cap) |
| 35 | `AlreadyEnrolled` | Student is already enrolled |
| 36 | Reserved (`CircuitBreakerTripped`) | Legacy error code retained for compatibility |
| 37 | `TransferAmountMismatch` | Token transfer delivered an unexpected amount |
| 38 | `EnrollmentNotFound` | No enrollment exists for the student/course pair |
| 39 | `EnrollmentStateError` | Completion or enrollment-state transition is invalid |
| 40 | `InvalidWithdrawal` | Withdrawal amount or destination is invalid (e.g. `amount <= 0`) |
| 41 | `InvalidCertificateInput` | Malformed certificate field |
| 42 | `CertificateAlreadyIssued` | Certificate already exists or was already issued |
| 43 | `MaxCertificatesReached` | Course certificate cap reached |
| 44 | `CertificateError` | Revocation, challenge, or certificate lookup failed |
| 45 | `RefundError` | Refund window, request state, or amount is invalid |
| 46 | `ApproverState` | Approver add/remove operation conflicts with current state |
| 47 | `ArbitrationError` | Arbitration config or case state is invalid |
| 48 | `WaitlistError` | Waitlist operation is invalid |
| 49 | `UpgradeError` | Upgrade proposal, timelock, or execution state is invalid |
| 50 | `InconsistentState` | Internal invariant or reserved-balance check failed |
| 79 | `InvalidCoupon` | Discount, use limit, or expiry is invalid |
| 80 | `CouponAlreadyExists` | The course already has a coupon with this hash |
| 81 | `CouponNotFound` | The code does not match a coupon for this course |
| 82 | `CouponExpired` | The ledger sequence reached the coupon expiry |
| 83 | `CouponExhausted` | All uses have been redeemed |
| 79 | `InvalidRating` | Star rating is outside the inclusive range 1–5 |
| 80 | `RatingError` | Rating rejected because the enrollment is incomplete or already rated |
| 51 | `InvalidMaxCoursesLimit` | Course-limit parameter is out of range |
| 52 | `InvalidCapBelowActiveEnrollments` | New platform enrollment cap is below the live count |
| 53 | `InvalidRefundWindow` | Refund-window parameter is out of range |
| 54 | `InvalidTokenDecimals` | Approved token does not report 7 decimals |
| 55 | `InvalidModeratorAddress` | Moderator address is invalid |
| 56 | `TreasuryUpdateNotFound` | No pending treasury update to finalize or cancel |
| 57 | `CoInstructorLimitExceeded` | Course would exceed the co-instructor limit |
| 58 | `CoInstructorShareTooLarge` | A co-instructor share exceeds the allowance |
| 59 | `CoInstructorSharesExceedTotal` | Co-instructor shares sum above the instructor portion |
| 60 | `InvalidCoInstructorAddress` | Co-instructor address is invalid |
| 61 | `DuplicateCoInstructor` | Co-instructor list contains duplicates |
| 62 | `CoInstructorInvitationNotFound` | No pending co-instructor invitation to accept |
| 63 | `InsufficientBalance` | Caller balance is insufficient for the transfer |
| 64 | `EnrollmentExpiryError` | Enrollment-expiry value or state is invalid |
| 65 | `InvalidRefundDeadline` | Refund processing deadline is invalid |
| 66 | `RefundRequestAlreadyExists` | A refund request already exists for the enrollment |
| 67 | `RefundWindowClosed` | The refund window is closed |
| 68 | `RefundWindowExpired` | The refund window has expired |
| 69 | `RefundRequestNotFound` | No refund request exists for the enrollment |
| 70 | `RefundRequestNotPending` | Refund request is not in the pending state |
| 71 | `RefundDeadlineNotElapsed` | Refund processing deadline has not elapsed |
| 72 | `RefundAmountExceedsPaid` | Refund exceeds the recorded payment |
| 73 | `InvalidRefundReserve` | Refund-reserve input is invalid |
| 74 | `NoPlatformFeesToSweep` | Sweep of accumulated platform fees found nothing to sweep |
| 75 | `InsufficientRefundReserve` | Refund reserve cannot cover the platform share |
| 76 | `InvalidModerationReason` | Moderation reason is missing or too long |
| 77 | `TokenNotApproved` | Token is not on the approved-token list |
| 78 | `TreasuryUpdatePending` | Another treasury update is already pending |
| 79 | `InsufficientWithdrawalSurplus` | `withdraw_tokens` amount exceeds the surplus above tracked liabilities; call `get_liability_breakdown(token)` to see the blocking components (#919) |
| 93 | `PayoutConfigNotFound` | No automatic payout configuration exists for the instructor/token pair (#969) |
| 94 | `InvalidPayoutThreshold` | Automated payout threshold is negative (#969) |
| 95 | `InvalidPayoutAddress` | Automated payout destination is invalid, e.g. the contract itself (#969) |
| 96 | `PayoutAddressChangeNotFound` | No pending payout address change exists to finalize (#969) |
| 97 | `PayoutAddressChangeNotReady` | The payout address change delay has not elapsed (#969) |
| 98 | `InvalidVerifierAddress` | Verifier address is invalid for this course (#972) |
| 99 | `DuplicateVerifier` | Address is already a verifier for this course (#972) |
| 100 | `VerifierNotFound` | Address is not a verifier for this course (#972) |
| 101 | `VerifierLimitExceeded` | Course verifier list is already at its maximum of 20 (#972) |
| 102 | `InvalidAnnouncement` | Announcement hash is zero or expiry is not in the future (#973) |

---

## Project Structure

```
hamplard-contract/
├── Cargo.toml                         ← Rust workspace config
├── Cargo.lock
├── .gitignore
├── README.md
└── contracts/
    └── hamplard/
        ├── Cargo.toml                 ← Contract package config
        ├── Makefile                   ← Build / deploy shortcuts
        └── src/
            ├── lib.rs                 ← Full contract logic
            ├── events.rs               ← Event topic catalogue list (#913)
            └── test.rs                ← unit and integration tests
```

---

## Prerequisites

```bash
# 1. Install rustup (if not already installed)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# 2. The correct Rust toolchain and wasm32v1-none target are declared in
#    rust-toolchain.toml at the repo root. rustup picks them up automatically
#    on the first cargo command — no manual rustup target add needed.
#
#    Pinned toolchain: 1.96.0  (builds the locked soroban-sdk =22.0.11 dependency tree)
#    Target:           wasm32v1-none

# 3. Stellar CLI
cargo install --locked stellar-cli --features opt

# 4. Testnet account
stellar keys generate --global my-account --network testnet
stellar keys fund my-account --network testnet
```

> **Toolchain pinning** — `rust-toolchain.toml` pins Rust to `1.88.0` and
> `soroban-sdk` is pinned to `=22.0.11` in `Cargo.toml`. Together with
> `Cargo.lock` this guarantees identical builds across machines and CI.
> When upgrading the SDK, update both files together.

---

## Setup & Installation

```bash
git clone https://github.com/Hamplard-Hub/Hamplard--contracts.git
cd Hamplard--contracts
cargo check
```

---

## Running Tests

Tests are run from the workspace root against the `hamplard` package using the
pinned toolchain declared in `rust-toolchain.toml`:

```bash
cargo test -p hamplard --no-fail-fast
cargo test -p hamplard --no-fail-fast -- --nocapture   # with output
cargo test -p hamplard --no-fail-fast test_full_lifecycle   # single test
```

Equivalently, from `contracts/hamplard`, run `make test`.

Expected: the full suite passes. `cargo test` prints one `ok` line per test
and a final `test result: ok.` summary (300+ tests).

---

## Dependency Checks

`deny.toml` at the repo root configures [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny),
which checks dependencies for security advisories, yanked crates, disallowed
licenses, duplicate versions and unknown sources. CI runs the same target on
every pull request, on pushes to `main`, and weekly.

```bash
# +stable because building cargo-deny needs a newer Rust than this repo pins
cargo +stable install --locked cargo-deny@0.22.3
make -C contracts/hamplard deny
```

If it reports something, update the crate with `cargo update -p <crate>`. Only
when no compatible fix exists, add an entry with a `reason` to `deny.toml`.

---

## Building

The Makefile lives in `contracts/hamplard`:

```bash
cd contracts/hamplard
make build      # → target/wasm32v1-none/release/hamplard.wasm
make optimize   # → target/wasm32v1-none/release/hamplard.optimized.wasm
```

---

## Deploying to Testnet

```bash
cd contracts/hamplard
export STELLAR_ACCOUNT=my-account # Must resolve to ADMIN_ADDRESS; it signs __constructor
export ADMIN_ADDRESS=<ADMIN_ADDRESS>
export SECONDARY_ADMIN_ADDRESS=<SECONDARY_ADMIN_ADDRESS>
export TREASURY_ADDRESS=<TREASURY_ADDRESS>
export DEFAULT_FEE_PCT=20
export MAX_COURSES_PER_INSTRUCTOR=10
export REFUND_WINDOW_LEDGERS=17280
export REVOCATION_CHALLENGE_PERIOD=17280
make -C contracts/hamplard deploy-testnet
# Deploys and initializes the contract atomically, then prints the contract ID and configuration
```

### Deploy and initialize manually with `stellar contract deploy`

Run the following from `contracts/hamplard`. `--source` must resolve to the
`ADMIN_ADDRESS`, which authorizes the constructor:

```bash
stellar contract deploy \
  --wasm target/wasm32v1-none/release/hamplard.optimized.wasm \
  --source my-account \
  --network testnet \
  -- \
  --admin <ADMIN_ADDRESS> \
  --secondary_admin <SECONDARY_ADMIN_ADDRESS> \
  --treasury <TREASURY_ADDRESS> \
  --default_fee_pct 20 \
  --max_courses_per_instructor 50 \
  --refund_window_ledgers 17280 \
  --revocation_challenge_period 17280
```

### Register and approve a test course

```bash
# Register a course.
#
# --instructor    Lead instructor's Stellar address. Must sign the transaction
#                 (pass --source for the same keypair). The instructor must not
#                 be frozen and must have room under both the total-course limit
#                 (MaxCoursesPerInstructor, default 50) and the pending-course
#                 limit (MaxPendingCoursesPerInstructor).
#
# --course_id     Unique, case-sensitive identifier. 1–256 bytes of printable
#                 ASCII (0x20–0x7E), excluding backtick and tilde. The ID must
#                 not be in use, and must not have been archived within the last
#                 ~30 days (172 800 ledgers).
#
# --price         Enrollment price in token stroops (7-decimal units). Pass 0
#                 for a free course. Any non-zero value must be in the range
#                 100 000 – 1 000 000 000 000 stroops (0.01 – 100 000 USDC).
#                 500 000 000 = 50 USDC.
#
# --token         Approved Stellar Asset Contract address for payments. The
#                 token must appear on the contract's whitelist and must have
#                 been admitted with 7-decimal precision.
#
# --platform_fee_pct  Whole-percent fee override (0–100). Pass 0 to follow the
#                 live per-token FeeConfig (or the global DefaultFee). A
#                 non-zero value must be ≥ the current live rate for the token
#                 (rounded up from basis points) and acts as a floor at
#                 enrollment.
#
# --max_capacity  Maximum number of lifetime enrollments, or null for
#                 unlimited. Must be ≥ 1 when provided; 0 is rejected.
#
# --content_hash  32-byte (64 hex chars) SHA-256 hash of the off-chain course
#                 content. Must not be all-zero bytes. Update with
#                 update_content_hash after any material content change.
#
# --categories    JSON array of classification tags. At most 10 tags, each
#                 up to 64 bytes. An empty array [] is valid.
#
# On success the contract emits:
#   event topics: ("course_registered", "COURSE-TAILORING-001")
#   event data:   (course_id, instructor, price, token, fee_pct, ledger)

stellar contract invoke \
  --id <CONTRACT_ID> \
  --source instructor-account \
  --network testnet \
  -- register_course \
  --instructor <INSTRUCTOR_ADDRESS> \
  --course_id "COURSE-TAILORING-001" \
  --price 500000000 \
  --token <USDC_SAC_ADDRESS> \
  --platform_fee_pct 0 \
  --max_capacity 100 \
  --content_hash <32_BYTE_HEX> \
  --categories '["tailoring"]'

# Approve the course (moves it from Pending → Active).
stellar contract invoke \
  --id <CONTRACT_ID> \
  --source my-account \
  --network testnet \
  -- approve_course \
  --caller <ADMIN_ADDRESS> \
  --course_id "COURSE-TAILORING-001"
```

> **USDC SAC on Testnet:** `CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA`

---

## Security Considerations

- **Authorization**: Every write function calls `require_auth()` on the relevant party. Instructors cannot approve their own courses. Students cannot issue their own certificates. Only admins can revoke certificates.
- **Dual-admin model**: The contract is initialised with two distinct admin addresses — `admin` and `secondary_admin` — so there is no single-address point of failure. Sensitive operations require **both** admin signatures (`require_multi_admin`): `archive_course`, `withdraw_tokens`, `update_treasury`, `transfer_admin`, `set_admin_expiry`, and the contract upgrade functions (`propose_upgrade`, `cancel_upgrade`, `upgrade_contract`, `set_upgrade_timelock`). Routine operations (approving courses, issuing certificates, fee configuration) need only one admin.
- **Two-step admin transfer with cooldown**: `transfer_admin(admin1, admin2, new_admin, new_secondary_admin)` only *proposes* the new pair; the new admins must call `accept_admin` to complete the rotation. A minimum cooldown between consecutive transfers prevents rapid re-rotation during incident response. `__constructor` also enforces that admin, secondary admin, and treasury are all distinct addresses.
- **Admin expiry**: `set_admin_expiry(admin1, admin2, expires_at)` accepts expiry values 17,280–1,000,000 ledgers ahead. After expiry, the existing pair may still recover by proposing a two-step admin transfer; accepting the new pair clears the old expiry.
- **Upgrade time-lock**: `set_upgrade_timelock` accepts delays of 17,280–1,000,000 ledgers, preserving a minimum review window while bounding accidental misconfiguration.
- **Scoped approvers**: Admins can delegate course moderation via `add_approver` / `remove_approver`. Approvers may approve and reject courses, but have no access to treasury, fee, or admin-transfer functions — and unlike the admin role, approver authority does not expire.
- **Instructor freezes**: `freeze_instructor` blocks an instructor and automatically pauses all of their Active courses; `unfreeze_instructor` reverses it. Frozen instructors cannot operate while the platform keeps student funds safe.
- **Student blocklist**: `block_student` bans an address from enrolling in any course or self-approving a refund; `unblock_student` lifts the ban.
- **Emergency withdrawal accounting**: `withdraw_tokens` can sweep only token balance above tracked instructor earnings, open arbitration fees, and refund reserves. A blocked sweep returns `InsufficientWithdrawalSurplus` (79), and `get_liability_breakdown(token)` reports each blocking component separately (#919).
- **No double enrollment**: The contract checks for an existing enrollment record before processing payment. A student cannot be charged twice for the same course.
- **Price protection**: `enroll()`, `batch_enroll()` and `re_enroll()` require a `max_price` and revert if the amount to be charged exceeds it.
- **Atomic payment split**: Both the platform and instructor transfers happen in the same transaction. There is no intermediate escrow that could be exploited.
- **Certificate immutability**: Revoked certificates are flagged — not deleted. This preserves the audit trail and prevents a revocation from being hidden. An unchallenged revocation becomes permanent after the challenge period; a challenged revocation stays disputed until an admin resolves it.
- **Fee validation**: Platform fee percentage is validated to be ≤ 100 at both `__constructor` and `register_course` time.
- **Event schema stability**: Event topics and data layouts are part of the public interface. Off-chain indexers must be updated in lockstep with any contract change to the events table above.

---

## Roadmap

- [x] Course registry with approval and rejection workflow
- [x] Enrollment payment with platform fee + instructor earnings credit
- [x] Instructor earnings withdrawal tracking
- [x] Batch enrollment and re-enrollment
- [x] On-chain certificate issuance, revocation, and challenge window
- [x] Course pause/unpause and permanent archive
- [x] Refund requests with admin approval
- [x] Waitlists, prerequisites, capacity limits, and enrollment windows
- [x] Arbitration fee configuration and per-token fee reserves
- [x] Two-admin governance, approvers, admin expiry, blocklist, and instructor freeze
- [x] Time-locked contract upgrade mechanism
- [x] 313 unit tests
- [x] Discount codes for courses
- [ ] Subscription enrollment model (monthly access)
- [ ] Co-instructor revenue shares and payouts
- [ ] Mainnet deployment

---

## Contributing

Before opening a pull request, read [CONTRIBUTING.md](CONTRIBUTING.md) for the
toolchain setup, required `fmt` / `clippy` / `test` checks, snapshot rules, and
storage-key and error-code stability requirements. All PRs should use the
[pull request template](.github/PULL_REQUEST_TEMPLATE.md) checklist and link the
issue they resolve.

---

## License

MIT

> **Note:** The events table above is the source of truth for off-chain indexers. When adding or changing an event in `contracts/hamplard/src/lib.rs`, update this table in the same PR.


### Instructor fee holidays

An administrator can call `set_instructor_fee_holiday(admin, instructor,
Some(until_ledger))` to waive all enrollment platform fees for that instructor
until the specified ledger. The deadline must be in the future and is exclusive:
normal fees resume automatically when the ledger sequence reaches it. Setting
`None` cancels the promotion immediately; setting a new future deadline replaces
it. `get_instructor_fee_holiday(instructor)` returns only an active deadline.

During the promotion, enrollment and re-enrollment allocate the full course price
to instructor earnings (including the existing co-instructor allocation rules).
The waiver overrides base fees, risk surcharges, and course fee floors, without
modifying their configuration. `quote_enrollment` includes this waiver; the
non-course-scoped `get_effective_fee_for_payment` cannot identify an instructor
and continues to return the configured generic fee.

Every set, replacement, or cancellation emits topics
`(fee_holiday_set, instructor)` with data `(admin, Option<until_ledger>)`.
Expiry requires no transaction and emits no additional event.

### Content commitment history

Course content updates retain an indexed history of commitments. `get_content_history_count(course_id)` returns the revision count; `get_content_history(course_id, offset, limit)` reads revisions in ascending order with a zero-based offset and a maximum of 50 entries per call. Each revision contains its content hash, monotonically increasing content version, and the ledger where it was recorded. Content versions are independent of the existing course metadata version. Registration and each successful content update append a revision, including updates that repeat the same hash.

Enrollment, batch enrollment, and re-enrollment capture the current content version. Completion captures the then-current version separately. Pass an attempt's `Enrollment.enrollment_ref` to `get_enrollment_content_versions` to retrieve both receipts; re-enrollment does not overwrite the previous attempt's receipt. Existing `Course` and `Enrollment` storage layouts are unchanged.

For courses created before this feature, the first enrollment, completion, or content update records the existing hash at the observation ledger. Earlier history and enrollment versions cannot be reconstructed: old attempts report an unknown (`None`) enrolled version, and a missing receipt returns `None`. History entries and receipts use persistent storage with the contract's normal TTL renewal policy; submit getter calls on-chain to renew their TTLs, and restore archived entries when needed. Simulation-only reads do not persist TTL renewal.

## Treasury split for deferred fee sweeps

`update_treasury_split(admin1, admin2, recipients)` schedules 1–10 distinct
`TreasuryShare { address, share_bps }` recipients. Each share must be positive,
and their total must equal 10000. Admin addresses and the contract itself are
invalid recipients. Both admins authorize the change, which shares the existing
17,280-ledger treasury timelock and single pending proposal slot. Use
`cancel_treasury_update` to cancel either kind of proposal; pending proposals
cannot be replaced silently.

`get_treasury_split()` returns effective recipients; `get_pending_treasury_split()`
returns an optional proposal, whose activation ledger is available from
`get_pending_treasury()`. Legacy deployments default to the existing treasury at
10000 bps. Single-address updates reset the split on activation. No existing
`TreasuryUpdate` fields or legacy entrypoint signatures change; the split lists
are instance sidecars. The first recipient remains the primary treasury for
legacy address getters and payments outside `sweep_platform_fees`.

Sweeps distribute the accrued platform-fee amount, rounding every recipient
except the last down to whole stroops. The final recipient receives the exact
remaining amount, so no dust is lost or stranded. Quotient/remainder arithmetic
avoids overflowing when scaling large balances. Zero payouts skip token calls.
All transfers, activation and accumulator reset occur in one transaction; a
failed transfer rolls everything back.

`treasury_split_proposed` records `(optional_recipients, effective_ledger)`.
`treasury_share_paid` has token as its second topic and `(recipient, amount)` data.
The existing `platform_fees_swept` remains an aggregate event: its treasury field
identifies the primary, and its amount is the total distributed across recipients.

### Batch certificate issuance

`batch_issue_certificates(admin, course_id, course_title, requests)` issues certificates for one course in a single atomic invocation. Each `CertificateRequest` supplies `student`, unique `certificate_id`, `enrollment_reference`, optional `expires_at_ledger`, and optional `instructor_attestation`. The returned IDs follow request order. As with `issue_certificate`, the issuer must be an authorized, unexpired admin; being the instructor alone does not grant issuance authority. Attestations have the same opaque, unverified semantics as single issuance.

Batches must contain 1 through `MAX_BATCH_SIZE` (50) requests. Duplicate students or certificate IDs return `InvalidCertificateInput`. Each request runs the existing issuance rules, including completion, blocked/refunded students, archived courses, certificate uniqueness, revoked-certificate replacement, and the live-certificate cap. A failure in any item rolls back **all** batch storage changes and issuance events. A successful batch emits the existing `certificate_issued` event for every item and updates the existing course/student indexes and counters.

Run the resource benchmark after the contract builds:

```sh
cargo test -p hamplard benchmark_batch_issue_certificates -- --ignored --nocapture
```

The benchmark measures CPU instructions and memory for batches of 1, 10, and 50 completed students, excluding fixture setup. It uses an unlimited measurement budget and does not claim that every maximum-size batch fits production transaction limits. Simulate the actual batch and split it into smaller transactions when necessary. No benchmark numbers are available for this change because the current upstream source has unrelated unclosed delimiters; resolve those build errors before running the benchmark and regression tests.

### Verified instructor badge

The primary admin calls `verify_instructor(instructor, level)` and must authorize
the invocation; expired admin roles are rejected. `0` means unverified/revoked;
nonzero `u32` values are admin-defined verification levels, not contract roles or
permissions. The admin may verify an instructor before their first course.
Calling with `0` revokes the badge without changing reputation counters.

`get_instructor_stats(instructor)` now returns `InstructorStatsView`, retaining
`total_students`, `total_completions`, and `total_certificates` and adding
`verification_level`. Missing badge data defaults to zero. Badge storage is a
separate persistent entry; deployed `InstructorStats` records and existing key
enums keep their encodings. Normal counter updates do not overwrite badges.

Changes emit topics `(instructor_verified, instructor)` with data
`(previous_level, level)`, including revocation to zero. The `course_registered`
event retains its topics and appends the level at registration to its data tuple:
`(course_id, instructor, price, token, fee_pct, ledger_sequence, verification_level)`.
This is a historical snapshot; consult current stats for later revocations.

**Client migration:** regenerate contract bindings for the new stats response and
update indexers from six to seven course-registration tuple fields. Stored course
and reputation records need no migration. Badge entries use the existing
persistent TTL policy; absent/archived badge data is not a verified status.

## Optional co-instructor permissions

Revenue sharing does not grant course-management access. After an invited
co-instructor accepts, the lead instructor can call
`set_co_permissions(caller, course_id, co_instructor, permissions)` with a bitmask:

| Bit | Operation |
| --- | --- |
| 1 | `update_content_hash` |
| 2 | `mark_completed` |
| 4 | `issue_certificate` |

Combine bits with OR (7 grants all); zero revokes all. Unknown bits and pending
invitations are rejected. Only the lead may manage grants, including after
enrollment; frozen leads and archived courses cannot change grants. Delegated
operations require the co-instructor's signature and reject a frozen caller or
frozen lead. Existing admin access/expiry checks and lead content access remain.
Completion still needs student consent when no evidence hash is supplied, and
all enrollment, certificate and course-state checks continue to apply.

`get_co_permissions(course_id, co_instructor)` returns the effective bitmask,
defaulting to zero for legacy courses or nonmembers. Grants are persistent
`DataKey2::CoPermissions(course_id, address)` entries, refreshed on reads/writes;
no fields are added to existing course or revenue-share records. Replacing the
co-instructor list clears grants, so reinvitation cannot revive old permissions.
Expired/absent grant entries deny access until the lead grants again.
`co_permissions_updated` has topics `(symbol, course_id)` and data
`(co_instructor, permissions)`.


### Completion fee rebates

`set_completion_rebate(admin, threshold_bps, rebate_bps)` configures both values
in basis points (0 through 10,000). The default is disabled (`rebate_bps = 0`).
At `sweep_platform_fees`, an instructor qualifies only when their current
`InstructorStats.total_completions / total_students` strictly exceeds the
threshold. Zero students never qualify. The comparison uses the exact ratio,
not a rounded percentage, and clamps inconsistent completion counts to students.

Each payment attributes only its platform-fee portion to its lead instructor.
The sweep pays the configured fraction of those unswept fees directly to the
eligible instructor, rounded down to token units, then sends the remainder to
treasury. Ordinary instructor earnings and co-instructor shares are unchanged.
Enrollment and re-enrollment both retain platform fees until sweep; historical
fees without attribution go entirely to treasury. Fee holidays producing zero
fees therefore produce no rebate base. Configuration and statistics are sampled
at sweep time; this is not a retroactive claim against already swept fees.

Each sweep processes at most 32 instructor fee buckets from a persistent queue.
Repeat sweeps while `get_platform_fees_accumulated(token)` remains nonzero.
Processed attribution is removed atomically with payment; remaining fees and
queue entries are retained, so later sweeps cannot lose or repay a rebate.
Insufficient available platform funds abort the sweep without spending instructor earnings, refund reserves, or
arbitration balances. A failed recipient transfer reverts the entire sweep.
Per-instructor buckets and queue entries are separate persistent records;
accrual and each sweep access bounded numbers of records. Restore archived
pending records using the standard Soroban restoration flow before sweeping.

## Certificate revocation catalogue

`revoke_with_reason(admin, certificate_id, reason, note_hash)` accepts
`RevocationReason::{Plagiarism, Error, Fraud, Other}` and an optional 32-byte
commitment to an off-chain note. It uses the same admin authentication, duplicate
revocation guard, challenge period and counters as the legacy free-text entrypoint.
The legacy `revoke_certificate` and bulk path remain callable: exact strings
`PLAGIARISM`, `ISSUED_IN_ERROR`, and `FRAUD` map to their catalogue values;
all other text maps to `Other`, with no note hash. Original free text remains in
the certificate. Typed `Error` uses `ISSUED_IN_ERROR` for legacy compatibility.

**Response ABI change:** `get_certificate_status` now returns
`CertificateStatusView { status: CertificateStatus, revocation: Option<RevocationDetails> }`.
Clients must regenerate bindings or use `get_certificate_state` for the previous
enum-only response. Verification and challenge-state semantics are unchanged.
Revocation metadata is returned even during the pending challenge window; callers
must use `status` for the effective verification decision. Unknown/unrevoked
certificates have no revocation metadata. An overturned challenge clears it.

`RevocationDetails { reason, note_hash }` lives in a separate persistent
`DataKey2::CertificateRevocationDetails(certificate_id)` entry, leaving existing
stored Certificate fields unchanged. Writes and status reads refresh its TTL.
Historical entries without a sidecar map their stored text to the catalogue;
missing/archived sidecars cannot recover a note hash and return `None` for it.
The new `revocation_reason` event has certificate ID as its second topic and
`(reason, note_hash)` as data. Existing revocation event payloads remain unchanged.
