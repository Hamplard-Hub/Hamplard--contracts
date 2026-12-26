# Hamplard Contract — Public API Specification

This file is the **canonical record of the contract's public interface**.
It is generated from `contracts/hamplard/src/lib.rs` and committed alongside
every change that alters the public API.

> **CI enforces this file.**  
> The `spec-drift` workflow compares a freshly extracted spec against this file
> on every pull request. Any change to a function name, parameter type, or
> return type that is not reflected here — with an accompanying CHANGELOG entry
> — will block merging.  
> See `.github/workflows/spec-drift.yml` for the check script.

---

## Version

Contract package version: `0.1.0`  
Source: `contracts/hamplard/src/lib.rs`  
Spec last updated: see `git log -1 CONTRACT_SPEC.md`

---

## Public Functions

### Initialization

```
pub fn version(env: Env) -> String
pub fn __constructor(env: Env, admin: Address, secondary_admin: Address, treasury: Address, default_fee_pct: u32, max_courses_per_instructor: u32, refund_window_ledgers: u32, revocation_challenge_period: u32)
pub fn init(env: Env, admin: Address, secondary_admin: Address, treasury: Address, default_fee_pct: u32, max_courses_per_instructor: u32, refund_window_ledgers: u32, revocation_challenge_period: u32)
```

### Admin & Governance

```
pub fn set_moderator(env: Env, admin: Address, moderator: Address)
pub fn revoke_moderator(env: Env, admin: Address)
pub fn get_moderator(env: Env) -> Option<Address>
pub fn transfer_admin(env: Env, admin1: Address, admin2: Address, new_admin: Address, new_secondary_admin: Address)
pub fn accept_admin(env: Env, new_admin: Address, new_secondary_admin: Address)
pub fn get_admin(env: Env) -> Address
pub fn get_secondary_admin(env: Env) -> Address
pub fn get_pending_admin(env: Env) -> Option<Address>
pub fn get_pending_secondary_admin(env: Env) -> Option<Address>
pub fn set_admin_expiry(env: Env, admin1: Address, admin2: Address, expires_at: Option<u32>)
pub fn get_admin_expiry(env: Env) -> Option<u32>
pub fn pause_platform(env: Env, admin: Address)
pub fn unpause_platform(env: Env, admin: Address)
pub fn is_platform_paused(env: Env) -> bool
pub fn withdraw_tokens(env: Env, admin1: Address, admin2: Address, token: Address, amount: i128, destination: Address)
pub fn add_approver(env: Env, admin: Address, approver: Address)
pub fn remove_approver(env: Env, admin: Address, approver: Address)
pub fn is_approver_address(env: Env, address: Address) -> bool
```

### Configuration

```
pub fn update_default_fee(env: Env, admin: Address, new_fee_pct: u32)
pub fn get_platform_fee(env: Env, admin: Address) -> u32
pub fn update_max_courses_limit(env: Env, admin: Address, new_max: u32)
pub fn get_max_courses_limit(env: Env) -> u32
pub fn update_max_pending_limit(env: Env, admin: Address, new_max: u32)
pub fn get_max_pending_limit(env: Env) -> u32
pub fn update_min_review_delay(env: Env, admin: Address, delay: u32)
pub fn get_min_review_delay(env: Env) -> u32
pub fn update_min_completion_ledgers(env: Env, admin: Address, ledgers: u32)
pub fn get_min_completion_ledgers(env: Env) -> u32
pub fn update_refund_window(env: Env, admin: Address, window: u32)
pub fn get_refund_window(env: Env) -> u32
pub fn set_refund_processing_deadline(env: Env, admin: Address, ledgers: u32)
pub fn get_refund_processing_deadline(env: Env) -> u32
pub fn set_revocation_challenge_period(env: Env, admin: Address, period: u32)
pub fn get_revocation_challenge_period(env: Env) -> u32
pub fn set_platform_enrollment_cap(env: Env, admin: Address, cap: Option<u32>)
pub fn get_platform_enrollment_cap(env: Env) -> Option<u32>
pub fn set_high_value_course_threshold(env: Env, admin: Address, threshold: i128)
pub fn get_high_value_course_threshold(env: Env) -> Option<i128>
```

### Token Management

```
pub fn add_approved_token(env: Env, admin: Address, token: Address)
pub fn remove_approved_token(env: Env, admin: Address, token: Address)
pub fn is_token_approved(env: Env, token: Address) -> bool
pub fn get_approved_tokens(env: Env, admin: Address) -> Vec<Address>
pub fn set_token_btc_eth(env: Env, admin: Address, token: Address, is_btc_eth: bool)
pub fn is_btc_eth_token(env: Env, token: Address) -> bool
```

### Fee Configuration

```
pub fn set_fee_config(env: Env, admin: Address, token: Address, fee_bps: u32)
pub fn remove_fee_config(env: Env, admin: Address, token: Address)
pub fn get_fee_config(env: Env, token: Address) -> FeeConfig
pub fn set_risk_config_enabled(env: Env, admin: Address, enabled: bool)
pub fn is_risk_config_enabled(env: Env) -> bool
pub fn set_risk_fee_config(env: Env, admin: Address, large_payment_surcharge_bps: u32, large_payment_threshold: i128, new_customer_surcharge_bps: u32, btc_eth_surcharge_bps: u32)
pub fn get_risk_fee_config(env: Env) -> RiskFeeConfig
pub fn calculate_risk_score(env: Env, student: Address, token: Address, payment_amount: i128) -> RiskScore
pub fn get_effective_fee_for_payment(env: Env, student: Address, token: Address, payment_amount: i128) -> RiskFeeApplied
pub fn preview_payment_fee(env: Env, student: Address, token: Address, payment_amount: i128) -> RiskFeeApplied
pub fn do_complete_payment(env: Env, student: Address, token: Address, payment_amount: i128) -> RiskFeeApplied
```

### Treasury

```
pub fn update_treasury(env: Env, admin1: Address, admin2: Address, new_treasury: Address)
pub fn cancel_treasury_update(env: Env, admin1: Address, admin2: Address)
pub fn get_treasury(env: Env) -> Address
pub fn get_pending_treasury(env: Env) -> Option<TreasuryUpdate>
pub fn finalize_treasury_update(env: Env) -> Address
```

### Course Management

```
pub fn register_course(env: Env, instructor: Address, course_id: String, price: i128, token: Address, platform_fee_pct: u32, max_capacity: Option<u32>, content_hash: BytesN<32>, categories: Vec<String>) -> String
pub fn approve_course(env: Env, caller: Address, course_id: String)
pub fn reject_course(env: Env, caller: Address, course_id: String, reason: String)
pub fn resubmit_course(env: Env, instructor: Address, course_id: String)
pub fn pause_course(env: Env, caller: Address, course_id: String)
pub fn unpause_course(env: Env, caller: Address, course_id: String)
pub fn archive_course(env: Env, admin1: Address, admin2: Address, course_id: String, students_to_refund: Option<Vec<Address>>)
pub fn transfer_course(env: Env, instructor: Address, admin: Address, course_id: String, new_instructor: Address)
pub fn update_course(env: Env, caller: Address, course_id: String, new_price: Option<i128>, new_max_capacity: Option<Option<u32>>, new_capacity_mode: Option<CapacityMode>) -> u32
pub fn clear_course_max_capacity(env: Env, caller: Address, course_id: String)
pub fn set_enrollment_start_ledger(env: Env, caller: Address, course_id: String, enrollment_start_ledger: Option<u32>)
pub fn set_enrollment_expiry(env: Env, caller: Address, course_id: String, expiry_ledgers: Option<u32>)
pub fn set_course_expiry(env: Env, caller: Address, course_id: String, expires_at_ledger: Option<u32>)
pub fn set_prerequisite_courses(env: Env, caller: Address, course_id: String, prerequisite_course_ids: Vec<String>)
pub fn update_content_hash(env: Env, caller: Address, course_id: String, content_hash: BytesN<32>)
pub fn set_max_certificates(env: Env, caller: Address, course_id: String, max_certs: Option<u32>)
pub fn set_co_instructors(env: Env, caller: Address, course_id: String, co_instructor_addresses: Vec<Address>, co_instructor_shares_bps: Vec<u32>)
pub fn accept_co_instructor(env: Env, co_instructor: Address, course_id: String)
pub fn get_course(env: Env, course_id: String) -> Option<Course>
pub fn get_course_terms(env: Env, course_id: String, version: u32) -> Option<CourseTerms>
pub fn list_courses(env: Env, offset: u32, limit: u32) -> Vec<String>
pub fn list_courses_by_status(env: Env, status: CourseStatus, offset: u32, limit: u32) -> Vec<String>
```

### Enrollment

```
pub fn enroll(env: Env, student: Address, course_id: String, max_price: i128) -> bool
pub fn batch_enroll(env: Env, student: Address, course_ids: Vec<String>, max_price: i128) -> i128
pub fn re_enroll(env: Env, student: Address, course_id: String, max_price: i128) -> bool
pub fn expire_enrollment(env: Env, student: Address, course_id: String)
pub fn quote_enrollment(env: Env, course_id: String, student: Address) -> (i128, i128, i128)
pub fn is_enrolled(env: Env, student: Address, course_id: String) -> bool
pub fn get_enrollment_status(env: Env, student: Address, course_id: String) -> EnrollmentStatus
pub fn has_completed(env: Env, student: Address, course_id: String) -> Option<bool>
pub fn get_enrollment(env: Env, caller: Address, student: Address, course_id: String) -> Option<Enrollment>
pub fn get_enrollment_history(env: Env, caller: Address, student: Address, course_id: String) -> Vec<Enrollment>
pub fn get_student_enrollment_count(env: Env, student: Address) -> u32
pub fn get_total_active_enrollments(env: Env) -> u32
pub fn mark_completed(env: Env, admin: Address, student: Address, course_id: String, evidence_hash: Option<BytesN<32>>)
pub fn join_waitlist(env: Env, student: Address, course_id: String)
pub fn leave_waitlist(env: Env, student: Address, course_id: String)
pub fn get_waitlist(env: Env, course_id: String) -> Option<Vec<Address>>
```

### Refunds

```
pub fn request_refund(env: Env, student: Address, course_id: String)
pub fn cancel_refund_request(env: Env, student: Address, course_id: String)
pub fn process_refund(env: Env, admin: Address, student: Address, course_id: String, approved: bool, refund_amount: Option<i128>)
pub fn claim_refund(env: Env, student: Address, course_id: String)
pub fn fund_refund_reserve(env: Env, funder: Address, token: Address, amount: i128)
pub fn get_refund_reserve(env: Env, token: Address) -> i128
pub fn get_refund_request(env: Env, student: Address, course_id: String) -> Option<RefundRequest>
```

### Earnings & Financials

```
pub fn withdraw_earnings(env: Env, instructor: Address, token: Address, amount: i128, destination: Option<Address>)
pub fn withdraw_all_earnings(env: Env, instructor: Address, token: Address, destination: Option<Address>)
pub fn get_instructor_earnings(env: Env, instructor: Address, token: Address) -> i128
pub fn get_instructor_earning_tokens(env: Env, instructor: Address) -> Vec<Address>
pub fn get_instructor_lifetime_earnings(env: Env, instructor: Address, token: Address) -> i128
pub fn get_total_liabilities(env: Env, token: Address) -> i128
pub fn get_owed_balance(env: Env, token: Address) -> i128
pub fn get_outstanding_earnings(env: Env, token: Address) -> i128
pub fn get_total_arbitration_fees(env: Env, token: Address) -> i128
pub fn get_platform_fees_collected(env: Env, token: Address) -> i128
pub fn get_surplus_balance(env: Env, token: Address) -> i128
pub fn get_platform_fees_accumulated(env: Env, token: Address) -> i128
pub fn sweep_platform_fees(env: Env, caller: Address, token: Address)
```

### Certificates

```
pub fn issue_certificate(env: Env, admin: Address, student: Address, course_id: String, certificate_id: String, course_title: String, enrollment_reference: String, expires_at_ledger: Option<u32>, instructor_attestation: Option<BytesN<64>>) -> String
pub fn renew_certificate(env: Env, admin: Address, certificate_id: String, new_expiry: u32)
pub fn revoke_certificate(env: Env, admin: Address, certificate_id: String, reason: String)
pub fn bulk_revoke_course_certificates(env: Env, admin: Address, course_id: String, offset: u32, limit: u32) -> (u32, u32)
pub fn challenge_revocation(env: Env, student: Address, certificate_id: String)
pub fn resolve_revocation_challenge(env: Env, admin: Address, certificate_id: String, uphold_revocation: bool)
pub fn extend_certificate_ttl(env: Env, certificate_id: String)
pub fn get_certificate(env: Env, caller: Address, certificate_id: String) -> Certificate
pub fn get_certificate_status(env: Env, certificate_id: String) -> CertificateStatus
pub fn verify_certificate(env: Env, certificate_id: String) -> bool
pub fn verify_certificate_for(env: Env, certificate_id: String, student: Address) -> bool
pub fn get_course_certificates(env: Env, course_id: String) -> Vec<String>
pub fn get_course_certificates_page(env: Env, course_id: String, offset: u32, limit: u32) -> Vec<String>
pub fn get_course_certificate_count(env: Env, course_id: String) -> u32
pub fn get_certificates_by_student(env: Env, student: Address, offset: u32, limit: u32) -> Vec<String>
```

### Instructor Management

```
pub fn freeze_instructor(env: Env, admin: Address, instructor: Address, reason: String)
pub fn unfreeze_instructor(env: Env, admin: Address, instructor: Address)
pub fn is_instructor_frozen(env: Env, instructor: Address) -> bool
pub fn get_instructor_freeze_reason(env: Env, instructor: Address) -> Option<String>
pub fn get_instructor_course_count(env: Env, instructor: Address) -> u32
pub fn get_courses_by_instructor(env: Env, instructor: Address, offset: u32, limit: u32) -> Vec<String>
pub fn get_instructor_stats(env: Env, instructor: Address) -> InstructorStats
pub fn get_all_instructors(env: Env, admin: Address) -> Vec<Address>
pub fn get_instructor_count(env: Env, admin: Address) -> u32
```

### Student Management

```
pub fn block_student(env: Env, admin: Address, student: Address, reason: String)
pub fn unblock_student(env: Env, admin: Address, student: Address)
pub fn is_student_blocked(env: Env, student: Address) -> bool
pub fn get_student_block_reason(env: Env, student: Address) -> Option<String>
```

### Arbitration

```
pub fn set_arbitration_fee_config(env: Env, admin: Address, token: Address, fee_per_case: i128)
pub fn get_arbitration_fee_config(env: Env, token: Address) -> ArbitrationFeeConfig
pub fn get_arbitration_fees_held(env: Env, token: Address) -> i128
pub fn escalate_to_arbitration(env: Env, caller: Address, course_id: String)
pub fn get_arbitration_case(env: Env, caller: Address, course_id: String) -> Option<ArbitrationCase>
pub fn resolve_arbitration(env: Env, admin: Address, caller: Address, course_id: String, for_student: bool)
```

### Contract Upgrades

```
pub fn propose_upgrade(env: Env, admin1: Address, admin2: Address, new_wasm_hash: BytesN<32>)
pub fn cancel_upgrade(env: Env, admin1: Address, admin2: Address)
pub fn upgrade_contract(env: Env, admin1: Address, admin2: Address)
pub fn set_upgrade_timelock(env: Env, admin1: Address, admin2: Address, ledgers: u32)
pub fn get_upgrade_timelock(env: Env) -> u32
pub fn get_pending_upgrade(env: Env) -> Option<PendingUpgrade>
```

### Migrations (admin only)

```
pub fn migrate_course_storage(env: Env, admin: Address, course_id: String)
pub fn migrate_instructor_counters(env: Env, admin: Address, instructors: Vec<Address>)
```

---

## Deprecated Functions

| Function | Replacement | Reason |
|---|---|---|
| `get_course_certificates(env, course_id)` | `get_course_certificates_page(env, course_id, offset, limit)` | Returns at most `MAX_PAGE_SIZE` (50) entries; use the paged getter for courses with more certificates. |

---

## Notes

- `env: Env` is the implicit Soroban environment parameter and is not passed by callers.
- All `Address` types are Stellar account or contract addresses.
- `i128` amounts are in stroops (7 decimal places for USDC).
- `BytesN<32>` is a fixed 32-byte array (SHA-256 hash).
- `MAX_PAGE_SIZE` = 50 — applies to all paginated getters.
