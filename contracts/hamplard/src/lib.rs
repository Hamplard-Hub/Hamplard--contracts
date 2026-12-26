//! # Hamplard — On-chain course enrollment, payments, and certificates
//!
//! Hamplard is a Soroban contract for course registration, enrollment payments,
//! certificates, and refund processing. Course records and payment state live
//! on-chain; course content and student progress remain off-chain.
//!
//! ## Roles and authorization
//!
//! - **Admins:** administer courses, platform configuration, certificates,
//!   refunds, treasury updates, and upgrades. Operations marked as multi-sig
//!   require both the primary and secondary admins.
//! - **Approvers and moderators:** perform the approval and moderation actions
//!   granted to them; they cannot use admin-only fund or configuration methods.
//! - **Instructors:** register and manage their courses and withdraw their
//!   accumulated earnings.
//! - **Students:** enroll, request or cancel refunds, claim eligible refunds,
//!   and use other student self-service methods.
//! - **Treasury:** receives platform fees and is otherwise a passive recipient.
//!
//! ## Enrollment payments and instructor earnings
//!
//! On enrollment, the contract transfers the course price from the student,
//! retains the platform-fee share for rebate/treasury sweeps, and credits the
//! remaining instructor share to on-chain instructor earnings. Instructor
//! revenue is pull-based: an instructor must call `withdraw_earnings` or
//! `withdraw_all_earnings` to transfer accumulated earnings. Co-instructor
//! shares are recorded and accounted for from that instructor portion.
//!
//! ## Refund lifecycle
//!
//! Refunds have three related paths:
//!
//! 1. `request_refund` lets an eligible student create a pending request
//!    within the configured refund window.
//! 2. `process_refund` lets an admin approve or reject a pending request.
//!    Approval applies the refund; rejection moves the request to `Rejected`
//!    without moving funds.
//! 3. `claim_refund` lets the requesting student approve their own pending
//!    request after its recorded processing deadline has elapsed.
//!
//! `archive_course` is a separate multi-admin operation. When archiving a
//! paused course, admins may provide a list of incomplete enrollments to refund.
//! It can therefore issue refunds without a preceding request, while the
//! request-based paths remain available for ordinary student refunds. Refunds
//! use the enrollment's recorded payment split; the platform portion is funded
//! from the refund reserve and the instructor portion from contract-held
//! instructor earnings. Completed enrollments are not refundable.
//!
//! ## Treasury updates
//!
//! `update_treasury` schedules a new treasury address, which becomes effective
//! after `TREASURY_UPDATE_DELAY_LEDGERS` (17,280 ledgers, approximately one
//! day at five seconds per ledger). `finalize_treasury_update` is
//! permissionless and applies a matured update on-chain.
//!
//! ## Moderator Role
//! - `set_moderator` — sets the moderator address (admin only)
//! - `revoke_moderator` — revokes the configured moderator (admin only)
//! - The moderator may perform day-to-day moderation: `approve_course`,
//!   `reject_course`, `pause_course`, `block_student`, `unblock_student`,
//!   and `mark_completed`.
//! - The moderator may NOT move funds (`withdraw_tokens`, `process_refund`,
//!   `archive_course`) or change configuration (`update_default_fee`,
//!   `set_fee_config`, `add_approved_token`, `transfer_admin`, etc.).
//! ## Contract metadata
//!
//! The deployed contract includes its version and this repository URL in
//! `contractmeta!` metadata so operators can identify the source of a Wasm
//! build.
//!
//! ## Instructor reputation
//!
//! Completions, refunds, lost arbitration disputes, and course ratings are
//! accumulated incrementally per lead instructor. `get_instructor_reputation`
//! is a read-only getter that returns those counters and a deterministic
//! integer score. The formula is documented on
//! [`compute_instructor_reputation_score`].
//!
//! ## Public limitations
//!
//! Course content delivery, course quality, token price risk, and other
//! off-chain concerns are not enforced by this contract.
#![allow(clippy::too_many_arguments)]
#![no_std]
mod content_history;
pub use content_history::{ContentRevision, EnrollmentContentVersions};

mod completion_rebate;

use soroban_sdk::{
    contract, contractimpl, contracttype, token, Address, Bytes, BytesN, Env, Map, String, Symbol,
    Vec,
};

mod storage;
pub use storage::{DataKey, DataKey2, DataKey3};
pub use storage::{DataKey, DataKey2, DataKey3, DataKey4};
/// Stable contract error codes returned by every failure path.
///
/// Codes are part of the public interface: clients and indexers should
/// match on the numeric value, which never changes once assigned.
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    Unauthorized = 2,
    AdminExpired = 3,
    InvalidAdminConfig = 4,
    InvalidFeeConfig = 5,
    InvalidTreasury = 6,
    CourseNotFound = 7,
    InstructorFrozen = 8,
    InstructorState = 9,
    ArchivedCourseImmutable = 10,
    InvalidCourseInput = 11,
    InvalidPrice = 12,
    CourseAlreadyRegistered = 13,
    CourseIdInCooldown = 14,
    InstructorCourseLimitReached = 15,
    GovernanceWindowNotElapsed = 16,
    CourseNotPending = 17,
    HighValueApprovalConflict = 18,
    CounterUnderflow = 19,
    CourseNotActive = 20,
    CourseNotPaused = 21,
    InvalidCourseTransfer = 22,
    CourseMustBePausedToArchive = 23,
    TooManyRefundStudents = 24,
    ArithmeticOverflow = 25,
    InvalidPrerequisite = 26,
    EmptyBatch = 27,
    BatchTooLarge = 28,
    DuplicateCourseInBatch = 29,
    PlatformPaused = 30,
    StudentBlocked = 31,
    EntryRestricted = 32,
    InstructorReferenceInvalid = 33,
    CourseNotAvailable = 34,
    AlreadyEnrolled = 35,
    CircuitBreakerTripped = 36,
    TransferAmountMismatch = 37,
    EnrollmentNotFound = 38,
    EnrollmentStateError = 39,
    InvalidWithdrawal = 40,
    InvalidCertificateInput = 41,
    CertificateAlreadyIssued = 42,
    MaxCertificatesReached = 43,
    /// Legacy catch-all for certificate failures. Prefer the specific
    /// `Certificate*` codes below; retained for backwards compatibility.
    CertificateError = 44,
    /// Legacy catch-all for refund failures. Prefer the specific
    /// `Refund*` codes below; retained for backwards compatibility.
    RefundError = 45,
    ApproverState = 46,
    /// Legacy catch-all for arbitration failures. Prefer the specific
    /// `Arbitration*` codes below; retained for backwards compatibility.
    ArbitrationError = 47,
    /// Legacy catch-all for waitlist failures. Prefer the specific
    /// `Waitlist*` codes below; retained for backwards compatibility.
    WaitlistError = 48,
    /// Legacy catch-all for upgrade failures. Prefer the specific
    /// `Upgrade*` codes below; retained for backwards compatibility.
    UpgradeError = 49,
    /// Persisted contract state is corrupted or uses an unsupported storage layout.
    InconsistentState = 50,
    InvalidMaxCoursesLimit = 51,
    /// set_platform_enrollment_cap() received a cap below the current
    /// TotalActiveEnrollments count. Lowering the cap below the live count
    /// would prevent all new enrollments without expiring existing ones.
    InvalidCapBelowActiveEnrollments = 52,
    /// update_refund_window() or init() received a refund_window_ledgers value
    /// that exceeds MAX_REFUND_WINDOW_LEDGERS.
    InvalidRefundWindow = 53,
    /// An approved token reported a precision other than 7 decimals (#705).
    InvalidTokenDecimals = 54,
    InvalidModeratorAddress = 55,
    TreasuryUpdateNotFound = 56,
    CoInstructorLimitExceeded = 57,
    CoInstructorShareTooLarge = 58,
    CoInstructorSharesExceedTotal = 59,
    InvalidCoInstructorAddress = 60,
    DuplicateCoInstructor = 61,
    CoInstructorInvitationNotFound = 62,
    InsufficientBalance = 63,
    EnrollmentExpiryError = 64,
    InvalidRefundDeadline = 65,
    RefundRequestAlreadyExists = 66,
    RefundWindowClosed = 67,
    RefundWindowExpired = 68,
    RefundRequestNotFound = 69,
    RefundRequestNotPending = 70,
    RefundDeadlineNotElapsed = 71,
    RefundAmountExceedsPaid = 72,
    InvalidRefundReserve = 73,
    NoPlatformFeesToSweep = 74,
    InsufficientRefundReserve = 75,
    InvalidModerationReason = 76,
    TokenNotApproved = 77,
    TreasuryUpdatePending = 78,
    InvalidCheckpoint = 79,
    CheckpointsIncomplete = 80,
    DisputeNotFound = 93,
    DisputeAlreadyExists = 94,
    DisputeNotOpen = 81,
    InvalidDisputeReason = 82,
    InvalidLanguageCode = 83,
    PreviewEnrollmentNotActive = 84,
    PreviewEnrollmentExpired = 85,
    PreviewConfigNotFound = 86,
    CoInstructorInvitationExpired = 95,
    // ---- Specific replacements for legacy catch-all codes ----
    /// Enrollment state failure: enrollment is not in the required state.
    EnrollmentNotCompleted = 96,
    /// Enrollment state failure: enrollment has already been refunded.
    EnrollmentAlreadyRefunded = 97,
    /// Enrollment state failure: enrollment has expired.
    EnrollmentExpired = 98,
    /// Certificate failure: certificate has been revoked.
    CertificateRevoked = 99,
    /// Certificate failure: certificate was not found.
    CertificateNotFound = 100,
    /// Certificate failure: certificate has expired.
    CertificateExpired = 101,
    /// Arbitration failure: arbitration case was not found.
    ArbitrationCaseNotFound = 102,
    /// Arbitration failure: arbitration case is not open.
    ArbitrationCaseNotOpen = 103,
    /// Waitlist failure: course is not at capacity, so waitlist is unavailable.
    WaitlistNotAtCapacity = 87,
    /// Waitlist failure: student is already on the waitlist.
    WaitlistAlreadyJoined = 88,
    /// Waitlist failure: student is not on the waitlist.
    WaitlistEntryNotFound = 89,
    /// Waitlist failure: waitlist has reached its maximum size.
    WaitlistFull = 90,
    /// Upgrade failure: no upgrade proposal is pending.
    UpgradeProposalNotFound = 91,
    /// Upgrade failure: upgrade time-lock has not elapsed.
    UpgradeTimelockNotElapsed = 92,
    InvalidCoupon = 104,
    CouponAlreadyExists = 105,
    CouponNotFound = 106,
    CouponExpired = 107,
    CouponExhausted = 108,
    InvalidReferrer = 109,
    InvalidSubscriptionPlan = 110,
    SubscriptionExpired = 111,
    InvalidCohort = 112,
    OutsideCohortWindow = 113,
    CohortNotEnded = 114,
    TransferNotAllowed = 115,
    InvalidTransferPolicy = 116,
    InvalidBundle = 117,
    BundleNotFound = 118,
    InvalidScholarshipPool = 119,
    ScholarshipPoolNotFound = 120,
    ScholarshipPoolExhausted = 121,
    ScholarshipAlreadyClaimed = 122,
    ScholarshipPoolNotExpired = 123,
    InvalidInstallmentPlan = 124,
    InstallmentsNotEnabled = 125,
    InstallmentNotFound = 126,
    InstallmentOverdue = 127,
    /// `rate_course` received a star value outside 1..=5.
    InvalidRating = 128,
    /// Rating rejected: enrollment is missing or incomplete, or this
    /// student already rated the current enrollment.
    RatingError = 129,
    /// withdraw_tokens() was asked for more than the surplus balance — the
    /// contract-held token balance minus tracked liabilities. The blocking
    /// components (un-withdrawn instructor earnings, arbitration fees held,
    /// refund reserve) are returned by get_liability_breakdown(token) (#919).
    InsufficientWithdrawalSurplus = 130,
    /// rate_course() received a star rating outside 1..=5 (#962).
    /// register_instructor() received an all-zero profile hash.
    InvalidInstructorProfile = 79,
    /// No automated payout configuration exists for the instructor/token pair.
    PayoutConfigNotFound = 93,
    /// Payout threshold must be non-negative.
    InvalidPayoutThreshold = 94,
    /// Payout destination address is invalid.
    InvalidPayoutAddress = 95,
    /// No payout address change is pending for the instructor/token pair.
    PayoutAddressChangeNotFound = 96,
    /// The payout address change delay has not elapsed yet.
    PayoutAddressChangeNotReady = 97,
    /// Verifier address is invalid for this course.
    InvalidVerifierAddress = 98,
    /// Address is already registered as a verifier for this course.
    DuplicateVerifier = 99,
    /// Address is not a verifier for this course.
    VerifierNotFound = 100,
    /// Course verifier list is already at its maximum size.
    VerifierLimitExceeded = 101,
    /// Announcement hash or expiry is invalid.
    InvalidAnnouncement = 102,
    InvalidInstructorProfile = 131,
}

impl From<Error> for soroban_sdk::Error {
    fn from(e: Error) -> Self {
        soroban_sdk::Error::from_contract_error(e as u32)
    }
}
// Embed version and source metadata into the deployed Wasm so operators can
// identify which build is live after an upgrade.
soroban_sdk::contractmeta!(key = "version", val = "0.1.0");
soroban_sdk::contractmeta!(key = "repo", val = "https://github.com/Hamplard-Hub/Hamplard--contracts");

// HamplardError has been merged into the unified Error enum.
// Error::CourseNotActive = 20, Error::TokenNotApproved = 77.
/// Number of ledgers to extend the instance TTL by on user activity.
const INSTANCE_TTL_EXTEND: u32 = 100_000;
/// Threshold below which the instance TTL is extended.
const INSTANCE_TTL_THRESHOLD: u32 = 50_000;

// ============================================================
// FEE & RISK DATA TYPES
// ============================================================

/// Per-token fee configuration — allows the admin to configure different
/// platform fee rates for different approved tokens.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct FeeConfig {
    /// Basis points (0-10000) charged as platform fee for this token.
    /// E.g. 2000 = 20%, 500 = 5%, 0 = free.
    pub fee_bps: u32,
}

/// Revenue threshold and platform fee for an instructor fee tier.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct InstructorFeeTier {
    pub minimum_lifetime_revenue: i128,
    pub fee_bps: u32,
}

/// Configuration for arbitration fee per case.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct ArbitrationFeeConfig {
    /// Minimum fee required to escalate a dispute to arbitration,
    /// denominated in the settlement token's stroops.
    pub fee_per_case: i128,
}

/// Per-token breakdown of the liabilities that block `withdraw_tokens` (#919).
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct LiabilityBreakdown {
    /// Un-withdrawn instructor earnings owed for this token.
    pub instructor_earnings: i128,
    /// Arbitration fees held for open dispute cases in this token.
    pub arbitration_fees_held: i128,
    /// Refund reserve backing the platform-fee share of refunds in this token.
    pub refund_reserve: i128,
    /// Platform-fee share committed to pending refund requests in this token.
    pub committed_refund_reserve: i128,
    /// Un-withdrawn referral earnings owed for this token.
    pub referral_earnings: i128,
    /// Sum of all components above.
    pub total: i128,
}

/// Composite storage key for an arbitration case (caller + course_id).
/// Used as a direct storage key to avoid exceeding DataKey's 50-variant XDR limit.
#[contracttype]
#[derive(Clone, Debug)]
pub struct ArbitrationCaseKey {
    pub caller: Address,
    pub course_id: String,
}

/// The outcome / lifecycle status of an arbitration case.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub enum DisputeStatus {
    /// Awaiting admin resolution.
    Open,
    /// Admin ruled in favour of the student (fee refunded to caller).
    ResolvedForStudent,
    /// Admin ruled in favour of the instructor (fee paid to instructor).
    ResolvedForInstructor,
    /// Closed as stale after the resolution deadline passed; fee refunded to caller.
    ClosedStale,
}

/// A persistent record of an arbitration case created by `escalate_to_arbitration`.
#[contracttype]
#[derive(Clone, Debug)]
pub struct ArbitrationCase {
    /// Globally unique identifier, including the course ID and a contract counter.
    pub case_id: String,
    /// The student / caller who escalated the dispute.
    pub caller: Address,
    /// The course this dispute concerns.
    pub course_id: String,
    /// Instructor of the course at the time the case was opened.
    pub instructor: Address,
    /// Token used for the course (arbitration fee was collected in this token).
    pub token: Address,
    /// Arbitration fee collected at escalation time.
    pub fee_paid: i128,
    /// Ledger sequence when the case was opened.
    pub opened_at_ledger: u32,
    /// Ledger sequence after which an unresolved case is stale and can be closed.
    pub resolution_deadline_ledger: u32,
    /// Current status of the case.
    pub status: DisputeStatus,
}

/// A quality dispute raised by a student about a course.
/// Admins can resolve with an instructor warning or refund.
#[derive(Clone, Debug)]
pub struct Dispute {
    /// Unique dispute ID (e.g., "DISP-123456")
    pub id: String,
    /// Student who raised the dispute
    pub student: Address,
    /// Course being disputed
    pub course_id: String,
    /// Content hash (IPFS or similar) for the reason
    pub reason_hash: BytesN<32>,
    /// Ledger sequence when dispute was opened
    pub opened_at_ledger: u32,
    /// Dispute lifecycle status
    pub status: DisputeStatusQuality,
    /// Resolution details when resolved
    pub resolution: Option<DisputeResolution>,
    /// Instructor who is the subject of the dispute
    pub instructor: Address,
}

/// Lifecycle status of a quality dispute.
#[contracttype]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DisputeStatusQuality {
    /// Awaiting admin resolution
    Open,
    /// Admin has reviewed and taken action
    Resolved,
    /// Dispute closed after resolution
    Closed,
}

/// Resolution outcome for a dispute.
#[derive(Clone, Debug)]
pub enum DisputeResolution {
    /// Admin issued a warning to the instructor
    InstructorWarning,
    /// Admin refunded the student
    StudentRefund,
}

/// Preview enrollment configuration for a course.
/// Allows students to sample content before full enrollment.
#[contracttype]
#[derive(Clone, Debug)]
pub struct PreviewConfig {
    /// Whether preview enrollment is enabled for this course
    pub enabled: bool,
    /// How long preview access is valid (in ledgers)
    pub preview_duration_ledgers: u32,
    /// What percentage of content is accessible in preview (0-10000 bps = 0-100%)
    pub preview_access_bps: u32,
}

/// A preview enrollment record (temporary access before full enrollment).
#[contracttype]
#[derive(Clone)]
pub struct PreviewEnrollment {
    /// The student previewing the course
    pub student: Address,
    /// The course being previewed
    pub course_id: String,
    /// When the preview started
    pub started_at_ledger: u32,
    /// When the preview expires
    pub expires_at_ledger: u32,
}

/// Configuration for risk-based fee surcharges.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct RiskFeeConfig {
    /// Extra basis points added for large payments above `large_payment_threshold`
    pub large_payment_surcharge_bps: u32,
    /// Threshold in stroops above which a payment is considered "large"
    pub large_payment_threshold: i128,
    /// Extra basis points added for new customers (first enrollment)
    pub new_customer_surcharge_bps: u32,
    /// Extra basis points for BTC/ETH currency (higher volatility)
    pub btc_eth_surcharge_bps: u32,
}

/// A computed risk score with the associated surcharge.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct RiskScore {
    /// The computed risk score (0-100, arbitrary scale)
    pub score: u32,
    /// Total surcharge basis points to add to base fee
    pub surcharge_bps: u32,
}

/// Emitted when a risk-adjusted fee is applied to a payment.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct RiskFeeApplied {
    pub payment_amount: i128,
    pub base_fee_bps: u32,
    pub risk_surcharge_bps: u32,
    pub effective_fee_bps: u32,
    pub platform_fee: i128,
}

/// Emitted when an enrollment is rejected due to course status.
/// Includes course_id, student address, course status, and ledger sequence
/// so rejection reasons are auditable off-chain.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct EnrollmentRejected {
    pub course_id: String,
    pub student: Address,
    pub status: CourseStatus,
    pub ledger_sequence: u32,
}

/// Emitted when an enrollment payment fails, along with the scoped reason code.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct EnrollmentFailed {
    pub course_id: String,
    pub student: Address,
    pub reason_code: String,
    pub ledger_sequence: u32,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct InitializedEvent {
    pub admin: Address,
    pub secondary_admin: Address,
    pub treasury: Address,
    pub default_fee_pct: u32,
    pub max_courses_per_instructor: u32,
    pub refund_window_ledgers: u32,
}

// ============================================================
// DATA TYPES
// ============================================================

/// A co-instructor of a course with a revenue share in basis points.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CoInstructor {
    /// Address of the co-instructor.
    pub address: Address,
    /// Revenue share in basis points (0-10000).
    pub share_bps: u32,
}

/// Revenue share assigned to an organisation for a course.
///
/// Organisation shares count toward the same 10 000 bps cap as co-instructor
/// shares, but organisations are not co-instructors and receive no course
/// management permissions. Earnings credited to the organisation address can
/// be withdrawn by that address through the normal earnings withdrawal path.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct OrganizationShare {
    pub address: Address,
    pub share_bps: u32,
}

/// Automated payout configuration for one `(instructor, token)` pair.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PayoutConfig {
    pub instructor: Address,
    pub token: Address,
    pub payout_address: Address,
    pub threshold: i128,
}

/// A time-locked payout address change awaiting activation.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PendingPayoutAddressChange {
    pub new_address: Address,
    pub effective_ledger: u32,
}

/// Summary returned by a paginated `process_payouts` batch.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PayoutBatchResult {
    pub processed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub total_paid: i128,
}

/// A platform-wide announcement published by an admin.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct Announcement {
    pub hash: BytesN<32>,
    pub severity: u32,
    pub expires_at_ledger: u32,
    pub posted_at_ledger: u32,
}

/// A pending co-instructor invitation awaiting acceptance before `expires_at_ledger`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PendingCoInstructorInvitation {
    /// Revenue share in basis points (0-10000).
    pub share_bps: u32,
    /// Ledger sequence after which the invitation can no longer be accepted.
    pub expires_at_ledger: u32,
}

/// The status of a course listing
#[contracttype]
#[derive(Clone, PartialEq, Debug)]
pub enum CourseStatus {
    /// Submitted by instructor — awaiting admin approval
    Pending,
    /// Approved by admin — visible and enrollable
    Active,
    /// Paused by instructor or admin — not enrollable
    Paused,
    /// Permanently removed from the platform
    Archived,
    /// Rejected by admin — not approved for the platform
    Rejected,
}

/// Controls how `max_capacity` is enforced for a course.
///
/// - `Lifetime`   — the default; `max_capacity` caps the all-time total number
///   of enrollments (existing behaviour, including completed and refunded seats).
/// - `Concurrent` — `max_capacity` caps the number of *active* (i.e. enrolled
///   but not yet completed or refunded) seats at any one time.  A seat is freed
///   when `mark_completed()` or a refund path decrements `active_enrollments`,
///   allowing a new student to take that seat.
#[contracttype]
#[derive(Clone, PartialEq, Debug)]
pub enum CapacityMode {
    /// Cap total lifetime enrollments (default).
    Lifetime,
    /// Cap concurrent active seats — seats freed on completion or refund.
    Concurrent,
}

/// Identifies which role or system state paused a course.
#[contracttype]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PausedBy {
    None,
    Instructor,
    Admin,
    Moderator,
    /// Automatically paused while the instructor is frozen.
    InstructorFreeze,
}

/// Price of a course denominated in one approved token.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct TokenPrice {
    pub token: Address,
    pub price: i128,
}

/// A course listing stored on-chain
/// Full content (videos, materials, descriptions) lives off-chain in the backend.
/// The contract stores only what is needed to enforce payments and certificates.
#[contracttype]
#[derive(Clone)]
pub struct Course {
    /// Unique course ID — must match the backend DB record
    pub id: String,
    /// Instructor's Stellar address — receives their revenue share
    pub instructor: Address,
    /// USDC price per enrollment (in stroops, 7 decimal places).
    /// Must be either exactly 0 (free course) or within
    /// `[MIN_COURSE_PRICE_STROOPS, MAX_COURSE_PRICE_STROOPS]`
    /// (0.01 USDC to 100,000 USDC) — enforced at registration to catch
    /// prices accidentally entered in the wrong unit.
    pub price: i128,
    /// A scheduled price replacement. It is applied at or after its ledger.
    pub pending_price: Option<i128>,
    pub pending_price_effective_ledger: Option<u32>,
    /// Platform fee percentage (0-100). Remainder goes to instructor.
    /// e.g. platform_fee_percent = 20 → instructor gets 80%
    pub platform_fee_percent: u32,
    /// USDC token contract address (Stellar Asset Contract)
    pub token: Address,
    /// Total number of non-refunded enrollments (incremented on each enroll
    /// and re-enroll, decremented when an enrollment is refunded). `max_capacity`
    /// is a lifetime cap on this counter, so a refund releases a seat.
    pub total_enrollments: u32,
    /// Total active enrollments (enrolled but not completed)
    pub active_enrollments: u32,
    /// Total USDC earned across all enrollments, net of refunds (in stroops).
    /// Incremented by `course.price` on enrollment and decremented by the
    /// refunded `amount_paid` on every refund path (process_refund, archive_course).
    pub total_earned: i128,
    /// Cumulative USDC refunded to students for this course (in stroops).
    /// Incremented on every refund path: by the actual refunded amount in
    /// `process_refund` (partial refunds count only what was paid back) and by
    /// `platform_amount + instructor_amount` per student in `archive_course`.
    /// Combined with `refund_count` this gives an on-chain refund rate.
    ///
    /// Storage layout: added after earlier deployments. Courses persisted
    /// before this field existed lack the key and must be migrated.
    pub total_refunded: i128,
    /// Number of enrollments refunded for this course (one per refunded
    /// enrollment, via either `process_refund` or `archive_course`).
    /// See `total_refunded` for the storage layout note.
    pub refund_count: u32,
    /// Course status
    pub status: CourseStatus,
    /// Ledger sequence when the course was registered
    pub created_at_ledger: u32,
    pub max_capacity: Option<u32>,
    /// Whether `max_capacity` is enforced as a lifetime total or a concurrent
    /// active-seat cap. Defaults to `CapacityMode::Lifetime` so existing
    /// behaviour is unchanged when `capacity_mode` is not explicitly set.
    pub capacity_mode: CapacityMode,
    /// Optional ledger sequence before which new enrollments are rejected.
    /// Allows instructors/admins to create a grace period after approval before
    /// student intake begins.
    pub enrollment_start_ledger: Option<u32>,
    /// Optional enrollment expiry duration in ledger sequences.
    /// If set, an enrollment is considered inactive (expired) after
    /// `enrolled_at_ledger + enrollment_expiry_ledgers` ledgers.
    /// Expired enrollments cannot be marked completed and `has_completed()`
    /// returns `Some(false)` for them.
    ///
    /// Expiry alone does not remove the enrollment record or free a
    /// `max_capacity` slot: capacity is checked against `total_enrollments`.
    /// A student with an expired enrollment can start a new attempt through
    /// `re_enroll()`, which archives the expired record.
    pub enrollment_expiry_ledgers: Option<u32>,
    /// Minimum ledger sequences that must elapse between a student's
    /// enroll() and mark_completed() for this course. Captured from the
    /// platform's `DefaultMinCompletionLedgers` at registration time and
    /// optionally overridden per course via `set_course_min_completion_ledgers()`.
    pub min_completion_ledgers: u32,
    /// Incremental version counter tracking course metadata updates
    pub version: u32,
    /// Ledger sequence when the course was last updated
    pub last_updated_ledger: u32,
    /// Optional ledger sequence when the course expires (no further enrollments)
    pub expires_at_ledger: Option<u32>,
    /// SHA-256 (or equivalent 32-byte) hash of the off-chain course content
    /// (syllabus, video manifest, etc.) at registration time.
    /// Allows students and auditors to verify that off-chain materials have not
    /// been silently changed after enrollment by comparing against the stored
    /// commitment. Updated only by the instructor or admin via
    /// `update_content_hash()`.
    pub content_hash: BytesN<32>,
    /// Optional maximum number of certificates that can be issued for this course.
    /// When set, the cap applies to *live* certificates: `certificates_issued - certificates_revoked`.
    /// Revoking a certificate therefore frees one slot so it can be reissued to another student.
    pub max_certificates: Option<u32>,
    /// Gross number of certificates ever issued for this course (never decremented).
    pub certificates_issued: u32,
    /// Number of those certificates that have since been revoked (via `revoke_certificate`
    /// or `bulk_revoke_course_certificates`). The live (net-active) count is
    /// `certificates_issued - certificates_revoked`.
    pub certificates_revoked: u32,
    /// Course IDs that must be completed (with an issued, non-revoked
    /// certificate) before a student may enroll in this course. Empty
    /// means no prerequisites. Configured via `set_prerequisite_courses`.
    pub prerequisite_course_ids: Vec<String>,
    /// Ledger sequence when the course was archived. Used to enforce
    /// a cooldown period before the same course ID can be re-registered.
    /// This prevents confusion where a new course inherits the identity
    /// of an archived one, potentially misleading students with historical
    /// enrollment records.
    pub archived_at_ledger: Option<u32>,
    /// Category tags for the course (e.g. "programming", "design") (#165)
    pub categories: Vec<String>,
    /// Co-instructors and their revenue shares in basis points.
    /// Shares are taken from the instructor portion of each enrollment and
    /// must total at most 10 000 bps; any remainder goes to the lead
    /// instructor. Configured via `set_co_instructors()` and locked once the
    /// course has received its first enrollment so the split cannot be
    /// changed retroactively.
    pub co_instructors: Vec<CoInstructor>,
    /// Role that paused the course via `pause_course`, if currently paused.
    pub paused_by: PausedBy,
    /// Number of progress checkpoints configured for this course (`0` = disabled).
    pub total_checkpoints: u32,
    /// Optional ISO 639-1 language code (e.g., "en", "es", "fr")
    pub language: Option<String>,
    /// Additional accepted token prices. The primary `(token, price)` pair
    /// remains the default and is also returned by `get_course_token_prices`.
    pub token_prices: Vec<TokenPrice>,
}

#[contracttype]
pub struct Coupon {
    pub discount_bps: u32,
    pub max_uses: u32,
    pub uses: u32,
    pub expires_at_ledger: u32,
}

/// An enrollment record — one per student per course
#[contracttype]
#[derive(Clone)]
pub struct Enrollment {
    /// The student's Stellar address
    pub student: Address,
    /// The course ID this enrollment belongs to
    pub course_id: String,
    /// Amount paid at enrollment (in stroops)
    pub amount_paid: i128,
    /// Ledger sequence when the student enrolled
    pub enrolled_at_ledger: u32,
    /// Whether the student has completed the course
    pub completed: bool,
    /// Whether a certificate has been issued on-chain
    pub certificate_issued: bool,
    /// The ID of the certificate issued, if any
    pub certificate_id: Option<String>,
    /// Optional fixed-size proof of completion evidence.
    /// Stored as a 32-byte hash to keep on-chain verification compact and deterministic.
    pub evidence_hash: Option<BytesN<32>>,
    /// Whether this enrollment has been refunded
    pub is_refunded: bool,
    /// Course version active at the time of enrollment
    pub course_version: u32,
    /// Hash of the course content at the time of enrollment (#416)
    pub content_hash: BytesN<32>,
    /// Platform's share of `amount_paid`, as actually deducted at
    /// enroll()/re_enroll() time via `deduct_fee()`. Persisted so that a
    /// later refund splits funds in the same proportion that was actually
    /// collected, even if `FeeConfig(token)` or `course.platform_fee_percent`
    /// changes afterward.
    pub platform_amount: i128,
    /// Instructor's share of `amount_paid`, as actually credited to
    /// `InstructorEarnings` at enroll()/re_enroll() time.
    pub instructor_amount: i128,
    /// Unique generated reference ID for this enrollment.
    pub enrollment_ref: String,
    /// Ledger sequence when the enrollment was marked completed, if any (#166)
    pub completed_at_ledger: Option<u32>,
    /// Snapshot of the course's `enrollment_expiry_ledgers` at enrollment time (#340)
    pub enrollment_expiry_ledgers: Option<u32>,
    /// Number of progress checkpoints completed by the student (#971).
    pub checkpoints_completed: u32,
    /// Cohort selected at enrollment time, when the course uses cohorts (#958).
    pub cohort_id: Option<String>,
    /// Optional referrer credited with a share of the platform fee (#956).
    pub referrer: Option<Address>,
    /// Token actually used to pay for this enrollment (#968).
    pub payment_token: Address,
}

/// A bundle of courses sold together at one price.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CourseBundle {
    pub bundle_id: String,
    pub instructor: Address,
    pub course_ids: Vec<String>,
    pub price: i128,
    pub token: Address,
    pub created_at_ledger: u32,
}

/// Instructor-configured installment plan for a course.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct InstallmentPlan {
    pub num_installments: u32,
    pub interval_ledgers: u32,
    pub grace_period_ledgers: u32,
}

/// Per-enrollment installment progress.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct InstallmentState {
    pub total_installments: u32,
    pub installments_paid: u32,
    pub next_due_ledger: u32,
    pub interval_ledgers: u32,
    pub grace_period_ledgers: u32,
    pub total_price: i128,
    pub overdue: bool,
}

/// Sponsor-funded scholarship pool for a course.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct ScholarshipPool {
    pub pool_id: String,
    pub sponsor: Address,
    pub course_id: String,
    pub token: Address,
    pub total_amount: i128,
    pub balance: i128,
    pub seats_total: u32,
    pub seats_remaining: u32,
    pub expires_at_ledger: u32,
    pub allowlist_root: Option<BytesN<32>>,
    pub created_at_ledger: u32,
}

/// Compact snapshot of a course's terms at a specific version (#371).
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CourseTerms {
    /// Course price at this version (in stroops)
    pub price: i128,
    /// Platform fee percentage at this version (0-100)
    pub platform_fee_percent: u32,
    /// Content commitment hash active at this version
    pub content_hash: BytesN<32>,
    /// Optional maximum capacity at this version
    pub max_capacity: Option<u32>,
    /// Capacity enforcement mode at this version
    pub capacity_mode: CapacityMode,
}

/// Per-student data for atomic certificate issuance to one course cohort.
#[contracttype]
#[derive(Clone)]
pub struct CertificateRequest {
    pub student: Address,
    pub certificate_id: String,
    pub enrollment_reference: String,
    pub expires_at_ledger: Option<u32>,
    pub instructor_attestation: Option<BytesN<64>>,
}

/// An on-chain certificate of completion
/// Acts as a lightweight NFT — a verifiable proof of skill attainment.
#[contracttype]
#[derive(Clone)]
pub struct Certificate {
    /// Unique certificate ID
    pub id: String,
    /// The student's Stellar address
    pub student: Address,
    /// The course ID completed
    pub course_id: String,
    /// Short course title stored on-chain for easy verification
    pub course_title: String,
    /// Course version the student completed (snapshot from the enrollment, #416)
    pub course_version: u32,
    /// Course content hash the student completed (snapshot from the enrollment, #416)
    pub content_hash: BytesN<32>,
    /// Reference back to the enrollment record (e.g. backend ID)
    pub enrollment_reference: String,
    /// Instructor's address (for attribution)
    pub instructor: Address,
    /// The contract address that issued this certificate.
    /// Allows external verifiers to distinguish certificates issued by
    /// different deployments (testnet, mainnet, upgraded versions) without
    /// relying on off-chain metadata.
    pub issued_by: Address,
    /// Ledger sequence when the certificate was issued
    pub issued_at_ledger: u32,
    /// Whether this certificate has been revoked (e.g. cheating).
    /// Admin review may restore it after resolving a holder's challenge.
    pub revoked: bool,
    /// Admin address that performed the revocation, if revoked
    pub revoked_by: Option<Address>,
    /// Ledger sequence when the revocation occurred, if revoked
    pub revocation_ledger: Option<u32>,
    /// Reason code supplied by the revoking admin, if revoked
    pub revocation_reason: Option<String>,
    /// Optional ledger sequence when the certificate expires
    pub expires_at_ledger: Option<u32>,
    /// Optional bytes supplied by the caller at issuance, intended to carry
    /// an instructor-produced Ed25519 signature over the certificate data.
    ///
    /// **This field is NOT verified on-chain.** The contract stores whatever
    /// 64 bytes the admin supplies without checking them against the
    /// instructor's key.  On-chain verification is not possible because
    /// `Course.instructor` is a Soroban `Address`, not a raw 32-byte Ed25519
    /// public key; there is no protocol primitive to extract a raw key from
    /// an arbitrary Soroban address.
    ///
    /// External verifiers MUST validate this signature themselves using the
    /// instructor's known public key and the canonical signed payload
    /// (SHA-256 of `certificate_id || student || course_id || issued_at_ledger`).
    /// Treat the field as unverified attestation data, not a proof of
    /// endorsement.
    ///
    /// **Limitation:** only Ed25519 Stellar accounts are supported as signers;
    /// multisig and contract-based accounts cannot produce a usable signature
    /// for this field.
    pub instructor_attestation: Option<BytesN<64>>,
    /// Ledger sequence after which an unchallenged revocation becomes permanent.
    /// `Some(seq)` means revocation is pending and challengeable until the
    /// current ledger reaches `seq`. `None` means no pending revocation.
    pub revocation_deadline: Option<u32>,
    /// ID of the replacement certificate issued after this one was revoked
    /// for `ISSUED_IN_ERROR`.  Set by `issue_certificate` when it creates a
    /// corrected certificate against the same enrollment.  The old revoked
    /// certificate remains on-chain; this field lets verifiers find the
    /// replacement without an off-chain index.
    pub superseded_by: Option<String>,
    /// Immutable certificate template version referenced at issuance.
    /// `None` for certificates issued with free-form title text via
    /// `issue_certificate` before templates existed.
    pub template_version: Option<u32>,
    /// Optional 32-byte hash of the certificate metadata document (#964).
    pub metadata_hash: Option<BytesN<32>>,
    /// Optional URI pointing to the rendered certificate metadata document (#964).
    pub metadata_uri: Option<String>,
}

/// A versioned, immutable certificate template registered per course.
///
/// Each registration creates a new version; earlier versions are never
/// overwritten, so certificates issued against them keep their original
/// title, issuer name and hash.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CertificateTemplate {
    /// Course this template belongs to
    pub course_id: String,
    /// Monotonically increasing template version (starts at 1)
    pub version: u32,
    /// Certificate title shown on issued certificates
    pub title: String,
    /// Name of the issuing instructor or organization
    pub issuer_name: String,
    /// 32-byte hash of the off-chain template artwork/rendering
    pub template_hash: BytesN<32>,
    /// Instructor or admin that registered this version
    pub updated_by: Address,
    /// Ledger sequence when this version was registered
    pub created_at_ledger: u32,
}

/// Public verification data for a certificate.
#[contracttype]
#[derive(Clone, Debug)]
pub struct CertificateProof {
    /// Contract deployment that issued the certificate.
    pub issuer: Address,
    /// Course completed by the student.
    pub course: String,
    /// Student who earned the certificate.
    pub student: Address,
    /// Ledger sequence when the certificate was issued.
    pub issued_at_ledger: u32,
    /// Current verification status, including revocation state.
    pub status: CertificateStatus,
}

/// Verification status of an on-chain certificate returned by `get_certificate_status`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CertificateStatus {
    /// No certificate exists with the given ID.
    NotFound,
    /// Certificate exists, is not disputed or permanently revoked, and has not expired.
    Valid,
    /// Certificate has been permanently revoked.
    Revoked,
    /// Certificate has passed its `expires_at_ledger` sequence.
    Expired,
    /// A pending revocation has been challenged and awaits admin resolution.
    Disputed,
}

/// Standard revocation catalogue. Unknown legacy text maps to Other.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RevocationReason {
    Plagiarism,
    IssuedInError,
    Fraud,
    Other,
}

impl RevocationReason {
    /// Backwards-compatible name for the `IssuedInError` variant.
    #[allow(non_upper_case_globals)]
    pub const Error: RevocationReason = RevocationReason::IssuedInError;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevocationDetails {
    pub reason: RevocationReason,
    pub note_hash: Option<BytesN<32>>,
}

impl soroban_sdk::TryFromVal<Env, soroban_sdk::Val> for RevocationDetails {
    type Error = soroban_sdk::ConversionError;

    fn try_from_val(env: &Env, val: &soroban_sdk::Val) -> Result<Self, Self::Error> {
        use soroban_sdk::{ConversionError, Map, Symbol, Val};
        let fields = Map::<Symbol, Val>::try_from_val(env, val)?;
        let reason = fields
            .get(Symbol::new(env, "reason"))
            .ok_or(ConversionError)?;
        let note_hash = fields
            .get(Symbol::new(env, "note_hash"))
            .ok_or(ConversionError)?;
        Ok(Self {
            reason: RevocationReason::try_from_val(env, &reason)?,
            note_hash: Option::<BytesN<32>>::try_from_val(env, &note_hash)?,
        })
    }
}

impl soroban_sdk::TryFromVal<Env, RevocationDetails> for soroban_sdk::Val {
    type Error = soroban_sdk::ConversionError;

    fn try_from_val(env: &Env, val: &RevocationDetails) -> Result<Self, Self::Error> {
        use soroban_sdk::{ConversionError, Map, Symbol, TryIntoVal, Val};
        let mut fields = Map::<Symbol, Val>::new(env);
        fields.set(
            Symbol::new(env, "reason"),
            val.reason
                .try_into_val(env)
                .map_err(|_| ConversionError)?,
        );
        fields.set(
            Symbol::new(env, "note_hash"),
            val.note_hash
                .try_into_val(env)
                .map_err(|_| ConversionError)?,
        );
        fields.try_into_val(env).map_err(|_| ConversionError)
    }
}

/// Public verification state plus non-private revocation metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CertificateStatusView {
    pub status: CertificateStatus,
    pub revocation: Option<RevocationDetails>,
}

impl soroban_sdk::TryFromVal<Env, soroban_sdk::Val> for CertificateStatusView {
    type Error = soroban_sdk::ConversionError;

    fn try_from_val(env: &Env, val: &soroban_sdk::Val) -> Result<Self, Self::Error> {
        use soroban_sdk::{ConversionError, Map, Symbol, Val};
        let fields = Map::<Symbol, Val>::try_from_val(env, val)?;
        let status = fields
            .get(Symbol::new(env, "status"))
            .ok_or(ConversionError)?;
        let revocation = fields
            .get(Symbol::new(env, "revocation"))
            .ok_or(ConversionError)?;
        Ok(Self {
            status: CertificateStatus::try_from_val(env, &status)?,
            revocation: Option::<RevocationDetails>::try_from_val(env, &revocation)?,
        })
    }
}

impl soroban_sdk::TryFromVal<Env, CertificateStatusView> for soroban_sdk::Val {
    type Error = soroban_sdk::ConversionError;

    fn try_from_val(env: &Env, val: &CertificateStatusView) -> Result<Self, Self::Error> {
        use soroban_sdk::{ConversionError, Map, Symbol, TryIntoVal, Val};
        let mut fields = Map::<Symbol, Val>::new(env);
        fields.set(
            Symbol::new(env, "status"),
            val.status
                .try_into_val(env)
                .map_err(|_| ConversionError)?,
        );
        fields.set(
            Symbol::new(env, "revocation"),
            val.revocation
                .try_into_val(env)
                .map_err(|_| ConversionError)?,
        );
        fields.try_into_val(env).map_err(|_| ConversionError)
    }
}

/// Pending platform treasury update with effective ledger sequence
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct TreasuryUpdate {
    pub address: Address,
    pub effective_ledger: u32,
}

/// One recipient of swept platform fees; shares are basis points.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct TreasuryShare {
    pub address: Address,
    pub share_bps: u32,
}

/// The status of a refund request
#[contracttype]
#[derive(Clone, PartialEq, Debug)]
pub enum RefundStatus {
    Pending,
    Approved,
    Rejected,
    /// Withdrawn by the student before any admin decision. A cancelled
    /// request no longer blocks completion or a fresh request in-window.
    Cancelled,
}

/// Lifecycle status of an enrollment returned by `get_enrollment_status`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnrollmentStatus {
    /// No enrollment exists for this student/course pair.
    None,
    /// Enrollment exists and is currently active.
    Active,
    /// Enrollment exists and has been marked completed.
    Completed,
    /// Enrollment exists but is past its effective expiry policy.
    Expired,
    /// Enrollment has been refunded.
    Refunded,
    /// Enrollment access is suspended because an installment payment is overdue.
    Suspended,
}

/// A refund request record
#[contracttype]
#[derive(Clone)]
pub struct RefundRequest {
    pub student: Address,
    pub course_id: String,
    pub requested_at_ledger: u32,
    /// Ledger sequence by which an admin must process this request.
    /// After it elapses the student may self-approve the refund via
    /// `claim_refund` without admin action. Snapshotted at request time
    /// as `requested_at_ledger + refund_processing_deadline`, so later
    /// config changes do not affect requests already pending.
    pub deadline_ledger: u32,
    pub status: RefundStatus,
    pub refund_amount: Option<i128>,
}

struct RefundBreakdown {
    refund_amount: i128,
    platform_refund: i128,
    instructor_refund: i128,
}

/// Aggregate on-chain reputation stats for an instructor, accumulated
/// across all of their courses. Gives students an on-chain signal of an
/// instructor's track record without relying on off-chain review systems.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct InstructorStats {
    /// Enrollment entries across the instructor's courses, including free
    /// enrollments; refunded entries are removed from this count.
    pub total_students: u32,
    /// Total number of enrollments marked completed via `mark_completed`.
    pub total_completions: u32,
    /// Number of certificates issued via `issue_certificate` that are not currently revoked.
    pub total_certificates: u32,
}

/// Public reputation view. Stored InstructorStats records keep their original encoding.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct InstructorStatsView {
    pub total_students: u32,
    pub total_completions: u32,
    pub total_certificates: u32,
    /// Zero means unverified/revoked; nonzero levels are assigned by the admin.
    pub verification_level: u32,
}

/// A distinct key tag avoids changing deployed counters or existing key enums.
#[contracttype]
#[derive(Clone)]
enum InstructorVerificationKey {
    InstructorVerificationLevel(Address),
}

/// Lifetime counters used to compute an instructor's reputation score.
///
/// These values are updated incrementally by completion, refund, lost-dispute,
/// and rating flows. They are stored separately from [`InstructorStats`] so
/// existing stats records keep their original layout.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct InstructorReputationStats {
    /// Enrollments marked completed via `mark_completed`.
    pub completions: u32,
    /// Incomplete enrollments refunded via `process_refund`, `claim_refund`,
    /// or `archive_course`.
    pub refunds: u32,
    /// Arbitration cases resolved in the student's favour (`for_student = true`).
    pub disputes_lost: u32,
    /// Sum of 1–5 star ratings submitted for this instructor's courses.
    pub rating_sum: u32,
    /// Number of ratings included in `rating_sum`.
    pub rating_count: u32,
}

/// Read-only reputation view returned by `get_instructor_reputation`.
///
/// `score` is an integer in basis points on the closed interval `[0, 10_000]`.
/// Instructors with no recorded activity return a zeroed record and a score of
/// `0` rather than panicking.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct InstructorReputation {
    /// Combined trust signal computed from the stored counters below.
    pub score: u32,
    /// Completions recorded for this instructor.
    pub completions: u32,
    /// Refunds recorded for this instructor.
    pub refunds: u32,
    /// Lost arbitration disputes recorded for this instructor.
    pub disputes_lost: u32,
    /// Sum of star ratings recorded for this instructor.
    pub rating_sum: u32,
    /// Number of star ratings recorded for this instructor.
    pub rating_count: u32,
}

/// Per-course aggregate of student star ratings.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CourseRatingStats {
    /// Number of ratings submitted for the course.
    pub rating_count: u32,
    /// Sum of 1–5 star ratings submitted for the course.
    pub rating_sum: u32,
}

/// Maximum reputation score, in basis points (100.00%).
pub const REPUTATION_MAX_BPS: u32 = 10_000;
/// Neutral component used when a completion or rating sample is missing.
pub const REPUTATION_NEUTRAL_BPS: u32 = 5_000;
/// Weight of the completion/refund component, out of 100.
pub const REPUTATION_COMPLETION_WEIGHT: u32 = 60;
/// Weight of the rating component, out of 100.
pub const REPUTATION_RATING_WEIGHT: u32 = 40;
/// Score reduction, in basis points, applied for each lost dispute.
pub const REPUTATION_DISPUTE_PENALTY_BPS: u32 = 250;
/// Inclusive star bounds accepted by `rate_course`.
pub const REPUTATION_MIN_STARS: u32 = 1;
/// Inclusive star bounds accepted by `rate_course`.
pub const REPUTATION_MAX_STARS: u32 = 5;

/// Empty reputation counters for an instructor with no recorded activity.
pub fn empty_instructor_reputation_stats() -> InstructorReputationStats {
    InstructorReputationStats {
        completions: 0,
        refunds: 0,
        disputes_lost: 0,
        rating_sum: 0,
        rating_count: 0,
    }
}

/// Compute a deterministic integer reputation score from stored stats.
///
/// The score is in basis points on `[0, 10_000]`. All arithmetic uses `u64`
/// intermediates so `u32` counters cannot overflow the intermediate products.
/// Division is performed only after the corresponding denominator is known to
/// be non-zero.
///
/// # Formula
///
/// Let `C` = completions, `R` = refunds, `D` = disputes lost, `S` = rating
/// sum, and `N` = rating count.
///
/// 1. If `C = R = D = N = 0`, the instructor has no history and the score is
///    `0`.
/// 2. Completion component (`0..=10_000`):
///    - if `C + R = 0`, use the neutral value `5_000`
///    - otherwise `min(10_000, C * 10_000 / (C + R))`
/// 3. Rating component (`0..=10_000`):
///    - if `N = 0`, use the neutral value `5_000`
///    - otherwise `min(10_000, S * 10_000 / (N * 5))`
/// 4. Weighted base:
///    `base = (completion_bps * 60 + rating_bps * 40) / 100`
/// 5. Each lost dispute subtracts `250` bps, floored at `0`:
///    `score = base - min(base, D * 250)`
///
/// Refunds lower the score by reducing the completion component. Unrated
/// instructors are scored with a neutral rating component so a missing review
/// sample neither rewards nor punishes them.
pub fn compute_instructor_reputation_score(stats: &InstructorReputationStats) -> u32 {
    if stats.completions == 0
        && stats.refunds == 0
        && stats.disputes_lost == 0
        && stats.rating_count == 0
    {
        return 0;
    }

    let completions = stats.completions as u64;
    let refunds = stats.refunds as u64;
    let volume = completions.saturating_add(refunds);
    let completion_bps = if volume == 0 {
        REPUTATION_NEUTRAL_BPS as u64
    } else {
        completions
            .saturating_mul(REPUTATION_MAX_BPS as u64)
            .checked_div(volume)
            .unwrap_or(0)
            .min(REPUTATION_MAX_BPS as u64)
    };

    let rating_count = stats.rating_count as u64;
    let rating_bps = if rating_count == 0 {
        REPUTATION_NEUTRAL_BPS as u64
    } else {
        let denom = rating_count.saturating_mul(REPUTATION_MAX_STARS as u64);
        (stats.rating_sum as u64)
            .saturating_mul(REPUTATION_MAX_BPS as u64)
            .checked_div(denom)
            .unwrap_or(0)
            .min(REPUTATION_MAX_BPS as u64)
    };

    let weighted = completion_bps
        .saturating_mul(REPUTATION_COMPLETION_WEIGHT as u64)
        .saturating_add(rating_bps.saturating_mul(REPUTATION_RATING_WEIGHT as u64));
    let base = weighted.checked_div(100).unwrap_or(0);

    let penalty = (stats.disputes_lost as u64)
        .saturating_mul(REPUTATION_DISPUTE_PENALTY_BPS as u64)
        .min(base);
    let score = base.saturating_sub(penalty);
    score.min(REPUTATION_MAX_BPS as u64) as u32
}

/// Hot enrollment and revenue counters for a course, stored separately from
/// the static `Course` metadata so enrollments do not rewrite the full
/// `Course` entry.

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CourseRevenue {
    /// Token in which this course's enrollment payments were collected.
    pub token: Address,
    /// Cumulative enrollment revenue before refunds, in token stroops.
    pub gross: i128,
    /// Cumulative amount refunded to students, in token stroops.
    pub refunded: i128,
    /// Gross revenue less refunds, in token stroops.
    pub net: i128,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CourseStats {
    /// Total number of non-refunded enrollments.
    pub total_enrollments: u32,
    /// Total active enrollments (enrolled but not completed or refunded).
    pub active_enrollments: u32,
    /// Total USDC earned across all enrollments, net of refunds (in stroops).
    pub total_earned: i128,
    /// Total number of enrollments marked completed.
    pub total_completions: u32,
    /// Total number of refunded enrollments.
    pub total_refunds: u32,
    /// Cumulative gross revenue across all enrollment attempts, in stroops.
    pub gross_revenue: i128,
    /// Cumulative refunds across all enrollment attempts, in stroops.
    pub total_refunded: i128,
    /// Gross revenue less refunds, in stroops.
    pub net_revenue: i128,
    /// Revenue breakdown keyed by token.
    pub revenue_by_token: Vec<CourseRevenue>,
}

/// Aggregate on-chain rating for a course (#962): how many completed
/// students have rated it and the sum of their star ratings, so the
/// average is `sum / count` when `count > 0`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CourseRating {
    pub count: u32,
    pub sum: u32,
}

/// One student's current rating of a course (#962). Stored per
/// (student, course) so re-rating updates this record and adjusts the
/// aggregate instead of counting a second rating for the enrollment.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct StudentCourseRating {
    pub stars: u32,
    pub review_hash: BytesN<32>,
}

/// Per-token net platform fees included in [`PlatformStats`]. Amounts are
/// denominated in the token's smallest units and are reduced when a platform
/// fee is refunded.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PlatformFeeStats {
    pub token: Address,
    pub total_fees: i128,
}

/// Incrementally maintained platform-wide counters returned by
/// `get_platform_stats`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PlatformStats {
    pub pending_courses: u32,
    pub active_courses: u32,
    pub paused_courses: u32,
    pub archived_courses: u32,
    pub rejected_courses: u32,
    pub total_active_enrollments: u32,
    /// Currently live certificates (issued certificates minus revoked ones).
    pub total_certificates: u32,
    pub fees_by_token: Vec<PlatformFeeStats>,
}

/// One row of a student's dashboard overview (#996), returned by
/// `get_student_overview`. Every field is derived from the student's
/// single `Enrollment` record for the course — no `Course` or
/// `Certificate` record is read to build an entry.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct StudentOverviewEntry {
    /// The course this enrollment belongs to.
    pub course_id: String,
    /// Lifecycle status derived from the enrollment record (refunded and
    /// completed take precedence over expiry, mirroring
    /// `get_enrollment_status`).
    pub status: EnrollmentStatus,
    /// Completion progress in basis points: `10_000` once the enrollment
    /// is marked completed, otherwise `0`. Fine-grained lesson progress
    /// is tracked off-chain, so on-chain progress is intentionally
    /// binary.
    pub progress_bps: u32,
    /// ID of the certificate issued for this enrollment, if any.
    pub certificate_id: Option<String>,
    /// Ledger sequence when the student enrolled.
    pub enrolled_at_ledger: u32,
    /// Ledger sequence when the enrollment was marked completed, if any.
    pub completed_at_ledger: Option<u32>,
}

// ============================================================
// STORAGE KEYS
// ============================================================

// Key enums (`DataKey`, `DataKey2`) are defined in `storage.rs` and re-exported below.

/// An ordered collection of courses that earns a path certificate on completion.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct LearningPath {
    pub id: String,
    pub creator: Address,
    pub course_ids: Vec<String>,
    pub created_at_ledger: u32,
}

/// Verifiable record issued when a student completes every course in a path.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct LearningPathCertificate {
    pub path_id: String,
    pub student: Address,
    pub course_ids: Vec<String>,
    pub issued_at_ledger: u32,
    pub issued_by: Address,
}

/// Optional course-management permissions; revenue sharing grants none by default.
pub const CO_PERMISSION_CONTENT: u32 = 1;
pub const CO_PERMISSION_COMPLETION: u32 = 2;
pub const CO_PERMISSION_CERTIFICATE: u32 = 4;
pub const CO_PERMISSION_ALL: u32 = 7;

/// A scheduled course price change awaiting its effective ledger.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PendingPriceChange {
    pub new_price: i128,
    pub effective_ledger: u32,
}

/// Sensitive admin action types that may be queued behind the shared timelock.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdminActionKind {
    DefaultFee,
    Treasury,
    MaxPendingLimit,
    MaxCoursesLimit,
    MinCompletionLedgers,
    RefundWindow,
}

/// A generic sensitive admin action proposal (#979).
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct AdminAction {
    pub kind: AdminActionKind,
    /// Numeric value for fee/limit/ledger actions.
    pub value: i128,
    /// Target address for treasury actions.
    pub address: Option<Address>,
}

/// A queued timelocked admin action returned by listing/getter APIs.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct QueuedAdminAction {
    pub id: u64,
    pub action: AdminAction,
    pub proposed_by: Address,
    pub proposed_at_ledger: u32,
    pub effective_ledger: u32,
}

/// Localized certificate title for a BCP-47-style language code.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct LocalizedTitle {
    pub lang: String,
    pub title: String,
}

/// Result of verifying a certificate together with its display titles.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CertificateVerification {
    pub valid: bool,
    pub course_title: Option<String>,
    pub localized_titles: Vec<LocalizedTitle>,
    pub metadata_hash: Option<BytesN<32>>,
    pub metadata_uri: Option<String>,
}

/// Off-chain instructor-signed proof that a student completed a course.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionReceipt {
    pub student: Address,
    pub course_id: String,
    pub instructor: Address,
    pub nonce: u64,
    pub expires_at_ledger: u32,
    pub evidence_hash: Option<BytesN<32>>,
}

/// A proposed contract code upgrade awaiting its governance time-lock.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PendingUpgrade {
    /// Hash of the new Wasm code, previously uploaded via
    /// `env.deployer().upload_contract_wasm()`.
    pub new_wasm_hash: BytesN<32>,
    /// Ledger sequence when the upgrade was proposed.
    pub proposed_at_ledger: u32,
    /// Ledger sequence at or after which `upgrade_contract` may execute.
    pub effective_ledger: u32,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CourseRegisteredEvent {
    pub course_id: String,
}

/// Assignment of a specific approver to review a pending course by a deadline.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct ApproverAssignment {
    /// The approver assigned to review this course.
    pub approver: Address,
    /// Ledger sequence by which the review must be completed.
    pub deadline_ledger: u32,
    /// Ledger sequence when the assignment was made.
    pub assigned_at_ledger: u32,
}

/// A monthly (or other period) pass granting a student access to all
/// courses from one instructor (#957).
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct SubscriptionPlan {
    pub id: u32,
    pub instructor: Address,
    pub token: Address,
    pub price: i128,
    pub period_ledgers: u32,
}

/// An active or expired subscription held by a student for an instructor.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct Subscription {
    pub student: Address,
    pub instructor: Address,
    pub plan_id: u32,
    pub started_at_ledger: u32,
    pub expires_at_ledger: u32,
}

/// A cohort window for a course (#958). Enrollment is open from
/// `cohort_start_ledger - enrollment_lead_ledgers` up to (but not including)
/// `cohort_start_ledger`; completion is only allowed at or after
/// `cohort_end_ledger`.
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct CourseCohort {
    pub cohort_id: String,
    pub cohort_start_ledger: u32,
    pub cohort_end_ledger: u32,
    pub enrollment_opens_at_ledger: u32,
}

/// Per-course enrollment transfer configuration (#959).
#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct TransferPolicy {
    pub enabled: bool,
    pub max_progress_ledgers: u32,
}

// ============================================================
// CONTRACT
// ============================================================

/// Pure surcharge rules shared by risk previews and payment fee deduction.
/// Missing configuration or disabled risk pricing yields no score or surcharge.
fn risk_surcharge(
    enabled: bool,
    config: Option<&RiskFeeConfig>,
    payment_amount: i128,
    is_new_customer: bool,
    is_btc_eth: bool,
) -> (u32, u32) {
    let config = match config {
        Some(config) if enabled => config,
        _ => {
            return (0, 0);
        }
    };

    let mut score: u32 = 0;
    let mut surcharge_bps: u32 = 0;

    // Large payment surcharge
    if payment_amount > config.large_payment_threshold {
        score = score.saturating_add(30);
        surcharge_bps = surcharge_bps.saturating_add(config.large_payment_surcharge_bps);
    }

    // New customer surcharge
    if is_new_customer {
        score = score.saturating_add(40);
        surcharge_bps = surcharge_bps.saturating_add(config.new_customer_surcharge_bps);
    }

    // BTC/ETH surcharge
    if is_btc_eth {
        score = score.saturating_add(30);
        surcharge_bps = surcharge_bps.saturating_add(config.btc_eth_surcharge_bps);
    }

    (score, surcharge_bps)
}

#[contract]
pub struct HamplardContract;

#[contractimpl]
impl HamplardContract {
    /// Minimum ledgers before instance storage TTL extension is triggered (~1 year)
    const INSTANCE_TTL_THRESHOLD: u32 = 6_000_000;
    const INSTANCE_TTL_EXTEND_TO: u32 = 6_300_000;
    /// Minimum ledgers before persistent storage TTL extension is triggered (~1 year)
    pub(crate) const PERSISTENT_TTL_THRESHOLD: u32 = 6_000_000;
    pub(crate) const PERSISTENT_TTL_EXTEND_TO: u32 = 6_300_000;
    const CIRCUIT_BREAKER_THRESHOLD: u32 = 5;
    /// Consecutive enrollment failures that trip the circuit breaker (#178).
    const MAX_COURSE_ID_LEN: u32 = 256;
    const MAX_COURSE_TITLE_LEN: u32 = 512;
    /// Consecutive failed enrollment attempts against a course that trip the
    /// circuit breaker and auto-pause the course (#178).
    /// Maximum length, in bytes, of an admin-supplied moderation reason.
    pub const MAX_MODERATION_REASON_LEN: u32 = 256;
    /// Minimum non-zero course price accepted at registration, denominated
    /// in stroops at the expected 7-decimal-place precision (0.01 USDC).
    /// Catches an instructor accidentally entering a price in whole-dollar
    /// units instead of stroops (e.g. typing `50` meaning $50, instead of
    /// the correct `500_000_000`).
    const MIN_COURSE_PRICE_STROOPS: i128 = 100_000;
    /// Maximum course price accepted at registration, denominated in
    /// stroops at the expected 7-decimal-place precision (100,000 USDC).
    /// Catches an accidental extra digit turning a reasonable price into
    /// an absurd one.
    const MAX_COURSE_PRICE_STROOPS: i128 = 1_000_000_000_000;
    /// Default governance time-lock for contract upgrades, in ledger
    /// sequences (~17,280 ledgers ≈ 1 day at 5s/ledger). Used when the
    /// admin has not configured a custom value via `set_upgrade_timelock`.
    const DEFAULT_UPGRADE_TIMELOCK_LEDGERS: u32 = 17_280;
    /// Mandatory notice period before a scheduled course price change can
    /// take effect (~1 day at 5s/ledger).
    const MIN_PRICE_CHANGE_NOTICE_LEDGERS: u32 = 17_280;
    /// Keep a full review window even when admins configure the upgrade delay.
    const MIN_UPGRADE_TIMELOCK_LEDGERS: u32 = 17_280;
    /// Prevent an accidental configuration from making upgrades unusable.
    const MAX_UPGRADE_TIMELOCK_LEDGERS: u32 = 1_000_000;
    /// Cooldown period in ledger sequences after a course is archived
    /// before the same course ID can be re-registered. This prevents
    /// confusion where a new course inherits the identity of an archived
    /// one, potentially misleading students with historical enrollment
    /// records. (~172,800 ledgers ≈ 10 days at 5s/ledger)
    const ARCHIVE_COOLDOWN_LEDGERS: u32 = 172_800;
    /// Default revocation challenge period in ledger sequences
    /// (~17,280 ledgers ≈ 1 day at 5s/ledger).
    const DEFAULT_REVOCATION_CHALLENGE_PERIOD: u32 = 17_280;

    /// Maximum number of addresses that may be on a course waitlist at once.
    const MAX_WAITLIST_ENTRIES: u32 = 500;

    /// Consecutive enrollment payment failures after which a course is
    /// automatically paused as a circuit breaker (#178).

    /// Default refund processing deadline in ledger sequences
    /// (~17,280 ledgers ≈ 1 day at 5s/ledger). After this many ledgers
    /// elapse from a refund request, the student may self-approve it via
    /// `claim_refund` without admin action.
    const DEFAULT_REFUND_PROCESSING_DEADLINE: u32 = 17_280;

    /// Circuit breaker threshold: number of consecutive enrollment payment
    /// failures before a course is auto-paused.
    /// Bounds for the admin-configurable refund processing deadline. The
    /// floor gives the admin a real window to act before a student can
    /// self-approve; the ceiling stops the feature being silently disabled
    /// with an absurdly large value.
    const MIN_REFUND_PROCESSING_DEADLINE: u32 = 10;
    const MAX_REFUND_PROCESSING_DEADLINE: u32 = 1_000_000;
    /// Maximum allowed refund window in ledger sequences (~172,800 ledgers
    /// ≈ 10 days at 5s/ledger). Bounds `update_refund_window()` so an
    /// excessively long window cannot leave instructor earnings exposed
    /// indefinitely or allow refunds long after a course was consumed.
    /// `__constructor` and `update_refund_window()` must reject values above this.
    pub(crate) const MAX_REFUND_WINDOW_LEDGERS: u32 = 172_800;
    /// Default refund window used when storage has no value (~1 day at 5s/ledger).
    pub(crate) const DEFAULT_REFUND_WINDOW_LEDGERS: u32 = 17_280;
    /// Maximum number of course IDs allowed in a single `batch_enroll()` call.
    pub(crate) const MAX_BATCH_SIZE: u32 = 50;
    /// Consecutive failed payment attempts before the course is circuit-breaker paused.
    /// Maximum number of course IDs returned by a single `list_courses()` call.
    /// Larger catalogs must be walked with successive `offset` values so one
    /// invocation cannot exceed the transaction CPU/instruction budget.
    pub(crate) const MAX_PAGE_SIZE: u32 = 50;
    /// Maximum number of courses in a learning path.
    const MAX_LEARNING_PATH_COURSES: u32 = 50;
    /// Maximum number of learning paths indexed for any one course.
    const MAX_LEARNING_PATHS_PER_COURSE: u32 = 50;
    /// Maximum number of students that may be refunded in a single
    /// `archive_course()` call. Large courses must be refunded in multiple
    /// transactions.
    pub(crate) const MAX_STUDENTS_TO_REFUND: u32 = 100;
    /// Minimum ledger sequences that must elapse between consecutive
    /// `transfer_admin()` calls. Prevents rapid admin key rotation
    /// after a compromise (~17,280 ledgers ≈ 1 day at 5s/ledger). (#176)
    const MIN_ADMIN_TRANSFER_COOLDOWN: u32 = 17_280;
    /// How long a pending admin transfer stays acceptable (~17,280 ledgers ≈ 1 day
    /// at 5s/ledger). After this window `accept_admin()` rejects the stale
    /// proposal and clears it, so compromised keys nominated long ago cannot be
    /// activated later. (#427)
    pub const ADMIN_PROPOSAL_VALIDITY_LEDGERS: u32 = 17_280;
    /// Admin expiry must leave at least one transfer cooldown for recovery.
    const MIN_ADMIN_EXPIRY_DELAY_LEDGERS: u32 = 17_280;
    const MAX_ADMIN_EXPIRY_DELAY_LEDGERS: u32 = 1_000_000;
    /// Time-lock delay in ledger sequences before a proposed treasury address
    /// change takes effect (~17,280 ledgers ≈ 1 day at 5s/ledger).
    /// Gives monitors and admins sufficient time to detect and react to a
    /// malicious treasury change.
    pub const TREASURY_UPDATE_DELAY_LEDGERS: u32 = 17_280;
    /// Upper bound for minimum completion duration (both platform default and
    /// per-course overrides). At 5 seconds per ledger this is roughly 58 days.
    /// Without an upper bound an extreme value would make a course impossible
    /// to complete. (#444)
    pub(crate) const MAX_MIN_COMPLETION_LEDGERS: u32 = 1_000_000;
    /// Default resolution window for open arbitration cases (~7 days at 5s/ledger).
    pub const ARBITRATION_RESOLUTION_DEADLINE_LEDGERS: u32 = 120_960;
    /// Maximum number of categories a course can have (#165)
    const MAX_CATEGORIES: u32 = 10;
    /// Maximum length of a category name in characters (#165)
    const MAX_CATEGORY_LEN: u32 = 64;
    /// Maximum number of co-instructors that can be attached to one course.
    const MAX_CO_INSTRUCTORS: u32 = 10;
    /// Default validity window for pending co-instructor invitations (~1 day at 5s/ledger).
    pub const DEFAULT_CO_INSTRUCTOR_INVITATION_EXPIRY_LEDGERS: u32 = 17_280;
    /// Minimum allowed co-instructor invitation expiry window in ledgers.
    pub const MIN_CO_INSTRUCTOR_INVITATION_EXPIRY_LEDGERS: u32 = 1;
    /// Maximum allowed co-instructor invitation expiry window in ledgers (~58 days at 5s/ledger).
    pub const MAX_CO_INSTRUCTOR_INVITATION_EXPIRY_LEDGERS: u32 = 1_000_000;
    /// Revenue shares are expressed in basis points (100% = 10 000 bps).
    const MAX_SHARE_BPS: u32 = 10_000;
    /// Time-lock delay before a payout address change activates
    /// (~17,280 ledgers ≈ 1 day at 5s/ledger).
    pub const PAYOUT_ADDRESS_CHANGE_DELAY_LEDGERS: u32 = 17_280;
    /// Maximum number of third-party verifiers attached to one course.
    const MAX_COURSE_VERIFIERS: u32 = 20;
    /// Maximum number of platform announcements retained on-chain.
    pub const MAX_ANNOUNCEMENTS: u32 = 5;
    /// Token precision required for every approved token (#705).
    const EXPECTED_TOKEN_DECIMALS: u32 = 7;
    /// Maximum number of prerequisite courses stored on a course. The list is
    /// walked on every enrollment, so it must remain bounded (#699).
    const MAX_PREREQUISITE_COURSES: u32 = 10;
    /// Maximum length of a certificate revocation reason (#411)
    const MAX_REVOCATION_REASON_LEN: u32 = 64;
    /// Maximum length of a certificate template issuer name
    const MAX_CERTIFICATE_ISSUER_NAME_LEN: u32 = 256;
    /// Maximum length of a certificate metadata URI (#964)
    const MAX_CERTIFICATE_METADATA_URI_LEN: u32 = 256;
    /// 100% in basis points: upper bound for any single fee surcharge and for
    /// the platform default fee plus all risk surcharges combined
    const MAX_FEE_BPS: u32 = 10_000;
    /// Consecutive payment failures tolerated per course before the
    /// enrollment circuit breaker trips (#178).
    const DEFAULT_FEE_PCT: u32 = 20;
    /// Maximum length of an ISO 639-1 language code (should be 2, plus room for future)
    const MAX_LANGUAGE_CODE_LEN: u32 = 10;
    /// Default preview enrollment duration in ledgers (~1 day at 5s/ledger = ~17,280 ledgers)
    const DEFAULT_PREVIEW_DURATION_LEDGERS: u32 = 17_280;
    /// Default preview content access percentage in basis points (20% = 2000 bps)
    const DEFAULT_PREVIEW_ACCESS_BPS: u32 = 2000;
    /// Maximum number of warnings before auto-pausing an instructor's courses
    const MAX_INSTRUCTOR_WARNING_COUNT: u32 = 3;
    /// Maximum length of a dispute reason (stored as hash, so this is max hash size)
    const MAX_DISPUTE_REASON_SIZE: usize = 32;
    /// Maximum number of course tags
    const MAX_COURSE_TAGS: u32 = 10;
    /// Maximum length of an individual tag
    const MAX_TAG_LENGTH: u32 = 32;
    /// Threshold for circuit breaker (number of consecutive enrollment failures before auto-pause)
    /// Number of consecutive enrollment payment failures before the circuit-breaker
    /// auto-pauses the course to protect students from a broken token contract.
    /// Number of consecutive enrollment payment failures before the circuit-breaker
    /// auto-pauses the course to protect students from a broken token contract.
    /// Consecutive enrollment payment failures that auto-pause a course.

    // ----------------------------------------------------------
    // INIT
    // ----------------------------------------------------------

    /// Returns the crate version of this contract build as a string.
    /// Useful for verifying which implementation is live after an upgrade.
    pub fn version(env: Env) -> String {
        String::from_str(&env, env!("CARGO_PKG_VERSION"))
    }

    /// Initialise the contract atomically at deployment time.
    /// Runs as the Soroban `__constructor`, preventing any front-running
    /// between contract deployment and initialisation.
    /// Emits `initialized` so indexers can discover the initial configuration.
    ///
    /// # Arguments
    /// - `admin`                       — admin address (approves courses, issues certificates)
    /// - `secondary_admin`             — secondary admin address for multi-sig operations
    /// - `treasury`                    — platform treasury address (receives platform fee share)
    /// - `default_fee_pct`             — default platform fee percentage (e.g. 20 = 20%)
    /// - `max_courses_per_instructor`  — max active courses per instructor
    /// - `refund_window_ledgers`       — number of ledger sequences after enrollment during which a
    ///                                   refund request is accepted; requests after this window are
    ///                                   automatically rejected (e.g. 17_280 ≈ 1 day at 5s/ledger).
    ///                                   Unit: ledgers, 0 to `MAX_REFUND_WINDOW_LEDGERS`
    ///                                   (172,800 ≈ 10 days at 5s/ledger)
    /// - `revocation_challenge_period` — ledger sequences during which a certificate revocation
    ///                                   can be challenged. Unit: ledgers, 1 to 1,209,600
    ///                                   (≈ 70 days at 5s/ledger)
    pub fn __constructor(
        env: Env,
        admin: Address,
        secondary_admin: Address,
        treasury: Address,
        default_fee_pct: u32,
        max_courses_per_instructor: u32,
        refund_window_ledgers: u32,
        revocation_challenge_period: u32,
    ) {
        admin.require_auth();
        secondary_admin.require_auth();

        if env.storage().instance().has(&DataKey::Admin) {
            soroban_sdk::panic_with_error!(&env, Error::AlreadyInitialized);
        }

        if max_courses_per_instructor == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidMaxCoursesLimit);
        }

        if default_fee_pct > 100 {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }

        if refund_window_ledgers > Self::MAX_REFUND_WINDOW_LEDGERS {
            soroban_sdk::panic_with_error!(&env, Error::InvalidRefundWindow);
        }

        if treasury == env.current_contract_address() {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
        }

        if admin == treasury {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        if secondary_admin == treasury {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        if admin == secondary_admin {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        if revocation_challenge_period == 0 || revocation_challenge_period > 1_209_600 {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }

        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Moderator, &admin);
        env.storage()
            .instance()
            .set(&DataKey::SecondaryAdmin, &secondary_admin);
        env.storage().instance().set(&DataKey::Treasury, &treasury);
        env.storage()
            .instance()
            .set(&DataKey::PlatformPaused, &false);
        env.storage()
            .instance()
            .set(&DataKey::DefaultFee, &default_fee_pct);
        env.storage().instance().set(
            &DataKey::MaxCoursesPerInstructor,
            &max_courses_per_instructor,
        );
        env.storage()
            .instance()
            .set(&DataKey::RefundWindow, &refund_window_ledgers);
        env.storage().instance().set(
            &DataKey::RevocationChallengePeriod,
            &revocation_challenge_period,
        );
        env.storage()
            .instance()
            .set(&DataKey::InitLedger, &env.ledger().sequence());

        env.events().publish(
            (Symbol::new(&env, "initialized"), admin.clone()),
            (
                admin,
                secondary_admin,
                treasury,
                default_fee_pct,
                max_courses_per_instructor,
                refund_window_ledgers,
            ),
        );
    }

    /// Delegates to `__constructor`. `refund_window_ledgers` and
    /// `revocation_challenge_period` are in ledgers, with the same bounds
    /// (17,280 ledgers ≈ 1 day at 5s/ledger).
    pub fn init(
        env: Env,
        admin: Address,
        secondary_admin: Address,
        treasury: Address,
        default_fee_pct: u32,
        max_courses_per_instructor: u32,
        refund_window_ledgers: u32,
        revocation_challenge_period: u32,
    ) {
        Self::__constructor(
            env,
            admin,
            secondary_admin,
            treasury,
            default_fee_pct,
            max_courses_per_instructor,
            refund_window_ledgers,
            revocation_challenge_period,
        );
    }

    /// Admin sets (or rotates) the moderator address.
    ///
    /// The moderator is a hot key permitted to perform day-to-day moderation
    /// (approve/reject/pause/unpause courses, block/unblock students, mark completions)
    /// without holding the admin key that can move funds or change config.
    ///
    /// # Arguments
    /// - `admin`     — current admin (must sign)
    /// - `moderator` — new moderator address
    pub fn set_moderator(env: Env, admin: Address, moderator: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_moderator");
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if moderator == env.current_contract_address() {
            soroban_sdk::panic_with_error!(&env, Error::InvalidModeratorAddress);
        }

        env.storage()
            .instance()
            .set(&DataKey::Moderator, &moderator);

        env.events().publish(
            (Symbol::new(&env, "moderator_set"), admin.clone()),
            (admin, moderator, env.ledger().sequence()),
        );
    }

    /// Revoke the configured moderator; the admin retains moderation privileges.
    ///
    /// # Arguments
    /// - `admin` — registered admin address; it must authorize this call.
    ///
    /// # Authorization
    /// Requires an active (unexpired) admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `admin` is not the registered admin.
    /// - `AdminExpired` (3) if the admin role has expired.
    ///
    /// # Events
    /// Emits `moderator_revoked` with the admin and former moderator, if one was set.
    /// No event is emitted when no moderator is configured.
    pub fn revoke_moderator(env: Env, admin: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "revoke_moderator");
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if let Some(moderator) = env
            .storage()
            .instance()
            .get::<DataKey, Address>(&DataKey::Moderator)
        {
            env.storage().instance().remove(&DataKey::Moderator);
            env.events().publish(
                (Symbol::new(&env, "moderator_revoked"), admin.clone()),
                (admin, moderator, env.ledger().sequence()),
            );
        }
    }

    /// Return the moderator address currently configured for the contract.
    ///
    /// The moderator is an optional address that may raise and resolve
    /// disputes in addition to the admin. The value is set by `set_moderator`
    /// and cleared by `revoke_moderator`; while no moderator is configured
    /// this returns `None` and only the admin can moderate.
    ///
    /// # Arguments
    /// - `env` — the contract environment (implicit; no caller arguments)
    ///
    /// # Returns
    /// `Some(moderator)` when a moderator is configured, otherwise `None`.
    ///
    /// # Authorization
    /// Permissionless read-only view; no signature or role is required.
    ///
    /// # Errors
    /// None. This function never panics.
    ///
    /// # Events
    /// Emits no events. The related `moderator_set` and `moderator_revoked`
    /// events are emitted by `set_moderator` and `revoke_moderator`.
    pub fn get_moderator(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::Moderator)
    }

    /// Instructor or admin configures an optional ledger sequence when enrollment opens.
    ///
    /// Set to `None` to allow enrollment immediately after the course becomes Active.
    /// When set, `enroll()` rejects students until the current ledger sequence is
    /// greater than or equal to `enrollment_start_ledger`.
    ///
    /// # Arguments
    /// - `caller`                  — must be the course instructor or admin
    /// - `course_id`               — the course to update
    /// - `enrollment_start_ledger` — optional ledger sequence when enrollment opens.
    ///   Unit: an absolute ledger sequence number, not a duration
    ///   (17,280 ledgers ≈ 1 day at 5s/ledger)
    pub fn set_enrollment_start_ledger(
        env: Env,
        caller: Address,
        course_id: String,
        enrollment_start_ledger: Option<u32>,
    ) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;

        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        if course.status == CourseStatus::Rejected {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        course.enrollment_start_ledger = enrollment_start_ledger;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        env.events().publish(
            (Symbol::new(&env, "enrollment_start_set"), course_id.clone()),
            (
                course_id.clone(),
                caller.clone(),
                env.ledger().sequence(),
                enrollment_start_ledger,
            ),
        );
    }

    /// Instructor or admin sets or resets the per-course minimum completion
    /// duration (in ledger sequences) required between `enroll()` and
    /// `mark_completed()`.
    ///
    /// Pass `Some(ledgers)` within `0..=MAX_MIN_COMPLETION_LEDGERS` to set an
    /// explicit per-course minimum, or `None` to reset the course to the
    /// current platform default (`DefaultMinCompletionLedgers`).
    pub fn set_min_completion_ledgers(
        env: Env,
        caller: Address,
        course_id: String,
        min_completion_ledgers: Option<u32>,
    ) {
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        Self::require_admin_or_instructor(&env, &caller, &course);

        if !Self::is_admin(&env, &caller)
            && Self::is_instructor_frozen_internal(&env, &course.instructor)
        {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        if course.status == CourseStatus::Rejected {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let effective_ledgers = match min_completion_ledgers {
            Some(ledgers) => {
                Self::validate_min_completion_ledgers(&env, ledgers);
                ledgers
            }
            None => env
                .storage()
                .instance()
                .get(&DataKey2::DefaultMinCompletionLedgers)
                .unwrap_or(0),
        };

        let old_ledgers = course.min_completion_ledgers;
        course.min_completion_ledgers = effective_ledgers;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        env.events().publish(
            (
                Symbol::new(&env, "course_min_completion_set"),
                course_id.clone(),
            ),
            (
                course_id,
                caller,
                env.ledger().sequence(),
                old_ledgers,
                effective_ledgers,
            ),
        );
    }

    // ----------------------------------------------------------
    // COURSE MANAGEMENT
    // ----------------------------------------------------------

    /// Instructor registers a new course on-chain.
    /// The course starts in Pending status — an admin must approve it
    /// before students can enroll.
    ///
    /// # Arguments
    /// - `instructor`       — instructor's Stellar address (must sign)
    /// - `course_id`        — unique, case-sensitive ID stored as supplied
    /// - `price`            — enrollment price in USDC stroops
    /// - `token`            — USDC Stellar Asset Contract address; must already
    ///   be on the enrollment whitelist (`add_approved_token`), otherwise
    ///   registration reverts
    /// - `platform_fee_pct` — optional fee override; pass 0 to follow the live
    ///   per-token fee (`FeeConfig(token)` / `DefaultFee`). A non-zero value
    ///   must be at least the token's current fee and is charged at enrollment
    ///   as a floor on the live per-token fee.
    /// - `content_hash`     — 32-byte hash of the off-chain course content at registration time
    fn validate_course_id(env: &Env, input: &String) -> String {
        if input.is_empty() || input.len() > Self::MAX_COURSE_ID_LEN {
            soroban_sdk::panic_with_error!(env, Error::InvalidCourseInput);
        }

        let mut id_bytes = [0u8; Self::MAX_COURSE_ID_LEN as usize];
        let id_bytes = &mut id_bytes[..input.len() as usize];
        input.copy_into_slice(id_bytes);
        for byte in id_bytes.iter() {
            if !(0x20..=0x7E).contains(byte) || *byte == b'`' || *byte == b'~' {
                soroban_sdk::panic_with_error!(env, Error::InvalidCourseInput);
            }
        }

        input.clone()
    }

    /// Register (or update) an instructor profile before publishing (#997).
    ///
    /// Instructors previously appeared in `InstructorRegistry` only when
    /// they registered their first course. Calling this first records the
    /// instructor in the same registry — indexed by
    /// `DataKey3::InstructorRegistryIndex` — and stores `profile_hash`, a
    /// 32-byte commitment to the off-chain profile (bio, credentials,
    /// verification documents) that indexers and the frontend can resolve
    /// and verify against.
    ///
    /// Calling again with a new hash updates the profile in place; the
    /// registry entry is never duplicated. The instructor must sign, a
    /// frozen instructor cannot register or update a profile, and an
    /// all-zero hash is rejected as it commits to nothing.
    ///
    /// Emits `instructor_registered` with topics
    /// `("instructor_registered", instructor)` and data
    /// `(instructor, instructor, ledger_seq, profile_hash,
    /// registry_entry_created)`, where `registry_entry_created` is `true`
    /// only when this call added the instructor to the registry.
    pub fn register_instructor(env: Env, instructor: Address, profile_hash: BytesN<32>) {
        instructor.require_auth();

        if profile_hash.to_array().iter().all(|&b| b == 0) {
            soroban_sdk::panic_with_error!(&env, Error::InvalidInstructorProfile);
        }
        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        let registry_entry_created = Self::ensure_instructor_indexed(&env, &instructor);
        Self::persist(
            &env,
            &DataKey3::InstructorProfile(instructor.clone()),
            &profile_hash,
        );

        let ledger_seq = env.ledger().sequence();
        env.events().publish(
            (Symbol::new(&env, "instructor_registered"), instructor.clone()),
            (
                instructor.clone(),
                instructor,
                ledger_seq,
                profile_hash,
                registry_entry_created,
            ),
        );
    }

    /// Get the profile hash an instructor registered with
    /// `register_instructor()`, or `None` if they have not registered a
    /// profile yet (including instructors who only appear in the registry
    /// because they registered a course).
    pub fn get_instructor_profile(env: Env, instructor: Address) -> Option<BytesN<32>> {
        let key = DataKey3::InstructorProfile(instructor);
        Self::extend_persistent_ttl_if_exists(&env, &key);
        env.storage().persistent().get(&key)
    }

    /// Register a new course on behalf of an instructor.
    ///
    /// The course starts in `Pending` status and must be approved by an admin
    /// or approver before students can enroll.
    ///
    /// # Arguments
    ///
    /// - `instructor` — Lead instructor address. Must sign the transaction.
    ///   The instructor must not be frozen and must not have already reached
    ///   the per-instructor course limit (`MaxCoursesPerInstructor`, default 50)
    ///   or the per-instructor pending-course limit
    ///   (`MaxPendingCoursesPerInstructor`, defaults to `MaxCoursesPerInstructor`).
    ///
    /// - `course_id` — Unique, case-sensitive identifier for the course.
    ///   Must be 1–256 bytes of printable ASCII (0x20–0x7E), excluding `` ` ``
    ///   and `~`. The ID must not already be in use by an active course, and
    ///   must not refer to a course archived within the last 172 800 ledgers
    ///   (~30 days).
    ///
    /// - `price` — Enrollment price in token stroops (the smallest unit of the
    ///   token, as reported by its `decimals()` function). Must be either
    ///   exactly `0` (free course) or in the range
    ///   [`MIN_COURSE_PRICE_STROOPS`, `MAX_COURSE_PRICE_STROOPS`]
    ///   (100 000 – 1 000 000 000 000 stroops). Values outside that range
    ///   are rejected to catch prices entered in the wrong unit.
    ///
    /// - `token` — The Stellar Asset Contract address used for enrollment
    ///   payments. Must appear on the approved-token whitelist and must have
    ///   been admitted with the expected 7-decimal precision. The token is
    ///   checked before any cross-contract call, so an unapproved token
    ///   contract is never invoked.
    ///
    /// - `platform_fee_pct` — Per-course platform-fee override, expressed as
    ///   a whole percentage (0–100). Pass `0` to follow the live per-token
    ///   `FeeConfig` (or the global `DefaultFee` when no per-token config
    ///   exists). A non-zero value is treated as a floor: it must be ≥ the
    ///   current live rate for the token (in whole percent, rounded up from
    ///   basis points) and ≤ 100.
    ///
    /// - `max_capacity` — Optional enrollment cap. `None` means unlimited.
    ///   `Some(0)` is rejected because it would make the course permanently
    ///   unenrollable. Use `Some(n)` where `n ≥ 1` to cap lifetime
    ///   enrollments. The capacity mode defaults to `Lifetime` and can be
    ///   changed later with `update_course`.
    ///
    /// - `content_hash` — 32-byte SHA-256 (or equivalent) hash of the
    ///   off-chain course content, stored as an on-chain commitment. All-zero
    ///   bytes are rejected. Update with `update_content_hash` after any
    ///   material content change.
    ///
    /// - `categories` — Classification tags for the course. At most 10 tags,
    ///   each up to 64 bytes. An empty slice is valid (no categories).
    ///
    /// # Returns
    ///
    /// The normalised `course_id` string as stored on-chain.
    ///
    /// # Errors
    ///
    /// | Error | Code | Condition |
    /// |---|---|---|
    /// | `CourseNotAvailable` | 34 | `token` is not on the approved-token whitelist |
    /// | `InvalidTokenDecimals` | 54 | `token` was approved with unexpected decimal precision |
    /// | `InstructorFrozen` | 8 | `instructor` is currently frozen |
    /// | `InvalidCourseInput` | 11 | `course_id` is empty, too long, or contains disallowed characters; `max_capacity` is `Some(0)`; `content_hash` is all-zero; too many categories or a category string is too long |
    /// | `InvalidPrice` | 12 | `price < 0`, or `price` is non-zero and outside [100 000, 1 000 000 000 000] stroops |
    /// | `CourseAlreadyRegistered` | 13 | A course with this `course_id` already exists |
    /// | `CourseIdInCooldown` | 14 | The ID refers to a course archived within the last 172 800 ledgers (~30 days) |
    /// | `InvalidMaxCoursesLimit` | 51 | The stored `MaxCoursesPerInstructor` is 0 (misconfigured contract state) |
    /// | `InstructorCourseLimitReached` | 15 | `instructor` already has `MaxCoursesPerInstructor` total courses, or `MaxPendingCoursesPerInstructor` pending courses |
    /// | `InvalidFeeConfig` | 5 | `platform_fee_pct > 100`, or the non-zero override is below the current live fee rate for `token` |
    ///
    /// # Events
    ///
    /// Emits a `course_registered` event on success.
    ///
    /// - **Topics:** `("course_registered", course_id)`
    /// - **Data:** `(course_id, instructor, price, token, fee_pct, ledger)`
    ///
    /// | Field | Type | Description |
    /// |---|---|---|
    /// | `course_id` | `String` | The normalised course identifier |
    /// | `instructor` | `Address` | Lead instructor address |
    /// | `price` | `i128` | Enrollment price in token stroops |
    /// | `token` | `Address` | Payment token SAC address |
    /// | `fee_pct` | `u32` | Resolved platform-fee percentage stored on the course (the live rate when `platform_fee_pct` was 0, otherwise the supplied override) |
    /// | `ledger` | `u32` | Ledger sequence at registration time |
    pub fn register_course(
        env: Env,
        instructor: Address,
        course_id: String,
        price: i128,
        token: Address,
        platform_fee_pct: u32,
        max_capacity: Option<u32>,
        content_hash: BytesN<32>,
        categories: Vec<String>,
    ) -> String {
        Self::require_not_paused(&env);
        instructor.require_auth();
        let course_id = Self::validate_course_id(&env, &course_id);

        // #391 - Check the whitelist BEFORE any cross-contract call, so an
        // attacker-supplied token contract never executes inside registration.
        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(token.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        // #705 — Precision was validated and cached when the token was
        // approved, so registration never calls out to the token contract.
        let token_decimals: u32 = env
            .storage()
            .instance()
            .get(&DataKey2::ApprovedTokenDecimals(token.clone()))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidTokenDecimals));
        if token_decimals != Self::EXPECTED_TOKEN_DECIMALS {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTokenDecimals);
        }
        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        // `Some(0)` would make the course permanently unenrollable
        // (`total_enrollments >= 0` is always true); use `None` for unlimited.
        if max_capacity == Some(0) {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
        }

        // Validate categories (#165)
        if categories.len() > Self::MAX_CATEGORIES {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
        }
        for cat in categories.iter() {
            if cat.len() > Self::MAX_CATEGORY_LEN {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
            }
        }

        if price < 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
        }

        if content_hash.to_array().iter().all(|&b| b == 0) {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
        }

        // A price of exactly 0 is a valid free course. Any non-zero price
        // must be denominated in stroops at the token's expected 7-decimal
        // precision — reject values so small or so large that they signal
        // the price was entered in the wrong unit.
        if price != 0
            && (price < Self::MIN_COURSE_PRICE_STROOPS || price > Self::MAX_COURSE_PRICE_STROOPS)
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
        }

        if env
            .storage()
            .persistent()
            .has(&DataKey::Course(course_id.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::CourseAlreadyRegistered);
        }

        // Check if this course ID was previously used and is still within
        // the archival cooldown period. This prevents confusion where a new
        // course inherits the identity of an archived one.
        if let Some(old_course) = env
            .storage()
            .persistent()
            .get::<DataKey, Course>(&DataKey::ArchivedCourse(course_id.clone()))
        {
            if let Some(archived_ledger) = old_course.archived_at_ledger {
                let current_ledger = env.ledger().sequence();
                if current_ledger < archived_ledger + Self::ARCHIVE_COOLDOWN_LEDGERS {
                    soroban_sdk::panic_with_error!(&env, Error::CourseIdInCooldown);
                }
            }
        }

        let max_courses: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxCoursesPerInstructor)
            .unwrap_or(50);

        // A stored limit of 0 would block every instructor from registering
        // (instructor_course_count >= 0 is always true). Reject it defensively so a
        // misconfigured update_max_courses_limit(0) cannot silently freeze
        // all registrations; use a positive limit instead.
        if max_courses == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidMaxCoursesLimit);
        }

        // Persistent per-instructor count. This also performs the one-time
        // migration of a legacy InstructorCourseList Vec so the next course
        // is appended at the correct index (#396).
        let instructor_course_count = Self::instructor_course_index_count(&env, &instructor);
        let course_count_key = DataKey2::InstructorCourseCountPersistent(instructor.clone());

        if instructor_course_count >= max_courses {
            soroban_sdk::panic_with_error!(&env, Error::InstructorCourseLimitReached);
        }

        let pending_count_key = DataKey2::InstructorPendingCountPersistent(instructor.clone());
        let current_pending_count = Self::read_instructor_pending_course_count(&env, &instructor);

        if current_pending_count >= Self::effective_max_pending_courses(&env, max_courses) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorCourseLimitReached);
        }

        // Validate against the same fee source-of-truth that deduct_fee()
        // uses at enrollment: the per-token `FeeConfig(token)`, falling back
        // to `DefaultFee`. Validating against `DefaultFee` alone would accept
        // overrides below a higher per-token rate (or reject overrides above
        // a lower one) that enrollment would never actually charge.
        let token_fee_bps = Self::get_fee_config(env.clone(), token.clone()).fee_bps;

        let fee = if platform_fee_pct == 0 {
            // Snapshot of the live token rate, rounded up to whole percent.
            // Informational only — with no override, enrollment always
            // follows the live FeeConfig(token) / DefaultFee.
            token_fee_bps.div_ceil(100)
        } else {
            if platform_fee_pct > 100 {
                soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
            }
            if platform_fee_pct * 100 < token_fee_bps {
                soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
            }
            platform_fee_pct
        };

        let min_completion_ledgers: u32 = env
            .storage()
            .instance()
            .get(&DataKey2::DefaultMinCompletionLedgers)
            .unwrap_or(0);

        let course = Course {
            id: course_id.clone(),
            instructor: instructor.clone(),
            price,
            pending_price: None,
            pending_price_effective_ledger: None,
            platform_fee_percent: fee,
            token,
            total_enrollments: 0,
            active_enrollments: 0,
            total_earned: 0,
            total_refunded: 0,
            refund_count: 0,
            status: CourseStatus::Pending,
            created_at_ledger: env.ledger().sequence(),
            max_capacity,
            capacity_mode: CapacityMode::Lifetime,
            enrollment_start_ledger: None,
            enrollment_expiry_ledgers: None,
            min_completion_ledgers,
            version: 1,
            last_updated_ledger: env.ledger().sequence(),
            expires_at_ledger: None,
            content_hash,
            max_certificates: None,
            certificates_issued: 0,
            certificates_revoked: 0,
            prerequisite_course_ids: Vec::new(&env),
            archived_at_ledger: None,
            categories,
            co_instructors: Vec::new(&env),
            paused_by: PausedBy::None,
            total_checkpoints: 0,
            language: None,
            token_prices: Vec::new(&env),
        };

        Self::persist(&env, &DataKey::Course(course_id.clone()), &course);
        Self::save_course_terms(&env, &course);
        // Course IDs may be registered again after archival; keep revisions monotonic.
        content_history::append(&env, &course_id, &course.content_hash);
        Self::adjust_course_status_count(&env, &CourseStatus::Pending, 1);

        // Append to the indexed on-chain catalog. Only two fixed-size entries
        // are written, so registration cost is independent of catalog size (#395).
        let catalog_count = Self::course_catalog_count(&env);
        Self::persist(&env, &DataKey2::CourseIndex(catalog_count), &course_id);
        Self::persist(&env, &DataKey2::CourseCount, &(catalog_count + 1));

        Self::persist(&env, &course_count_key, &(instructor_course_count + 1));
        Self::persist(&env, &pending_count_key, &(current_pending_count + 1));

        // Append to the instructor's indexed course list (#396).
        Self::persist(
            &env,
            &DataKey2::InstructorCourseIndex(instructor.clone(), instructor_course_count),
            &course_id,
        );

        // Add instructor to the global registry (indexed) if this is their
        // first course and they did not already register a profile (#997).
        Self::ensure_instructor_indexed(&env, &instructor);

        // Topics stay `(course_registered, course_id)` so existing course-scoped
        // subscriptions keep working; the data payload now carries everything
        // an indexer needs without a get_course() round trip (#388).
        env.events().publish(
            (Symbol::new(&env, "course_registered"), course_id.clone()),
            (
                course_id.clone(),
                instructor.clone(),
                price,
                course.token.clone(),
                fee,
                env.ledger().sequence(),
                Self::instructor_verification_level(&env, &instructor),
            ),
        );

        course_id
    }

    /// Admin-only: assign a registered approver to review a pending course by a deadline.
    ///
    /// # Arguments
    /// - `admin`           — must be an admin; will have `require_auth()` called
    /// - `course_id`       — the course to assign (must exist and be Pending)
    /// - `approver`        — a registered approver address
    /// - `deadline_ledger` — ledger sequence by which the review must be completed
    pub fn assign_approver(
        env: Env,
        admin: Address,
        course_id: String,
        approver: Address,
        deadline_ledger: u32,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "assign_approver");
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if course.status != CourseStatus::Pending {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotPending);
        }
        if !Self::is_approver(&env, &approver) {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        let ledger_seq = env.ledger().sequence();
        let assignment = ApproverAssignment {
            approver: approver.clone(),
            deadline_ledger,
            assigned_at_ledger: ledger_seq,
        };
        Self::persist(&env, &DataKey2::ApproverAssignment(course_id.clone()), &assignment);

        env.events().publish(
            (Symbol::new(&env, "approver_assigned"), course_id.clone()),
            (course_id, approver, deadline_ledger, ledger_seq),
        );
    }

    /// Returns the approver assignment for a course, if one exists.
    pub fn get_approver_assignment(env: Env, course_id: String) -> Option<ApproverAssignment> {
        env.storage()
            .persistent()
            .get::<DataKey2, ApproverAssignment>(&DataKey2::ApproverAssignment(course_id))
    }

    /// Returns `true` if an assignment exists for the course, the course is still Pending,
    /// and the current ledger sequence exceeds the assignment's `deadline_ledger`.
    pub fn is_review_overdue(env: Env, course_id: String) -> bool {
        if let Some(assignment) = env
            .storage()
            .persistent()
            .get::<DataKey2, ApproverAssignment>(&DataKey2::ApproverAssignment(course_id.clone()))
        {
            if env.ledger().sequence() > assignment.deadline_ledger {
                if let Some(course) = Self::get_course_internal(&env, &course_id) {
                    return course.status == CourseStatus::Pending;
                }
            }
        }
        false
    }

    /// Create a new course by copying settings from an existing source course.
    ///
    /// Allows an instructor to start a new edition of a course without re-entering
    /// all settings from scratch. The new course starts in Pending status with zero
    /// enrollments and must go through the normal approval flow. Co-instructors and
    /// enrollment data are not copied.
    ///
    /// # Arguments
    /// - `instructor` — must be the owner of the source course
    /// - `source_id`  — the existing course to copy settings from
    /// - `new_id`     — the new course ID for the cloned edition
    ///
    /// # Returns
    /// The validated new course ID.
    ///
    /// Emits `course_cloned` with `(new_id, source_id, instructor, ledger_seq)`.
    pub fn clone_course(
        env: Env,
        instructor: Address,
        source_id: String,
        new_id: String,
    ) -> String {
        instructor.require_auth();

        // Load source course — error if not found.
        let source: Course = env
            .storage()
            .persistent()
            .get(&DataKey::Course(source_id.clone()))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        // Only the course owner can clone it.
        if source.instructor != instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        // Validate and normalise the new course ID.
        let new_id = Self::validate_course_id(&env, &new_id);

        // Reject if the new ID is already in use.
        if env
            .storage()
            .persistent()
            .has(&DataKey::Course(new_id.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::CourseAlreadyRegistered);
        }

        // Check archival cooldown — same logic as register_course.
        if let Some(old_course) = env
            .storage()
            .persistent()
            .get::<DataKey, Course>(&DataKey::ArchivedCourse(new_id.clone()))
        {
            if let Some(archived_ledger) = old_course.archived_at_ledger {
                let current_ledger = env.ledger().sequence();
                if current_ledger < archived_ledger + Self::ARCHIVE_COOLDOWN_LEDGERS {
                    soroban_sdk::panic_with_error!(&env, Error::CourseIdInCooldown);
                }
            }
        }

        // Reject if instructor is frozen.
        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        // Enforce instructor course limits — same checks as register_course.
        let max_courses: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxCoursesPerInstructor)
            .unwrap_or(50);

        if max_courses == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidMaxCoursesLimit);
        }

        let instructor_course_count = Self::instructor_course_index_count(&env, &instructor);

        if instructor_course_count >= max_courses {
            soroban_sdk::panic_with_error!(&env, Error::InstructorCourseLimitReached);
        }

        let current_pending_count = Self::read_instructor_pending_course_count(&env, &instructor);

        if current_pending_count >= Self::effective_max_pending_courses(&env, max_courses) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorCourseLimitReached);
        }

        // Reject if the platform is paused.
        Self::require_not_paused(&env);

        // Build the new course, copying settings from the source and resetting
        // all counters, status, and per-edition fields.
        let new_course = Course {
            id: new_id.clone(),
            instructor: instructor.clone(),
            status: CourseStatus::Pending,
            total_enrollments: 0,
            active_enrollments: 0,
            total_earned: 0,
            total_refunded: 0,
            refund_count: 0,
            created_at_ledger: env.ledger().sequence(),
            last_updated_ledger: env.ledger().sequence(),
            version: 1,
            archived_at_ledger: None,
            certificates_issued: 0,
            certificates_revoked: 0,
            enrollment_start_ledger: None,
            co_instructors: Vec::new(&env),
            paused_by: PausedBy::None,
            pending_price: None,
            pending_price_effective_ledger: None,
            // Copied from source
            price: source.price,
            platform_fee_percent: source.platform_fee_percent,
            token: source.token.clone(),
            max_capacity: source.max_capacity,
            capacity_mode: source.capacity_mode.clone(),
            enrollment_expiry_ledgers: source.enrollment_expiry_ledgers,
            min_completion_ledgers: source.min_completion_ledgers,
            expires_at_ledger: source.expires_at_ledger,
            content_hash: source.content_hash.clone(),
            max_certificates: source.max_certificates,
            prerequisite_course_ids: source.prerequisite_course_ids.clone(),
            categories: source.categories.clone(),
            total_checkpoints: source.total_checkpoints,
            language: source.language.clone(),
            token_prices: source.token_prices.clone(),
        };

        // Persist the new course.
        Self::persist(&env, &DataKey::Course(new_id.clone()), &new_course);
        Self::save_course_terms(&env, &new_course);
        content_history::append(&env, &new_id, &new_course.content_hash);
        Self::adjust_course_status_count(&env, &CourseStatus::Pending, 1);

        // Append to the indexed on-chain catalog.
        let catalog_count = Self::course_catalog_count(&env);
        Self::persist(&env, &DataKey2::CourseIndex(catalog_count), &new_id);
        Self::persist(&env, &DataKey2::CourseCount, &(catalog_count + 1));

        // Update instructor course counts and index.
        let course_count_key = DataKey2::InstructorCourseCountPersistent(instructor.clone());
        let pending_count_key = DataKey2::InstructorPendingCountPersistent(instructor.clone());
        Self::persist(&env, &course_count_key, &(instructor_course_count + 1));
        Self::persist(&env, &pending_count_key, &(current_pending_count + 1));
        Self::persist(
            &env,
            &DataKey2::InstructorCourseIndex(instructor.clone(), instructor_course_count),
            &new_id,
        );

        // Register instructor in the global registry if this is their first course.
        Self::ensure_instructor_indexed(&env, &instructor);

        // Emit course_cloned event.
        env.events().publish(
            (Symbol::new(&env, "course_cloned"), new_id.clone()),
            (
                new_id.clone(),
                source_id.clone(),
                instructor.clone(),
                env.ledger().sequence(),
            ),
        );

        new_id
    }

    /// Admin or approved approver approves a Pending course, making it Active and enrollable.
    ///
    /// # Arguments
    /// - `caller`    — must be admin or an approved approver
    /// - `course_id` — the course to approve
    ///
    /// # High-value course two-approval flow
    ///
    /// When `set_high_value_course_threshold` has set a threshold and the
    /// course price meets or exceeds it, two **distinct** admins or approvers
    /// must each call `approve_course` before the course becomes Active:
    ///
    /// 1. The first caller's address is recorded in persistent storage.
    ///    The function returns without changing the course status.
    /// 2. A second, different caller completes the approval; the pending record
    ///    is cleared and the course moves to Active.
    ///
    /// If the same address calls twice, the contract panics with
    /// `Error::HighValueApprovalConflict` (code 18). Rejecting the course or
    /// re-registering it clears the pending record so the sequence restarts.
    pub fn approve_course(env: Env, caller: Address, course_id: String) {
        Self::approve_course_internal(&env, &caller, &course_id, None, false);
    }

    /// Admin or approved approver approves a Pending course with an optional
    /// 32-byte review note hash stored for the instructor and emitted in `course_approved`.
    pub fn approve_course_with_note(
        env: Env,
        caller: Address,
        course_id: String,
        review_note_hash: Option<BytesN<32>>,
    ) {
        Self::approve_course_internal(&env, &caller, &course_id, review_note_hash, true);
    }

    fn approve_course_internal(
        env: &Env,
        caller: &Address,
        course_id: &String,
        review_note_hash: Option<BytesN<32>>,
        include_note_in_event: bool,
    ) {
        caller.require_auth();
        Self::require_moderator_or_admin_or_approver(&env, &caller, "approve_course");
        // If a specific approver is assigned, only that approver or admin may decide.
        if let Some(assignment) = env
            .storage()
            .persistent()
            .get::<DataKey2, ApproverAssignment>(&DataKey2::ApproverAssignment(course_id.clone()))
        {
            if !Self::is_admin(env, caller) && *caller != assignment.approver {
                soroban_sdk::panic_with_error!(env, Error::Unauthorized);
            }
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let mut course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CourseNotFound));

        if course.status != CourseStatus::Pending {
            soroban_sdk::panic_with_error!(env, Error::CourseNotPending);
        }

        // #380 — Reject approval if the course's token is no longer (or never
        // was) on the whitelist.  Without this guard a course could become
        // Active while its token is unapproved, making every subsequent
        // enrollment fail with "course token is not approved".
        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(course.token.clone()))
        {
            soroban_sdk::panic_with_error!(env, Error::CourseNotAvailable);
        }

        // Enforce governance window: approve_course cannot be called
        // immediately after init(). This ensures there's a review period
        // where the community can observe admin actions before the platform
        // starts accepting courses.
        if let Some(init_ledger) = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::InitLedger)
        {
            let min_delay = env
                .storage()
                .instance()
                .get::<DataKey, u32>(&DataKey::MinReviewDelay)
                .unwrap_or(0);
            let elapsed = env
                .ledger()
                .sequence()
                .checked_sub(init_ledger)
                .unwrap_or(0);
            if elapsed < min_delay {
                soroban_sdk::panic_with_error!(env, Error::GovernanceWindowNotElapsed);
            }
        }

        let delay = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::MinReviewDelay)
            .unwrap_or(0);

        let elapsed = env
            .ledger()
            .sequence()
            .checked_sub(course.created_at_ledger)
            .unwrap_or(0);

        if elapsed < delay {
            soroban_sdk::panic_with_error!(env, Error::GovernanceWindowNotElapsed);
        }

        if Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        // Issue 167: High-value course co-signature
        let threshold: Option<i128> = env
            .storage()
            .instance()
            .get(&DataKey2::HighValueCourseThreshold);
        if let Some(threshold_val) = threshold {
            if course.price >= threshold_val {
                let approval_key = DataKey2::HighValueCourseApproval(course_id.clone());
                let prior_approver: Option<Address> = env.storage().persistent().get(&approval_key);
                match prior_approver {
                    None => {
                        // Record first approval and return — need a second admin.
                        // Use persistent storage so the pending approval survives instance TTL bumps.
                        Self::persist(&env, &approval_key, caller);
                        return;
                    }
                    Some(ref prior) if prior == caller => {
                        soroban_sdk::panic_with_error!(env, Error::HighValueApprovalConflict);
                    }
                    Some(_) => {
                        // Different admin — proceed and clear the approval key.
                        env.storage().persistent().remove(&approval_key);
                    }
                }
            }
        }

        course.status = CourseStatus::Active;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(env, course_id, &course);
        Self::store_review_note_hash(env, course_id, &review_note_hash);
        Self::move_course_status_count(env, &CourseStatus::Pending, &CourseStatus::Active);

        let pending_key = DataKey2::InstructorPendingCountPersistent(course.instructor.clone());
        let pending_count = Self::read_instructor_pending_course_count(env, &course.instructor);
        let new_pending_count = pending_count
            .checked_sub(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CounterUnderflow));
        Self::persist(&env, &pending_key, &new_pending_count);

        let ledger_seq = env.ledger().sequence();
        if include_note_in_event {
            env.events().publish(
                (Symbol::new(env, "course_approved"), course_id.clone()),
                (
                    course_id.clone(),
                    course.instructor,
                    caller.clone(),
                    ledger_seq,
                    review_note_hash,
                ),
            );
        } else {
            env.events().publish(
                (Symbol::new(env, "course_approved"), course_id.clone()),
                (
                    course_id.clone(),
                    course.instructor,
                    caller.clone(),
                    ledger_seq,
                ),
            );
        }
    }

    /// Admin or approved approver rejects a Pending course, transitioning it to Rejected status.
    ///
    /// # Arguments
    /// - `caller`    — must be admin or an approved approver
    /// - `course_id` — the course to reject
    /// - `reason`    — rejection reason (e.g., "CONTENT_POLICY_VIOLATION", "DUPLICATE_COURSE")
    /// Sets the price threshold above which a course requires two different admins
    /// to approve (co-signature). Issue #167.
    pub fn set_high_value_course_threshold(env: Env, admin: Address, threshold: i128) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_high_value_course_threshold");
        if threshold <= 0 {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }
        let old_threshold: Option<i128> = env
            .storage()
            .instance()
            .get(&DataKey2::HighValueCourseThreshold);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey2::HighValueCourseThreshold, &threshold);

        env.events().publish(
            (Symbol::new(&env, "high_value_threshold_set"), admin.clone()),
            (admin.clone(), threshold, env.ledger().sequence()),
        );
        let ledger_seq = env.ledger().sequence();
        let key = Symbol::new(&env, "high_value_course_threshold");
        env.events().publish(
            (Symbol::new(&env, "config_updated"), key.clone()),
            (key, admin, ledger_seq, old_threshold, threshold),
        );
    }

    /// Return the price threshold above which a course requires two admins
    /// to approve it (co-signature). Issue #167.
    ///
    /// The threshold is configured by `set_high_value_course_threshold` and is
    /// denominated in the smallest unit of the course's payment token. When it
    /// is unset, high-value co-signature approval is not enforced.
    ///
    /// # Arguments
    /// - `env` — the contract environment (implicit; no caller arguments)
    ///
    /// # Returns
    /// `Some(threshold)` when a threshold has been configured, otherwise
    /// `None`.
    ///
    /// # Authorization
    /// Permissionless read-only view; no signature or role is required.
    ///
    /// # Errors
    /// None. This function never panics.
    ///
    /// # Events
    /// Emits no events. The related `high_value_threshold_set` event is
    /// emitted by `set_high_value_course_threshold`.
    pub fn get_high_value_course_threshold(env: Env) -> Option<i128> {
        env.storage()
            .instance()
            .get(&DataKey2::HighValueCourseThreshold)
    }

    /// Reject a pending course and release its instructor's total and pending course slots.
    ///
    /// # Arguments
    /// - `caller` — registered admin or approved approver; it must authorize this call.
    /// - `course_id` — identifier of the pending course to reject.
    /// - `reason` — reason recorded in the rejection event.
    ///
    /// # Authorization
    /// Requires an admin or approved approver. An admin must have an unexpired role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `caller` is neither an admin nor an approver.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `CourseNotFound` (7) if the course does not exist.
    /// - `CourseNotPending` (17) if the course is not pending review.
    /// - `CounterUnderflow` (19) if an instructor course counter cannot be decremented.
    ///
    /// # Events
    /// Emits `course_rejected` with the course, instructor, caller, reason, and ledger.
    pub fn reject_course(env: Env, caller: Address, course_id: String, reason: String) {
        Self::reject_course_internal(&env, &caller, &course_id, &reason, None, false);
    }

    /// Admin or approved approver rejects a Pending course with an optional
    /// 32-byte review note hash stored for the instructor and emitted in `course_rejected`.
    pub fn reject_course_with_note(
        env: Env,
        caller: Address,
        course_id: String,
        reason: String,
        review_note_hash: Option<BytesN<32>>,
    ) {
        Self::reject_course_internal(&env, &caller, &course_id, &reason, review_note_hash, true);
    }

    fn reject_course_internal(
        env: &Env,
        caller: &Address,
        course_id: &String,
        reason: &String,
        review_note_hash: Option<BytesN<32>>,
        include_note_in_event: bool,
    ) {
        caller.require_auth();
        Self::require_moderator_or_admin_or_approver(&env, &caller, "reject_course");
        // If an approver assignment exists, only the assigned approver or admin may decide.
        if let Some(assignment) = env.storage().persistent().get::<DataKey2, ApproverAssignment>(&DataKey2::ApproverAssignment(course_id.clone())) {
            if !Self::is_admin(env, caller) && *caller != assignment.approver {
                soroban_sdk::panic_with_error!(env, Error::Unauthorized);
            }
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let mut course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CourseNotFound));

        if course.status != CourseStatus::Pending {
            soroban_sdk::panic_with_error!(env, Error::CourseNotPending);
        }

        course.status = CourseStatus::Rejected;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(env, course_id, &course);
        Self::store_review_note_hash(env, course_id, &review_note_hash);
        Self::move_course_status_count(env, &CourseStatus::Pending, &CourseStatus::Rejected);

        // Clear any pending high-value approval so a later re-registration
        // cannot inherit a stale first-approval from the rejected state.
        env.storage()
            .persistent()
            .remove(&DataKey2::HighValueCourseApproval(course_id.clone()));

        // #376 — Decrement the total course count so a rejected course does
        // not permanently occupy a slot against MaxCoursesPerInstructor.
        let count_key = DataKey2::InstructorCourseCountPersistent(course.instructor.clone());
        let count = Self::read_instructor_course_count(env, &course.instructor);
        let new_count = count
            .checked_sub(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CounterUnderflow));
        Self::persist(&env, &count_key, &new_count);

        // The course was Pending when rejected, so also release the pending slot.
        let pending_key = DataKey2::InstructorPendingCountPersistent(course.instructor.clone());
        let pending_count = Self::read_instructor_pending_course_count(env, &course.instructor);
        let new_pending_count = pending_count
            .checked_sub(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CounterUnderflow));
        Self::persist(&env, &pending_key, &new_pending_count);

        let ledger_seq = env.ledger().sequence();
        if include_note_in_event {
            env.events().publish(
                (Symbol::new(env, "course_rejected"), course_id.clone()),
                (
                    course_id.clone(),
                    course.instructor,
                    caller.clone(),
                    reason.clone(),
                    ledger_seq,
                    review_note_hash,
                ),
            );
        } else {
            env.events().publish(
                (Symbol::new(env, "course_rejected"), course_id.clone()),
                (
                    course_id.clone(),
                    course.instructor,
                    caller.clone(),
                    reason.clone(),
                    ledger_seq,
                ),
            );
        }
    }

    /// Instructor resubmits a Rejected course for review, moving it back to
    /// Pending and resetting the governance review clock.
    ///
    /// This avoids burning the original course ID: the instructor keeps their
    /// existing backend record and simply re-enters the approval queue.
    ///
    /// # Arguments
    /// - `instructor` — must be the course owner and must sign
    /// - `course_id`  — the previously-rejected course to resubmit
    pub fn resubmit_course(env: Env, instructor: Address, course_id: String) {
        Self::require_not_paused(&env);
        instructor.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if course.instructor != instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if course.status != CourseStatus::Rejected {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotPending);
        }

        // Check the pending slot limit before re-entering the queue.
        let max_courses: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxCoursesPerInstructor)
            .unwrap_or(50);
        let current_pending = Self::read_instructor_pending_course_count(&env, &instructor);
        if current_pending >= max_courses {
            soroban_sdk::panic_with_error!(&env, Error::InstructorCourseLimitReached);
        }

        // Also reclaim the total-count slot (rejected courses don't consume a
        // slot against MaxCoursesPerInstructor, so this re-registers the course
        // in the live count).
        let current_count = Self::read_instructor_course_count(&env, &instructor);
        if current_count >= max_courses {
            soroban_sdk::panic_with_error!(&env, Error::InstructorCourseLimitReached);
        }

        // Reset the review clock so the MinReviewDelay governance window is
        // measured from the resubmission, not the original registration.
        course.status = CourseStatus::Pending;
        course.created_at_ledger = env.ledger().sequence();
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist(&env, &DataKey::Course(course_id.clone()), &course);
        Self::move_course_status_count(&env, &CourseStatus::Rejected, &CourseStatus::Pending);

        // Increment both the total and pending counters.
        let count_key = DataKey2::InstructorCourseCountPersistent(instructor.clone());
        Self::persist(&env, &count_key, &(current_count + 1));

        let pending_key = DataKey2::InstructorPendingCountPersistent(instructor.clone());
        Self::persist(&env, &pending_key, &(current_pending + 1));

        env.events().publish(
            (Symbol::new(&env, "course_resubmitted"), course_id.clone()),
            (course_id, instructor, env.ledger().sequence()),
        );
    }

    /// Instructor, admin, or moderator pauses a course.
    /// Existing enrollments are unaffected — students can still access content.
    /// New enrollments are blocked until the course is unpaused.
    pub fn pause_course(env: Env, caller: Address, course_id: String) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;
        let is_moderator = Self::is_moderator(&env, &caller);

        if !is_admin && !is_instructor && !is_moderator {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if is_admin {
            Self::require_admin(&env, &caller, "pause_course");
        }

        if !is_admin
            && is_instructor
            && Self::is_instructor_frozen_internal(&env, &course.instructor)
        {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if course.status != CourseStatus::Active {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotActive);
        }

        course.status = CourseStatus::Paused;
        course.paused_by = if is_admin {
            PausedBy::Admin
        } else if is_moderator {
            PausedBy::Moderator
        } else {
            PausedBy::Instructor
        };
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);
        Self::move_course_status_count(&env, &CourseStatus::Active, &CourseStatus::Paused);

        env.events().publish(
            (Symbol::new(&env, "course_paused"), course_id.clone()),
            (
                course_id,
                CourseStatus::Paused,
                caller,
                env.ledger().sequence(),
            ),
        );
    }

    /// Restore a paused course to Active.
    ///
    /// # Arguments
    /// - `caller` — course instructor, admin, or moderator; it must authorize this call.
    /// - `course_id` — identifier of the paused course to resume.
    ///
    /// # Authorization
    /// Requires the instructor, an active admin, or a moderator. Only an admin or
    /// moderator may undo a pause made by an admin or moderator. A frozen instructor
    /// cannot resume their own course.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `caller` lacks permission to resume the course.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `InstructorFrozen` (8) if a frozen instructor attempts to resume it.
    /// - `CourseNotFound` (7) if the course does not exist.
    /// - `CourseNotPaused` (21) if the course is not paused.
    ///
    /// # Events
    /// Emits `course_unpaused` with the course, Active status, caller, and ledger.
    pub fn unpause_course(env: Env, caller: Address, course_id: String) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;
        let is_moderator = Self::is_moderator(&env, &caller);

        if !is_admin && !is_instructor && !is_moderator {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if is_admin {
            Self::require_admin(&env, &caller, "unpause_course");
        }

        // A frozen instructor must not be able to undo the pause themselves.
        if !is_admin
            && is_instructor
            && Self::is_instructor_frozen_internal(&env, &course.instructor)
        {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if course.status != CourseStatus::Paused {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotPaused);
        }

        if (course.paused_by == PausedBy::Admin || course.paused_by == PausedBy::Moderator)
            && !is_admin
            && !is_moderator
        {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        course.status = CourseStatus::Active;
        course.paused_by = PausedBy::None;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);
        Self::move_course_status_count(&env, &CourseStatus::Paused, &CourseStatus::Active);

        env.events().publish(
            (Symbol::new(&env, "course_unpaused"), course_id.clone()),
            (
                course_id,
                CourseStatus::Active,
                caller,
                env.ledger().sequence(),
            ),
        );
    }

    /// Transfer course ownership from the current instructor to a new instructor.
    ///
    /// Only the current instructor may initiate the transfer, and the platform
    /// admin must co-approve in the same invocation. The course record is
    /// updated in place: enrollment history, earnings already credited to the
    /// previous instructor, and all other course state are left untouched.
    /// The course is neither archived nor re-registered.
    ///
    /// # Arguments
    /// - `instructor`     — current course instructor (must sign)
    /// - `admin`          — platform admin (must sign; co-approval)
    /// - `course_id`      — the course to transfer
    /// - `new_instructor` — address that will become the course instructor
    pub fn transfer_course(
        env: Env,
        instructor: Address,
        admin: Address,
        course_id: String,
        new_instructor: Address,
    ) {
        instructor.require_auth();
        admin.require_auth();
        new_instructor.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if instructor != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        Self::require_admin(&env, &admin, "transfer_course");
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        if new_instructor == course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseTransfer);
        }

        // Reject addresses that must not become instructor: admin, treasury,
        // or any existing co-instructor (who would otherwise be paid twice).
        if Self::is_admin(&env, &new_instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseTransfer);
        }
        let treasury = Self::read_treasury(&env);
        if new_instructor == treasury {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseTransfer);
        }
        for co in course.co_instructors.iter() {
            if co.address == new_instructor {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCourseTransfer);
            }
        }

        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if Self::is_instructor_frozen_internal(&env, &new_instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        let max_courses: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxCoursesPerInstructor)
            .unwrap_or(50);

        let new_count_key = DataKey2::InstructorCourseCountPersistent(new_instructor.clone());
        let new_count = Self::instructor_course_index_count(&env, &new_instructor);
        if new_count >= max_courses {
            soroban_sdk::panic_with_error!(&env, Error::InstructorCourseLimitReached);
        }

        if course.status == CourseStatus::Pending {
            let new_pending = Self::read_instructor_pending_course_count(&env, &new_instructor);
            if new_pending >= Self::effective_max_pending_courses(&env, max_courses) {
                soroban_sdk::panic_with_error!(&env, Error::InstructorCourseLimitReached);
            }
        }

        let previous_instructor = course.instructor.clone();

        course.instructor = new_instructor.clone();
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        let old_count_key = DataKey2::InstructorCourseCountPersistent(previous_instructor.clone());
        let old_count = Self::read_instructor_course_count(&env, &previous_instructor);
        let decremented_old = old_count
            .checked_sub(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));
        Self::persist(&env, &old_count_key, &decremented_old);
        Self::persist(&env, &new_count_key, &(new_count + 1));

        if course.status == CourseStatus::Pending {
            let old_pending_key =
                DataKey2::InstructorPendingCountPersistent(previous_instructor.clone());
            let old_pending =
                Self::read_instructor_pending_course_count(&env, &previous_instructor);
            let decremented_pending = old_pending
                .checked_sub(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));
            Self::persist(&env, &old_pending_key, &decremented_pending);

            let new_pending_key =
                DataKey2::InstructorPendingCountPersistent(new_instructor.clone());
            let new_pending = Self::read_instructor_pending_course_count(&env, &new_instructor);
            Self::persist(&env, &new_pending_key, &(new_pending + 1));
        }

        // The previous instructor's list is append-only (it records every
        // course they ever registered). Append the course to the new
        // instructor's indexed list so they can query it going forward (#396).
        Self::persist(
            &env,
            &DataKey2::InstructorCourseIndex(new_instructor.clone(), new_count),
            &course_id,
        );

        env.events().publish(
            (Symbol::new(&env, "course_transferred"), course_id.clone()),
            (
                course_id,
                previous_instructor,
                new_instructor,
                admin,
                env.ledger().sequence(),
            ),
        );
    }

    /// Admin archives a course permanently and optionally issues refunds.
    /// This is the primary refund mechanism in Hamplard — only admins can initiate refunds.
    ///
    /// **Refund Behavior:**
    /// - If `students_to_refund` is provided, the contract refunds each listed student
    ///   their full enrollment amount (both platform fee and instructor share)
    /// - Only incomplete enrollments are refunded (where `completed == false`)
    /// - Refunds are proportionally sourced from the platform treasury and instructor account
    /// - There is no time window restriction — refunds can be issued at any point
    ///   so long as the course is paused before archiving
    ///
    /// **Multi-admin Authorization:**
    /// Both `admin1` and `admin2` must sign this transaction (multi-sig requirement).
    /// This prevents a single compromised admin from unilaterally refunding or archiving courses.
    ///
    /// **Course State Requirement:**
    /// The course must be in `Paused` status before archiving. This is a safety mechanism
    /// to prevent accidental archive of active courses. Pause first, then archive.
    ///
    /// # Arguments
    /// - `admin1`              — primary admin address (must sign)
    /// - `admin2`              — secondary admin address (must sign)
    /// - `course_id`           — the course to archive
    /// - `students_to_refund`  — optional list of student addresses to refund
    pub fn archive_course(
        env: Env,
        admin1: Address,
        admin2: Address,
        course_id: String,
        students_to_refund: Option<Vec<Address>>,
    ) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if !matches!(
            &course.status,
            &CourseStatus::Paused | &CourseStatus::Pending | &CourseStatus::Rejected
        ) {
            soroban_sdk::panic_with_error!(&env, Error::CourseMustBePausedToArchive);
        }

        if let Some(ref students) = students_to_refund {
            if students.len() > Self::MAX_STUDENTS_TO_REFUND {
                soroban_sdk::panic_with_error!(&env, Error::TooManyRefundStudents);
            }
        }

        let mut refund_count = 0u32;
        let mut total_refunded = 0i128;

        if let Some(ref students) = students_to_refund {
            for student in students.iter() {
                let enrollment_key = DataKey::Enrollment(student.clone(), course_id.clone());
                if env.storage().persistent().has(&enrollment_key) {
                    let enrollment: Enrollment = env
                        .storage()
                        .persistent()
                        .get(&enrollment_key)
                        .unwrap_or_else(|| {
                            soroban_sdk::panic_with_error!(&env, Error::InconsistentState)
                        });

                    if !enrollment.completed && !enrollment.is_refunded {
                        let breakdown = Self::refund_enrollment(&env, &mut course, &student, None);

                        refund_count = refund_count.checked_add(1).unwrap_or_else(|| {
                            soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                        });
                        total_refunded = total_refunded
                            .checked_add(breakdown.refund_amount)
                            .unwrap_or_else(|| {
                                soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                            });

                        let mut stats = Self::read_course_stats(&env, &course_id, &course);
                        // Capacity is a lifetime cap on non-refunded
                        // enrollments, so a refund releases the seat. (#324)
                        if stats.total_enrollments > 0 {
                            stats.total_enrollments -= 1;
                        }
                        stats.total_earned = stats
                            .total_earned
                            .checked_sub(breakdown.refund_amount)
                            .unwrap_or_else(|| {
                                soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow)
                            });
                        stats.total_refunds = stats.total_refunds.checked_add(1).unwrap_or_else(|| {
                            soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                        });
                        stats.total_refunded = stats
                            .total_refunded
                            .checked_add(breakdown.refund_amount)
                            .unwrap_or_else(|| {
                                soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                            });
                        stats.net_revenue = stats.total_earned;
                        Self::record_course_revenue(
                            &env,
                            &mut stats,
                            &enrollment.payment_token,
                            0,
                            breakdown.refund_amount,
                        );
                        Self::write_course_stats(&env, &course_id, &stats);
                        course.active_enrollments = stats.active_enrollments;
                        course.total_enrollments = stats.total_enrollments;
                        course.total_earned = stats.total_earned;

                        // Decrement total_students in InstructorStats so
                        // archive-refunded enrollments no longer count toward
                        // the instructor's reputation. (#323)
                        Self::update_instructor_stats(&env, &course.instructor, |s| {
                            s.total_students = s.total_students.saturating_sub(1);
                        });
                        Self::increment_reputation_refund(&env, &course.instructor);

                        Self::emit_refund_issued(
                            &env,
                            &course_id,
                            &student,
                            breakdown.refund_amount,
                            breakdown.platform_refund,
                            breakdown.instructor_refund,
                        );

                        // Resolve any pending refund request so it cannot get stuck
                        // in Pending after archive_course() refunds and removes the
                        // enrollment. (#321)
                        let refund_req_key =
                            DataKey::RefundRequest(student.clone(), course_id.clone());
                        if let Some(mut refund_req) = env
                            .storage()
                            .persistent()
                            .get::<DataKey, RefundRequest>(&refund_req_key)
                        {
                            if refund_req.status == RefundStatus::Pending {
                                refund_req.status = RefundStatus::Approved;
                                refund_req.refund_amount = Some(breakdown.refund_amount);
                                Self::persist(&env, &refund_req_key, &refund_req);
                            }
                        }

                        Self::promote_from_waitlist(&env, &course_id);
                    }
                }
            }
        }

        // Record this batch's refunds in the course's cumulative stats.
        if refund_count > 0 {
            course.refund_count = course
                .refund_count
                .checked_add(refund_count)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
            course.total_refunded = course
                .total_refunded
                .checked_add(total_refunded)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        }

        // Only archive when there are no remaining active enrollments.
        // If students remain enrolled, persist the decremented counts so
        // follow-up refund batches observe the updated course state.
        if course.active_enrollments > 0 {
            Self::persist_course(&env, &course_id, &course);
            return;
        }

        // #376 — Capture the status before we overwrite it; we need to know
        // whether to also release the pending slot.
        let pre_archive_status = course.status.clone();

        course.status = CourseStatus::Archived;
        course.archived_at_ledger = Some(env.ledger().sequence());
        course.last_updated_ledger = env.ledger().sequence();
        Self::move_course_status_count(&env, &pre_archive_status, &CourseStatus::Archived);

        // Clear any pending high-value approval or scheduled archive notice;
        // the course is immutable after archiving.
        env.storage()
            .persistent()
            .remove(&DataKey2::HighValueCourseApproval(course_id.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey3::ScheduledArchive(course_id.clone()));

        Self::persist(&env, &DataKey::ArchivedCourse(course_id.clone()), &course);

        env.storage()
            .persistent()
            .remove(&DataKey::Course(course_id.clone()));

        // #376 — Decrement the total course count so an archived course does
        // not permanently occupy a slot against MaxCoursesPerInstructor.
        // Rejected courses already released that slot in `reject_course`.
        if pre_archive_status != CourseStatus::Rejected {
            let count_key = DataKey2::InstructorCourseCountPersistent(course.instructor.clone());
            let count = Self::read_instructor_course_count(&env, &course.instructor);
            let new_count = count
                .checked_sub(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));
            Self::persist(&env, &count_key, &new_count);
        }

        // If the archived course was still Pending, release the pending slot too.
        if pre_archive_status == CourseStatus::Pending {
            let pending_key = DataKey2::InstructorPendingCountPersistent(course.instructor.clone());
            let pending_count =
                Self::read_instructor_pending_course_count(&env, &course.instructor);
            let new_pending_count = pending_count
                .checked_sub(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));
            Self::persist(&env, &pending_key, &new_pending_count);
        }
        // #697 — Remove per-course storage entries that are no longer needed
        // once a course is archived to avoid persistent rent leakage.
        env.storage()
            .persistent()
            .remove(&DataKey::CourseWaitlist(course_id.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey::CourseFailureCount(course_id.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey2::CourseFeeOverrideBps(course_id.clone()));
        env.storage()
            .instance()
            .remove(&DataKey2::HighValueCourseApproval(course_id.clone()));

        // Include refund accounting in the archive event so indexers can reconcile
        // the operation without replaying every enrollment history entry.
        env.events().publish(
            (Symbol::new(&env, "course_archived"), course_id.clone()),
            (
                course_id.clone(),
                admin1.clone(),
                admin2.clone(),
                refund_count,
                total_refunded,
            ),
        );
    }

    /// Cancel a pending treasury update before it takes effect.
    ///
    /// Requires both admin signatures, mirroring `update_treasury`. Once
    /// cancelled, the current `Treasury` address remains in effect and all
    /// future enrollments continue routing platform fees to it. Panics if
    /// there is no pending treasury update to cancel.
    ///
    /// # Arguments
    /// - `admin1` — first admin (must sign)
    /// - `admin2` — second admin (must sign)
    pub fn cancel_treasury_update(env: Env, admin1: Address, admin2: Address) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let pending: TreasuryUpdate = env
            .storage()
            .instance()
            .get(&DataKey::PendingTreasury)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::TreasuryUpdateNotFound));

        env.storage().instance().remove(&DataKey::PendingTreasury);
        env.storage().instance().remove(&DataKey2::PendingTreasurySplit);

        env.events().publish(
            (
                Symbol::new(&env, "treasury_update_cancelled"),
                admin1.clone(),
            ),
            (pending.address, pending.effective_ledger, admin1, admin2),
        );
    }

    /// Schedule a course price change with the mandatory notice period.
    ///
    /// The instructor or an admin may schedule a valid price. The current price
    /// remains in force until `effective_ledger`; reads and enrollment paths
    /// apply the change lazily once that ledger is reached.
    pub fn schedule_price_change(
        env: Env,
        caller: Address,
        course_id: String,
        new_price: i128,
        effective_ledger: u32,
    ) -> PendingPriceChange {
        caller.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| panic!("course not found"));
        if !Self::is_admin(&env, &caller) && caller != course.instructor {
            panic!("unauthorized");
        }
        if !Self::is_admin(&env, &caller)
            && Self::is_instructor_frozen_internal(&env, &course.instructor)
        {
            panic!("instructor is frozen");
        }
        if course.status == CourseStatus::Archived {
            panic!("cannot update archived course");
        }
        if new_price < 0
            || (new_price != 0
                && (new_price < Self::MIN_COURSE_PRICE_STROOPS
                    || new_price > Self::MAX_COURSE_PRICE_STROOPS))
        {
            panic!("price is outside the expected USDC precision range");
        }
        let minimum = env
            .ledger()
            .sequence()
            .checked_add(Self::MIN_PRICE_CHANGE_NOTICE_LEDGERS)
            .unwrap_or(u32::MAX);
        if effective_ledger < minimum {
            panic!("price change notice period has not elapsed");
        }
        let pending = PendingPriceChange {
            new_price,
            effective_ledger,
        };
        env.storage().persistent().set(
            &DataKey::Course(course_id.clone()),
            &Course {
                pending_price: Some(pending.new_price),
                pending_price_effective_ledger: Some(pending.effective_ledger),
                ..course
            },
        );
        env.events().publish(
            (
                Symbol::new(&env, "price_change_scheduled"),
                course_id.clone(),
            ),
            (course_id, new_price, effective_ledger, caller),
        );
        pending
    }

    /// Instructor or admin updates course details (e.g. price, capacity).
    /// Increments the course version so prior student enrollments remain bound to
    /// their original enrollment terms.
    pub fn update_course(
        env: Env,
        caller: Address,
        course_id: String,
        new_price: Option<i128>,
        new_max_capacity: Option<Option<u32>>,
        new_capacity_mode: Option<CapacityMode>,
    ) -> u32 {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;

        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        // A rejected course has no live listing to update; changing its terms
        // or bumping its version would emit a misleading course_updated event.
        // Re-submission creates a new course record instead (#386).
        if course.status == CourseStatus::Rejected {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotActive);
        }

        // Snapshot the values that may change so the event can carry a diff.
        let old_price = course.price;
        let old_max_capacity = course.max_capacity;

        let mut modified = false;

        if let Some(price) = new_price {
            if price < 0 {
                soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
            }
            if price != 0
                && (price < Self::MIN_COURSE_PRICE_STROOPS
                    || price > Self::MAX_COURSE_PRICE_STROOPS)
            {
                soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
            }
            course.price = price;
            modified = true;
            // A price change may move the course across the high-value threshold;
            // clear any pending first-approval so it cannot be inherited at the new price.
            env.storage()
                .persistent()
                .remove(&DataKey2::HighValueCourseApproval(course_id.clone()));
        }

        if let Some(mode) = new_capacity_mode {
            course.capacity_mode = mode;
            modified = true;
            // #702 — switching mode redefines which counter max_capacity caps.
            // Validate against the existing cap when no new cap is supplied.
            if new_max_capacity.is_none() {
                if let Some(cap) = course.max_capacity {
                    let current_enrollments = match course.capacity_mode {
                        CapacityMode::Lifetime => course.total_enrollments,
                        CapacityMode::Concurrent => course.active_enrollments,
                    };
                    if cap < current_enrollments {
                        soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
                    }
                }
            }
        }

        if let Some(capacity) = new_max_capacity {
            if capacity == Some(0) {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
            }
            if let Some(cap) = capacity {
                let current_enrollments = match course.capacity_mode {
                    CapacityMode::Lifetime => course.total_enrollments,
                    CapacityMode::Concurrent => course.active_enrollments,
                };
                if cap < current_enrollments {
                    soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
                }
            }
            course.max_capacity = capacity;
            modified = true;
        }

        if !modified {
            return course.version;
        }

        course.version = course
            .version
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        course.last_updated_ledger = env.ledger().sequence();

        Self::persist(&env, &DataKey::Course(course_id.clone()), &course);
        Self::save_course_terms(&env, &course);

        env.events().publish(
            (Symbol::new(&env, "course_updated"), course_id.clone()),
            (
                course_id,
                course.version,
                caller,
                old_price,
                course.price,
                old_max_capacity,
                course.max_capacity,
            ),
        );

        course.version
    }

    /// Remove the capacity cap on a course, making it unlimited.
    /// Can be called by the course instructor or an admin.
    pub fn clear_course_max_capacity(env: Env, caller: Address, course_id: String) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;

        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        let old_max_capacity = course.max_capacity;
        let old_price = course.price;

        course.max_capacity = None;
        course.version = course
            .version
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        course.last_updated_ledger = env.ledger().sequence();

        Self::persist(&env, &DataKey::Course(course_id.clone()), &course);
        Self::save_course_terms(&env, &course);

        env.events().publish(
            (Symbol::new(&env, "course_updated"), course_id.clone()),
            (
                course_id,
                course.version,
                caller,
                old_price,
                course.price,
                old_max_capacity,
                course.max_capacity,
            ),
        );
    }

    /// Instructor configures an optional enrollment expiry for a course.
    ///
    /// After `expiry_ledgers` ledger sequences from the moment a student
    /// enrolls, that enrollment is considered expired and cannot be marked
    /// as completed. Set to `None` to remove the expiry.
    ///
    /// # Arguments
    /// - `caller`         — must be the course instructor or admin
    /// - `course_id`      — the course to update
    /// - `expiry_ledgers` — optional expiry duration in ledger sequences.
    ///   Unit: ledgers, counted from each student's enrollment ledger
    ///   (17,280 ledgers ≈ 1 day at 5s/ledger)
    pub fn set_enrollment_expiry(
        env: Env,
        caller: Address,
        course_id: String,
        expiry_ledgers: Option<u32>,
    ) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        // One authorization path and one frozen-instructor guard (#639).
        Self::require_admin_or_instructor(&env, &caller, &course);
        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;

        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !Self::is_admin(&env, &caller)
            && Self::is_instructor_frozen_internal(&env, &course.instructor)
        {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        course.enrollment_expiry_ledgers = expiry_ledgers;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        env.events().publish(
            (
                Symbol::new(&env, "enrollment_expiry_set"),
                course_id.clone(),
            ),
            (course_id, expiry_ledgers),
        );
    }

    /// Instructor or admin sets or clears the course expiry ledger.
    ///
    /// A configured expiry must be strictly after the current ledger sequence
    /// and strictly after `enrollment_start_ledger` (when set), so setting it
    /// can never make an otherwise enrollable course immediately unusable.
    /// Passing `None` clears the expiry (#698).
    ///
    /// # Arguments
    /// - `caller`              — must be the course instructor or admin
    /// - `course_id`           — the course to update
    /// - `expires_at_ledger`   — optional ledger sequence when course expires (no further enrollments).
    ///   Unit: an absolute ledger sequence number, not a duration
    ///   (17,280 ledgers ≈ 1 day at 5s/ledger)
    pub fn set_course_expiry(
        env: Env,
        caller: Address,
        course_id: String,
        expires_at_ledger: Option<u32>,
    ) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;

        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        // #698 — An expiry at or before "now", or one that closes enrollment
        // before it even opens, silently makes the course unenrollable.
        if let Some(expiry) = expires_at_ledger {
            if expiry <= env.ledger().sequence() {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
            }
            if let Some(start) = course.enrollment_start_ledger {
                if expiry <= start {
                    soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
                }
            }
        }

        course.expires_at_ledger = expires_at_ledger;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        env.events().publish(
            (Symbol::new(&env, "course_expiry_set"), course_id.clone()),
            (course_id, expires_at_ledger),
        );
    }

    /// Instructor or admin configures the list of prerequisite course IDs
    /// that a student must have completed — with an issued, non-revoked
    /// certificate — before they may enroll in this course.
    ///
    /// Pass an empty list to remove all prerequisites. The list is bounded to
    /// `MAX_PREREQUISITE_COURSES`, de-duplicated, restricted to Active courses,
    /// and may not form a direct cycle with another course (#699).
    ///
    /// # Arguments
    /// - `caller`                  — must be the course instructor or admin
    /// - `course_id`               — the course to update
    /// - `prerequisite_course_ids` — course IDs that must be completed first
    pub fn set_prerequisite_courses(
        env: Env,
        caller: Address,
        course_id: String,
        prerequisite_course_ids: Vec<String>,
    ) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        // One authorization path and one frozen-instructor guard (#639).
        Self::require_admin_or_instructor(&env, &caller, &course);
        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;

        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !Self::is_admin(&env, &caller)
            && Self::is_instructor_frozen_internal(&env, &course.instructor)
        {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        // #699 — Bound the list because it is walked on every enrollment.
        if prerequisite_course_ids.len() > Self::MAX_PREREQUISITE_COURSES {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPrerequisite);
        }

        let mut unique_prerequisites: Vec<String> = Vec::new(&env);
        for i in 0..prerequisite_course_ids.len() {
            let prereq_id = prerequisite_course_ids
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));

            if prereq_id == course_id {
                soroban_sdk::panic_with_error!(&env, Error::InvalidPrerequisite);
            }

            let mut duplicate = false;
            for existing in unique_prerequisites.iter() {
                if existing == prereq_id {
                    duplicate = true;
                    break;
                }
            }
            if duplicate {
                continue;
            }

            let prereq = Self::get_course_internal(&env, &prereq_id).unwrap_or_else(|| {
                soroban_sdk::panic_with_error!(&env, Error::InvalidPrerequisite)
            });
            if prereq.status != CourseStatus::Active {
                soroban_sdk::panic_with_error!(&env, Error::InvalidPrerequisite);
            }
            for other in prereq.prerequisite_course_ids.iter() {
                if other == course_id.clone() {
                    soroban_sdk::panic_with_error!(&env, Error::InvalidPrerequisite);
                }
            }

            unique_prerequisites.push_back(prereq_id);
        }

        course.prerequisite_course_ids = unique_prerequisites.clone();
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        env.events().publish(
            (
                Symbol::new(&env, "prerequisite_courses_set"),
                course_id.clone(),
            ),
            (course_id, unique_prerequisites),
        );
    }

    /// Update the content hash commitment for a course.
    ///
    /// Only the course instructor or the platform admin may call this.
    /// The course must not be Archived — content updates on a retired course
    /// have no practical effect and are rejected to avoid misleading auditors.
    ///
    /// # Arguments
    /// - `caller`       — instructor or admin address (must sign)
    /// - `course_id`    — the course whose hash is being updated
    /// - `content_hash` — new 32-byte hash of the off-chain course content
    pub fn update_content_hash(
        env: Env,
        caller: Address,
        course_id: String,
        content_hash: BytesN<32>,
    ) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if Self::is_admin(&env, &caller) || caller == course.instructor {
            Self::require_admin_or_instructor(&env, &caller, &course);
            if !Self::is_admin(&env, &caller)
                && Self::is_instructor_frozen_internal(&env, &course.instructor)
            {
                soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
            }
        } else {
            Self::require_co_permission(&env, &caller, &course_id, &course, CO_PERMISSION_CONTENT);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        content_history::ensure_current(&env, &course_id, &course.content_hash);
        content_history::append(&env, &course_id, &content_hash);
        course.content_hash = content_hash.clone();
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        env.events().publish(
            (Symbol::new(&env, "content_hash_updated"), course_id.clone()),
            (course_id, caller, content_hash),
        );
    }

    /// Number of recorded content revisions, independent of metadata version.
    /// Legacy courses return zero until first observed by enrollment/update/completion.
    pub fn get_content_history_count(env: Env, course_id: String) -> u32 {
        content_history::count(&env, &course_id)
    }

    /// Read immutable revisions in ascending order. Offset is zero-based;
    /// limit is capped at 50. Submit reads on-chain to renew persistent TTLs.
    pub fn get_content_history(
        env: Env,
        course_id: String,
        offset: u32,
        limit: u32,
    ) -> Vec<ContentRevision> {
        content_history::page(&env, &course_id, offset, limit)
    }

    /// Content versions captured for one enrollment attempt, identified by
    /// Enrollment.enrollment_ref (including archived/refunded attempts).
    /// None means no receipt was recorded before this feature was deployed.
    pub fn get_enrollment_content_versions(
        env: Env,
        enrollment_ref: String,
    ) -> Option<EnrollmentContentVersions> {
        content_history::enrollment(&env, &enrollment_ref)
    }

    /// Set or update the maximum number of certificates for a course.
    ///
    /// Enforces a hard limit on certificate issuance to prevent credential dilution.
    /// Once the course reaches this limit, issue_certificate() will reject further
    /// issuance attempts.
    ///
    /// Only the course instructor or the platform admin may call this.
    /// The course must not be Archived.
    ///
    /// # Arguments
    /// - `caller`       — instructor or admin address (must sign)
    /// - `course_id`    — the course whose certificate limit is being set
    /// - `max_certs`    — optional maximum number of certificates. Pass None to remove the limit
    pub fn set_max_certificates(
        env: Env,
        caller: Address,
        course_id: String,
        max_certs: Option<u32>,
    ) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;

        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        // Validate: if setting a limit, it must be at least as high as the current
        // live (net-active) certificate count — issued minus already-revoked.
        if let Some(limit) = max_certs {
            let live_certs = course
                .certificates_issued
                .saturating_sub(course.certificates_revoked);
            if limit < live_certs {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
            }
        }

        course.max_certificates = max_certs;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        env.events().publish(
            (Symbol::new(&env, "max_certificates_set"), course_id.clone()),
            (course_id, caller, max_certs),
        );
    }

    /// Configure the co-instructors of a course and their revenue shares.
    ///
    /// This is the first step of a two-step consent flow.  `set_co_instructors`
    /// records the proposed addresses and their shares as *pending invitations*;
    /// no address becomes active until it calls `accept_co_instructor()`.
    ///
    /// This design prevents arbitrary addresses (including exchange or contract
    /// addresses that cannot withdraw) from being attached to a course and
    /// credited earnings without their knowledge.
    ///
    /// `co_instructor_addresses` and `co_instructor_shares_bps` must have the
    /// same length. Shares are basis points of the instructor portion of each
    /// enrollment and must total at most 10 000 bps; any remainder is paid to
    /// the lead instructor. Once the course has received its first enrollment
    /// the split is locked so it cannot be changed retroactively.
    ///
    /// Calling `set_co_instructors` again replaces the entire pending list,
    /// clearing unaccepted invitations.  Already-accepted co-instructors in
    /// `course.co_instructors` are cleared and must re-accept from the new
    /// proposal.
    ///
    /// # Arguments
    /// - `caller`                    — course instructor or admin (must sign)
    /// - `course_id`                 — the course to configure
    /// - `co_instructor_addresses`   — co-instructor addresses to invite
    /// - `co_instructor_shares_bps`  — matching revenue shares in basis points
    pub fn set_co_instructors(
        env: Env,
        caller: Address,
        course_id: String,
        co_instructor_addresses: Vec<Address>,
        co_instructor_shares_bps: Vec<u32>,
    ) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        if !is_admin && caller != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        // Lock only while non-refunded enrollments exist; once every
        // enrollment has been refunded, co-instructors can be reconfigured.
        if course.total_enrollments > 0 {
            soroban_sdk::panic_with_error!(&env, Error::InstructorState);
        }

        if co_instructor_addresses.len() != co_instructor_shares_bps.len() {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
        }

        if co_instructor_addresses.len() > Self::MAX_CO_INSTRUCTORS {
            soroban_sdk::panic_with_error!(&env, Error::CoInstructorLimitExceeded);
        }

        let admin: Option<Address> = env.storage().instance().get(&DataKey::Admin);
        let secondary_admin: Option<Address> =
            env.storage().instance().get(&DataKey::SecondaryAdmin);
        let treasury = Self::read_treasury(&env);
        let existing_organization = Self::read_organization_share(&env, &course_id);

        let mut co_instructors: Vec<CoInstructor> = Vec::new(&env);
        let mut total_share_bps: u32 = 0;

        for i in 0..co_instructor_addresses.len() {
            let address = co_instructor_addresses
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            let share_bps = co_instructor_shares_bps
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));

            if share_bps > Self::MAX_SHARE_BPS {
                soroban_sdk::panic_with_error!(&env, Error::CoInstructorShareTooLarge);
            }

            if let Some(organization) = &existing_organization {
                if organization.address == address {
                    soroban_sdk::panic_with_error!(&env, Error::DuplicateCoInstructor);
                }
            }

            if address == course.instructor {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCoInstructorAddress);
            }

            if address == env.current_contract_address() {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCoInstructorAddress);
            }

            if admin.as_ref() == Some(&address) {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCoInstructorAddress);
            }

            if secondary_admin.as_ref() == Some(&address) {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCoInstructorAddress);
            }

            if address == treasury {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCoInstructorAddress);
            }

            for existing in co_instructors.iter() {
                if existing.address == address {
                    soroban_sdk::panic_with_error!(&env, Error::DuplicateCoInstructor);
                }
            }

            total_share_bps = total_share_bps
                .checked_add(share_bps)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

            co_instructors.push_back(CoInstructor { address, share_bps });
        }

        let organization_share_bps = existing_organization
            .map(|organization| organization.share_bps)
            .unwrap_or(0);
        let combined_share_bps = total_share_bps
            .checked_add(organization_share_bps)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        if combined_share_bps > Self::MAX_SHARE_BPS {
            soroban_sdk::panic_with_error!(&env, Error::CoInstructorSharesExceedTotal);
        }

        // Clear the live co-instructor list — new assignments are not active
        // until each address calls accept_co_instructor().
        for co in course.co_instructors.iter() {
            env.storage().persistent().remove(
                &DataKey3::CoPermissions(course_id.clone(), co.address),
            );
        }
        course.co_instructors = Vec::new(&env);
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        // Evict any existing pending invitations for this course before
        // writing the new ones, so a re-proposal starts from a clean slate.
        let pending_list_key = DataKey2::PendingCoInstructorList(course_id.clone());
        let old_pending: Vec<Address> = env
            .storage()
            .persistent()
            .get(&pending_list_key)
            .unwrap_or_else(|| Vec::new(&env));
        for i in 0..old_pending.len() {
            let addr = old_pending
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            env.storage()
                .persistent()
                .remove(&DataKey2::PendingCoInstructor(course_id.clone(), addr));
        }

        // Write new pending invitations with expiry.
        let expiry_ledgers = Self::get_co_instructor_invite_expiry(env.clone());
        let expires_at_ledger = env
            .ledger()
            .sequence()
            .checked_add(expiry_ledgers)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

        let mut pending_addresses: Vec<Address> = Vec::new(&env);
        for i in 0..co_instructors.len() {
            let co = co_instructors
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            let inv_key = DataKey2::PendingCoInstructor(course_id.clone(), co.address.clone());
            let invitation = PendingCoInstructorInvitation {
                share_bps: co.share_bps,
                expires_at_ledger,
            };
            Self::persist(&env, &inv_key, &invitation);
            pending_addresses.push_back(co.address.clone());
        }
        Self::persist(&env, &pending_list_key, &pending_addresses);

        env.events().publish(
            (
                Symbol::new(&env, "co_instructors_proposed"),
                course_id.clone(),
            ),
            (course_id, co_instructors, env.ledger().sequence()),
        );
    }

    /// Replace an accepted co-instructor's optional permissions (1 content,
    /// 2 completion, 4 certificate). Only the lead instructor may sign; zero
    /// revokes all permissions. Revenue shares and existing records are unchanged.
    pub fn set_co_permissions(
        env: Env,
        caller: Address,
        course_id: String,
        co_instructor: Address,
        permissions: u32,
    ) {
        caller.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if caller != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if Self::is_instructor_frozen_internal(&env, &caller) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        if permissions & !CO_PERMISSION_ALL != 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
        }
        if !course
            .co_instructors
            .iter()
            .any(|co| co.address == co_instructor)
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCoInstructorAddress);
        }
        let key = DataKey3::CoPermissions(course_id.clone(), co_instructor.clone());
        if permissions == 0 {
            env.storage().persistent().remove(&key);
        } else {
            env.storage().persistent().set(&key, &permissions);
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
        env.events().publish(
            (Symbol::new(&env, "co_permissions_updated"), course_id),
            (co_instructor, permissions),
        );
    }

    /// Return effective permissions, or zero for nonmembers and legacy records.
    pub fn get_co_permissions(env: Env, course_id: String, co_instructor: Address) -> u32 {
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if !course
            .co_instructors
            .iter()
            .any(|co| co.address == co_instructor)
        {
            return 0;
        }
        let key = DataKey3::CoPermissions(course_id, co_instructor);
        let permissions = env.storage().persistent().get(&key).unwrap_or(0);
        if env.storage().persistent().has(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
        permissions
    }

    /// Accept a co-instructor invitation for a course.
    ///
    /// After `set_co_instructors` proposes a list, each invited address must
    /// call this function to consent to the role before the invitation expires.
    /// Only then does the address appear in `course.co_instructors` and start
    /// receiving earnings from new enrollments.
    ///
    /// A co-instructor who does not accept is never credited earnings, so
    /// exchange addresses or contract addresses that cannot withdraw are
    /// never trapped with unreachable funds.
    ///
    /// # Arguments
    /// - `co_instructor` — the invited address (must sign)
    /// - `course_id`     — the course the invitation is for
    ///
    /// # Panics
    /// - If there is no pending invitation for `(course_id, co_instructor)`.
    /// - If the invitation has expired (`current_ledger > expires_at_ledger`).
    pub fn accept_co_instructor(env: Env, co_instructor: Address, course_id: String) {
        Self::require_not_paused(&env);
        co_instructor.require_auth();

        let inv_key = DataKey2::PendingCoInstructor(course_id.clone(), co_instructor.clone());

        let invitation: PendingCoInstructorInvitation = env
            .storage()
            .persistent()
            .get(&inv_key)
            .unwrap_or_else(|| {
                soroban_sdk::panic_with_error!(&env, Error::CoInstructorInvitationNotFound)
            });

        if env.ledger().sequence() > invitation.expires_at_ledger {
            soroban_sdk::panic_with_error!(&env, Error::CoInstructorInvitationExpired);
        }

        let share_bps = invitation.share_bps;

        // Remove the pending invitation entry and update the pending list.
        env.storage().persistent().remove(&inv_key);
        Self::remove_from_pending_co_instructor_list(&env, &course_id, &co_instructor);

        // Add to the live co-instructor list on the course.
        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let organization_share_bps = Self::read_organization_share(&env, &course_id)
            .map(|organization| organization.share_bps)
            .unwrap_or(0);
        let mut combined_share_bps = organization_share_bps
            .checked_add(share_bps)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        for existing in course.co_instructors.iter() {
            combined_share_bps = combined_share_bps
                .checked_add(existing.share_bps)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        }
        if combined_share_bps > Self::MAX_SHARE_BPS {
            soroban_sdk::panic_with_error!(&env, Error::CoInstructorSharesExceedTotal);
        }
        course.co_instructors.push_back(CoInstructor {
            address: co_instructor.clone(),
            share_bps,
        });
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist(&env, &DataKey::Course(course_id.clone()), &course);

        env.events().publish(
            (
                Symbol::new(&env, "co_instructor_accepted"),
                course_id.clone(),
            ),
            (co_instructor, course_id, share_bps, env.ledger().sequence()),
        );
    }

    /// Cancel a pending co-instructor invitation for a course.
    ///
    /// Allows the lead instructor (or an admin) to revoke an unaccepted
    /// invitation before it is accepted or expires.
    ///
    /// # Arguments
    /// - `caller`        — course lead instructor or admin (must sign)
    /// - `course_id`     — the course the invitation belongs to
    /// - `co_instructor` — the invited address whose invitation is cancelled
    pub fn cancel_co_instructor_invitation(
        env: Env,
        caller: Address,
        course_id: String,
        co_instructor: Address,
    ) {
        caller.require_auth();

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        if !is_admin && caller != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        let inv_key = DataKey2::PendingCoInstructor(course_id.clone(), co_instructor.clone());
        if !env.storage().persistent().has(&inv_key) {
            soroban_sdk::panic_with_error!(&env, Error::CoInstructorInvitationNotFound);
        }

        env.storage().persistent().remove(&inv_key);
        Self::remove_from_pending_co_instructor_list(&env, &course_id, &co_instructor);

        env.events().publish(
            (
                Symbol::new(&env, "co_instructor_cancelled"),
                course_id.clone(),
            ),
            (caller, co_instructor, course_id, env.ledger().sequence()),
        );
    }

    /// Configure the validity window (in ledger sequences) for pending
    /// co-instructor invitations.
    ///
    /// Bounded to `[MIN_CO_INSTRUCTOR_INVITATION_EXPIRY_LEDGERS, MAX_CO_INSTRUCTOR_INVITATION_EXPIRY_LEDGERS]`.
    pub fn set_co_instructor_invite_expiry(env: Env, admin: Address, ledgers: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_co_instructor_invite_expiry");

        if ledgers < Self::MIN_CO_INSTRUCTOR_INVITATION_EXPIRY_LEDGERS
            || ledgers > Self::MAX_CO_INSTRUCTOR_INVITATION_EXPIRY_LEDGERS
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
        }

        let old_ledgers = Self::get_co_instructor_invite_expiry(env.clone());
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey3::CoInstructorInviteExpiryLedgers, &ledgers);

        env.events().publish(
            (
                Symbol::new(&env, "co_instructor_expiry_updated"),
                admin.clone(),
            ),
            (admin, old_ledgers, ledgers),
        );
    }

    /// Return the configured validity window (in ledger sequences) for pending
    /// co-instructor invitations.
    pub fn get_co_instructor_invite_expiry(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey3::CoInstructorInviteExpiryLedgers)
            .unwrap_or(Self::DEFAULT_CO_INSTRUCTOR_INVITATION_EXPIRY_LEDGERS)
    }

    /// Remove `co_instructor` from `PendingCoInstructorList(course_id)`, deleting
    /// the list entry if it becomes empty.
    fn remove_from_pending_co_instructor_list(
        env: &Env,
        course_id: &String,
        co_instructor: &Address,
    ) {
        let list_key = DataKey2::PendingCoInstructorList(course_id.clone());
        let old_list: Vec<Address> = env
            .storage()
            .persistent()
            .get(&list_key)
            .unwrap_or_else(|| Vec::new(env));
        let mut new_list: Vec<Address> = Vec::new(env);
        for i in 0..old_list.len() {
            let addr = old_list
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::InconsistentState));
            if addr != *co_instructor {
                new_list.push_back(addr);
            }
        }
        if new_list.is_empty() {
            env.storage().persistent().remove(&list_key);
        } else {
            env.storage().persistent().set(&list_key, &new_list);
            env.storage().persistent().extend_ttl(
                &list_key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
    }

    // ----------------------------------------------------------
    // ENROLLMENT & PAYMENT
    // ----------------------------------------------------------

    /// Waive the entire platform fee for future payments on a course.
    /// Passing `false` restores the course's previous fee rules.
    pub fn set_course_fee_waiver(env: Env, admin: Address, course_id: String, waived: bool) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_course_fee_waiver");

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        let key = DataKey2::CourseFeeOverrideBps(course_id.clone());
        if waived {
            Self::persist(&env, &key, &0u32);
        } else {
            env.storage().persistent().remove(&key);
        }
        env.events()
            .publish((Symbol::new(&env, "course_fee_waiver"), course_id), waived);
    }

    fn resolve_course_token_price_internal(course: &Course, token: &Address) -> Option<i128> {
        if *token == course.token {
            return Some(course.price);
        }
        for entry in course.token_prices.iter() {
            if entry.token == *token {
                return Some(entry.price);
            }
        }
        None
    }

    fn validate_course_price(env: &Env, price: i128) {
        if price < 0
            || (price != 0
                && (price < Self::MIN_COURSE_PRICE_STROOPS
                    || price > Self::MAX_COURSE_PRICE_STROOPS))
        {
            soroban_sdk::panic_with_error!(env, Error::InvalidPrice);
        }
    }

    /// Add or update the price of `course_id` in an approved `token` (#968).
    pub fn set_course_token_price(
        env: Env,
        caller: Address,
        course_id: String,
        token: Address,
        price: i128,
    ) -> bool {
        caller.require_auth();
        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let is_admin = Self::is_admin(&env, &caller);
        if !is_admin && caller != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if is_admin {
            Self::require_admin(&env, &caller, "set_course_token_price");
        }
        Self::validate_course_price(&env, price);
        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(token.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved);
        }
        if token == course.token {
            course.price = price;
        } else {
            let mut found = false;
            let mut updated = Vec::new(&env);
            for entry in course.token_prices.iter() {
                if entry.token == token {
                    updated.push_back(TokenPrice {
                        token: token.clone(),
                        price,
                    });
                    found = true;
                } else {
                    updated.push_back(entry);
                }
            }
            if !found {
                updated.push_back(TokenPrice {
                    token: token.clone(),
                    price,
                });
            }
            course.token_prices = updated;
        }
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);
        env.events().publish(
            (Symbol::new(&env, "course_token_price_set"), course_id.clone()),
            (course_id, token, price, env.ledger().sequence()),
        );
        true
    }

    /// Alias for `set_course_token_price`.
    pub fn add_course_token_price(
        env: Env,
        caller: Address,
        course_id: String,
        token: Address,
        price: i128,
    ) -> bool {
        Self::set_course_token_price(env, caller, course_id, token, price)
    }

    /// Alias for `set_course_token_price`.
    pub fn set_course_price_in_token(
        env: Env,
        caller: Address,
        course_id: String,
        token: Address,
        price: i128,
    ) -> bool {
        Self::set_course_token_price(env, caller, course_id, token, price)
    }

    /// Quote the payment split for a course paid in a specific token.
    pub fn quote_enrollment_with_token(
        env: Env,
        course_id: String,
        student: Address,
        token: Address,
    ) -> (i128, i128, i128) {
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let price = Self::resolve_course_token_price_internal(&course, &token)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved));
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(&env, &student, &token);
        let (instructor_share, platform_fee, _) = Self::calculate_enrollment_split(
            &env,
            &token,
            price,
            Self::course_fee_override_bps(&env, &course_id),
            Some(course_id.clone()),
            student,
            is_new_customer,
            is_btc_eth,
            Some(&course.instructor),
        );
        (price, platform_fee, instructor_share)
    }

    /// Replace the full list of token prices accepted by a course (#968).
    pub fn set_course_token_prices(
        env: Env,
        caller: Address,
        course_id: String,
        prices: Vec<TokenPrice>,
    ) -> bool {
        caller.require_auth();
        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let is_admin = Self::is_admin(&env, &caller);
        if !is_admin && caller != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if is_admin {
            Self::require_admin(&env, &caller, "set_course_token_prices");
        }
        if prices.is_empty() {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
        }
        let mut seen: Map<Address, bool> = Map::new(&env);
        let mut additional = Vec::new(&env);
        for entry in prices.iter() {
            if seen.contains_key(entry.token.clone()) {
                soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
            }
            seen.set(entry.token.clone(), true);
            Self::validate_course_price(&env, entry.price);
            if !env
                .storage()
                .instance()
                .has(&DataKey::ApprovedToken(entry.token.clone()))
            {
                soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved);
            }
            if entry.token == course.token {
                course.price = entry.price;
            } else {
                additional.push_back(entry);
            }
        }
        course.token_prices = additional;
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);
        env.events().publish(
            (Symbol::new(&env, "course_token_prices_updated"), course_id.clone()),
            (course_id, prices.len(), env.ledger().sequence()),
        );
        true
    }

    /// Read the price of a course in a specific token, if accepted.
    pub fn get_course_token_price(env: Env, course_id: String, token: Address) -> Option<i128> {
        let course = Self::get_course_internal(&env, &course_id)?;
        Self::resolve_course_token_price_internal(&course, &token)
    }

    /// List every accepted `(token, price)` pair for a course.
    pub fn get_course_token_prices(env: Env, course_id: String) -> Vec<TokenPrice> {
        let Some(course) = Self::get_course_internal(&env, &course_id) else {
            return Vec::new(&env);
        };
        let mut prices = Vec::new(&env);
        prices.push_back(TokenPrice {
            token: course.token.clone(),
            price: course.price,
        });
        for entry in course.token_prices.iter() {
            if entry.token != course.token {
                prices.push_back(entry);
            }
        }
        prices
    }

    /// Net revenue earned by a course in a specific token (#968).
    pub fn get_course_earnings_by_token(env: Env, course_id: String, token: Address) -> i128 {
        let stats = Self::read_course_stats(&env, &course_id, &Self::get_course_internal(&env, &course_id).unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound)));
        for revenue in stats.revenue_by_token.iter() {
            if revenue.token == token {
                return revenue.net;
            }
        }
        0
    }

    /// Quote the payment split for enrolling a student in a course.
    ///
    /// Returns `(price, platform_fee, instructor_share)` using the course's
    /// fee waiver or its token fee configuration, registration-time fee floor,
    /// and current risk settings, with all fees waived during an active
    /// instructor fee holiday.
    pub fn quote_enrollment(env: Env, course_id: String, student: Address) -> (i128, i128, i128) {
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(&env, &student, &course.token);
        let (instructor_share, platform_fee, _) = Self::calculate_enrollment_split(
            &env,
            &course.token,
            course.price,
            Self::course_fee_override_bps(&env, &course_id),
            Some(course_id.clone()),
            student.clone(),
            is_new_customer,
            is_btc_eth,
            Some(&course.instructor),
        );

        (course.price, platform_fee, instructor_share)
    }

    /// Quote the enrollment split together with the tier selected for the instructor.
    pub fn quote_enrollment_with_tier(
        env: Env,
        course_id: String,
        student: Address,
    ) -> (i128, i128, i128, Option<InstructorFeeTier>) {
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let (is_new_customer, is_btc_eth) =
            Self::resolve_risk_flags(&env, &student, &course.token);
        let tier = Self::instructor_fee_tier(&env, &course.instructor, &course.token);
        let (instructor_share, platform_fee, _) = Self::calculate_enrollment_split(
            &env,
            &course.token,
            course.price,
            Self::course_fee_override_bps(&env, &course_id),
            Some(course_id.clone()),
            student.clone(),
            is_new_customer,
            is_btc_eth,
            Some(&course.instructor),
        );
        (course.price, platform_fee, instructor_share, tier)
    }

    /// Create a promotion for a course owned by the signing instructor.
    /// `code_hash` is the SHA-256 hash of the coupon code bytes. The coupon
    /// can be redeemed before `expires_at_ledger` until `max_uses` is reached.
    pub fn create_coupon(
        env: Env,
        instructor: Address,
        course_id: String,
        code_hash: BytesN<32>,
        discount_bps: u32,
        max_uses: u32,
        expires_at_ledger: u32,
    ) {
        instructor.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if instructor != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        if !(1..=10_000).contains(&discount_bps)
            || max_uses == 0
            || expires_at_ledger <= env.ledger().sequence()
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCoupon);
        }

        let key = DataKey2::CourseCoupon(course_id, course.created_at_ledger, code_hash);
        if env.storage().persistent().has(&key) {
            soroban_sdk::panic_with_error!(&env, Error::CouponAlreadyExists);
        }
        Self::persist(
            &env,
            &key,
            &Coupon {
                discount_bps,
                max_uses,
                uses: 0,
                expires_at_ledger,
            },
        );
    }

    /// Student enrolls in a course and pays the fee.
    ///
    /// The payment is split automatically:
    ///   - Platform fee  → treasury address
    ///   - Instructor fee → credited to instructor earnings (withdraw via withdraw_earnings)
    ///
    /// A student cannot enroll in the same course twice.
    ///
    /// # Arguments
    /// - `student`   — student's Stellar address (must sign)
    /// - `course_id` — the course to enroll in
    /// - `max_price` — maximum payment after any coupon discount
    /// - `coupon_code` — the coupon code bytes, or `None` for the listed price
    /// - `referrer` — optional address credited with a share of the platform fee
    pub fn enroll(
        env: Env,
        student: Address,
        course_id: String,
        max_price: i128,
        coupon_code: Option<Bytes>,
        referrer: Option<Address>,
    ) -> bool {
        Self::require_not_paused(&env);
        student.require_auth();
        if let Some(ref r) = referrer {
            if *r == student {
                soroban_sdk::panic_with_error!(&env, Error::InvalidReferrer);
            }
        }
        Self::enroll_internal(&env, &student, &course_id, max_price, coupon_code, referrer)
    }

    /// Enroll paying in a specific approved token listed by the course (#968).
    pub fn enroll_with_token(
        env: Env,
        student: Address,
        course_id: String,
        token: Address,
        max_price: i128,
        coupon_code: Option<Bytes>,
        referrer: Option<Address>,
    ) -> bool {
        Self::require_not_paused(&env);
        student.require_auth();
        if let Some(ref r) = referrer {
            if *r == student {
                soroban_sdk::panic_with_error!(&env, Error::InvalidReferrer);
            }
        }
        Self::enroll_internal_with_payer_token(
            &env,
            &student,
            &student,
            &course_id,
            max_price,
            coupon_code,
            referrer,
            Some(token),
        )
    }

    /// Alias for [`enroll_with_token`].
    pub fn enroll_with_payment_token(
        env: Env,
        student: Address,
        course_id: String,
        token: Address,
        max_price: i128,
        coupon_code: Option<Bytes>,
        referrer: Option<Address>,
    ) -> bool {
        Self::enroll_with_token(
            env,
            student,
            course_id,
            token,
            max_price,
            coupon_code,
            referrer,
        )
    }

    /// Alias for `enroll_with_token`.
    pub fn enroll_in_token(
        env: Env,
        student: Address,
        course_id: String,
        token: Address,
        max_price: i128,
    ) -> bool {
        Self::enroll_with_token(env, student, course_id, token, max_price, None, None)
    }

    /// Alias for `enroll_with_token` accepting coupon and referrer.
    pub fn enroll_token(
        env: Env,
        student: Address,
        course_id: String,
        token: Address,
        max_price: i128,
        coupon_code: Option<Bytes>,
        referrer: Option<Address>,
    ) -> bool {
        Self::enroll_with_token(
            env,
            student,
            course_id,
            token,
            max_price,
            coupon_code,
            referrer,
        )
    }

    /// Enroll a student in multiple courses atomically.
    /// The entire batch succeeds or the entire batch fails — no partial state.
    ///
    /// # Arguments
    /// - `student`    — student's Stellar address (must sign)
    /// - `course_ids` — list of course IDs to enroll in
    ///
    /// # Returns
    /// The exact total amount paid across all enrollments in the batch.
    ///
    /// # Panics
    /// - If `course_ids` is empty
    /// - If `course_ids` contains duplicates
    /// - If `course_ids.len()` exceeds `MAX_BATCH_SIZE`
    /// - If any course fails validation
    /// Enroll a student in multiple courses atomically.
    ///
    /// `max_price` is applied per course (each course price must be <= `max_price`).
    pub fn batch_enroll(
        env: Env,
        student: Address,
        course_ids: Vec<String>,
        max_price: i128,
    ) -> i128 {
        Self::require_not_paused(&env);
        student.require_auth();

        if course_ids.is_empty() {
            soroban_sdk::panic_with_error!(&env, Error::EmptyBatch);
        }

        if course_ids.len() > Self::MAX_BATCH_SIZE {
            soroban_sdk::panic_with_error!(&env, Error::BatchTooLarge);
        }

        // Reject duplicate course IDs in linear time via a host map so a
        // MAX_BATCH_SIZE input cannot burn quadratic CPU budget.
        let mut seen: Map<String, bool> = Map::new(&env);
        for i in 0..course_ids.len() {
            let id = course_ids
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            if seen.contains_key(id.clone()) {
                soroban_sdk::panic_with_error!(&env, Error::DuplicateCourseInBatch);
            }
            seen.set(id, true);
        }

        // Validate every course before any mutation, reading each record once (#706)
        for i in 0..course_ids.len() {
            let course_id = course_ids
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            let course = Self::get_course_internal(&env, &course_id)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
            Self::validate_enrollment(&env, &student, &course_id, &course);
            // #361 — price guard for every course before any payment moves.
            Self::assert_price_within_limit(&env, course.price, max_price);
        }

        // All validations passed — enroll atomically. Use the same internal
        // enrollment path as single enroll so risk flags, circuit breaker,
        // and student enrollment counts stay consistent. (#704)
        let mut total_paid = 0i128;
        for i in 0..course_ids.len() {
            let course_id = course_ids
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            Self::enroll_internal(&env, &student, &course_id, max_price, None, None);
            total_paid = total_paid
                .checked_add(
                    Self::get_course_internal(&env, &course_id)
                        .map(|c| c.price)
                        .unwrap_or(0),
                )
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        }

        env.events().publish(
            (Symbol::new(&env, "batch_enrolled"), student.clone()),
            (student, course_ids, total_paid, env.ledger().sequence()),
        );

        total_paid
    }

    // ============================================================
    // #953 GIFT ENROLLMENTS
    // ============================================================

    /// Enroll `student` in a course, with `payer` funding the payment.
    pub fn enroll_for(
        env: Env,
        payer: Address,
        student: Address,
        course_id: String,
        max_price: i128,
    ) -> bool {
        payer.require_auth();
        Self::enroll_internal_with_payer(&env, &payer, &student, &course_id, max_price, None, None)
    }

    /// Return the address that originally paid for a student's enrollment.
    pub fn get_enrollment_payer(env: Env, student: Address, course_id: String) -> Address {
        Self::enrollment_payer(&env, &student, &course_id)
    }

    // ============================================================
    // #952 COURSE BUNDLES
    // ============================================================

    /// Create a bundle of courses sold together at a single price.
    pub fn create_bundle(
        env: Env,
        instructor: Address,
        bundle_id: String,
        course_ids: Vec<String>,
        price: i128,
        token: Address,
    ) -> bool {
        instructor.require_auth();
        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        let bundle_id = Self::validate_course_id(&env, &bundle_id);
        let key = DataKey3::Bundle(bundle_id.clone());
        if env.storage().persistent().has(&key) {
            soroban_sdk::panic_with_error!(&env, Error::InvalidBundle);
        }
        if course_ids.is_empty() {
            soroban_sdk::panic_with_error!(&env, Error::EmptyBatch);
        }
        if course_ids.len() > Self::MAX_BATCH_SIZE {
            soroban_sdk::panic_with_error!(&env, Error::BatchTooLarge);
        }
        if price <= 0 || price > Self::MAX_COURSE_PRICE_STROOPS {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
        }
        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(token.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved);
        }

        let mut seen: Map<String, bool> = Map::new(&env);
        let mut reference_total: i128 = 0;
        for i in 0..course_ids.len() {
            let course_id = course_ids.get(i).unwrap();
            if seen.contains_key(course_id.clone()) {
                soroban_sdk::panic_with_error!(&env, Error::DuplicateCourseInBatch);
            }
            seen.set(course_id.clone(), true);

            let course = Self::get_course_internal(&env, &course_id)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
            if course.token != token {
                soroban_sdk::panic_with_error!(&env, Error::InvalidBundle);
            }
            if Self::is_any_course_instructor_frozen(&env, &course) {
                soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
            }
            if course.status != CourseStatus::Active {
                soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
            }
            reference_total = reference_total
                .checked_add(course.price)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        }
        if reference_total <= 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidBundle);
        }

        let bundle = CourseBundle {
            bundle_id: bundle_id.clone(),
            instructor: instructor.clone(),
            course_ids: course_ids.clone(),
            price,
            token: token.clone(),
            created_at_ledger: env.ledger().sequence(),
        };
        Self::persist(&env, &key, &bundle);
        env.events().publish(
            (Symbol::new(&env, "bundle_created"), bundle_id),
            (
                instructor,
                course_ids,
                price,
                token,
                env.ledger().sequence(),
            ),
        );
        true
    }

    /// Read a course bundle by ID.
    pub fn get_bundle(env: Env, bundle_id: String) -> Option<CourseBundle> {
        env.storage()
            .persistent()
            .get(&DataKey3::Bundle(bundle_id))
    }

    /// Alias for `get_bundle`.
    pub fn get_course_bundle(env: Env, bundle_id: String) -> Option<CourseBundle> {
        env.storage()
            .persistent()
            .get(&DataKey3::Bundle(bundle_id))
    }

    /// Atomically enroll a student in every course in a bundle and pay once.
    pub fn enroll_bundle(
        env: Env,
        student: Address,
        bundle_id: String,
        max_price: i128,
    ) -> bool {
        student.require_auth();
        let bundle: CourseBundle = env
            .storage()
            .persistent()
            .get(&DataKey3::Bundle(bundle_id.clone()))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::BundleNotFound));
        if bundle.price > max_price {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
        }

        let course_ids = bundle.course_ids.clone();
        let mut courses: Vec<Course> = Vec::new(&env);
        let mut total_reference: i128 = 0;
        for i in 0..course_ids.len() {
            let course_id = course_ids.get(i).unwrap();
            let course = Self::get_course_internal(&env, &course_id)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
            Self::validate_enrollment(&env, &student, &course_id, &course);
            total_reference = total_reference
                .checked_add(course.price)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
            courses.push_back(course);
        }

        let token_client = token::Client::new(&env, &bundle.token);
        if bundle.price > 0 {
            let before = token_client.balance(&env.current_contract_address());
            if token_client
                .try_transfer(&student, &env.current_contract_address(), &bundle.price)
                .is_err()
            {
                Self::emit_enrollment_failed(
                    &env,
                    &student,
                    &bundle_id,
                    "INSUFFICIENT_BALANCE",
                );
                return false;
            }
            let after = token_client.balance(&env.current_contract_address());
            let received = after
                .checked_sub(before)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
            if received != bundle.price {
                Self::emit_enrollment_failed(
                    &env,
                    &student,
                    &bundle_id,
                    "TRANSFER_AMOUNT_MISMATCH",
                );
                return false;
            }
        }

        let mut distributed: i128 = 0;
        for i in 0..courses.len() {
            let course = courses.get(i).unwrap();
            let course_id = course_ids.get(i).unwrap();
            let remaining_courses = courses.len() - i - 1;
            let share = if remaining_courses == 0 {
                bundle
                    .price
                    .checked_sub(distributed)
                    .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow))
            } else if total_reference > 0 {
                bundle
                    .price
                    .checked_mul(course.price)
                    .unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    })
                    / total_reference
            } else {
                0
            };
            distributed = distributed
                .checked_add(share)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

            let (is_new_customer, is_btc_eth) =
                Self::resolve_risk_flags(&env, &student, &bundle.token);
            let fee_override = Self::course_fee_override_bps(&env, &course_id);
            let (instructor_amount, platform_amount) = Self::deduct_fee(
                &env,
                &bundle.token,
                share,
                fee_override,
                Some(course_id.clone()),
                student.clone(),
                is_new_customer,
                is_btc_eth,
                Some(&course.instructor),
            );

            if platform_amount > 0 {
                let treasury = Self::effective_treasury(&env);
                token_client.transfer(
                    &env.current_contract_address(),
                    &treasury,
                    &platform_amount,
                );
                Self::increment_platform_fees_collected(
                    &env,
                    &bundle.token,
                    platform_amount,
                );
            }
            if instructor_amount > 0 {
                Self::credit_instructor_shares(&env, &course, &course.token, instructor_amount);
            }

            Self::record_enrollment_from_held_funds(
                &env,
                &student,
                &course_id,
                &course,
                share,
                platform_amount,
                instructor_amount,
                share,
                share,
            );
        }

        env.events().publish(
            (Symbol::new(&env, "bundle_enrolled"), bundle_id.clone()),
            (
                student,
                bundle_id,
                bundle.price,
                course_ids,
                env.ledger().sequence(),
            ),
        );
        true
    }

    // ============================================================
    // #955 INSTALLMENT PAYMENTS
    // ============================================================

    fn configure_installment_plan_internal(
        env: &Env,
        instructor: &Address,
        course_id: &String,
        num_installments: u32,
        interval_ledgers: u32,
        grace_period_ledgers: u32,
    ) {
        instructor.require_auth();
        if Self::is_instructor_frozen_internal(env, instructor) {
            soroban_sdk::panic_with_error!(env, Error::InstructorFrozen);
        }
        let course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CourseNotFound));
        if course.instructor != instructor.clone() {
            soroban_sdk::panic_with_error!(env, Error::Unauthorized);
        }
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(env, Error::ArchivedCourseImmutable);
        }
        if num_installments == 0
            || num_installments > 52
            || (num_installments > 1 && interval_ledgers == 0)
        {
            soroban_sdk::panic_with_error!(env, Error::InvalidInstallmentPlan);
        }
        let plan = InstallmentPlan {
            num_installments,
            interval_ledgers,
            grace_period_ledgers,
        };
        Self::persist(
            env,
            &DataKey3::InstallmentPlan(course_id.clone()),
            &plan,
        );
        env.events().publish(
            (
                Symbol::new(env, "installment_plan_set"),
                course_id.clone(),
            ),
            (
                instructor.clone(),
                num_installments,
                interval_ledgers,
                grace_period_ledgers,
                env.ledger().sequence(),
            ),
        );
    }

    /// Instructor enables installment payments for a course.
    pub fn enable_installments(
        env: Env,
        instructor: Address,
        course_id: String,
        num_installments: u32,
        interval_ledgers: u32,
        grace_period_ledgers: u32,
    ) {
        Self::configure_installment_plan_internal(
            &env,
            &instructor,
            &course_id,
            num_installments,
            interval_ledgers,
            grace_period_ledgers,
        );
    }

    /// Alias for `enable_installments`.
    pub fn set_installment_plan(
        env: Env,
        instructor: Address,
        course_id: String,
        num_installments: u32,
        interval_ledgers: u32,
        grace_period_ledgers: u32,
    ) {
        Self::configure_installment_plan_internal(
            &env,
            &instructor,
            &course_id,
            num_installments,
            interval_ledgers,
            grace_period_ledgers,
        );
    }

    /// Alias for `enable_installments`.
    pub fn configure_installments(
        env: Env,
        instructor: Address,
        course_id: String,
        num_installments: u32,
        interval_ledgers: u32,
        grace_period_ledgers: u32,
    ) {
        Self::configure_installment_plan_internal(
            &env,
            &instructor,
            &course_id,
            num_installments,
            interval_ledgers,
            grace_period_ledgers,
        );
    }

    /// Return the installment plan configured for a course, if any.
    pub fn get_installment_plan(env: Env, course_id: String) -> Option<InstallmentPlan> {
        Self::get_installment_plan_internal(&env, &course_id)
    }

    /// Pay the next installment on a student's enrollment.
    pub fn pay_installment(env: Env, student: Address, course_id: String) -> bool {
        student.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let enrollment_key = DataKey::Enrollment(student.clone(), course_id.clone());
        let mut enrollment: Enrollment = env
            .storage()
            .persistent()
            .get(&enrollment_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentNotFound));
        let state_key = DataKey3::InstallmentState(student.clone(), course_id.clone());
        let mut state: InstallmentState = env
            .storage()
            .persistent()
            .get(&state_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InstallmentsNotEnabled));
        if state.installments_paid >= state.total_installments {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        let due_index = state.installments_paid;
        let amount_due =
            Self::installment_due_amount(state.total_price, state.total_installments, due_index);
        let (is_new_customer, is_btc_eth) =
            Self::resolve_risk_flags(&env, &student, &course.token);
        let fee_override = Self::course_fee_override_bps(&env, &course_id);
        let (instructor_amount, platform_amount) = Self::deduct_fee(
            &env,
            &course.token,
            amount_due,
            fee_override,
            Some(course_id.clone()),
            student.clone(),
            is_new_customer,
            is_btc_eth,
            Some(&course.instructor),
        );

        let token_client = token::Client::new(&env, &course.token);
        if amount_due > 0 {
            let before = token_client.balance(&env.current_contract_address());
            if token_client
                .try_transfer(&student, &env.current_contract_address(), &amount_due)
                .is_err()
            {
                Self::emit_enrollment_failed(
                    &env,
                    &student,
                    &course_id,
                    "INSUFFICIENT_BALANCE",
                );
                return false;
            }
            let after = token_client.balance(&env.current_contract_address());
            let received = after
                .checked_sub(before)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
            if received != amount_due {
                Self::emit_enrollment_failed(
                    &env,
                    &student,
                    &course_id,
                    "TRANSFER_AMOUNT_MISMATCH",
                );
                return false;
            }
            if platform_amount > 0 {
                let treasury = Self::effective_treasury(&env);
                token_client.transfer(
                    &env.current_contract_address(),
                    &treasury,
                    &platform_amount,
                );
                Self::increment_platform_fees_collected(
                    &env,
                    &course.token,
                    platform_amount,
                );
            }
            if instructor_amount > 0 {
                Self::credit_instructor_shares(&env, &course, &course.token, instructor_amount);
            }
        }

        enrollment.amount_paid = enrollment
            .amount_paid
            .checked_add(amount_due)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        enrollment.platform_amount = enrollment
            .platform_amount
            .checked_add(platform_amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        enrollment.instructor_amount = enrollment
            .instructor_amount
            .checked_add(instructor_amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(&env, &enrollment_key, &enrollment);

        let now = env.ledger().sequence();
        state.installments_paid = state
            .installments_paid
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        state.overdue = false;
        if state.installments_paid >= state.total_installments {
            state.next_due_ledger = 0;
        } else {
            state.next_due_ledger = now.saturating_add(state.interval_ledgers);
        }
        Self::persist(&env, &state_key, &state);

        let mut stats = Self::read_course_stats(&env, &course_id, &course);
        stats.total_earned = stats
            .total_earned
            .checked_add(amount_due)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::write_course_stats(&env, &course_id, &stats);

        env.events().publish(
            (Symbol::new(&env, "installment_paid"), course_id.clone()),
            (
                student,
                course_id,
                amount_due,
                state.installments_paid,
                state.next_due_ledger,
                now,
            ),
        );
        true
    }

    /// Return the installment state for a student's enrollment.
    pub fn get_installment_state(
        env: Env,
        student: Address,
        course_id: String,
    ) -> Option<InstallmentState> {
        Self::refresh_installment_overdue(&env, &student, &course_id);
        env.storage()
            .persistent()
            .get(&DataKey3::InstallmentState(student, course_id))
    }

    /// Whether the student's next installment is overdue beyond its grace period.
    pub fn is_installment_overdue(env: Env, student: Address, course_id: String) -> bool {
        Self::refresh_installment_overdue(&env, &student, &course_id)
    }

    /// Whether a student currently has accessible course access.
    pub fn can_access_course(env: Env, student: Address, course_id: String) -> bool {
        if !env
            .storage()
            .persistent()
            .has(&DataKey::Enrollment(student.clone(), course_id.clone()))
        {
            return false;
        }
        !Self::refresh_installment_overdue(&env, &student, &course_id)
    }

    // ============================================================
    // #954 SPONSOR-FUNDED SCHOLARSHIP POOLS
    // ============================================================

    fn create_scholarship_pool_internal(
        env: &Env,
        sponsor: &Address,
        course_id: &String,
        token: &Address,
        amount: i128,
        seats: u32,
        expires_at_ledger: Option<u32>,
        allowlist_root: Option<BytesN<32>>,
    ) -> String {
        sponsor.require_auth();
        if amount <= 0 || seats == 0 {
            soroban_sdk::panic_with_error!(env, Error::InvalidScholarshipPool);
        }
        let course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CourseNotFound));
        if course.token != token.clone() {
            soroban_sdk::panic_with_error!(env, Error::InvalidScholarshipPool);
        }
        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(token.clone()))
        {
            soroban_sdk::panic_with_error!(env, Error::TokenNotApproved);
        }

        let token_client = token::Client::new(env, token);
        let before = token_client.balance(&env.current_contract_address());
        if token_client
            .try_transfer(sponsor, &env.current_contract_address(), &amount)
            .is_err()
        {
            soroban_sdk::panic_with_error!(env, Error::InsufficientBalance);
        }
        let after = token_client.balance(&env.current_contract_address());
        let received = after
            .checked_sub(before)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        if received != amount {
            soroban_sdk::panic_with_error!(env, Error::TransferAmountMismatch);
        }

        let counter_key = DataKey3::ScholarshipPoolCounter;
        let counter: u32 = env
            .storage()
            .persistent()
            .get(&counter_key)
            .unwrap_or(0);
        let next_counter = counter
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        let pool_id = Self::counter_to_string(env, next_counter);
        Self::persist(env, &counter_key, &next_counter);

        let now = env.ledger().sequence();
        let expires = expires_at_ledger.unwrap_or_else(|| now.saturating_add(1_000));
        let pool = ScholarshipPool {
            pool_id: pool_id.clone(),
            sponsor: sponsor.clone(),
            course_id: course_id.clone(),
            token: token.clone(),
            total_amount: amount,
            balance: amount,
            seats_total: seats,
            seats_remaining: seats,
            expires_at_ledger: expires,
            allowlist_root,
            created_at_ledger: now,
        };
        Self::persist(
            env,
            &DataKey3::ScholarshipPool(pool_id.clone()),
            &pool,
        );
        Self::persist(
            env,
            &DataKey3::ScholarshipPoolAlias(course_id.clone()),
            &pool_id,
        );
        env.events().publish(
            (Symbol::new(env, "scholarship_pool_created"), pool_id.clone()),
            (
                sponsor.clone(),
                course_id.clone(),
                token.clone(),
                amount,
                seats,
                expires,
                now,
            ),
        );
        pool_id
    }

    /// Sponsor creates a scholarship pool for a course.
    pub fn create_scholarship_pool(
        env: Env,
        sponsor: Address,
        course_id: String,
        token: Address,
        amount: i128,
        seats: u32,
    ) -> String {
        Self::create_scholarship_pool_internal(
            &env,
            &sponsor,
            &course_id,
            &token,
            amount,
            seats,
            None,
            None,
        )
    }

    /// Sponsor creates a scholarship pool with an explicit expiry and allow-list root.
    pub fn create_scholarship_pool_opts(
        env: Env,
        sponsor: Address,
        course_id: String,
        token: Address,
        amount: i128,
        seats: u32,
        expires_at_ledger: Option<u32>,
        allowlist_root: Option<BytesN<32>>,
    ) -> String {
        Self::create_scholarship_pool_internal(
            &env,
            &sponsor,
            &course_id,
            &token,
            amount,
            seats,
            expires_at_ledger,
            allowlist_root,
        )
    }

    /// Alias for `create_scholarship_pool_opts`.
    pub fn create_scholarship_pool_root(
        env: Env,
        sponsor: Address,
        course_id: String,
        token: Address,
        amount: i128,
        seats: u32,
        expires_at_ledger: Option<u32>,
        allowlist_root: Option<BytesN<32>>,
    ) -> String {
        Self::create_scholarship_pool_internal(
            &env,
            &sponsor,
            &course_id,
            &token,
            amount,
            seats,
            expires_at_ledger,
            allowlist_root,
        )
    }

    /// Claim one scholarship seat from a sponsor-funded pool.
    pub fn claim_scholarship(env: Env, student: Address, pool_id: String) -> bool {
        student.require_auth();
        let pool_id = Self::resolve_scholarship_pool_id(&env, &pool_id);
        let pool_key = DataKey3::ScholarshipPool(pool_id.clone());
        let mut pool: ScholarshipPool = env
            .storage()
            .persistent()
            .get(&pool_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ScholarshipPoolNotFound));
        if env.ledger().sequence() >= pool.expires_at_ledger {
            soroban_sdk::panic_with_error!(&env, Error::InvalidScholarshipPool);
        }
        if pool.seats_remaining == 0 {
            soroban_sdk::panic_with_error!(&env, Error::ScholarshipPoolExhausted);
        }
        let claim_key = DataKey3::ScholarshipClaimed(pool_id.clone(), student.clone());
        if env.storage().persistent().has(&claim_key) {
            soroban_sdk::panic_with_error!(&env, Error::ScholarshipAlreadyClaimed);
        }
        let course = Self::get_course_internal(&env, &pool.course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if course.token != pool.token {
            soroban_sdk::panic_with_error!(&env, Error::InvalidScholarshipPool);
        }
        Self::validate_enrollment(&env, &student, &pool.course_id, &course);
        if course.price > pool.balance {
            soroban_sdk::panic_with_error!(&env, Error::ScholarshipPoolExhausted);
        }

        let (is_new_customer, is_btc_eth) =
            Self::resolve_risk_flags(&env, &student, &course.token);
        let fee_override = Self::course_fee_override_bps(&env, &pool.course_id);
        let (instructor_amount, platform_amount) = Self::deduct_fee(
            &env,
            &pool.token,
            course.price,
            fee_override,
            Some(pool.course_id.clone()),
            student.clone(),
            is_new_customer,
            is_btc_eth,
            Some(&course.instructor),
        );
        let token_client = token::Client::new(&env, &pool.token);
        if platform_amount > 0 {
            let treasury = Self::effective_treasury(&env);
            token_client.transfer(
                &env.current_contract_address(),
                &treasury,
                &platform_amount,
            );
            Self::increment_platform_fees_collected(&env, &pool.token, platform_amount);
        }
        if instructor_amount > 0 {
            Self::credit_instructor_shares(&env, &course, &course.token, instructor_amount);
        }

        pool.balance = pool
            .balance
            .checked_sub(course.price)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));
        pool.seats_remaining -= 1;
        Self::persist(&env, &pool_key, &pool);
        Self::persist(&env, &claim_key, &true);

        Self::record_enrollment_from_held_funds(
            &env,
            &student,
            &pool.course_id,
            &course,
            0,
            platform_amount,
            instructor_amount,
            course.price,
            course.price,
        );

        env.events().publish(
            (
                Symbol::new(&env, "scholarship_claimed"),
                pool_id.clone(),
            ),
            (
                student,
                pool_id,
                pool.course_id,
                pool.sponsor,
                course.price,
                env.ledger().sequence(),
            ),
        );
        true
    }

    /// Read a scholarship pool by ID.
    pub fn get_scholarship_pool(env: Env, pool_id: String) -> ScholarshipPool {
        let pool_id = Self::resolve_scholarship_pool_id(&env, &pool_id);
        env.storage()
            .persistent()
            .get(&DataKey3::ScholarshipPool(pool_id))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ScholarshipPoolNotFound))
    }

    /// Remaining funded balance of a scholarship pool.
    pub fn get_scholarship_pool_balance(env: Env, pool_id: String) -> i128 {
        Self::get_scholarship_pool(env, pool_id).balance
    }

    /// Remaining seats in a scholarship pool.
    pub fn get_scholarship_pool_seats(env: Env, pool_id: String) -> u32 {
        Self::get_scholarship_pool(env, pool_id).seats_remaining
    }

    fn withdraw_scholarship_pool_internal(
        env: &Env,
        sponsor: &Address,
        pool_id: &String,
    ) -> i128 {
        sponsor.require_auth();
        let pool_id = Self::resolve_scholarship_pool_id(env, pool_id);
        let pool_key = DataKey3::ScholarshipPool(pool_id.clone());
        let mut pool: ScholarshipPool = env
            .storage()
            .persistent()
            .get(&pool_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ScholarshipPoolNotFound));
        if pool.sponsor != sponsor.clone() {
            soroban_sdk::panic_with_error!(env, Error::Unauthorized);
        }
        if env.ledger().sequence() < pool.expires_at_ledger {
            soroban_sdk::panic_with_error!(env, Error::ScholarshipPoolNotExpired);
        }
        let amount = pool.balance;
        if amount > 0 {
            let token_client = token::Client::new(env, &pool.token);
            token_client.transfer(&env.current_contract_address(), sponsor, &amount);
            pool.balance = 0;
            Self::persist(env, &pool_key, &pool);
        }
        env.events().publish(
            (
                Symbol::new(env, "scholarship_funds_withdrawn"),
                pool_id.clone(),
            ),
            (sponsor.clone(), amount, env.ledger().sequence()),
        );
        amount
    }

    /// Sponsor withdraws unused pool funds after the pool expiry.
    pub fn withdraw_scholarship_funds(
        env: Env,
        sponsor: Address,
        pool_id: String,
    ) -> i128 {
        Self::withdraw_scholarship_pool_internal(&env, &sponsor, &pool_id)
    }

    /// Alias for `withdraw_scholarship_funds`.
    pub fn withdraw_pool_funds(env: Env, sponsor: Address, pool_id: String) -> i128 {
        Self::withdraw_scholarship_pool_internal(&env, &sponsor, &pool_id)
    }

    /// Alias for `withdraw_scholarship_funds`.
    pub fn withdraw_unused_pool_funds(
        env: Env,
        sponsor: Address,
        pool_id: String,
    ) -> i128 {
        Self::withdraw_scholarship_pool_internal(&env, &sponsor, &pool_id)
    }

    /// Alias for `withdraw_scholarship_funds`.
    pub fn withdraw_scholarship_pool(
        env: Env,
        sponsor: Address,
        pool_id: String,
    ) -> i128 {
        Self::withdraw_scholarship_pool_internal(&env, &sponsor, &pool_id)
    }

    /// Alias for `withdraw_scholarship_funds`.
    pub fn withdraw_scholarship_pool_funds(
        env: Env,
        sponsor: Address,
        pool_id: String,
    ) -> i128 {
        Self::withdraw_scholarship_pool_internal(&env, &sponsor, &pool_id)
    }


    /// #706 — Callers read the `Course` once and pass it in so validation does
    /// not load the same record again.
    fn validate_enrollment(env: &Env, student: &Address, course_id: &String, course: &Course) {
        Self::validate_enrollment_for(env, student, course_id, course, course.price, true);
    }

    /// The shared enrollment guard chain.
    ///
    /// `enroll()` and `re_enroll()` both run it, so the two paid entry points
    /// can never drift apart again: every guard added here is enforced by both.
    ///
    /// `require_not_enrolled` is the only genuine difference between them — a
    /// first enrollment must not find an existing record, while a re-enrollment
    /// requires one and therefore skips that single check.
    fn validate_enrollment_for(
        env: &Env,
        student: &Address,
        course_id: &String,
        course: &Course,
        payment_amount: i128,
        require_not_enrolled: bool,
    ) {
        // #706 — `course` is supplied by the caller; do not read it again.

        if Self::is_student_blocked_internal(env, student) {
            Self::emit_enrollment_failed(env, student, course_id, "STUDENT_BLOCKED");
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }

        if Self::is_any_course_instructor_frozen(env, &course) {
            Self::emit_enrollment_failed(env, student, course_id, "INSTRUCTOR_FROZEN");
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if Self::is_admin(env, student) {
            Self::emit_enrollment_failed(env, student, course_id, "ADMIN_SELF_ENROLLMENT");
            soroban_sdk::panic_with_error!(&env, Error::EntryRestricted);
        }

        if Self::is_instructor_frozen_internal(env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if Self::is_admin(env, student) {
            soroban_sdk::panic_with_error!(&env, Error::EntryRestricted);
        }

        // Issue 168: Self-enrollment guard
        if *student == env.current_contract_address() {
            Self::emit_enrollment_failed(env, student, course_id, "ADMIN_SELF_ENROLLMENT");
            soroban_sdk::panic_with_error!(&env, Error::EntryRestricted);
        }

        if *student == course.instructor {
            Self::emit_enrollment_failed(env, student, course_id, "INSTRUCTOR_SELF_ENROLLMENT");
            soroban_sdk::panic_with_error!(&env, Error::EntryRestricted);
        }

        if course.status != CourseStatus::Active {
            // Emit rejection event with current status before panicking
            // so off-chain systems can distinguish status-based rejections
            // from other panic causes.
            env.events().publish(
                (Symbol::new(env, "enrollment_rejected"), course_id.clone()),
                EnrollmentRejected {
                    course_id: course_id.clone(),
                    student: student.clone(),
                    status: course.status.clone(),
                    ledger_sequence: env.ledger().sequence(),
                },
            );
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        if env.ledger().sequence() <= course.created_at_ledger {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        if let Some(enrollment_start_ledger) = course.enrollment_start_ledger {
            if env.ledger().sequence() < enrollment_start_ledger {
                Self::emit_enrollment_failed(env, student, course_id, "ENROLLMENT_NOT_STARTED");
                soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
            }
        }

        // Cohorts, when configured, replace open-ended enrollment with a
        // per-cohort window (#958).
        let _ = Self::resolve_cohort_for_enrollment(env, course_id);

        if require_not_enrolled
            && env
                .storage()
                .persistent()
                .has(&DataKey::Enrollment(student.clone(), course_id.clone()))
        {
            Self::emit_enrollment_failed(env, student, course_id, "ALREADY_ENROLLED");
            soroban_sdk::panic_with_error!(&env, Error::AlreadyEnrolled);
        }
        if let Some(cap) = course.max_capacity {
            let count = match course.capacity_mode {
                CapacityMode::Lifetime => course.total_enrollments,
                CapacityMode::Concurrent => course.active_enrollments,
            };
            if count >= cap {
                soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
            }
        }

        // Only enrollments with a positive payment count toward the platform cap.
        if payment_amount > 0 {
            if let Some(platform_cap) = env
                .storage()
                .instance()
                .get::<DataKey, u32>(&DataKey::PlatformEnrollmentCap)
            {
                let total_active: u32 = Self::read_total_active_enrollments(env);
                if total_active >= platform_cap {
                    Self::emit_enrollment_failed(env, student, course_id, "PLATFORM_CAP_EXCEEDED");
                    soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
                }
            }
        }

        if let Some(expiry) = course.expires_at_ledger {
            if env.ledger().sequence() >= expiry {
                Self::emit_enrollment_failed(env, student, course_id, "COURSE_EXPIRED");
                soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
            }
        }

        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(course.token.clone()))
        {
            Self::emit_enrollment_failed(env, student, course_id, "UNAPPROVED_TOKEN");
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        // #705 — Token precision is validated once by add_approved_token and
        // cached at approval time. Only whitelisted tokens reach this point,
        // so enrollment no longer performs a cross-contract decimals() call.

        // Every prerequisite course must have an issued, non-revoked
        // certificate on record for this student before enrollment proceeds.
        for i in 0..course.prerequisite_course_ids.len() {
            let prereq_id = course
                .prerequisite_course_ids
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::InconsistentState));

            let prereq_enrollment: Option<Enrollment> = env
                .storage()
                .persistent()
                .get(&DataKey::Enrollment(student.clone(), prereq_id.clone()));

            let has_valid_certificate = match prereq_enrollment {
                Some(e) if e.certificate_issued => match e.certificate_id {
                    Some(cert_id) => env
                        .storage()
                        .persistent()
                        .get::<DataKey, Certificate>(&DataKey::Certificate(cert_id))
                        .map(|c| !c.revoked)
                        .unwrap_or(false),
                    None => false,
                },
                _ => false,
            };

            if !has_valid_certificate {
                Self::emit_enrollment_failed(env, student, course_id, "PREREQUISITE_NOT_MET");
                soroban_sdk::panic_with_error!(&env, Error::InvalidPrerequisite);
            }
        }
    }

    /// Reverts when the course's current price exceeds the maximum the student
    /// is willing to pay. Guards against an instructor raising the price
    /// between the student's price quote and transaction execution (#361).
    fn assert_price_within_limit(env: &Env, price: i128, max_price: i128) {
        if price > max_price {
            soroban_sdk::panic_with_error!(env, Error::InvalidPrice);
        }
    }

    fn emit_enrollment_failed(env: &Env, student: &Address, course_id: &String, reason_code: &str) {
        env.events().publish(
            (Symbol::new(env, "enrollment_failed"), course_id.clone()),
            EnrollmentFailed {
                course_id: course_id.clone(),
                student: student.clone(),
                reason_code: String::from_str(env, reason_code),
                ledger_sequence: env.ledger().sequence(),
            },
        );
    }

    fn get_installment_plan_internal(
        env: &Env,
        course_id: &String,
    ) -> Option<InstallmentPlan> {
        env.storage()
            .persistent()
            .get(&DataKey3::InstallmentPlan(course_id.clone()))
    }

    fn installment_due_amount(total: i128, num_installments: u32, index: u32) -> i128 {
        if num_installments <= 1 {
            return total;
        }
        let count = num_installments as i128;
        let base = total / count;
        let remainder = total % count;
        if index >= num_installments - 1 {
            base + remainder
        } else {
            base
        }
    }

    fn persist_installment_state_after_enroll(
        env: &Env,
        student: &Address,
        course_id: &String,
        plan: Option<&InstallmentPlan>,
    ) {
        let key = DataKey3::InstallmentState(student.clone(), course_id.clone());
        match plan {
            Some(plan) if plan.num_installments > 1 => {
                let total_price = Self::get_course_internal(env, course_id)
                    .map(|course| course.price)
                    .unwrap_or(0);
                let now = env.ledger().sequence();
                let state = InstallmentState {
                    total_installments: plan.num_installments,
                    installments_paid: 1,
                    next_due_ledger: now.saturating_add(plan.interval_ledgers),
                    interval_ledgers: plan.interval_ledgers,
                    grace_period_ledgers: plan.grace_period_ledgers,
                    total_price,
                    overdue: false,
                };
                Self::persist(env, &key, &state);
            }
            _ => {
                env.storage().persistent().remove(&key);
            }
        }
    }

    fn refresh_installment_overdue(env: &Env, student: &Address, course_id: &String) -> bool {
        let key = DataKey3::InstallmentState(student.clone(), course_id.clone());
        let Some(mut state) = env
            .storage()
            .persistent()
            .get::<DataKey3, InstallmentState>(&key)
        else {
            return false;
        };
        let overdue = if state.installments_paid >= state.total_installments {
            false
        } else {
            let deadline = state
                .next_due_ledger
                .saturating_add(state.grace_period_ledgers);
            env.ledger().sequence() > deadline
        };
        if state.overdue != overdue {
            state.overdue = overdue;
            Self::persist(env, &key, &state);
        }
        overdue
    }

    fn enrollment_payer(env: &Env, student: &Address, course_id: &String) -> Address {
        env.storage()
            .persistent()
            .get(&DataKey3::EnrollmentPayer(student.clone(), course_id.clone()))
            .unwrap_or_else(|| student.clone())
    }

    fn clear_enrollment_payer(env: &Env, student: &Address, course_id: &String) {
        env.storage()
            .persistent()
            .remove(&DataKey3::EnrollmentPayer(student.clone(), course_id.clone()));
    }

    fn resolve_scholarship_pool_id(env: &Env, pool_id: &String) -> String {
        if env
            .storage()
            .persistent()
            .has(&DataKey3::ScholarshipPool(pool_id.clone()))
        {
            return pool_id.clone();
        }
        env.storage()
            .persistent()
            .get(&DataKey3::ScholarshipPoolAlias(pool_id.clone()))
            .unwrap_or_else(|| pool_id.clone())
    }

    fn record_enrollment_from_held_funds(
        env: &Env,
        student: &Address,
        course_id: &String,
        course: &Course,
        amount_paid: i128,
        platform_amount: i128,
        instructor_amount: i128,
        stats_revenue: i128,
        event_paid_amount: i128,
    ) {
        let enrollment_ref = Self::generate_enrollment_ref(env);
        let enrollment = Enrollment {
            student: student.clone(),
            course_id: course_id.clone(),
            amount_paid,
            enrolled_at_ledger: env.ledger().sequence(),
            completed: false,
            certificate_issued: false,
            certificate_id: None,
            evidence_hash: None,
            is_refunded: false,
            course_version: course.version,
            content_hash: course.content_hash.clone(),
            platform_amount,
            instructor_amount,
            enrollment_ref,
            completed_at_ledger: None,
            enrollment_expiry_ledgers: course.enrollment_expiry_ledgers,
            checkpoints_completed: 0,
            cohort_id: None,
            referrer: None,
            payment_token: course.token.clone(),
        };
        Self::persist(
            env,
            &DataKey::Enrollment(student.clone(), course_id.clone()),
            &enrollment,
        );

        let mut stats = Self::read_course_stats(env, course_id, course);
        stats.total_enrollments = stats
            .total_enrollments
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        stats.active_enrollments = stats
            .active_enrollments
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        stats.total_earned = stats
            .total_earned
            .checked_add(stats_revenue)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        Self::write_course_stats(env, course_id, &stats);

        let total_active = Self::read_total_active_enrollments(env);
        Self::write_total_active_enrollments(
            env,
            total_active
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow)),
        );

        Self::update_instructor_stats(env, &course.instructor, |s| {
            s.total_students = s
                .total_students
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        });
        Self::increment_student_enrollment_count(env, student);

        let treasury = Self::effective_treasury(env);
        env.events().publish(
            (Symbol::new(env, "student_enrolled"), course_id.clone()),
            (
                student.clone(),
                course_id.clone(),
                event_paid_amount,
                platform_amount,
                instructor_amount,
                env.ledger().sequence(),
                treasury,
                Self::payout_breakdown(env, course, instructor_amount),
            ),
        );
    }

    fn enroll_internal(
        env: &Env,
        student: &Address,
        course_id: &String,
        max_price: i128,
        coupon_code: Option<Bytes>,
        referrer: Option<Address>,
    ) -> bool {
        Self::enroll_internal_with_payer(env, student, student, course_id, max_price, coupon_code, referrer)
    }

    fn enroll_internal_with_payer(
        env: &Env,
        payer: &Address,
        student: &Address,
        course_id: &String,
        max_price: i128,
        coupon_code: Option<Bytes>,
        referrer: Option<Address>,
    ) -> bool {
        Self::enroll_internal_with_payer_token(
            env, payer, student, course_id, max_price, coupon_code, referrer, None,
        )
    }

    fn enroll_internal_with_payer_token(
        env: &Env,
        payer: &Address,
        student: &Address,
        course_id: &String,
        max_price: i128,
        coupon_code: Option<Bytes>,
        referrer: Option<Address>,
        payment_token: Option<Address>,
    ) -> bool {
        let mut course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let payment_token = payment_token.unwrap_or_else(|| course.token.clone());
        let unit_price = Self::resolve_course_token_price_internal(&course, &payment_token)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved));
        let validation_course = Course {
            token: payment_token.clone(),
            price: unit_price,
            ..course.clone()
        };
        Self::validate_enrollment(env, student, course_id, &validation_course);

        let coupon = coupon_code.map(|code| {
            let code_hash = env.crypto().sha256(&code).to_bytes();
            let key = DataKey2::CourseCoupon(
                course_id.clone(),
                course.created_at_ledger,
                code_hash.clone(),
            );
            let coupon: Coupon = env
                .storage()
                .persistent()
                .get(&key)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CouponNotFound));
            if env.ledger().sequence() >= coupon.expires_at_ledger {
                soroban_sdk::panic_with_error!(env, Error::CouponExpired);
            }
            if coupon.uses >= coupon.max_uses {
                soroban_sdk::panic_with_error!(env, Error::CouponExhausted);
            }
            (key, code_hash, coupon)
        });
        let amount = coupon.as_ref().map_or(unit_price, |(_, _, coupon)| {
            unit_price - Self::compute_fee_amount(env, unit_price, coupon.discount_bps)
        });
        Self::validate_enrollment_for(env, student, course_id, &validation_course, amount, true);
        let cohort_id = Self::resolve_cohort_for_enrollment(env, course_id);

        // #361 — Guard against a price change between the price the student
        // approved and execution: revert before any payment is attempted when
        // the current price exceeds the student's stated maximum.
        Self::assert_price_within_limit(env, amount, max_price);

        // Atomicity guarantee: Soroban executes a single contract invocation
        // (and everything it calls) as one atomic unit — no other
        // transaction can observe or mutate this course's state between the
        // status check in validate_enrollment() above and the token
        // transfer below. This re-check exists anyway, immediately before
        // payment, so that if a future refactor ever separates
        // course-fetching from payment (e.g. introduces an async step),
        // the status is still re-verified at the tightest possible point
        // rather than relying solely on the earlier check.
        if course.status != CourseStatus::Active {
            // Emit rejection event with current status before panicking
            // so off-chain systems can distinguish status-based rejections
            // from other panic causes.
            env.events().publish(
                (Symbol::new(env, "enrollment_rejected"), course_id.clone()),
                EnrollmentRejected {
                    course_id: course_id.clone(),
                    student: student.clone(),
                    status: course.status.clone(),
                    ledger_sequence: env.ledger().sequence(),
                },
            );
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        // Failure counter is pre-incremented so repeated failures on a broken
        // token eventually trip the circuit breaker (#178), then cleared on
        // success below.
        let failure_key = DataKey::CourseFailureCount(course_id.clone());
        let failure_count: u32 = env.storage().persistent().get(&failure_key).unwrap_or(0);
        let new_failure_count = failure_count
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        Self::persist(env, &failure_key, &new_failure_count);

        // Trip before attempting another transfer once the course has
        // exhausted its consecutive-failure budget (#178). The counter is
        // cleared as part of the tripping call so a later retry starts from
        // a clean slate, and the course record is left untouched: callers
        // observe the rejection event and decide on moderation separately.
        if new_failure_count >= Self::CIRCUIT_BREAKER_THRESHOLD {
            Self::emit_enrollment_failed(env, student, course_id, "CIRCUIT_BREAKER_TRIPPED");
            Self::persist(env, &failure_key, &0u32);
            soroban_sdk::panic_with_error!(env, Error::CircuitBreakerTripped);
        }

        // Shared payment + fee split with re_enroll() (#359).
        let Some((actual_amount_paid, platform_amount, instructor_amount)) =
            Self::collect_enrollment_payment_from(
                env,
                payer,
                student,
                course_id,
                &course,
                &payment_token,
                amount,
                referrer.as_ref(),
            )
        else {
            return false;
        };
        let installment_plan = Self::get_installment_plan_internal(env, course_id);
        let earned_increment = if installment_plan.is_some() {
            actual_amount_paid
        } else {
            unit_price
        };
        let treasury = Self::read_treasury(env);

        // Transfer succeeded — reset the circuit-breaker failure counter.
        // Also check whether the pre-incremented count crossed the threshold:
        // if CIRCUIT_BREAKER_THRESHOLD consecutive calls all failed before this
        // success, the course will have been paused by a prior invocation, so
        // this success can still proceed (the course status check in
        // validate_enrollment would have rejected it if it were Paused).
        Self::persist(&env, &failure_key, &0u32);

        // Record enrollment
        let enrollment_ref = Self::generate_enrollment_ref(&env);
        let enrollment = Enrollment {
            student: student.clone(),
            course_id: course_id.clone(),
            amount_paid: actual_amount_paid,
            enrolled_at_ledger: env.ledger().sequence(),
            completed: false,
            certificate_issued: false,
            certificate_id: None,
            evidence_hash: None,
            is_refunded: false,
            course_version: course.version,
            content_hash: course.content_hash.clone(),
            platform_amount,
            instructor_amount,
            enrollment_ref: enrollment_ref.clone(),
            completed_at_ledger: None,
            enrollment_expiry_ledgers: course.enrollment_expiry_ledgers,
            checkpoints_completed: 0,
            cohort_id,
            referrer: referrer.clone(),
            payment_token: payment_token.clone(),
        };

        let content_version = content_history::ensure_current(&env, &course_id, &course.content_hash);
        content_history::record_enrollment(&env, &enrollment.enrollment_ref, content_version);

        Self::persist(
            &env,
            &DataKey::Enrollment(student.clone(), course_id.clone()),
            &enrollment,
        );
        Self::index_enrollment_ref(&env, &enrollment_ref, &student, &course_id);
        if payer != student {
            Self::persist(
                env,
                &DataKey3::EnrollmentPayer(student.clone(), course_id.clone()),
                payer,
            );
        }
        Self::persist_installment_state_after_enroll(
            env,
            student,
            course_id,
            installment_plan.as_ref(),
        );
        // Index the course under the student for the dashboard overview
        // (#996); deduped, so repeat paths never add a second entry.
        Self::index_student_course(env, student, course_id);

        // Update course stats without rewriting the static Course entry.
        let mut stats = Self::read_course_stats(&env, &course_id, &course);
        stats.total_enrollments = stats
            .total_enrollments
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        stats.active_enrollments = stats
            .active_enrollments
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        stats.total_earned = stats
            .total_earned
            .checked_add(earned_increment)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        stats.gross_revenue = stats
            .gross_revenue
            .checked_add(unit_price)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        stats.net_revenue = stats.total_earned;
        Self::record_course_revenue(&env, &mut stats, &payment_token, unit_price, 0);
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);
        Self::write_course_stats(&env, &course_id, &stats);

        // Platform-wide counter — written once (#641).
        if actual_amount_paid > 0 {
            Self::adjust_total_active_enrollments(env, true);
        }

        Self::update_instructor_stats(env, &course.instructor, |s| {
            s.total_students = s
                .total_students
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        });

        Self::increment_student_enrollment_count(env, student);

        if let Some((key, code_hash, mut coupon)) = coupon {
            coupon.uses += 1;
            Self::persist(env, &key, &coupon);
            let ledger_seq = env.ledger().sequence();
            env.events().publish(
                (Symbol::new(env, "coupon_redeemed"), course_id.clone()),
                (
                    course_id.clone(),
                    student.clone(),
                    ledger_seq,
                    code_hash,
                    coupon.discount_bps,
                    actual_amount_paid,
                    coupon.uses,
                ),
            );
        }

        // Emit enrollment receipt event with complete payment breakdown
        env.events().publish(
            (Symbol::new(env, "student_enrolled"), course_id.clone()),
            (
                student.clone(),
                course_id.clone(),
                actual_amount_paid,
                platform_amount,
                instructor_amount,
                env.ledger().sequence(),
                treasury.clone(),
                Self::payout_breakdown(env, &course, instructor_amount),
            ),
        );

        if payer != student {
            let gift_payload = (
                payer.clone(),
                student.clone(),
                course_id.clone(),
                actual_amount_paid,
                env.ledger().sequence(),
            );
            env.events().publish(
                (Symbol::new(env, "enrolled_for"), course_id.clone()),
                gift_payload.clone(),
            );
            env.events().publish(
                (Symbol::new(env, "enrollment_gifted"), course_id.clone()),
                gift_payload,
            );
        }

        true
    }

    /// Like `enroll_internal`, but skips the `validate_enrollment()` guard.
    ///
    /// This is used by `batch_enroll()` after it has already validated every
    /// course in the batch up front, avoiding the duplicate validation cost
    /// that previously doubled the read/CPU work per course.
    ///
    /// # Safety
    ///
    /// Callers must ensure `validate_enrollment()` was already called for
    /// this `(student, course_id)` pair in the same transaction. Direct
    /// external callers must use `enroll_internal()` instead.
    fn enroll_internal_validated(
        env: &Env,
        student: &Address,
        course_id: &String,
        max_price: i128,
    ) -> bool {
        let mut course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        Self::assert_price_within_limit(env, course.price, max_price);

        if course.status != CourseStatus::Active {
            env.events().publish(
                (Symbol::new(env, "enrollment_rejected"), course_id.clone()),
                EnrollmentRejected {
                    course_id: course_id.clone(),
                    student: student.clone(),
                    status: course.status.clone(),
                    ledger_sequence: env.ledger().sequence(),
                },
            );
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        // Transfer full price from student to contract, then distribute platform fee.
        //
        // #178 — Circuit breaker: if the token transfer panics (e.g. broken token
        // contract, zero balance on the contract side, or a token-level pause),
        // the Soroban runtime will revert the entire transaction so we never reach
        // the failure-counter increment. Instead we track the number of *successful*
        // path executions vs panics externally by using a per-course failure counter
        // stored in persistent storage. Because Soroban reverts all state on panic,
        // we must increment the failure counter BEFORE attempting the transfer and
        // then clear/decrement it AFTER a successful transfer.
        let failure_key = DataKey::CourseFailureCount(course_id.clone());
        let failure_count: u32 = env.storage().persistent().get(&failure_key).unwrap_or(0);
        let new_failure_count = failure_count
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        Self::persist(env, &failure_key, &new_failure_count);

        let Some((actual_amount_paid, platform_amount, instructor_amount)) =
            Self::collect_enrollment_payment(env, student, course_id, &course, &course.token, course.price, None)
        else {
            return false;
        };
        let treasury = Self::read_treasury(env);

        Self::persist(env, &failure_key, &0u32);

        if new_failure_count >= Self::CIRCUIT_BREAKER_THRESHOLD
            && course.status == CourseStatus::Active
        {
            course.status = CourseStatus::Paused;
            course.last_updated_ledger = env.ledger().sequence();
            Self::persist_course(env, course_id, &course);
            env.events().publish(
                (
                    Symbol::new(env, "course_circuit_breaker_tripped"),
                    course_id.clone(),
                ),
                (
                    course_id.clone(),
                    new_failure_count,
                    env.ledger().sequence(),
                ),
            );
        }

        let enrollment_ref = Self::generate_enrollment_ref(env);
        let enrollment = Enrollment {
            student: student.clone(),
            course_id: course_id.clone(),
            amount_paid: actual_amount_paid,
            enrolled_at_ledger: env.ledger().sequence(),
            completed: false,
            certificate_issued: false,
            certificate_id: None,
            evidence_hash: None,
            is_refunded: false,
            course_version: course.version,
            content_hash: course.content_hash.clone(),
            platform_amount,
            instructor_amount,
            enrollment_ref: enrollment_ref.clone(),
            completed_at_ledger: None,
            enrollment_expiry_ledgers: course.enrollment_expiry_ledgers,
            checkpoints_completed: 0,
            cohort_id: Self::resolve_cohort_for_enrollment(env, course_id),
            referrer: None,
            payment_token: course.token.clone(),
        };

        let content_version = content_history::ensure_current(&env, &course_id, &course.content_hash);
        content_history::record_enrollment(&env, &enrollment.enrollment_ref, content_version);

        Self::persist(
            env,
            &DataKey::Enrollment(student.clone(), course_id.clone()),
            &enrollment,
        );
        Self::index_enrollment_ref(&env, &enrollment_ref, &student, &course_id);
        // Index the course under the student for the dashboard overview
        // (#996); deduped, so repeat paths never add a second entry.
        Self::index_student_course(env, student, course_id);

        let mut stats = Self::read_course_stats(env, course_id, &course);
        stats.total_enrollments = stats
            .total_enrollments
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        stats.active_enrollments = stats
            .active_enrollments
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        stats.total_earned = stats
            .total_earned
            .checked_add(course.price)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        stats.gross_revenue = stats
            .gross_revenue
            .checked_add(course.price)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        stats.net_revenue = stats.total_earned;
        Self::record_course_revenue(&env, &mut stats, &course.token, course.price, 0);
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(env, course_id, &course);
        Self::write_course_stats(env, course_id, &stats);

        let total_active = Self::read_total_active_enrollments(env);
        Self::write_total_active_enrollments(
            env,
            total_active
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow)),
        );

        Self::update_instructor_stats(env, &course.instructor, |s| {
            s.total_students = s
                .total_students
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        });
        Self::increment_student_enrollment_count(env, student);

        env.events().publish(
            (Symbol::new(env, "student_enrolled"), course_id.clone()),
            (
                student.clone(),
                course_id.clone(),
                actual_amount_paid,
                platform_amount,
                instructor_amount,
                env.ledger().sequence(),
                treasury,
                Self::payout_breakdown(env, &course, instructor_amount),
            ),
        );

        true
    }

    /// Collect payment and split fees for a paid enrollment.
    ///
    /// Both `enroll()` and `re_enroll()` go through this helper so the payment
    /// path (risk flags, fee deduction, token transfer, fee accrual and
    /// instructor credit) is defined once (#359). On a transfer failure an
    /// `enrollment_failed` event is emitted and `None` is returned; no
    /// enrollment or counter state has been touched at that point.
    fn collect_enrollment_payment(
        env: &Env,
        student: &Address,
        course_id: &String,
        course: &Course,
        token: &Address,
        amount: i128,
        referrer: Option<&Address>,
    ) -> Option<(i128, i128, i128)> {
        if Self::active_subscription(env, student, &course.instructor).is_some() {
            return Some((0, 0, 0));
        }
        Self::collect_enrollment_payment_from(
            env, student, student, course_id, course, token, amount, referrer,
        )
    }

    fn collect_enrollment_payment_from(
        env: &Env,
        payer: &Address,
        student: &Address,
        course_id: &String,
        course: &Course,
        token: &Address,
        amount: i128,
        referrer: Option<&Address>,
    ) -> Option<(i128, i128, i128)> {
        // `amount` is the price after any coupon discount; an installment plan
        // splits that amount and only the first installment is charged now.
        let charge_amount = match Self::get_installment_plan_internal(env, course_id) {
            Some(plan) => Self::installment_due_amount(
                amount,
                plan.num_installments,
                0,
            ),
            None => amount,
        };
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(env, student, token);
        let (instructor_amount, platform_amount) = Self::deduct_fee(
            env,
            token,
            charge_amount,
            Self::course_fee_override_bps(env, course_id),
            Some(course_id.clone()),
            student.clone(),
            is_new_customer,
            is_btc_eth,
            Some(&course.instructor),
        );

        if charge_amount == 0 {
            return Some((0, platform_amount, instructor_amount));
        }

        let token_client = token::Client::new(env, token);
        let balance_before = token_client.balance(&env.current_contract_address());
        if token_client
            .try_transfer(payer, &env.current_contract_address(), &charge_amount)
            .is_err()
        {
            Self::emit_enrollment_failed(env, student, course_id, "INSUFFICIENT_BALANCE");
            return None;
        }
        let balance_after = token_client.balance(&env.current_contract_address());
        let amount_paid = balance_after
            .checked_sub(balance_before)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        if amount_paid != charge_amount {
            Self::emit_enrollment_failed(env, student, course_id, "TRANSFER_AMOUNT_MISMATCH");
            return None;
        }

        if platform_amount > 0 {
            let referral_reward = if let Some(referrer) = referrer {
                let share_bps = Self::get_referral_share_bps(env.clone());
                let reward = platform_amount
                    .checked_mul(share_bps as i128)
                    .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow))
                    / 10_000;
                if reward > 0 {
                    Self::credit_referral_earnings(env, referrer, token, reward);
                }
                reward
            } else {
                0
            };
            let treasury_amount = platform_amount
                .checked_sub(referral_reward)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
            // The treasury share is accrued in-contract and paid out in
            // bounded batches by sweep_platform_fees().
            if treasury_amount > 0 {
                Self::accrue_platform_fee(env, course_id, course, token, treasury_amount);
            }
            if referral_reward > 0 {
                Self::increment_platform_fees_collected(env, token, referral_reward);
            }
        }
        if instructor_amount > 0 {
            Self::credit_instructor_shares(env, course, token, instructor_amount);
        }

        Some((amount_paid, platform_amount, instructor_amount))
    }

    /// Re-enroll a student after a completed or expired prior attempt.
    ///
    /// Unlike `enroll()`, this is allowed even though an `Enrollment` record
    /// already exists for this (student, course_id) pair when that record is
    /// completed or has expired. The prior record — including evidence hash
    /// and certificate linkage for completed attempts — is archived to
    /// `EnrollmentHistory` before a fresh `Enrollment` is created, so nothing
    /// about the original attempt or any certificate already issued for it
    /// is overwritten. The student is charged again, exactly as for a
    /// first-time enrollment.
    ///
    /// An incomplete, unexpired enrollment must still be completed before
    /// re-enrolling.
    ///
    /// # Arguments
    /// - `student`   — student's Stellar address (must sign)
    /// - `course_id` — the course to re-enroll in
    pub fn re_enroll(env: Env, student: Address, course_id: String, max_price: i128) -> bool {
        Self::require_not_paused(&env);
        student.require_auth();

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        // #361 — Guard against a price change between the price the student
        // approved and execution: revert before any payment is attempted when
        // the current price exceeds the student's stated maximum.
        Self::assert_price_within_limit(&env, course.price, max_price);

        // A re-enrollment is a paid enrollment and must clear exactly the same
        // guards as a first one — paused platform, blocked student, frozen
        // instructor, admin/contract/self-enrollment, course status/schedule,
        // token allowlist, prerequisites, capacity (capacity_mode aware) and
        // the platform-wide cap. The only skipped guard is "already enrolled",
        // because a prior record is required here (#353, #641).
        Self::validate_enrollment_for(&env, &student, &course_id, &course, course.price, false);
        let cohort_id = Self::resolve_cohort_for_enrollment(&env, &course_id);

        let enrollment_key = DataKey::Enrollment(student.clone(), course_id.clone());
        let previous_enrollment: Enrollment = env
            .storage()
            .persistent()
            .get(&enrollment_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError));

        let previous_enrollment_expired =
            Self::is_enrollment_expired(&env, &course, &previous_enrollment);
        if !previous_enrollment.completed && !previous_enrollment_expired {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        if let Some(expiry) = course.expires_at_ledger {
            if env.ledger().sequence() >= expiry {
                soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
            }
        }

        let Some((actual_amount_paid, platform_amount, instructor_amount)) =
            Self::collect_enrollment_payment(&env, &student, &course_id, &course, &course.token, course.price, None)
        else {
            return false;
        };
        let installment_plan = Self::get_installment_plan_internal(&env, &course_id);
        let earned_increment = if installment_plan.is_some() {
            actual_amount_paid
        } else {
            course.price
        };
        let treasury = Self::read_treasury(&env);

        let previous_was_completed = previous_enrollment.completed;
        let previous_was_paid = previous_enrollment.amount_paid > 0;

        // Archive the prior enrollment — completed or expired — before it is
        // overwritten. Completed attempts keep their evidence hash and
        // certificate_id linkage; expired attempts remain incomplete.
        let history_key = DataKey::EnrollmentHistory(student.clone(), course_id.clone());
        let mut history: Vec<Enrollment> = env
            .storage()
            .persistent()
            .get(&history_key)
            .unwrap_or_else(|| Vec::new(&env));
        
        // Cap history at 10 entries to prevent unbounded growth
        const MAX_HISTORY: u32 = 10;
        if history.len() >= MAX_HISTORY {
            history.remove(0);
        }
        
        history.push_back(previous_enrollment);
        Self::persist(&env, &history_key, &history);

        let new_enrollment_ref = Self::generate_enrollment_ref(&env);
        let new_enrollment = Enrollment {
            student: student.clone(),
            course_id: course_id.clone(),
            amount_paid: actual_amount_paid,
            enrolled_at_ledger: env.ledger().sequence(),
            completed: false,
            certificate_issued: false,
            certificate_id: None,
            evidence_hash: None,
            is_refunded: false,
            course_version: course.version,
            content_hash: course.content_hash.clone(),
            platform_amount,
            instructor_amount,
            enrollment_ref: new_enrollment_ref,
            completed_at_ledger: None,
            enrollment_expiry_ledgers: course.enrollment_expiry_ledgers,
            checkpoints_completed: 0,
            cohort_id,
            referrer: None,
            payment_token: course.token.clone(),
        };

        let content_version = content_history::ensure_current(&env, &course_id, &course.content_hash);
        content_history::record_enrollment(&env, &new_enrollment.enrollment_ref, content_version);
        Self::persist(&env, &enrollment_key, &new_enrollment);
        Self::index_enrollment_ref(&env, &new_enrollment.enrollment_ref, &student, &course_id);
        env.storage()
            .persistent()
            .remove(&DataKey3::EnrollmentPayer(student.clone(), course_id.clone()));
        Self::persist_installment_state_after_enroll(
            &env,
            &student,
            &course_id,
            installment_plan.as_ref(),
        );
        // Already indexed from the first enrollment; this deduped call
        // (#996) only backfills students enrolled before the index existed.
        Self::index_student_course(&env, &student, &course_id);

        let mut stats = Self::read_course_stats(&env, &course_id, &course);
        stats.total_enrollments = stats
            .total_enrollments
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

        // A completed attempt was already removed from the active counters
        // by mark_completed(). An expired attempt is still counted as active,
        // so release that slot before counting the new enrollment.
        if !previous_was_completed && stats.active_enrollments > 0 {
            stats.active_enrollments -= 1;
        }
        stats.active_enrollments = stats
            .active_enrollments
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        stats.total_earned = stats
            .total_earned
            .checked_add(earned_increment)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        stats.gross_revenue = stats
            .gross_revenue
            .checked_add(course.price)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        stats.net_revenue = stats.total_earned;
        Self::record_course_revenue(&env, &mut stats, &course.token, course.price, 0);
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);
        Self::write_course_stats(&env, &course_id, &stats);

        if !previous_was_completed && previous_was_paid {
            Self::adjust_total_active_enrollments(&env, false);
        }
        if course.price > 0 {
            Self::adjust_total_active_enrollments(&env, true);
        }

        Self::update_instructor_stats(&env, &course.instructor, |s| {
            s.total_students = s
                .total_students
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        });

        Self::increment_student_enrollment_count(&env, &student);

        // #358 - re-enrollment moves the same funds as enroll(), so it emits
        // the same single canonical payment event (see #366).
        env.events().publish(
            (Symbol::new(&env, "student_enrolled"), course_id.clone()),
            (
                student.clone(),
                course_id.clone(),
                actual_amount_paid,
                platform_amount,
                instructor_amount,
                env.ledger().sequence(),
                treasury.clone(),
                Self::payout_breakdown(&env, &course, instructor_amount),
            ),
        );

        env.events().publish(
            (Symbol::new(&env, "student_re_enrolled"), course_id.clone()),
            (
                student,
                course_id,
                actual_amount_paid,
                platform_amount,
                instructor_amount,
                env.ledger().sequence(),
            ),
        );

        true
    }

    /// Instructor withdraws a specific positive `amount` of accumulated earnings
    /// for a given token. Panics with `Error::InvalidWithdrawal` when
    /// `amount <= 0`. Use `withdraw_all_earnings()` to withdraw the full
    /// available balance.
    ///
    /// `destination` is where the funds are sent. `None` sends them to
    /// `instructor` (previous behaviour). Only the instructor must sign;
    /// the destination does not need to authorize anything. (#349)
    ///
    /// Frozen instructors cannot withdraw until an admin unfreezes them.
    /// Withdrawals reduce `get_instructor_earnings()` but do not change
    /// `get_instructor_lifetime_earnings()`.
    ///
    /// Emits `earnings_withdrawn`:
    /// - Topics: `("earnings_withdrawn", instructor, token)`
    /// - Data: `(token, withdraw_amount, recipient, new_balance, ledger_sequence)`
    pub fn withdraw_earnings(
        env: Env,
        instructor: Address,
        token: Address,
        amount: i128,
        destination: Option<Address>,
    ) {
        Self::require_not_paused(&env);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        instructor.require_auth();

        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if amount <= 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidWithdrawal);
        }

        Self::withdraw_earnings_internal(&env, &instructor, &token, amount, destination);
    }

    /// Instructor withdraws all accumulated earnings for a given token.
    ///
    /// `destination` is where the funds are sent. `None` sends them to
    /// `instructor`. Only the instructor must sign; the destination does not
    /// need to authorize anything. (#346, #349)
    ///
    /// Frozen instructors cannot withdraw until an admin unfreezes them.
    /// Returns without transferring when the available balance is zero.
    /// Withdrawals reduce `get_instructor_earnings()` but do not change
    /// `get_instructor_lifetime_earnings()`.
    pub fn withdraw_all_earnings(
        env: Env,
        instructor: Address,
        token: Address,
        destination: Option<Address>,
    ) {
        Self::require_not_paused(&env);
        instructor.require_auth();

        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        let earnings_key = DataKey::InstructorEarnings(instructor.clone(), token.clone());
        let balance: i128 = env.storage().persistent().get(&earnings_key).unwrap_or(0);

        Self::withdraw_earnings_internal(&env, &instructor, &token, balance, destination);
    }

    fn withdraw_earnings_internal(
        env: &Env,
        instructor: &Address,
        token: &Address,
        withdraw_amount: i128,
        destination: Option<Address>,
    ) {
        let recipient = destination.unwrap_or_else(|| instructor.clone());

        if recipient == env.current_contract_address() {
            soroban_sdk::panic_with_error!(env, Error::InvalidWithdrawal);
        }

        if withdraw_amount == 0 {
            return;
        }

        let earnings_key = DataKey::InstructorEarnings(instructor.clone(), token.clone());
        let balance: i128 = env.storage().persistent().get(&earnings_key).unwrap_or(0);

        if withdraw_amount > balance {
            soroban_sdk::panic_with_error!(env, Error::InvalidWithdrawal);
        }

        let new_balance = balance
            .checked_sub(withdraw_amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));

        if new_balance == 0 {
            env.storage().persistent().remove(&earnings_key);
            Self::remove_instructor_earning_token(&env, &instructor, &token);
        } else {
            Self::persist(env, &earnings_key, &new_balance);
        }

        // Decrement total outstanding instructor earnings for this token
        let outstanding_key = DataKey2::TotalInstructorEarnings(token.clone());
        let current_outstanding: i128 = env.storage().instance().get(&outstanding_key).unwrap_or(0);
        let new_outstanding = current_outstanding.saturating_sub(withdraw_amount);
        if new_outstanding == 0 {
            env.storage().instance().remove(&outstanding_key);
        } else {
            env.storage()
                .instance()
                .set(&outstanding_key, &new_outstanding);
        }

        let token_client = token::Client::new(env, token);
        token_client.transfer(
            &env.current_contract_address(),
            &recipient,
            &withdraw_amount,
        );

        env.events().publish(
            (
                Symbol::new(env, "earnings_withdrawn"),
                instructor.clone(),
                token.clone(),
            ),
            (
                token.clone(),
                withdraw_amount,
                recipient,
                new_balance,
                env.ledger().sequence(),
            ),
        );
    }

    /// Get the currently withdrawable earnings for an instructor and token.
    /// This balance is reduced by `withdraw_earnings()` and by refunds.
    pub fn get_instructor_earnings(env: Env, instructor: Address, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::InstructorEarnings(instructor, token))
            .unwrap_or(0)
    }

    /// List all token addresses in which `instructor` currently holds a
    /// non-zero withdrawable earnings balance.
    pub fn get_instructor_earning_tokens(env: Env, instructor: Address) -> Vec<Address> {
        env.storage()
            .persistent()
            .get(&DataKey2::InstructorEarningTokens(instructor))
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// Get lifetime net earnings for an instructor in a specific token.
    ///
    /// This counter is credited on enrollment and debited on refunds, and is
    /// intentionally unaffected by withdrawals. It is token-scoped so values
    /// denominated in different assets are never added together.
    pub fn get_instructor_lifetime_earnings(env: Env, instructor: Address, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::InstructorLifetimeEarnings(instructor, token))
            .unwrap_or(0)
    }

    /// Internal helper: per-component liability breakdown for a token (#919).
    ///
    /// Every component that can block an emergency `withdraw_tokens` sweep is
    /// reported separately so callers can see which liability holds funds.
    pub(crate) fn liability_breakdown_internal(
        env: &Env,
        token: &Address,
    ) -> LiabilityBreakdown {
        let instructor_earnings: i128 = env
            .storage()
            .instance()
            .get(&DataKey2::TotalInstructorEarnings(token.clone()))
            .unwrap_or(0);
        let arbitration_fees_held: i128 = env
            .storage()
            .persistent()
            .get(&DataKey2::ArbitrationFeesHeld(token.clone()))
            .unwrap_or(0);
        let refund_reserve: i128 = env
            .storage()
            .persistent()
            .get(&DataKey2::RefundReserve(token.clone()))
            .unwrap_or(0);
        let committed_refund_reserve: i128 = env
            .storage()
            .persistent()
            .get(&DataKey2::CommittedRefundReserve(token.clone()))
            .unwrap_or(0);
        let referral_earnings: i128 = env
            .storage()
            .instance()
            .get(&DataKey3::ReferralTotalEarnings(token.clone()))
            .unwrap_or(0);
        let total = instructor_earnings
            .checked_add(arbitration_fees_held)
            .and_then(|sum| sum.checked_add(refund_reserve))
            .and_then(|sum| sum.checked_add(committed_refund_reserve))
            .and_then(|sum| sum.checked_add(referral_earnings))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        LiabilityBreakdown {
            instructor_earnings,
            arbitration_fees_held,
            refund_reserve,
            committed_refund_reserve,
            referral_earnings,
            total,
        }
    }

    /// Internal helper: returns instructor earnings, open arbitration fees,
    /// refund-reserve balances, committed refund reserves and referral
    /// earnings owed for a token.
    pub(crate) fn get_total_liabilities_internal(env: &Env, token: &Address) -> i128 {
        Self::liability_breakdown_internal(env, token).total
    }

    /// Get total tracked liabilities for instructor earnings, open arbitration
    /// fees and the refund reserve for a token.
    pub fn get_total_liabilities(env: Env, token: Address) -> i128 {
        Self::get_total_liabilities_internal(&env, &token)
    }

    /// Get the per-component liability breakdown for a token (#919).
    ///
    /// `withdraw_tokens` fails with `Error::InsufficientWithdrawalSurplus`
    /// whenever the requested amount exceeds the surplus (balance minus
    /// liabilities). This getter names each blocking component — instructor
    /// earnings, arbitration fees held and the refund reserve — plus their
    /// total, so admins no longer have to guess which liability blocked the
    /// sweep.
    pub fn get_liability_breakdown(env: Env, token: Address) -> LiabilityBreakdown {
        Self::liability_breakdown_internal(&env, &token)
    }

    /// Return the total balance the contract owes for a token.
    ///
    /// This is an alias for `get_total_liabilities` and is the sum of
    /// un-withdrawn instructor earnings, open arbitration fees held, and the
    /// refund reserve for the token. It is the amount that must remain
    /// available before any surplus can be swept.
    ///
    /// # Arguments
    /// - `env`   — the contract environment (implicit)
    /// - `token` — the token contract address to query
    ///
    /// # Returns
    /// The total owed balance for `token`, in the token's smallest unit.
    ///
    /// # Authorization
    /// Permissionless read-only view; no signature or role is required.
    ///
    /// # Errors
    /// - `Error::ArithmeticOverflow` (code 25) — the sum of earnings,
    ///   arbitration fees and refund reserve exceeds `i128::MAX`.
    ///
    /// # Events
    /// Emits no events.
    pub fn get_owed_balance(env: Env, token: Address) -> i128 {
        Self::get_total_liabilities_internal(&env, &token)
    }

    /// Return the total un-withdrawn instructor earnings for a token.
    ///
    /// This aggregates every instructor's withdrawable balance for `token`.
    /// It decreases when instructors call `withdraw_earnings` and when
    /// earnings are refunded to students.
    ///
    /// # Arguments
    /// - `env`   — the contract environment (implicit)
    /// - `token` — the token contract address to query
    ///
    /// # Returns
    /// The outstanding instructor earnings for `token`, in the token's
    /// smallest unit; `0` when none have accrued.
    ///
    /// # Authorization
    /// Permissionless read-only view; no signature or role is required.
    ///
    /// # Errors
    /// None. This function never panics.
    ///
    /// # Events
    /// Emits no events.
    pub fn get_outstanding_earnings(env: Env, token: Address) -> i128 {
        env.storage()
            .instance()
            .get(&DataKey2::TotalInstructorEarnings(token))
            .unwrap_or(0)
    }

    /// Get total arbitration fees held for a token.
    ///
    /// Reads the same `ArbitrationFeesHeld` counter that the liability
    /// breakdown uses, so this getter and `get_liability_breakdown` can never
    /// disagree. The older `TotalArbitrationFees` instance counter is kept
    /// written for storage-layout compatibility but is no longer read.
    pub fn get_total_arbitration_fees(env: Env, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey2::ArbitrationFeesHeld(token))
            .unwrap_or(0)
    }

    /// Get net cumulative platform fees collected for a token.
    /// Incremented when platform fees are collected on enrollment and
    /// decremented when platform fees are refunded.
    pub fn get_platform_fees_collected(env: Env, token: Address) -> i128 {
        env.storage()
            .instance()
            .get(&DataKey2::PlatformFeesCollected(token))
            .unwrap_or(0)
    }

    /// Return the surplus token balance available to be swept by an admin.
    ///
    /// The surplus is the contract's actual token balance minus its tracked
    /// liabilities (outstanding instructor earnings, held arbitration fees and
    /// the refund reserve). It is the maximum amount `withdraw_tokens` can
    /// move out of the contract for `token`.
    ///
    /// # Arguments
    /// - `env`   — the contract environment (implicit)
    /// - `token` — the token contract address to query
    ///
    /// # Returns
    /// The surplus balance for `token`, in the token's smallest unit. Returns
    /// `0` when liabilities meet or exceed the contract's balance.
    ///
    /// # Authorization
    /// Permissionless read-only view; no signature or role is required.
    ///
    /// # Errors
    /// - `Error::ArithmeticOverflow` (code 25) — the tracked liabilities for
    ///   `token` overflow `i128` while being summed.
    ///
    /// # Events
    /// Emits no events.
    pub fn get_surplus_balance(env: Env, token: Address) -> i128 {
        let token_client = token::Client::new(&env, &token);
        let balance = token_client.balance(&env.current_contract_address());
        let liabilities = Self::get_total_liabilities_internal(&env, &token);
        balance.saturating_sub(liabilities)
    }

    // ----------------------------------------------------------
    // LEARNING PATHS
    // ----------------------------------------------------------

    /// Create an ordered learning path. Admins may combine any non-archived registered courses;
    /// instructors may create paths containing only their own courses.
    pub fn create_learning_path(
        env: Env,
        admin_or_instructor: Address,
        path_id: String,
        course_ids: Vec<String>,
    ) -> String {
        admin_or_instructor.require_auth();

        if path_id.is_empty() {
            panic!("path_id cannot be empty");
        }
        if path_id.len() > Self::MAX_COURSE_ID_LEN {
            panic!("path_id exceeds maximum length");
        }
        if course_ids.is_empty() {
            panic!("learning path cannot be empty");
        }
        if course_ids.len() > Self::MAX_LEARNING_PATH_COURSES {
            panic!("learning path exceeds maximum course count");
        }
        let path_key = DataKey3::LearningPath(path_id.clone());
        if env.storage().persistent().has(&path_key) {
            panic!("learning path already exists");
        }

        let is_admin = Self::is_admin(&env, &admin_or_instructor);
        if is_admin {
            Self::require_admin(&env, &admin_or_instructor, "create_learning_path");
        }
        let mut course_indexes: Vec<(String, Vec<String>)> = Vec::new(&env);
        for i in 0..course_ids.len() {
            let course_id = course_ids.get(i).unwrap();
            for j in 0..i {
                if course_ids.get(j).unwrap() == course_id {
                    panic!("learning path contains duplicate course");
                }
            }

            let course = Self::get_course_internal(&env, &course_id)
                .unwrap_or_else(|| panic!("course not found"));
            if course.status == CourseStatus::Archived {
                panic!("learning path cannot contain archived courses");
            }
            if !is_admin && course.instructor != admin_or_instructor {
                panic!("unauthorized: create_learning_path - instructor must own every course");
            }
            if !is_admin && Self::is_instructor_frozen_internal(&env, &admin_or_instructor) {
                panic!("instructor is frozen");
            }

            let index_key = DataKey3::LearningPathsForCourse(course_id.clone());
            let paths: Vec<String> = env
                .storage()
                .persistent()
                .get(&index_key)
                .unwrap_or_else(|| Vec::new(&env));
            if paths.len() >= Self::MAX_LEARNING_PATHS_PER_COURSE {
                panic!("course has reached maximum learning path count");
            }
            course_indexes.push_back((course_id, paths));
        }

        let created_at_ledger = env.ledger().sequence();
        let path = LearningPath {
            id: path_id.clone(),
            creator: admin_or_instructor.clone(),
            course_ids: course_ids.clone(),
            created_at_ledger,
        };
        env.storage().persistent().set(&path_key, &path);
        env.storage().persistent().extend_ttl(
            &path_key,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );

        let mut catalog: Vec<String> = env
            .storage()
            .persistent()
            .get(&DataKey3::LearningPathList)
            .unwrap_or_else(|| Vec::new(&env));
        catalog.push_back(path_id.clone());
        env.storage()
            .persistent()
            .set(&DataKey3::LearningPathList, &catalog);
        env.storage().persistent().extend_ttl(
            &DataKey3::LearningPathList,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );

        for i in 0..course_indexes.len() {
            let (course_id, mut paths) = course_indexes.get(i).unwrap();
            paths.push_back(path_id.clone());
            let key = DataKey3::LearningPathsForCourse(course_id);
            env.storage().persistent().set(&key, &paths);
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }

        env.events().publish(
            (Symbol::new(&env, "learning_path_created"), path_id.clone()),
            (admin_or_instructor, course_ids, created_at_ledger),
        );
        path_id
    }

    /// Get a learning path by ID.
    pub fn get_learning_path(env: Env, path_id: String) -> Option<LearningPath> {
        let key = DataKey3::LearningPath(path_id);
        if env.storage().persistent().has(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
        env.storage().persistent().get(&key)
    }

    /// Return a page of learning-path IDs from their creation-ordered catalog.
    pub fn list_learning_paths(env: Env, offset: u32, limit: u32) -> Vec<String> {
        let catalog: Vec<String> = env
            .storage()
            .persistent()
            .get(&DataKey3::LearningPathList)
            .unwrap_or_else(|| Vec::new(&env));
        let start = offset.min(catalog.len());
        let end = start
            .saturating_add(limit.min(Self::MAX_PAGE_SIZE))
            .min(catalog.len());
        let mut page = Vec::new(&env);
        for i in start..end {
            page.push_back(catalog.get(i).unwrap());
        }
        page
    }

    /// Get the path certificate issued to a student, if one exists.
    pub fn get_learning_path_certificate(
        env: Env,
        student: Address,
        path_id: String,
    ) -> Option<LearningPathCertificate> {
        let key = DataKey3::LearningPathCertificate(student, path_id);
        if env.storage().persistent().has(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
        env.storage().persistent().get(&key)
    }

    /// Verify that a path certificate was issued for the student and path.
    pub fn verify_learning_path_certificate(env: Env, student: Address, path_id: String) -> bool {
        match env
            .storage()
            .persistent()
            .get::<DataKey3, LearningPathCertificate>(&DataKey3::LearningPathCertificate(
                student.clone(),
                path_id.clone(),
            )) {
            Some(certificate) => {
                certificate.student == student
                    && certificate.path_id == path_id
                    && !certificate.course_ids.is_empty()
            }
            None => false,
        }
    }

    fn issue_completed_learning_path_certificates(
        env: &Env,
        student: &Address,
        course_id: &String,
    ) {
        let paths: Vec<String> = env
            .storage()
            .persistent()
            .get(&DataKey3::LearningPathsForCourse(course_id.clone()))
            .unwrap_or_else(|| Vec::new(env));
        for i in 0..paths.len() {
            let path_id = paths.get(i).unwrap();
            let cert_key =
                DataKey3::LearningPathCertificate(student.clone(), path_id.clone());
            if env.storage().persistent().has(&cert_key) {
                continue;
            }
            let Some(path) = env
                .storage()
                .persistent()
                .get::<DataKey3, LearningPath>(&DataKey3::LearningPath(path_id.clone()))
            else {
                continue;
            };
            let mut completed_all = true;
            for j in 0..path.course_ids.len() {
                let path_course_id = path.course_ids.get(j).unwrap();
                let enrollment: Option<Enrollment> = env
                    .storage()
                    .persistent()
                    .get(&DataKey::Enrollment(student.clone(), path_course_id));
                let Some(enrollment) = enrollment else {
                    completed_all = false;
                    break;
                };
                if !enrollment.completed || enrollment.is_refunded {
                    completed_all = false;
                    break;
                }
            }
            if !completed_all {
                continue;
            }
            let certificate = LearningPathCertificate {
                path_id: path_id.clone(),
                student: student.clone(),
                course_ids: path.course_ids.clone(),
                issued_at_ledger: env.ledger().sequence(),
                issued_by: env.current_contract_address(),
            };
            Self::persist(env, &cert_key, &certificate);
            env.events().publish(
                (
                    Symbol::new(env, "learning_path_certificate_issued"),
                    student.clone(),
                ),
                (student.clone(), path_id, certificate.course_ids, certificate.issued_at_ledger),
            );
        }
    }

    // ----------------------------------------------------------
    // COURSE COMPLETION & CERTIFICATES
    // ----------------------------------------------------------

    /// Admin marks a student's enrollment as completed.
    /// This is called by the admin after the backend verifies the student
    /// has finished all lessons and passed all assignments.
    ///
    /// # Arguments
    /// - `admin`         — must match stored admin
    /// - `student`       — the student's address
    /// - `course_id`     — the course completed
    /// - `evidence_hash` — fixed 32-byte proof of completion; when `None`, the
    ///   student must co-sign instead
    pub fn mark_completed(
        env: Env,
        admin: Address,
        student: Address,
        course_id: String,
        evidence_hash: Option<BytesN<32>>,
    ) {
        admin.require_auth();
        if Self::is_admin(&env, &admin) {
            Self::require_admin(&env, &admin, "mark_completed");
        } else if Self::is_course_verifier(env.clone(), course_id.clone(), admin.clone()) {
            // Third-party verifiers registered for this course may attest
            // completion. The `course_completed` event records this address
            // in its actor field so indexers can identify who marked it.
        } else {
            let permission_course = Self::get_course_internal(&env, &course_id)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
            Self::require_co_permission(&env, &admin, &course_id, &permission_course, CO_PERMISSION_COMPLETION);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        // Supplying a 32-byte evidence hash waives the student co-signature.
        // A fixed-size hash is always a valid value, even if all bytes are 0.
        match &evidence_hash {
            Some(_) => {}
            None => student.require_auth(),
        }

        // Check if student is blocked
        if Self::is_student_blocked_internal(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        // Validate course is in a valid state for completion (Active or Paused, not Archived)
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        let mut enrollment = Self::get_enrollment_internal(&env, &student, &course_id);

        if enrollment.is_refunded {
            soroban_sdk::panic_with_error!(&env, Error::RefundError);
        }

        // A pending refund request must be resolved or cancelled first, so a
        // student cannot complete and then still be refunded for the course.
        let refund_key = DataKey::RefundRequest(student.clone(), course_id.clone());
        let pending: Option<RefundRequest> = env.storage().persistent().get(&refund_key);
        if let Some(request) = pending {
            if request.status == RefundStatus::Pending {
                soroban_sdk::panic_with_error!(&env, Error::RefundError);
            }
        }

        let elapsed = env
            .ledger()
            .sequence()
            .checked_sub(enrollment.enrolled_at_ledger)
            .unwrap_or(0);
        if elapsed < course.min_completion_ledgers {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        if enrollment.course_id != course_id {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        if enrollment.completed {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        // Check enrollment expiry — expired enrollments cannot be completed
        if Self::is_enrollment_expired(&env, &course, &enrollment) {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentExpiryError);
        }

        let content_version = content_history::ensure_current(&env, &course_id, &course.content_hash);
        content_history::record_completion(&env, &enrollment.enrollment_ref, content_version);
        // A cohort enrollment may only be completed after its cohort ends (#958).
        if let Some(cohort_id) = &enrollment.cohort_id {
            if let Some(cohort) = Self::find_course_cohort(&env, &course_id, cohort_id) {
                if env.ledger().sequence() < cohort.cohort_end_ledger {
                    soroban_sdk::panic_with_error!(&env, Error::CohortNotEnded);
                }
            }
        }

        if Self::refresh_installment_overdue(&env, &student, &course_id) {
            soroban_sdk::panic_with_error!(&env, Error::InstallmentOverdue);
        }

        enrollment.completed = true;
        enrollment.evidence_hash = evidence_hash.clone();
        enrollment.completed_at_ledger = Some(env.ledger().sequence()); // Issue 166

        Self::persist(
            &env,
            &DataKey::Enrollment(student.clone(), course_id.clone()),
            &enrollment,
        );

        // Update active enrollments and completion count on course stats.
        let mut stats = Self::read_course_stats(&env, &course_id, &course);
        if stats.active_enrollments > 0 {
            stats.active_enrollments -= 1;
        }
        stats.total_completions = stats
            .total_completions
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::write_course_stats(&env, &course_id, &stats);
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        if enrollment.amount_paid > 0 {
            Self::adjust_total_active_enrollments(&env, false);
        }

        Self::update_instructor_stats(&env, &course.instructor, |s| {
            s.total_completions = s
                .total_completions
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        });
        Self::increment_reputation_completion(&env, &course.instructor);

        Self::issue_completed_learning_path_certificates(&env, &student, &course_id);

        let completion_ledger = env.ledger().sequence();
        env.events().publish(
            (Symbol::new(&env, "course_completed"), course_id.clone()),
            (
                course_id.clone(),
                student,
                admin,
                evidence_hash,
                completion_ledger,
            ),
        );
    }

    /// Record a 1–5 star rating for a completed enrollment.
    ///
    /// Only the enrolled student may rate, and only after `mark_completed`.
    /// Each `(student, course_id)` pair may submit one rating. The rating
    /// updates the course aggregate and the lead instructor's reputation
    /// counters (`rating_sum`, `rating_count`) in the same transaction.
    ///
    /// Ratings feed `get_instructor_reputation`; they are not a substitute
    /// for the completion, refund, or dispute counters.
    pub fn rate_course(env: Env, student: Address, course_id: String, stars: u32) {
        student.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if stars < REPUTATION_MIN_STARS || stars > REPUTATION_MAX_STARS {
            soroban_sdk::panic_with_error!(&env, Error::InvalidRating);
        }

        if Self::is_student_blocked_internal(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let enrollment = Self::get_enrollment_internal(&env, &student, &course_id);
        if enrollment.is_refunded || !enrollment.completed {
            soroban_sdk::panic_with_error!(&env, Error::RatingError);
        }

        let rating_key = DataKey3::StudentCourseRating(student.clone(), course_id.clone());
        if env.storage().persistent().has(&rating_key) {
            soroban_sdk::panic_with_error!(&env, Error::RatingError);
        }
        Self::persist(&env, &rating_key, &stars);

        let course_rating_key = DataKey3::CourseRatingStats(course_id.clone());
        let mut course_rating: CourseRatingStats = env
            .storage()
            .persistent()
            .get(&course_rating_key)
            .unwrap_or(CourseRatingStats {
                rating_count: 0,
                rating_sum: 0,
            });
        course_rating.rating_count = course_rating
            .rating_count
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        course_rating.rating_sum = course_rating
            .rating_sum
            .checked_add(stars)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(&env, &course_rating_key, &course_rating);

        Self::record_reputation_rating(&env, &course.instructor, stars);

        env.events().publish(
            (Symbol::new(&env, "course_rated"), course_id.clone()),
            (
                course_id,
                student,
                env.ledger().sequence(),
                stars,
                course.instructor,
            ),
        );
    }

    /// Read the aggregate star-rating counters for a course.
    ///
    /// Returns zeroed stats when the course has not been rated. This getter
    /// is read-only and does not mutate storage.
    pub fn get_course_rating(env: Env, course_id: String) -> CourseRatingStats {
        env.storage()
            .persistent()
            .get(&DataKey3::CourseRatingStats(course_id))
            .unwrap_or(CourseRatingStats {
                rating_count: 0,
                rating_sum: 0,
            })
    }

    /// Permissionlessly clean up an expired, never-completed enrollment.
    ///
    /// This entry point takes no authorization and requires no signer: any
    /// address may call it (the student, the instructor, the platform, or an
    /// unrelated third party) and simply pays the gas. That is intentional —
    /// expiry is a mechanical cleanup that must not depend on an admin being
    /// online, and gating it would let a stale active-enrollment record block
    /// waitlist promotion and capacity accounting indefinitely.
    ///
    /// It is safe to leave open because every transition is guarded by the
    /// enrollment's own recorded state, which the caller cannot influence:
    ///
    /// - the course must exist and not be `Archived` (`ArchivedCourseImmutable`);
    /// - the active enrollment must exist (`EnrollmentNotFound`);
    /// - a `completed` enrollment is rejected (`EnrollmentExpiryError`) — the
    ///   student already received the course value;
    /// - an already-refunded enrollment is rejected (`EnrollmentExpiryError`);
    /// - the recorded `enrollment_expiry_ledgers` must have elapsed
    ///   (`EnrollmentExpiryError`), so it can only fire once actually due.
    ///
    /// The expired enrollment is archived to `EnrollmentHistory`, then removed
    /// from active storage. `course.active_enrollments` and the platform-wide
    /// Paid-enrollment counters are decremented exactly once; a second call
    /// fails because the active enrollment no longer exists.
    ///
    /// If students are on the course waitlist, the next eligible student is
    /// dequeued and notified via a `waitlist_promoted` event so they can
    /// self-enroll (matching the waitlist notification model used by refunds).
    ///
    /// Refunds are explicitly out of scope: this function only releases the
    /// active-enrollment counters.
    pub fn expire_enrollment(env: Env, student: Address, course_id: String) {
        Self::require_not_paused(&env);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        let enrollment_key = DataKey::Enrollment(student.clone(), course_id.clone());
        let enrollment = env
            .storage()
            .persistent()
            .get::<DataKey, Enrollment>(&enrollment_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentNotFound));
        let enrollment_was_paid = enrollment.amount_paid > 0;

        if enrollment.completed {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentExpiryError);
        }
        if enrollment.is_refunded {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentExpiryError);
        }

        let expiry_ledgers = enrollment
            .enrollment_expiry_ledgers
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentExpiryError));
        let expiry_at = enrollment
            .enrolled_at_ledger
            .checked_add(expiry_ledgers)
            .unwrap_or(u32::MAX);
        if env.ledger().sequence() < expiry_at {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentExpiryError);
        }

        // Preserve an audit trail before removing the active record.
        let history_key = DataKey::EnrollmentHistory(student.clone(), course_id.clone());
        let mut history: Vec<Enrollment> = env
            .storage()
            .persistent()
            .get(&history_key)
            .unwrap_or_else(|| Vec::new(&env));
        history.push_back(enrollment.clone());
        Self::persist(&env, &history_key, &history);

        env.storage().persistent().remove(&enrollment_key);

        let mut stats = Self::read_course_stats(&env, &course_id, &course);
        if stats.active_enrollments > 0 {
            stats.active_enrollments -= 1;
            Self::write_course_stats(&env, &course_id, &stats);
        }
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        if enrollment_was_paid {
            Self::adjust_total_active_enrollments(&env, false);
        }

        let expired_at_ledger = env.ledger().sequence();
        env.events().publish(
            (Symbol::new(&env, "enrollment_expired"), course_id.clone()),
            (student, course_id.clone(), expired_at_ledger),
        );

        Self::promote_from_waitlist(&env, &course_id);
    }

    /// Issue up to MAX_BATCH_SIZE certificates atomically for one course.
    /// The same admin authorization and per-item rules as issue_certificate apply.
    /// Any invalid item rolls back every certificate, index, counter and event.
    /// Duplicate students or IDs are rejected as InvalidCertificateInput.
    /// Returns certificate IDs in request order; emits the existing per-item events.
    pub fn batch_issue_certificates(
        env: Env,
        admin: Address,
        course_id: String,
        course_title: String,
        requests: Vec<CertificateRequest>,
    ) -> Vec<String> {
        admin.require_auth();
        Self::require_admin(&env, &admin, "batch_issue_certificates");
        if requests.is_empty() {
            soroban_sdk::panic_with_error!(&env, Error::EmptyBatch);
        }
        if requests.len() > Self::MAX_BATCH_SIZE {
            soroban_sdk::panic_with_error!(&env, Error::BatchTooLarge);
        }
        let mut students = Map::<Address, bool>::new(&env);
        let mut identifiers = Map::<String, bool>::new(&env);
        for request in requests.iter() {
            if students.contains_key(request.student.clone())
                || identifiers.contains_key(request.certificate_id.clone())
            {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
            }
            students.set(request.student, true);
            identifiers.set(request.certificate_id, true);
        }
        let mut issued = Vec::new(&env);
        for request in requests.iter() {
            // Reuse the single-item path, including its live certificate cap,
            // revocation/reissue semantics, indexes and event payload.
            issued.push_back(Self::issue_certificate(
                env.clone(),
                admin.clone(),
                request.student,
                course_id.clone(),
                request.certificate_id,
                course_title.clone(),
                request.enrollment_reference,
                request.expires_at_ledger,
                request.instructor_attestation,
            ));
        }
        issued
    }

    /// Register a new version of a course's certificate template.
    ///
    /// Only the course instructor or an admin may call this. Each call
    /// appends a new immutable version (1, 2, ...); existing versions are
    /// never modified, so certificates already issued against them keep
    /// their original template. The course must not be Archived.
    ///
    /// # Arguments
    /// - `caller`        — instructor or admin address (must sign)
    /// - `course_id`     — the course the template belongs to
    /// - `title`         — certificate title (non-empty, bounded)
    /// - `issuer_name`   — issuing instructor/organization name (non-empty, bounded)
    /// - `template_hash` — non-zero 32-byte hash of the off-chain template
    pub fn register_certificate_template(
        env: Env,
        caller: Address,
        course_id: String,
        title: String,
        issuer_name: String,
        template_hash: BytesN<32>,
    ) -> CertificateTemplate {
        caller.require_auth();

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        let is_instructor = caller == course.instructor;
        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        if title.len() == 0 || title.len() > Self::MAX_COURSE_TITLE_LEN {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if issuer_name.len() == 0 || issuer_name.len() > Self::MAX_CERTIFICATE_ISSUER_NAME_LEN {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if template_hash.to_array().iter().all(|&b| b == 0) {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }

        let version_key = DataKey2::CertificateTemplateVersion(course_id.clone());
        let current_version: u32 = env.storage().persistent().get(&version_key).unwrap_or(0);
        let version = current_version
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

        let template = CertificateTemplate {
            course_id: course_id.clone(),
            version,
            title,
            issuer_name,
            template_hash,
            updated_by: caller.clone(),
            created_at_ledger: env.ledger().sequence(),
        };

        Self::persist(
            &env,
            &DataKey2::CertificateTemplate(course_id.clone(), version),
            &template,
        );
        Self::persist(&env, &version_key, &version);

        env.events().publish(
            (
                Symbol::new(&env, "certificate_template_registered"),
                course_id.clone(),
            ),
            (course_id, version, caller),
        );

        template
    }

    /// Get a specific immutable certificate template version for a course.
    pub fn get_certificate_template(
        env: Env,
        course_id: String,
        version: u32,
    ) -> Option<CertificateTemplate> {
        env.storage()
            .persistent()
            .get(&DataKey2::CertificateTemplate(course_id, version))
    }

    /// Get the latest registered certificate template version for a course,
    /// or `0` when no template has been registered.
    pub fn get_certificate_template_version(env: Env, course_id: String) -> u32 {
        env.storage()
            .persistent()
            .get(&DataKey2::CertificateTemplateVersion(course_id))
            .unwrap_or(0)
    }

    /// Issue an on-chain certificate to a student who has completed a course.
    /// Certificates are permanent, verifiable proofs of skill attainment.
    ///
    /// Admin calls this after `mark_completed`. The certificate ID must be
    /// unique (e.g. generated by the backend as UUID or hash).
    ///
    /// The enrollment is looked up by the explicit `(student, course_id)`
    /// pair — the same key it is stored under — so the certificate's
    /// course_id is always the course the student actually enrolled in and
    /// completed. `enrollment_reference` is a free-form backend identifier
    /// (e.g. a UUID) stored on the certificate for off-chain reconciliation;
    /// it is never parsed.
    ///
    /// # Arguments
    /// - `admin`                — must match stored admin
    /// - `student`              — the student receiving the certificate
    /// - `course_id`            — the course the student completed
    /// - `certificate_id`       — unique certificate identifier
    /// - `course_title`         — short title stored on-chain for verifiability
    /// - `enrollment_reference` — free-form backend enrollment ID (e.g. UUID)
    /// - `expires_at_ledger`       — optional expiry ledger. Unit: an absolute
    ///   ledger sequence number after the current ledger, not a duration
    ///   (17,280 ledgers ≈ 1 day at 5s/ledger)
    /// - `instructor_attestation`  — optional 64-byte blob supplied by the
    ///   instructor as an off-chain attestation.  **Not verified on-chain**;
    ///   see `Certificate.instructor_attestation` for the full limitation note.
    pub fn issue_certificate(
        env: Env,
        admin: Address,
        student: Address,
        course_id: String,
        certificate_id: String,
        course_title: String,
        enrollment_reference: String,
        expires_at_ledger: Option<u32>,
        instructor_attestation: Option<BytesN<64>>,
    ) -> String {
        Self::issue_certificate_internal(
            env.clone(),
            admin,
            student,
            course_id,
            certificate_id,
            course_title,
            enrollment_reference,
            expires_at_ledger,
            instructor_attestation,
            None,
            None,
            None,
        )
    }

    /// Issue a certificate with an optional metadata hash and URI pointer to
    /// the rendered credential document (#964).
    pub fn issue_certificate_with_metadata(
        env: Env,
        admin: Address,
        student: Address,
        course_id: String,
        certificate_id: String,
        course_title: String,
        enrollment_reference: String,
        expires_at_ledger: Option<u32>,
        instructor_attestation: Option<BytesN<64>>,
        metadata_hash: Option<BytesN<32>>,
        metadata_uri: Option<String>,
    ) -> String {
        Self::issue_certificate_internal(
            env,
            admin,
            student,
            course_id,
            certificate_id,
            course_title,
            enrollment_reference,
            expires_at_ledger,
            instructor_attestation,
            None,
            metadata_hash,
            metadata_uri,
        )
    }

    /// Alias for `issue_certificate_with_metadata`.
    pub fn issue_certificate_metadata(
        env: Env,
        admin: Address,
        student: Address,
        course_id: String,
        certificate_id: String,
        course_title: String,
        enrollment_reference: String,
        expires_at_ledger: Option<u32>,
        instructor_attestation: Option<BytesN<64>>,
        metadata_hash: Option<BytesN<32>>,
        metadata_uri: Option<String>,
    ) -> String {
        Self::issue_certificate_with_metadata(
            env,
            admin,
            student,
            course_id,
            certificate_id,
            course_title,
            enrollment_reference,
            expires_at_ledger,
            instructor_attestation,
            metadata_hash,
            metadata_uri,
        )
    }

    /// Issue a certificate using an immutable, versioned per-course template.
    ///
    /// `template_version` must have been registered for `course_id` via
    /// `register_certificate_template`. The certificate snapshots the
    /// template's title and records `template_version`; later template
    /// versions never alter this certificate.
    ///
    /// # Arguments
    /// - `admin`                — must match stored admin
    /// - `student`              — the student receiving the certificate
    /// - `course_id`            — the course the student completed
    /// - `certificate_id`       — unique certificate identifier
    /// - `template_version`     — exact template version to reference
    /// - `enrollment_reference` — free-form backend enrollment ID (e.g. UUID)
    /// - `expires_at_ledger`    — optional expiry ledger
    /// - `instructor_attestation` — optional unverified 64-byte attestation
    pub fn issue_certificate_with_template(
        env: Env,
        admin: Address,
        student: Address,
        course_id: String,
        certificate_id: String,
        template_version: u32,
        enrollment_reference: String,
        expires_at_ledger: Option<u32>,
        instructor_attestation: Option<BytesN<64>>,
    ) -> String {
        Self::issue_certificate_internal(
            env.clone(),
            admin,
            student,
            course_id,
            certificate_id,
            String::from_str(&env, ""),
            enrollment_reference,
            expires_at_ledger,
            instructor_attestation,
            Some(template_version),
            None,
            None,
        )
    }

    /// Issue a certificate from a registered template with optional metadata
    /// hash and URI (#964).
    pub fn issue_cert_with_template_meta(
        env: Env,
        admin: Address,
        student: Address,
        course_id: String,
        certificate_id: String,
        template_version: u32,
        enrollment_reference: String,
        expires_at_ledger: Option<u32>,
        instructor_attestation: Option<BytesN<64>>,
        metadata_hash: Option<BytesN<32>>,
        metadata_uri: Option<String>,
    ) -> String {
        Self::issue_certificate_internal(
            env.clone(),
            admin,
            student,
            course_id,
            certificate_id,
            String::from_str(&env, ""),
            enrollment_reference,
            expires_at_ledger,
            instructor_attestation,
            Some(template_version),
            metadata_hash,
            metadata_uri,
        )
    }

    fn issue_certificate_internal(
        env: Env,
        admin: Address,
        student: Address,
        course_id: String,
        certificate_id: String,
        course_title: String,
        enrollment_reference: String,
        expires_at_ledger: Option<u32>,
        instructor_attestation: Option<BytesN<64>>,
        template_version: Option<u32>,
        metadata_hash: Option<BytesN<32>>,
        metadata_uri: Option<String>,
    ) -> String {
        admin.require_auth();
        if Self::is_admin(&env, &admin) {
            Self::require_admin(&env, &admin, "issue_certificate");
        } else {
            let permission_course = Self::get_course_internal(&env, &course_id)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
            Self::require_co_permission(&env, &admin, &course_id, &permission_course, CO_PERMISSION_CERTIFICATE);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let (course_title, template_version) = match template_version {
            Some(version) => {
                let template: CertificateTemplate = env
                    .storage()
                    .persistent()
                    .get(&DataKey2::CertificateTemplate(course_id.clone(), version))
                    .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));
                (template.title, Some(template.version))
            }
            None => (course_title, None),
        };

        if certificate_id.len() == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if certificate_id.len() > Self::MAX_COURSE_ID_LEN {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if course_title.len() == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if course_title.len() > Self::MAX_COURSE_TITLE_LEN {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if enrollment_reference.len() == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if enrollment_reference.len() > Self::MAX_COURSE_ID_LEN {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if let Some(ref uri) = metadata_uri {
            if uri.len() > Self::MAX_CERTIFICATE_METADATA_URI_LEN {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
            }
        }
        if let Some(expiry) = expires_at_ledger {
            if expiry <= env.ledger().sequence() {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
            }
        }

        // Check if student is blocked
        if Self::is_student_blocked_internal(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        // Student must have completed the course — enrollment is looked up
        // from the authoritative enrollment record for (student, course_id).
        let mut enrollment = Self::get_enrollment_internal(&env, &student, &course_id);
        if enrollment.course_id != course_id {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }
        if enrollment.is_refunded {
            soroban_sdk::panic_with_error!(&env, Error::RefundError);
        }
        if !enrollment.completed {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }
        let course_for_checkpoints = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if course_for_checkpoints.total_checkpoints > 0
            && enrollment.checkpoints_completed < course_for_checkpoints.total_checkpoints
        {
            soroban_sdk::panic_with_error!(&env, Error::CheckpointsIncomplete);
        }

        // Track the previous certificate ID when replacing a revoked one, so we
        // can set `superseded_by` on the old cert after the new one is stored.
        let superseded_cert_id: Option<String> = if enrollment.certificate_issued {
            // Allow reissue only when the existing certificate is revoked.
            // Any other state means a valid certificate already exists.
            let prev_cert_id = enrollment
                .certificate_id
                .clone()
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));
            let prev_cert: Certificate = env
                .storage()
                .persistent()
                .get(&DataKey::Certificate(prev_cert_id.clone()))
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));
            if !prev_cert.revoked {
                soroban_sdk::panic_with_error!(&env, Error::CertificateAlreadyIssued);
            }
            Some(prev_cert_id)
        } else {
            None
        };

        // Certificate ID must be unique
        if env
            .storage()
            .persistent()
            .has(&DataKey::Certificate(certificate_id.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::CertificateAlreadyIssued);
        }

        // Archived courses are immutable — reject before any write so the
        // archived record is never promoted back to active storage.
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        // Check per-course certificate limit against *live* certificates
        // (issued minus revoked).  Revocations free a slot so it can be reused.
        if let Some(max_certs) = course.max_certificates {
            let live_certs = course
                .certificates_issued
                .saturating_sub(course.certificates_revoked);
            if live_certs >= max_certs {
                soroban_sdk::panic_with_error!(&env, Error::MaxCertificatesReached);
            }
        }

        let issued_at_ledger = env.ledger().sequence();
        let certificate = Certificate {
            id: certificate_id.clone(),
            student: enrollment.student.clone(),
            course_id: course_id.clone(),
            course_title,
            course_version: enrollment.course_version,
            content_hash: enrollment.content_hash.clone(),
            enrollment_reference: enrollment_reference.clone(),
            instructor: course.instructor.clone(),
            issued_by: env.current_contract_address(),
            issued_at_ledger,
            revoked: false,
            revoked_by: None,
            revocation_ledger: None,
            revocation_reason: None,
            expires_at_ledger,
            instructor_attestation,
            revocation_deadline: None,
            superseded_by: None,
            template_version,
            metadata_hash,
            metadata_uri,
        };

        Self::persist(
            &env,
            &DataKey::Certificate(certificate_id.clone()),
            &certificate,
        );

        // If this is a corrected reissue, back-link the old revoked certificate
        // to the new one so verifiers can follow the chain.
        if let Some(ref prev_id) = superseded_cert_id {
            let prev_key = DataKey::Certificate(prev_id.clone());
            if let Some(mut prev_cert) = env
                .storage()
                .persistent()
                .get::<DataKey, Certificate>(&prev_key)
            {
                prev_cert.superseded_by = Some(certificate_id.clone());
                Self::persist(&env, &prev_key, &prev_cert);
            }
        }

        // Mark enrollment as certificate issued
        enrollment.certificate_issued = true;
        enrollment.certificate_id = Some(certificate_id.clone());
        Self::persist(
            &env,
            &DataKey::Enrollment(student.clone(), course_id.clone()),
            &enrollment,
        );

        // Increment certificate count for course
        course.certificates_issued = course
            .certificates_issued
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::adjust_total_certificates(&env, true);
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);

        let course_certs_key = DataKey::CourseCertificates(course_id.clone());
        let mut course_certs: Vec<String> = env
            .storage()
            .persistent()
            .get(&course_certs_key)
            .unwrap_or_else(|| Vec::new(&env));
        course_certs.push_back(certificate_id.clone());
        Self::persist(&env, &course_certs_key, &course_certs);

        // Index the certificate under its student so a wallet or profile page
        // can enumerate all credentials (including revoked ones) on-chain (#414).
        let student_certs_key = DataKey2::StudentCertificates(student.clone());
        let mut student_certs: Vec<String> = env
            .storage()
            .persistent()
            .get(&student_certs_key)
            .unwrap_or_else(|| Vec::new(&env));
        student_certs.push_back(certificate_id.clone());
        Self::persist(&env, &student_certs_key, &student_certs);

        Self::update_instructor_stats(&env, &certificate.instructor, |s| {
            s.total_certificates = s
                .total_certificates
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        });

        // The certificate ID is indexed in the topics for efficient filtering;
        // the payload carries the issuance details and audit actor.
        env.events().publish(
            (
                Symbol::new(&env, "certificate_issued"),
                certificate_id.clone(),
            ),
            (
                certificate_id.clone(),
                student,
                course_id,
                admin,
                issued_at_ledger,
                certificate.instructor.clone(),
                expires_at_ledger,
            ),
        );

        certificate_id
    }

    /// Update the optional metadata hash and URI attached to an existing
    /// certificate (#964). Only an admin or the certificate's issuing
    /// instructor/co-permission holder may call this.
    ///
    /// Emits `certificate_metadata_updated` with
    /// `(certificate_id, caller, metadata_hash, metadata_uri)`.
    pub fn update_certificate_metadata(
        env: Env,
        issuer: Address,
        certificate_id: String,
        metadata_hash: Option<BytesN<32>>,
        metadata_uri: Option<String>,
    ) {
        issuer.require_auth();

        let key = DataKey::Certificate(certificate_id.clone());
        let mut certificate: Certificate = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));

        if Self::is_admin(&env, &issuer) {
            Self::require_admin(&env, &issuer, "update_certificate_metadata");
        } else if issuer != certificate.instructor {
            let course = Self::get_course_internal(&env, &certificate.course_id)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
            Self::require_co_permission(
                &env,
                &issuer,
                &certificate.course_id,
                &course,
                CO_PERMISSION_CERTIFICATE,
            );
        }

        if let Some(ref uri) = metadata_uri {
            if uri.len() > Self::MAX_CERTIFICATE_METADATA_URI_LEN {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
            }
        }
        if certificate.revoked {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }

        certificate.metadata_hash = metadata_hash.clone();
        certificate.metadata_uri = metadata_uri.clone();
        Self::persist(&env, &key, &certificate);

        env.events().publish(
            (
                Symbol::new(&env, "certificate_metadata_updated"),
                certificate_id.clone(),
            ),
            (certificate_id, issuer, metadata_hash, metadata_uri),
        );
    }

    /// Return the optional `(metadata_hash, metadata_uri)` stored on a
    /// certificate (#964).
    pub fn get_certificate_metadata(
        env: Env,
        certificate_id: String,
    ) -> (Option<BytesN<32>>, Option<String>) {
        let key = DataKey::Certificate(certificate_id);
        match env
            .storage()
            .persistent()
            .get::<DataKey, Certificate>(&key)
        {
            Some(cert) => (cert.metadata_hash, cert.metadata_uri),
            None => (None, None),
        }
    }

    /// Extend the expiry of an existing, non-revoked certificate (#419).
    ///
    /// Only an admin may call this. The new expiry must be in the future and
    /// must not shorten the current validity window. Revoked certificates
    /// (including ones with a pending, challengeable revocation) cannot be
    /// renewed; they must be reissued instead.
    ///
    /// `new_expiry` is an absolute ledger sequence number, not a duration
    /// (17,280 ledgers ≈ 1 day at 5s/ledger).
    ///
    /// Emits `certificate_renewed` with
    /// `(certificate_id, admin, new_expiry, ledger_sequence)`.
    pub fn renew_certificate(env: Env, admin: Address, certificate_id: String, new_expiry: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "renew_certificate");

        let current_ledger = env.ledger().sequence();
        if new_expiry <= current_ledger {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }

        let key = DataKey::Certificate(certificate_id.clone());
        let mut certificate: Certificate = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));
        if certificate.revoked {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }
        if let Some(existing) = certificate.expires_at_ledger {
            if new_expiry <= existing {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
            }
        }

        certificate.expires_at_ledger = Some(new_expiry);
        Self::persist(&env, &key, &certificate);

        env.events().publish(
            (
                Symbol::new(&env, "certificate_renewed"),
                certificate_id.clone(),
            ),
            (certificate_id, admin, new_expiry, current_ledger),
        );
    }

    /// Admin revokes a certificate (e.g. issued in error or academic dishonesty).
    /// Revocation is not immediate — it enters a pending state during which the
    /// certificate holder may dispute the revocation via `challenge_revocation()`.
    /// An unresolved dispute requires an admin decision; an unchallenged
    /// revocation becomes permanent when the configured challenge period expires.
    ///
    /// Revoked certificates remain on-chain for audit purposes but are flagged.
    /// The revoking admin's address, the ledger sequence, and a reason code are
    /// all persisted so the revocation is fully auditable after the fact.
    ///
    /// Revocation does **not** clear `Enrollment.certificate_issued` or
    /// `Enrollment.certificate_id` — that enrollment record permanently
    /// carries the fact that a certificate was issued for it.
    ///
    /// When the reason is `ISSUED_IN_ERROR` (e.g. wrong title, wrong expiry),
    /// the admin may call `issue_certificate` again for the same enrollment to
    /// issue a corrected replacement.  The replacement is a brand-new
    /// certificate with its own ID; the old revoked certificate remains
    /// on-chain and gains a `superseded_by` link to the new one.  Revocations
    /// made for any other reason (e.g. `ACADEMIC_DISHONESTY`) are final and
    /// block reissuance against the same enrollment.
    ///
    /// # Arguments
    /// - `admin`          — must match stored admin
    /// - `certificate_id` — the certificate to revoke
    /// - `reason`         — short reason code (e.g. "ACADEMIC_DISHONESTY", "ISSUED_IN_ERROR")
    ///   must be non-empty and at most `MAX_REVOCATION_REASON_LEN` (64) bytes
    ///
    /// # Panics
    /// - If `reason` is empty or longer than 64 bytes
    pub fn revoke_certificate(env: Env, admin: Address, certificate_id: String, reason: String) {
        let details = RevocationDetails {
            reason: Self::classify_revocation(&env, &reason),
            note_hash: None,
        };
        Self::revoke_certificate_internal(env, admin, certificate_id, reason, details);
    }

    /// Revoke using the standard catalogue and an optional off-chain note commitment.
    /// Preserves the legacy admin, duplicate, challenge and certificate checks.
    pub fn revoke_with_reason(
        env: Env,
        admin: Address,
        certificate_id: String,
        reason: RevocationReason,
        note_hash: Option<BytesN<32>>,
    ) {
        let text = String::from_str(
            &env,
            match reason {
                RevocationReason::Plagiarism => "PLAGIARISM",
                RevocationReason::IssuedInError => "ISSUED_IN_ERROR",
                RevocationReason::Fraud => "FRAUD",
                RevocationReason::Other => "OTHER",
            },
        );
        Self::revoke_certificate_internal(
            env,
            admin,
            certificate_id,
            text,
            RevocationDetails { reason, note_hash },
        );
    }

    fn revoke_certificate_internal(
        env: Env,
        admin: Address,
        certificate_id: String,
        reason: String,
        details: RevocationDetails,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "revoke_certificate");
        if reason.len() == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        if reason.len() > Self::MAX_REVOCATION_REASON_LEN {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCertificateInput);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        // The certificate must exist and must not already be revoked (either
        // pending or permanent). This check is kept here — rather than only in
        // the shared helper — so a duplicate single revocation still fails
        // loudly instead of silently succeeding.
        let cert = env
            .storage()
            .persistent()
            .get::<DataKey, Certificate>(&DataKey::Certificate(certificate_id.clone()))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));
        if cert.revoked {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }

        Self::apply_revocation(&env, &admin, &certificate_id, &reason, &details);
    }

    /// Admin revokes a page of certificates issued for a single course.
    ///
    /// Used when a course as a whole is found to be fraudulent or its content
    /// invalid: instead of calling `revoke_certificate()` once per graduate —
    /// operationally infeasible for courses with hundreds of students — the
    /// admin revokes the entire cohort at once.
    ///
    /// Each certificate receives exactly the same pending-revocation semantics
    /// as `revoke_certificate()`: the holder keeps the standard challenge
    /// period and may call `challenge_revocation()` to dispute it. Certificates
    /// that are already revoked are skipped, so the call is safe to retry.
    /// `limit` is clamped to `MAX_PAGE_SIZE`; continue from the returned offset
    /// until it reaches the indexed certificate count.
    ///
    /// # Arguments
    /// - `admin`     — must match stored admin
    /// - `course_id` — the course whose certificates should be revoked
    /// - `offset`    — zero-based index of the first certificate to process
    /// - `limit`     — requested page size; must be positive and is clamped
    ///
    /// # Returns
    /// A tuple of the number newly marked for revocation and the next offset.
    pub fn bulk_revoke_course_certificates(
        env: Env,
        admin: Address,
        course_id: String,
        offset: u32,
        limit: u32,
    ) -> (u32, u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "bulk_revoke_course_certificates");
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if Self::get_course_internal(&env, &course_id).is_none() {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotFound);
        }

        let certificate_ids = Self::get_course_certificates_page(
            env.clone(),
            course_id.clone(),
            0,
            Self::MAX_PAGE_SIZE,
        );
        if certificate_ids.is_empty() {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }
        if limit == 0 {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }

        let total = certificate_ids.len();
        let end = offset
            .saturating_add(limit.min(Self::MAX_PAGE_SIZE))
            .min(total);

        // One fixed reason code keeps the bulk path auditable and lets
        // off-chain indexers tell bulk revocations apart from targeted ones.
        let reason = String::from_str(&env, "BULK_COURSE_REVOCATION");
        let mut revoked_count: u32 = 0;

        for i in offset.min(total)..end {
            let certificate_id = certificate_ids
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            if Self::apply_revocation(
                &env,
                &admin,
                &certificate_id,
                &reason,
                &RevocationDetails { reason: Self::classify_revocation(&env, &reason), note_hash: None },
            ) {
                revoked_count = revoked_count.checked_add(1).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                });
            }
        }

        env.events().publish(
            (
                Symbol::new(&env, "course_certificates_revoked"),
                course_id.clone(),
            ),
            (admin, course_id, revoked_count, env.ledger().sequence()),
        );

        (revoked_count, end)
    }

    fn classify_revocation(env: &Env, text: &String) -> RevocationReason {
        if text == &String::from_str(env, "PLAGIARISM") {
            RevocationReason::Plagiarism
        } else if text == &String::from_str(env, "ISSUED_IN_ERROR") {
            RevocationReason::IssuedInError
        } else if text == &String::from_str(env, "FRAUD") {
            RevocationReason::Fraud
        } else {
            RevocationReason::Other
        }
    }

    /// Apply a pending revocation to a single certificate.
    ///
    /// Returns `true` when the certificate was newly flagged as revoked and
    /// `false` when it was already revoked (pending or permanent). Both
    /// `revoke_certificate` and `bulk_revoke_course_certificates` route
    /// through here so a certificate ends up in an identical state — same
    /// metadata, same event, same challenge-period rules — regardless of which
    /// path revoked it.
    fn apply_revocation(
        env: &Env,
        admin: &Address,
        certificate_id: &String,
        reason: &String,
        details: &RevocationDetails,
    ) -> bool {
        let certificate_key = DataKey::Certificate(certificate_id.clone());
        let mut cert: Certificate = env
            .storage()
            .persistent()
            .get(&certificate_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));

        if cert.revoked {
            return false;
        }

        let challenge_period: u32 = env
            .storage()
            .instance()
            .get(&DataKey::RevocationChallengePeriod)
            .unwrap_or(Self::DEFAULT_REVOCATION_CHALLENGE_PERIOD);

        let current_ledger = env.ledger().sequence();
        let deadline = current_ledger
            .checked_add(challenge_period)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

        cert.revoked = true;
        Self::persist(
            env,
            &DataKey3::CertificateRevocationDetails(certificate_id.clone()),
            details,
        );
        env.events().publish(
            (
                Symbol::new(env, "revocation_reason"),
                certificate_id.clone(),
            ),
            (details.reason.clone(), details.note_hash.clone()),
        );

        // #407 - a revoked certificate no longer counts toward the
        // instructor's track record.
        Self::update_instructor_stats(env, &cert.instructor, |s| {
            s.total_certificates = s.total_certificates.saturating_sub(1);
        });
        Self::adjust_total_certificates(env, false);
        cert.revoked_by = Some(admin.clone());
        cert.revocation_ledger = Some(current_ledger);
        cert.revocation_reason = Some(reason.clone());
        cert.revocation_deadline = Some(deadline);

        Self::persist(&env, &certificate_key, &cert);

        // Update the course counters: increment certificates_revoked and
        // decrement certificates_issued so the live (net-active) count stays
        // accurate and a freed slot can be reissued to another student.
        // We load the course here rather than up-front so we don't pay the
        // storage cost when the cert is already revoked (early-return above).
        let course_key = DataKey::Course(cert.course_id.clone());
        if let Some(mut course) = env
            .storage()
            .persistent()
            .get::<DataKey, Course>(&course_key)
        {
            course.certificates_revoked = course
                .certificates_revoked
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
            course.certificates_issued = course
                .certificates_issued
                .checked_sub(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
            course.last_updated_ledger = current_ledger;
            Self::persist(env, &course_key, &course);
        }

        env.events().publish(
            (
                Symbol::new(env, "certificate_revoked"),
                certificate_id.clone(),
            ),
            (
                admin.clone(),
                certificate_id.clone(),
                cert.student.clone(),
                cert.course_id.clone(),
                reason.clone(),
                current_ledger,
                deadline,
            ),
        );

        true
    }

    /// Student challenges a pending certificate revocation.
    ///
    /// During the configured challenge period (measured in ledger sequences),
    /// the certificate holder may dispute a pending revocation. A disputed
    /// certificate cannot be verified until an admin resolves the challenge.
    ///
    /// # Arguments
    /// - `student`        — must be the certificate holder
    /// - `certificate_id` — the certificate to challenge
    pub fn challenge_revocation(env: Env, student: Address, certificate_id: String) {
        Self::require_not_paused(&env);
        student.require_auth();

        let cert = env
            .storage()
            .persistent()
            .get::<DataKey, Certificate>(&DataKey::Certificate(certificate_id.clone()))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));

        // Only the certificate holder may challenge
        if cert.student != student {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }

        // A revocation must be pending (revoked == true with a deadline)
        if !cert.revoked {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }

        let deadline = cert
            .revocation_deadline
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));

        let current_ledger = env.ledger().sequence();

        // Challenge must be submitted before the deadline
        if current_ledger >= deadline {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }

        let challenge_key = DataKey2::RevocationChallenge(certificate_id.clone());
        if env.storage().persistent().has(&challenge_key) {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }
        Self::persist(&env, &challenge_key, &current_ledger);

        env.events().publish(
            (
                Symbol::new(&env, "revocation_challenged"),
                certificate_id.clone(),
            ),
            (student, certificate_id, current_ledger),
        );
    }

    /// Resolve a certificate revocation challenge.
    ///
    /// Upholding the revocation makes it permanent immediately. Overturning
    /// it restores the certificate and its instructor's active-certificate
    /// count.
    pub fn resolve_revocation_challenge(
        env: Env,
        admin: Address,
        certificate_id: String,
        uphold_revocation: bool,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "resolve_revocation_challenge");

        let certificate_key = DataKey::Certificate(certificate_id.clone());
        let mut cert: Certificate = env
            .storage()
            .persistent()
            .get(&certificate_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError));
        let challenge_key = DataKey2::RevocationChallenge(certificate_id.clone());
        if !cert.revoked || !env.storage().persistent().has(&challenge_key) {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }

        let current_ledger = env.ledger().sequence();
        if uphold_revocation {
            cert.revocation_deadline = Some(current_ledger);
        } else {
            cert.revoked = false;
            cert.revoked_by = None;
            cert.revocation_ledger = None;
            cert.revocation_reason = None;
            env.storage().persistent().remove(&DataKey3::CertificateRevocationDetails(certificate_id.clone()));
            cert.revocation_deadline = None;
            Self::update_instructor_stats(&env, &cert.instructor, |stats| {
                stats.total_certificates =
                    stats.total_certificates.checked_add(1).unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    });
            });
            Self::adjust_total_certificates(&env, true);
            let course_key = DataKey::Course(cert.course_id.clone());
            if let Some(mut course) = env
                .storage()
                .persistent()
                .get::<DataKey, Course>(&course_key)
            {
                course.certificates_revoked = course
                    .certificates_revoked
                    .checked_sub(1)
                    .unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    });
                course.certificates_issued = course
                    .certificates_issued
                    .checked_add(1)
                    .unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    });
                course.last_updated_ledger = current_ledger;
                Self::persist(&env, &course_key, &course);
            }
        }

        Self::persist(&env, &certificate_key, &cert);
        env.storage().persistent().remove(&challenge_key);
        env.events().publish(
            (
                Symbol::new(&env, "revocation_challenge_resolved"),
                certificate_id.clone(),
            ),
            (admin, uphold_revocation, current_ledger),
        );
    }

    // ----------------------------------------------------------
    // ADMIN MANAGEMENT
    // ----------------------------------------------------------

    /// Pause platform operations that are guarded by the platform pause state.
    ///
    /// # Arguments
    /// - `admin` — registered admin address; it must authorize this call.
    ///
    /// # Authorization
    /// Requires an active (unexpired) admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `admin` is not the registered admin.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `PlatformPaused` (30) if the platform is already paused.
    ///
    /// # Events
    /// Emits `platform_paused` with the admin and current ledger.
    pub fn pause_platform(env: Env, admin: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "pause_platform");
        if env
            .storage()
            .instance()
            .get(&DataKey::PlatformPaused)
            .unwrap_or(false)
        {
            soroban_sdk::panic_with_error!(&env, Error::PlatformPaused);
        }
        env.storage()
            .instance()
            .set(&DataKey::PlatformPaused, &true);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        env.events().publish(
            (Symbol::new(&env, "platform_paused"), admin.clone()),
            (admin.clone(), env.ledger().sequence()),
        );
    }

    /// Resume platform operations after a platform pause.
    ///
    /// # Arguments
    /// - `admin` — registered admin address; it must authorize this call.
    ///
    /// # Authorization
    /// Requires an active (unexpired) admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `admin` is not the registered admin.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `PlatformPaused` (30) if the platform is not currently paused.
    ///
    /// # Events
    /// Emits `platform_unpaused` with the admin and current ledger.
    pub fn unpause_platform(env: Env, admin: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "unpause_platform");
        if !env
            .storage()
            .instance()
            .get(&DataKey::PlatformPaused)
            .unwrap_or(false)
        {
            soroban_sdk::panic_with_error!(&env, Error::PlatformPaused);
        }
        env.storage()
            .instance()
            .set(&DataKey::PlatformPaused, &false);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        env.events().publish(
            (Symbol::new(&env, "platform_unpaused"), admin.clone()),
            (admin.clone(), env.ledger().sequence()),
        );
    }

    /// Emergency sweep of contract-held tokens to a destination address.
    ///
    /// # Arguments
    /// - `admin`       — admin address (must sign and be the registered admin)
    /// - `token`       — token contract address to withdraw
    /// - `amount`      — amount to withdraw in stroops; must be > 0
    /// - `destination` — recipient address
    ///
    /// Rejects `amount <= 0` with `Error::InvalidWithdrawal` before attempting
    /// the token transfer, consistent with `withdraw_earnings()`. (#236)
    ///
    /// Rejects amounts above the surplus (balance minus tracked liabilities)
    /// with the dedicated `Error::InsufficientWithdrawalSurplus` code so
    /// clients can distinguish a liability-blocked sweep from a malformed
    /// amount. `get_liability_breakdown(token)` reports which components
    /// hold the funds back. (#919)
    pub fn withdraw_tokens(
        env: Env,
        admin1: Address,
        admin2: Address,
        token: Address,
        amount: i128,
        destination: Address,
    ) {
        // #236 — Reject zero or negative amounts before any token interaction.
        // A zero-amount call would either be silently accepted by the token
        // contract (emitting a misleading tokens_withdrawn event) or panic
        // with an opaque error from the token contract rather than a clear
        // message from this contract. Negative amounts are never valid.
        if amount <= 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidWithdrawal);
        }

        if admin1 == admin2 {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);
        let token_client = token::Client::new(&env, &token);
        let contract_balance = token_client.balance(&env.current_contract_address());
        let total_liabilities = Self::get_total_liabilities_internal(&env, &token);

        let available_surplus = contract_balance.saturating_sub(total_liabilities);
        if amount > available_surplus {
            // #919 — dedicated code: the amount itself is valid, but tracked
            // liabilities (see get_liability_breakdown) reserve these funds.
            soroban_sdk::panic_with_error!(&env, Error::InsufficientWithdrawalSurplus);
        }

        token_client.transfer(&env.current_contract_address(), &destination, &amount);

        env.events().publish(
            (Symbol::new(&env, "tokens_withdrawn"), admin1.clone()),
            (
                admin1,
                admin2,
                token,
                amount,
                destination,
                env.ledger().sequence(),
            ),
        );
    }

    /// Propose a new admin address (step 1 of two-step transfer).
    /// The new admin must call accept_admin() to complete the handover.
    /// Propose a new admin address (step 1 of two-step transfer).
    /// The new admin must call accept_admin() to complete the handover.
    ///
    /// A minimum cooldown of `MIN_ADMIN_TRANSFER_COOLDOWN` ledger sequences
    /// must elapse between consecutive `transfer_admin()` calls. This prevents
    /// an attacker who briefly gains admin access from rapidly rotating keys
    /// to create confusion and make recovery harder. (#176)
    pub fn transfer_admin(
        env: Env,
        admin1: Address,
        admin2: Address,
        new_admin: Address,
        new_secondary_admin: Address,
    ) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin_identity(&env, &admin1, &admin2);

        let current_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
        let current_sec_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::SecondaryAdmin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));

        if new_admin == current_admin && new_secondary_admin == current_sec_admin {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        if new_admin == new_secondary_admin {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        let contract_addr = env.current_contract_address();
        if new_admin == contract_addr || new_secondary_admin == contract_addr {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        let treasury = Self::read_treasury(&env);
        if new_admin == treasury || new_secondary_admin == treasury {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        if let Some(pending_treasury) = env
            .storage()
            .instance()
            .get::<DataKey, TreasuryUpdate>(&DataKey::PendingTreasury)
        {
            if new_admin == pending_treasury.address
                || new_secondary_admin == pending_treasury.address
            {
                soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
            }
        }

        // #176 — Enforce minimum cooldown between consecutive transfer_admin() calls.
        // After a key compromise, rapid re-rotation confuses incident response
        // and makes recovery harder. The cooldown gives defenders a predictable
        // window to react before another rotation can be proposed.
        let current_ledger = env.ledger().sequence();
        if let Some(last_transfer_ledger) = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::LastAdminTransferLedger)
        {
            let elapsed = current_ledger.saturating_sub(last_transfer_ledger);
            if elapsed < Self::MIN_ADMIN_TRANSFER_COOLDOWN {
                soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
            }
        }

        // Record this transfer's ledger sequence for the next cooldown check.
        env.storage()
            .instance()
            .set(&DataKey::LastAdminTransferLedger, &current_ledger);

        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey::PendingAdmin, &new_admin);
        env.storage()
            .instance()
            .set(&DataKey::PendingSecondaryAdmin, &new_secondary_admin);
        // #427 — the proposal must be accepted within a bounded window.
        env.storage().instance().set(
            &DataKey2::PendingAdminExpiresAt,
            &(current_ledger
                .checked_add(Self::ADMIN_PROPOSAL_VALIDITY_LEDGERS)
                .unwrap_or(u32::MAX)),
        );

        env.events().publish(
            (Symbol::new(&env, "admin_proposed"), new_admin.clone()),
            (
                new_admin,
                new_secondary_admin,
                admin1,
                admin2,
                env.ledger().sequence(),
            ),
        );
    }

    /// Accept a pending admin transfer (step 2 of two-step transfer).
    /// Only the addresses nominated by transfer_admin() can call this.
    pub fn accept_admin(env: Env, new_admin: Address, new_secondary_admin: Address) {
        new_admin.require_auth();
        new_secondary_admin.require_auth();

        let pending: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingAdmin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig));

        let pending_sec: Address = env
            .storage()
            .instance()
            .get(&DataKey::PendingSecondaryAdmin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig));

        if pending != new_admin || pending_sec != new_secondary_admin {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        // #427 — a stale proposal (e.g. to keys compromised later) must not be
        // activatable years after it was made. Expire it and clear the pending
        // state so the current admins can propose a fresh pair.
        if let Some(expires_at) = env
            .storage()
            .instance()
            .get::<DataKey2, u32>(&DataKey2::PendingAdminExpiresAt)
        {
            if env.ledger().sequence() >= expires_at {
                env.storage().instance().remove(&DataKey::PendingAdmin);
                env.storage()
                    .instance()
                    .remove(&DataKey::PendingSecondaryAdmin);
                env.storage()
                    .instance()
                    .remove(&DataKey2::PendingAdminExpiresAt);
                soroban_sdk::panic_with_error!(&env, Error::AdminExpired);
            }
        }

        let previous_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig));

        // Capture the outgoing secondary admin before it is overwritten so the
        // emitted event fully describes the key rotation (#429).
        let previous_secondary_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::SecondaryAdmin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig));
        let previous_moderator: Option<Address> = env.storage().instance().get(&DataKey::Moderator);

        env.storage().instance().set(&DataKey::Admin, &new_admin);
        env.storage()
            .instance()
            .set(&DataKey::SecondaryAdmin, &new_secondary_admin);
        env.storage().instance().remove(&DataKey::PendingAdmin);
        env.storage()
            .instance()
            .remove(&DataKey::PendingSecondaryAdmin);
        env.storage().instance().remove(&DataKey::Moderator);
        env.storage()
            .instance()
            .remove(&DataKey2::PendingAdminExpiresAt);

        // Clear the admin expiry when new admins take over
        // This ensures the new admin pair starts fresh without inheriting
        // the previous admin's expiry time
        env.storage().instance().remove(&DataKey::AdminExpiresAt);

        let ledger_sequence = env.ledger().sequence();

        env.events().publish(
            (Symbol::new(&env, "admin_transferred"), new_admin.clone()),
            (
                previous_admin,
                new_admin.clone(),
                previous_secondary_admin,
                new_secondary_admin,
                ledger_sequence,
            ),
        );
        if let Some(moderator) = previous_moderator {
            env.events().publish(
                (Symbol::new(&env, "moderator_revoked"), new_admin.clone()),
                (new_admin, moderator, env.ledger().sequence()),
            );
        }
    }

    /// Update the platform treasury address.
    /// Emits `treasury_updated` immediately so the pending change is
    /// auditable in real time, even though it only takes effect
    /// `TREASURY_UPDATE_DELAY_LEDGERS` ledgers later (see `TreasuryUpdate`).
    ///
    /// Panics if an earlier update is still pending: a pending update is never
    /// silently replaced, so monitors can rely on it. Call
    /// `cancel_treasury_update` first. An update whose delay has elapsed is
    /// applied (`treasury_activated`) before the new proposal is checked.
    pub fn update_treasury(env: Env, admin1: Address, admin2: Address, new_treasury: Address) {
        Self::schedule_treasury(env, admin1, admin2, new_treasury, None);
    }

    /// Schedule 1–10 distinct treasury recipients with positive shares summing
    /// to 10000. Uses the same two-admin authorization, delay and cancellation
    /// as a single-address treasury update. The first address is the legacy
    /// primary treasury used outside deferred platform-fee sweeps.
    pub fn update_treasury_split(
        env: Env,
        admin1: Address,
        admin2: Address,
        recipients: Vec<TreasuryShare>,
    ) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);
        if recipients.is_empty() || recipients.len() > 10 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
        }
        let primary: Address = env.storage().instance().get(&DataKey::Admin).unwrap();
        let secondary: Address = env
            .storage()
            .instance()
            .get(&DataKey::SecondaryAdmin)
            .unwrap();
        let mut total = 0u32;
        for (i, recipient) in recipients.iter().enumerate() {
            if recipient.share_bps == 0
                || recipient.share_bps > 10000
                || recipient.address == primary
                || recipient.address == secondary
                || recipient.address == env.current_contract_address()
            {
                soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
            }
            for previous in recipients.iter().take(i) {
                if previous.address == recipient.address {
                    soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
                }
            }
            total += recipient.share_bps;
        }
        if total != 10000 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
        }
        let first = recipients.get(0).unwrap().address;
        Self::schedule_treasury(env, admin1, admin2, first, Some(recipients));
    }

    /// Effective sweep recipients. Legacy deployments return one 10000-bps
    /// recipient. A matured pending list becomes effective at the same ledger
    /// as its primary treasury, even before a state-changing call promotes it.
    pub fn get_treasury_split(env: Env) -> Vec<TreasuryShare> {
        if let Some(pending) = Self::get_pending_treasury(env.clone()) {
            if env.ledger().sequence() >= pending.effective_ledger {
                return env
                    .storage()
                    .instance()
                    .get(&DataKey2::PendingTreasurySplit)
                    .unwrap_or_else(|| {
                        soroban_sdk::vec![
                            &env,
                            TreasuryShare {
                                address: pending.address,
                                share_bps: 10000
                            }
                        ]
                    });
            }
        }
        env.storage()
            .instance()
            .get(&DataKey2::TreasurySplit)
            .unwrap_or_else(|| {
                soroban_sdk::vec![
                    &env,
                    TreasuryShare {
                        address: Self::get_treasury(env.clone()),
                        share_bps: 10000
                    }
                ]
            })
    }

    /// Pending split proposal, if any; timing is returned by get_pending_treasury.
    pub fn get_pending_treasury_split(env: Env) -> Option<Vec<TreasuryShare>> {
        env.storage()
            .instance()
            .get(&DataKey2::PendingTreasurySplit)
    }

    fn schedule_treasury(
        env: Env,
        admin1: Address,
        admin2: Address,
        new_treasury: Address,
        split: Option<Vec<TreasuryShare>>,
    ) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);

        if new_treasury == env.current_contract_address() {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
        }

        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
        let secondary_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::SecondaryAdmin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));

        if new_treasury == admin {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
        }

        if new_treasury == secondary_admin {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
        }

        // Apply a matured update first so it is never overwritten, then refuse
        // to replace one that is still pending (cancel it first).
        Self::read_treasury(&env);
        if env.storage().instance().has(&DataKey::PendingTreasury) {
            soroban_sdk::panic_with_error!(&env, Error::TreasuryUpdatePending);
        }

        let current_treasury: Address = env
            .storage()
            .instance()
            .get(&DataKey::Treasury)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury));

        if new_treasury == current_treasury && split.is_none() {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury);
        }

        // Perform a dry-run token transfer to verify the new treasury can receive tokens.
        // This prevents setting an incompatible address that would silently fail platform fee transfers.
        // We use the approved token (assuming USDC) for the validation - if the treasury can
        // receive one token, it's likely compatible with others. We pick a minimal non-zero
        // amount (1 stroop) to trigger actual reception logic without significant value transfer.

        // Note: Skipping dry-run token transfer validation for now
        // This would require iterating through all approved tokens

        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let old_treasury: Address = env
            .storage()
            .instance()
            .get(&DataKey::Treasury)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury));

        let ledger_sequence = env.ledger().sequence();
        let effective_ledger = ledger_sequence
            .checked_add(Self::TREASURY_UPDATE_DELAY_LEDGERS)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        let update = TreasuryUpdate {
            address: new_treasury.clone(),
            effective_ledger,
        };
        env.storage()
            .instance()
            .set(&DataKey::PendingTreasury, &update);
        match split {
            Some(recipients) => env
                .storage()
                .instance()
                .set(&DataKey2::PendingTreasurySplit, &recipients),
            None => env
                .storage()
                .instance()
                .remove(&DataKey2::PendingTreasurySplit),
        }
        env.events().publish(
            (Symbol::new(&env, "treasury_split_proposed"),),
            (
                Self::get_pending_treasury_split(env.clone()),
                effective_ledger,
            ),
        );

        env.events().publish(
            (Symbol::new(&env, "treasury_updated"), new_treasury.clone()),
            (
                old_treasury,
                new_treasury,
                admin1,
                admin2,
                ledger_sequence,
                effective_ledger,
            ),
        );
    }

    /// Get the effective platform treasury, i.e. where fees go right now.
    ///
    /// A scheduled `update_treasury` takes effect once the ledger reaches its
    /// `effective_ledger`, so this returns the pending address from that
    /// ledger onward. Read-only: unlike `enroll`, it never writes the
    /// promotion back to storage.
    pub fn get_treasury(env: Env) -> Address {
        if let Some(pending) = env
            .storage()
            .instance()
            .get::<DataKey, TreasuryUpdate>(&DataKey::PendingTreasury)
        {
            if env.ledger().sequence() >= pending.effective_ledger {
                return pending.address;
            }
        }
        env.storage()
            .instance()
            .get(&DataKey::Treasury)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury))
    }

    /// Get the scheduled treasury update that has not yet taken effect.
    ///
    /// Returns `None` when no update is scheduled, or once its
    /// `effective_ledger` has been reached (it is then the effective
    /// treasury; see `get_treasury`).
    pub fn get_pending_treasury(env: Env) -> Option<TreasuryUpdate> {
        env.storage()
            .instance()
            .get::<DataKey, TreasuryUpdate>(&DataKey::PendingTreasury)
            .filter(|p| env.ledger().sequence() < p.effective_ledger)
    }
    /// Apply a matured pending treasury update and emit `treasury_activated`.
    ///
    /// This function is **permissionless** — any caller may invoke it once
    /// the `effective_ledger` of the pending update has been reached.  It
    /// exists so that:
    ///
    /// 1. Off-chain systems can trigger the on-chain treasury switch at an
    ///    exact, predictable ledger without having to wait for the next
    ///    enrollment to happen naturally.
    /// 2. Every enrollment path (enroll, batch_enroll, re_enroll) and the
    ///    archive refund path each call `read_treasury()`, which also applies
    ///    the update lazily; this public entry point provides a dedicated,
    ///    observable transaction for the switch that emits an event indexers
    ///    can rely on.
    ///
    /// If no pending update exists, or its `effective_ledger` has not yet been
    /// reached, the call is a no-op (returns the already-active treasury
    /// address without emitting an event).
    ///
    /// # Returns
    /// The current effective treasury address after the call.
    pub fn finalize_treasury_update(env: Env) -> Address {
        Self::require_not_paused(&env);
        Self::read_treasury(&env)
    }

    /// Update the default platform fee percentage.
    ///
    /// Rejects a `new_fee_pct` that is identical to the currently stored
    /// value. A no-op update wastes ledger fees and emits a misleading
    /// fee-change event that could confuse off-chain monitors. (#175)
    pub fn update_default_fee(env: Env, admin: Address, new_fee_pct: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "update_default_fee");
        if new_fee_pct > 100 {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }
        Self::validate_fee_bps_with_risk(
            &env,
            new_fee_pct * 100,
            &Self::risk_fee_config(&env),
        );

        // #175 — Reject a same-value update before writing or emitting an event.
        let current_fee: u32 = env
            .storage()
            .instance()
            .get(&DataKey::DefaultFee)
            .unwrap_or(0);
        if new_fee_pct == current_fee {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }

        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey::DefaultFee, &new_fee_pct);

        let ledger_sequence = env.ledger().sequence();
        env.events().publish(
            (Symbol::new(&env, "default_fee_updated"), admin.clone()),
            (
                admin,
                ledger_sequence,
                current_fee,
                new_fee_pct,
            ),
        );
    }

    /// Admin adds a token contract address to the enrollment whitelist.
    ///
    /// The token must report exactly 7 decimals. Precision is checked here,
    /// once, and cached under `DataKey2::ApprovedTokenDecimals` so neither
    /// course registration nor enrollment needs a cross-contract call (#705).
    pub fn add_approved_token(env: Env, admin: Address, token: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "add_approved_token");

        // Guard: skip the write and list update if the token is already whitelisted.
        if env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(token.clone()))
        {
            return;
        }

        // #705 — Reject unsupported precision with a dedicated error before
        // the token enters the whitelist. CourseNotAvailable is reserved for
        // courses that cannot be enrolled in.
        let token_decimals = token::Client::new(&env, &token).decimals();
        if token_decimals != Self::EXPECTED_TOKEN_DECIMALS {
            soroban_sdk::panic_with_error!(&env, Error::InvalidTokenDecimals);
        }
        env.storage().instance().set(
            &DataKey2::ApprovedTokenDecimals(token.clone()),
            &token_decimals,
        );

        env.storage()
            .instance()
            .set(&DataKey::ApprovedToken(token.clone()), &true);

        // Maintain the ordered list for get_approved_tokens().
        let mut list: Vec<Address> = env
            .storage()
            .persistent()
            .get(&DataKey2::ApprovedTokenList)
            .unwrap_or_else(|| Vec::new(&env));
        list.push_back(token.clone());
        env.storage()
            .persistent()
            .set(&DataKey2::ApprovedTokenList, &list);

        env.events().publish(
            (Symbol::new(&env, "token_whitelisted"), admin.clone()),
            (admin, token, env.ledger().sequence()),
        );
    }

    /// Admin classifies an approved token as BTC/ETH-denominated (or not).
    /// Payments in a BTC/ETH token incur `RiskFeeConfig.btc_eth_surcharge_bps`
    /// at enroll()/re_enroll() when risk pricing is enabled.
    pub fn set_token_btc_eth(env: Env, admin: Address, token: Address, is_btc_eth: bool) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_token_btc_eth");
        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(token.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotAvailable);
        }

        if is_btc_eth {
            env.storage()
                .instance()
                .set(&DataKey2::BtcEthToken(token.clone()), &true);
        } else {
            env.storage()
                .instance()
                .remove(&DataKey2::BtcEthToken(token.clone()));
        }

        env.events().publish(
            (Symbol::new(&env, "token_btc_eth_updated"), admin.clone()),
            (token, is_btc_eth),
        );
    }

    /// Returns whether `token` is classified as BTC/ETH-denominated.
    ///
    /// `token` is the token contract address whose classification is checked.
    /// Admins set the flag with `set_token_btc_eth`; BTC/ETH tokens incur the
    /// configured `btc_eth_surcharge_bps` risk fee. Permissionless: any caller
    /// can invoke this read-only view.
    ///
    /// No authorization is required, no error code is returned, and no events
    /// are emitted; an unclassified token returns `false`.
    pub fn is_btc_eth_token(env: Env, token: Address) -> bool {
        Self::is_btc_eth_token_internal(&env, &token)
    }

    /// Returns `true` if the given token address is on the enrollment whitelist.
    ///
    /// No authentication required — instructors call this before registering a
    /// course to confirm their chosen token is accepted by the platform.
    pub fn is_token_approved(env: Env, token: Address) -> bool {
        env.storage().instance().has(&DataKey::ApprovedToken(token))
    }

    /// Returns the full list of whitelisted token addresses.
    ///
    /// Permissionless. Returns every address that has been added via
    /// `add_approved_token()` and not yet removed via `remove_approved_token()`.
    /// The ordering is insertion order (append-only).
    pub fn get_approved_tokens(env: Env) -> Vec<Address> {
        env.storage()
            .persistent()
            .get(&DataKey2::ApprovedTokenList)
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// Returns the number of enrollments a student has ever created on the
    /// platform. Zero means their next enrollment is as a new customer.
    pub fn get_student_enrollment_count(env: Env, student: Address) -> u32 {
        Self::get_student_enrollment_count_internal(&env, &student)
    }

    /// Admin removes a token contract address from the enrollment whitelist
    /// and clears its per-token platform and arbitration fee overrides.
    ///
    /// Existing courses using this token can no longer be enrolled in until
    /// the token is approved again. The removal event includes the token
    /// address; indexers can identify affected courses by paging through
    /// `list_courses()` and checking each record with `get_course()`.
    pub fn remove_approved_token(env: Env, admin: Address, token: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "remove_approved_token");
        env.storage()
            .instance()
            .remove(&DataKey::ApprovedToken(token.clone()));
        env.storage()
            .instance()
            .remove(&DataKey2::BtcEthToken(token.clone()));
        // #705 — Drop the cached precision alongside the approval flag.
        env.storage()
            .instance()
            .remove(&DataKey2::ApprovedTokenDecimals(token.clone()));
        env.storage()
            .instance()
            .remove(&DataKey::FeeConfig(token.clone()));
        env.storage()
            .instance()
            .remove(&DataKey2::ArbitrationFeeConfig(token.clone()));

        // Remove the token from the ordered list maintained for get_approved_tokens().
        let list: Vec<Address> = env
            .storage()
            .persistent()
            .get(&DataKey2::ApprovedTokenList)
            .unwrap_or_else(|| Vec::new(&env));
        let mut updated = Vec::new(&env);
        for i in 0..list.len() {
            let entry = list
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            if entry != token {
                updated.push_back(entry);
            }
        }
        env.storage()
            .persistent()
            .set(&DataKey2::ApprovedTokenList, &updated);

        env.events().publish(
            (
                Symbol::new(&env, "token_removed_from_whitelist"),
                admin.clone(),
            ),
            (admin, token, env.ledger().sequence()),
        );
    }

    /// Set the maximum number of courses an instructor may register.
    ///
    /// # Arguments
    /// - `admin` — registered admin address; it must authorize this call.
    /// - `new_max` — new nonzero per-instructor course limit.
    ///
    /// # Authorization
    /// Requires an active (unexpired) admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `admin` is not the registered admin.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `InvalidMaxCoursesLimit` (51) if `new_max` is zero.
    /// - `InvalidCourseInput` (11) if `new_max` equals the current limit.
    ///
    /// # Events
    /// Emits `max_courses_limit_updated` with the admin, old limit, and new limit.
    pub fn update_max_courses_limit(env: Env, admin: Address, new_max: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "update_max_courses_limit");
        if new_max == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidMaxCoursesLimit);
        }
        let old_max: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxCoursesPerInstructor)
            .unwrap_or(50);
        if new_max == old_max {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseInput);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey::MaxCoursesPerInstructor, &new_max);

        env.events().publish(
            (
                Symbol::new(&env, "max_courses_limit_updated"),
                admin.clone(),
            ),
            (admin, old_max, new_max),
        );
    }

    /// Admin sets the per-instructor cap on courses awaiting approval (#377).
    /// Independent of `MaxCoursesPerInstructor`; when never set, the pending
    /// cap falls back to the total cap (the previous behaviour).
    pub fn update_max_pending_limit(env: Env, admin: Address, new_max: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "update_max_pending_limit");
        if new_max == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidMaxCoursesLimit);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let old_max: u32 = Self::get_max_pending_limit(env.clone());
        env.storage()
            .instance()
            .set(&DataKey2::MaxPendingCoursesPerInstructor, &new_max);

        env.events().publish(
            (
                Symbol::new(&env, "max_pending_limit_updated"),
                admin.clone(),
            ),
            (admin, old_max, new_max, env.ledger().sequence()),
        );
    }

    /// Returns the per-instructor cap on courses awaiting approval (#377).
    ///
    /// Takes no arguments. The value is resolved in order: the cap stored by
    /// `update_max_pending_limit`; if that was never set, the total course cap
    /// reported by `get_max_courses_limit`; if neither is stored, `50`.
    /// `register_course`, and `transfer_course` for a pending course, reject an
    /// instructor who already has this many pending courses with
    /// `Error::InstructorCourseLimitReached` (code 15).
    ///
    /// Permissionless: any caller can invoke this read-only view. No
    /// authorization is required, no error code is returned, and no events are
    /// emitted.
    pub fn get_max_pending_limit(env: Env) -> u32 {
        let max_courses: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MaxCoursesPerInstructor)
            .unwrap_or(50);
        Self::effective_max_pending_courses(&env, max_courses)
    }

    fn effective_max_pending_courses(env: &Env, max_courses: u32) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey2::MaxPendingCoursesPerInstructor)
            .unwrap_or(max_courses)
    }
    /// Admin freezes/blocks a specific instructor address.
    /// Automatically pauses all of the instructor's currently Active courses
    /// to prevent students from enrolling in or paying for frozen instructor courses.
    pub fn freeze_instructor(env: Env, admin: Address, instructor: Address, reason: String) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "freeze_instructor");
        Self::validate_moderation_reason(&env, &reason);
        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorState);
        }
        env.storage()
            .instance()
            .set(&DataKey::InstructorBlocked(instructor.clone()), &true);
        Self::persist(
            &env,
            &DataKey2::InstructorBlockReason(instructor.clone()),
            &reason,
        );

        // Pause and mark only currently Active courses so unfreezing can
        // distinguish them from courses that were already paused.
        let course_list_key = DataKey::InstructorCourseList(instructor.clone());
        Self::extend_persistent_ttl_if_exists(&env, &course_list_key);
        if let Some(course_ids) = env
            .storage()
            .persistent()
            .get::<DataKey, Vec<String>>(&course_list_key)
        {
            for i in 0..course_ids.len() {
                let course_id = course_ids.get(i).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::InconsistentState)
                });
                if let Some(mut course) = env
                    .storage()
                    .persistent()
                    .get::<DataKey, Course>(&DataKey::Course(course_id.clone()))
                {
                    if course.instructor == instructor && course.status == CourseStatus::Active {
                        course.status = CourseStatus::Paused;
                        course.paused_by = PausedBy::InstructorFreeze;
                        course.last_updated_ledger = env.ledger().sequence();
                        Self::persist_course(&env, &course_id, &course);
                        Self::move_course_status_count(&env, &CourseStatus::Active, &CourseStatus::Paused);

                        env.events().publish(
                            (Symbol::new(&env, "course_paused"), course_id.clone()),
                            (
                                course_id.clone(),
                                instructor.clone(),
                                env.ledger().sequence(),
                            ),
                        );
                    }
                }
            }
        }

        env.events().publish(
            (Symbol::new(&env, "instructor_frozen"), instructor.clone()),
            (instructor, admin, reason),
        );
    }

    /// Unfreeze an instructor and resume their courses paused by the freeze.
    ///
    /// # Arguments
    /// - `admin` — registered admin address; it must authorize this call.
    /// - `instructor` — address of the instructor to unfreeze.
    ///
    /// # Authorization
    /// Requires an active (unexpired) admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `admin` is not the registered admin.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `InstructorState` (9) if the instructor is not frozen.
    ///
    /// # Events
    /// Emits `course_unpaused` for each restored course, then `instructor_unfrozen`.
    pub fn unfreeze_instructor(env: Env, admin: Address, instructor: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "unfreeze_instructor");
        if !Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorState);
        }

        let course_list_key = DataKey::InstructorCourseList(instructor.clone());
        Self::extend_persistent_ttl_if_exists(&env, &course_list_key);
        if let Some(course_ids) = env
            .storage()
            .persistent()
            .get::<DataKey, Vec<String>>(&course_list_key)
        {
            for i in 0..course_ids.len() {
                let course_id = course_ids.get(i).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::InconsistentState)
                });
                if let Some(mut course) = env
                    .storage()
                    .persistent()
                    .get::<DataKey, Course>(&DataKey::Course(course_id.clone()))
                {
                    if course.instructor == instructor
                        && course.status == CourseStatus::Paused
                        && course.paused_by == PausedBy::InstructorFreeze
                    {
                        course.status = CourseStatus::Active;
                        course.paused_by = PausedBy::None;
                        course.last_updated_ledger = env.ledger().sequence();
                        Self::persist_course(&env, &course_id, &course);
                        Self::move_course_status_count(&env, &CourseStatus::Paused, &CourseStatus::Active);

                        env.events().publish(
                            (Symbol::new(&env, "course_unpaused"), course_id.clone()),
                            (
                                course_id,
                                CourseStatus::Active,
                                admin.clone(),
                                env.ledger().sequence(),
                            ),
                        );
                    }
                }
            }
        }

        env.storage()
            .instance()
            .remove(&DataKey::InstructorBlocked(instructor.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey2::InstructorBlockReason(instructor.clone()));
        env.events().publish(
            (Symbol::new(&env, "instructor_unfrozen"), instructor.clone()),
            (instructor, admin),
        );
    }

    /// Admin adds an approver address that can approve/reject courses.
    /// Approvers have the authority to approve and reject courses without
    /// access to treasury, fee, or admin transfer functions.
    pub fn add_approver(env: Env, admin: Address, approver: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "add_approver");

        if approver == admin {
            soroban_sdk::panic_with_error!(&env, Error::ApproverState);
        }

        // Verify the address is not already an approver
        if Self::is_approver(&env, &approver) {
            soroban_sdk::panic_with_error!(&env, Error::ApproverState);
        }

        env.storage()
            .instance()
            .set(&DataKey::Approver(approver.clone()), &true);
        env.events().publish(
            (Symbol::new(&env, "approver_added"), approver.clone()),
            (approver, admin),
        );
    }

    /// Remove an approver and revoke their course approval authority.
    ///
    /// # Arguments
    /// - `admin` — registered admin address; it must authorize this call.
    /// - `approver` — address of the approver to remove.
    ///
    /// # Authorization
    /// Requires an active (unexpired) admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `admin` is not the registered admin.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `ApproverState` (46) if `approver` is not currently an approver.
    ///
    /// # Events
    /// Emits `approver_removed` with the removed approver and admin.
    pub fn remove_approver(env: Env, admin: Address, approver: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "remove_approver");

        // Verify the address is actually an approver
        if !Self::is_approver(&env, &approver) {
            soroban_sdk::panic_with_error!(&env, Error::ApproverState);
        }

        env.storage()
            .instance()
            .remove(&DataKey::Approver(approver.clone()));
        env.events().publish(
            (Symbol::new(&env, "approver_removed"), approver.clone()),
            (approver, admin),
        );
    }

    /// Returns whether `address` is an approved approver.
    ///
    /// `address` is the account whose approver status is checked. Admins add
    /// approvers with `add_approver` and remove them with `remove_approver`.
    /// Permissionless: any caller can invoke this read-only view.
    ///
    /// No authorization is required, no error code is returned, and no events
    /// are emitted; an address that was never approved returns `false`.
    pub fn is_approver_address(env: Env, address: Address) -> bool {
        Self::is_approver(&env, &address)
    }

    /// Returns whether `instructor` is frozen by an admin.
    ///
    /// `instructor` is the account whose moderation state is checked. Admins
    /// set the flag with `freeze_instructor` and clear it with
    /// `unfreeze_instructor`. Permissionless: any caller can invoke this
    /// read-only view.
    ///
    /// No authorization is required, no error code is returned, and no events
    /// are emitted; an instructor that is not frozen returns `false`.
    pub fn is_instructor_frozen(env: Env, instructor: Address) -> bool {
        Self::is_instructor_frozen_internal(&env, &instructor)
    }

    /// Returns the admin-supplied reason for freezing `instructor`, if frozen.
    ///
    /// `instructor` is the account whose freeze reason is checked. The reason
    /// is stored by `freeze_instructor` and removed by `unfreeze_instructor`.
    /// Permissionless: any caller can invoke this read-only view.
    ///
    /// Returns `None` when the instructor is not frozen or no reason is stored.
    /// No authorization is required, no error code is returned, and no events
    /// are emitted.
    pub fn get_instructor_freeze_reason(env: Env, instructor: Address) -> Option<String> {
        env.storage()
            .persistent()
            .get(&DataKey2::InstructorBlockReason(instructor))
    }

    /// Admin blocks/bans a specific student address from the platform.
    /// Blocked students cannot enroll in any course.
    pub fn block_student(env: Env, admin: Address, student: Address, reason: String) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "block_student");
        Self::validate_moderation_reason(&env, &reason);
        if Self::is_student_blocked_internal(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }
        env.storage()
            .instance()
            .set(&DataKey::StudentBlocked(student.clone()), &true);
        Self::persist(&env, &DataKey2::StudentBlockReason(student.clone()), &reason);
        env.events().publish(
            (Symbol::new(&env, "student_blocked"), student.clone()),
            (student, admin, reason),
        );
    }

    /// Unblock a student so they may enroll in courses again.
    ///
    /// # Arguments
    /// - `admin` — registered admin address; it must authorize this call.
    /// - `student` — address of the student to unblock.
    ///
    /// # Authorization
    /// Requires an active (unexpired) admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `admin` is not the registered admin.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `StudentBlocked` (31) if the student is not currently blocked.
    ///
    /// # Events
    /// Emits `student_unblocked` with the student, admin, and current ledger.
    pub fn unblock_student(env: Env, admin: Address, student: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "unblock_student");
        if !Self::is_student_blocked_internal(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }
        env.storage()
            .instance()
            .remove(&DataKey::StudentBlocked(student.clone()));
        env.storage()
            .persistent()
            .remove(&DataKey2::StudentBlockReason(student.clone()));
        env.events().publish(
            (Symbol::new(&env, "student_unblocked"), student.clone()),
            (student, admin, env.ledger().sequence()),
        );
    }

    /// Returns whether `student` is blocked by an admin.
    ///
    /// `student` is the account whose moderation state is checked. Admins set
    /// the flag with `block_student` and clear it with `unblock_student`.
    /// Permissionless: any caller can invoke this read-only view.
    ///
    /// No authorization is required, no error code is returned, and no events
    /// are emitted; a student that is not blocked returns `false`.
    pub fn is_student_blocked(env: Env, student: Address) -> bool {
        Self::is_student_blocked_internal(&env, &student)
    }

    /// Returns the admin-supplied reason for blocking `student`, if blocked.
    ///
    /// `student` is the account whose block reason is checked. The reason is
    /// stored by `block_student` and removed by `unblock_student`.
    /// Permissionless: any caller can invoke this read-only view.
    ///
    /// Returns `None` when the student is not blocked or no reason is stored.
    /// No authorization is required, no error code is returned, and no events
    /// are emitted.
    pub fn get_student_block_reason(env: Env, student: Address) -> Option<String> {
        env.storage()
            .persistent()
            .get(&DataKey2::StudentBlockReason(student))
    }

    /// Returns the configured per-instructor course limit.
    ///
    /// Takes no arguments. The limit is stored at deployment by the constructor
    /// (`max_courses_per_instructor`) and changed by `update_max_courses_limit`;
    /// `50` is returned when no limit is stored. `register_course` and
    /// `transfer_course` reject an instructor whose course count is at or above
    /// this limit with `Error::InstructorCourseLimitReached` (code 15).
    ///
    /// Permissionless: any caller can invoke this read-only view. No
    /// authorization is required, no error code is returned, and no events are
    /// emitted.
    pub fn get_max_courses_limit(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::MaxCoursesPerInstructor)
            .unwrap_or(50)
    }

    /// Set the admin role expiry ledger sequence 17,280–1,000,000 ledgers ahead.
    /// Pass `None` to remove the expiry before it takes effect.
    ///
    /// `expires_at` is an absolute ledger sequence number, not a duration. Its
    /// distance from the current ledger must be 17,280–1,000,000 ledgers
    /// (≈ 1–58 days at 5s/ledger).
    pub fn set_admin_expiry(env: Env, admin1: Address, admin2: Address, expires_at: Option<u32>) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);

        let old_expiry: Option<u32> = env.storage().instance().get(&DataKey::AdminExpiresAt);

        if let Some(expiry) = expires_at {
            let delay = expiry.saturating_sub(env.ledger().sequence());
            if delay < Self::MIN_ADMIN_EXPIRY_DELAY_LEDGERS
                || delay > Self::MAX_ADMIN_EXPIRY_DELAY_LEDGERS
            {
                soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
            }
            env.storage()
                .instance()
                .set(&DataKey::AdminExpiresAt, &expiry);
        } else {
            env.storage().instance().remove(&DataKey::AdminExpiresAt);
        }

        env.events().publish(
            (Symbol::new(&env, "admin_expiry_set"), admin1.clone()),
            (admin1, admin2, old_expiry, expires_at),
        );
    }

    /// Returns the ledger sequence at which the admin role expires, if set.
    ///
    /// Takes no arguments. The value is an absolute ledger sequence number, not
    /// a duration: from that ledger onward, admin-gated calls fail with
    /// `Error::AdminExpired` (code 3), except `transfer_admin`, which stays
    /// available so an expired pair can still hand over. It is set or cleared by
    /// `set_admin_expiry` and cleared when a new admin pair takes over through
    /// `accept_admin`.
    ///
    /// Returns `None` when no expiry is configured. Permissionless: any caller
    /// can invoke this read-only view. No authorization is required, no error
    /// code is returned, and no events are emitted.
    pub fn get_admin_expiry(env: Env) -> Option<u32> {
        env.storage().instance().get(&DataKey::AdminExpiresAt)
    }

    /// Get the current total active paid enrollments platform-wide.
    /// Free-course enrollments are excluded.
    pub fn get_total_active_enrollments(env: Env) -> u32 {
        Self::read_total_active_enrollments(&env)
    }

    /// Current primary admin address.
    pub fn get_admin(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig))
    }

    /// Returns the current secondary admin address.
    ///
    /// Takes no arguments. The secondary admin is the second signer required by
    /// multi-admin operations such as `transfer_admin` and `set_admin_expiry`.
    /// It is stored at deployment by the constructor and replaced when
    /// `accept_admin` completes a transfer.
    ///
    /// Permissionless: any caller can invoke this read-only view. No
    /// authorization is required and no events are emitted. Fails with
    /// `Error::InvalidAdminConfig` (code 4) when no secondary admin is stored,
    /// i.e. the contract has not been initialized.
    pub fn get_secondary_admin(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&DataKey::SecondaryAdmin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig))
    }

    /// Returns the primary admin proposed by `transfer_admin`, if any.
    ///
    /// Takes no arguments. The address is stored when the current admin pair
    /// calls `transfer_admin` and cleared when `accept_admin` completes the
    /// handover. This view does not check the proposal's acceptance window
    /// (`ADMIN_PROPOSAL_VALIDITY_LEDGERS`), so it can still report a proposal
    /// that `accept_admin` would reject with `Error::AdminExpired` (code 3).
    ///
    /// Returns `None` when no transfer is pending. Permissionless: any caller
    /// can invoke this read-only view. No authorization is required, no error
    /// code is returned, and no events are emitted.
    pub fn get_pending_admin(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::PendingAdmin)
    }

    /// Returns the secondary admin proposed by `transfer_admin`, if any.
    ///
    /// Takes no arguments. The address is stored and cleared together with the
    /// pending primary admin reported by `get_pending_admin`, and the same
    /// caveat applies: the proposal's acceptance window is not checked here.
    ///
    /// Returns `None` when no transfer is pending. Permissionless: any caller
    /// can invoke this read-only view. No authorization is required, no error
    /// code is returned, and no events are emitted.
    pub fn get_pending_secondary_admin(env: Env) -> Option<Address> {
        env.storage()
            .instance()
            .get(&DataKey::PendingSecondaryAdmin)
    }

    /// Set the platform-wide maximum total active paid-enrollment cap.
    /// Free-course enrollments are excluded from the counter and the cap.
    /// Pass `None` to remove the cap (unlimited paid enrollments).
    pub fn set_platform_enrollment_cap(env: Env, admin: Address, cap: Option<u32>) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_platform_enrollment_cap");

        let old_cap: Option<u32> = env
            .storage()
            .instance()
            .get(&DataKey::PlatformEnrollmentCap);
        let current_total = Self::read_total_active_enrollments(&env);

        if let Some(cap_value) = cap {
            // Reject a cap that would immediately prevent all new enrollments
            // by being below the number already active (#691).
            if cap_value < current_total {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCapBelowActiveEnrollments);
            }
            env.storage()
                .instance()
                .set(&DataKey::PlatformEnrollmentCap, &cap_value);
        } else {
            env.storage()
                .instance()
                .remove(&DataKey::PlatformEnrollmentCap);
        }

        env.events().publish(
            (
                Symbol::new(&env, "platform_enrollment_cap_set"),
                admin.clone(),
            ),
            (admin, old_cap, cap, current_total),
        );
    }

    /// Returns the platform-wide cap on total active paid enrollments, if set.
    ///
    /// Takes no arguments. The cap is stored or removed by
    /// `set_platform_enrollment_cap`. It is checked only when enrolling in a
    /// paid course: once the counter reported by `get_total_active_enrollments`
    /// is at or above the cap, the enrollment fails with
    /// `Error::CourseNotAvailable` (code 34).
    ///
    /// Returns `None` when no cap is configured (unlimited paid enrollments).
    /// Permissionless: any caller can invoke this read-only view. No
    /// authorization is required, no error code is returned, and no events are
    /// emitted.
    pub fn get_platform_enrollment_cap(env: Env) -> Option<u32> {
        env.storage()
            .instance()
            .get(&DataKey::PlatformEnrollmentCap)
    }

    // Existing deployments may still have the legacy instance value. Read it
    // until the first mutation migrates it to persistent storage.

    fn write_total_active_enrollments(env: &Env, count: u32) {
        let key = DataKey::TotalActiveEnrollments;
        Self::persist(env, &key, &count);
        if env.storage().instance().has(&key) {
            env.storage().instance().remove(&key);
        }
    }





    fn course_status_count(env: &Env, status: CourseStatus) -> u32 {
        env.storage()
            .persistent()
            .get(&DataKey2::CourseStatusCount(status))
            .unwrap_or(0)
    }

    fn adjust_course_status_count(env: &Env, status: &CourseStatus, delta: i32) {
        let key = DataKey2::CourseStatusCount(status.clone());
        let current = env.storage().persistent().get(&key).unwrap_or(0u32);
        let updated = if delta >= 0 {
            current.checked_add(delta as u32).unwrap_or_else(|| {
                soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow)
            })
        } else {
            current.saturating_sub((-delta) as u32)
        };
        if updated == 0 {
            env.storage().persistent().remove(&key);
        } else {
            Self::persist(env, &key, &updated);
        }
    }

    fn move_course_status_count(env: &Env, from: &CourseStatus, to: &CourseStatus) {
        if from != to {
            Self::adjust_course_status_count(env, from, -1);
            Self::adjust_course_status_count(env, to, 1);
        }
    }

    fn adjust_total_certificates(env: &Env, increment: bool) {
        let key = DataKey2::TotalCertificates;
        let current = env.storage().persistent().get(&key).unwrap_or(0u32);
        let updated = if increment {
            current
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow))
        } else {
            current.saturating_sub(1)
        };
        if updated == 0 {
            env.storage().persistent().remove(&key);
        } else {
            Self::persist(env, &key, &updated);
        }
    }

    /// Update the minimum review delay (in ledger sequences).
    /// Maximum: 120,960 ledgers (approximately seven days at five seconds per ledger).
    /// Longer delays could indefinitely prevent course approvals.
    pub fn update_min_review_delay(env: Env, admin: Address, delay: u32) {
        const MAX_REVIEW_DELAY_LEDGERS: u32 = 120_960;

        admin.require_auth();
        Self::require_admin(&env, &admin, "update_min_review_delay");
        assert!(
            delay <= MAX_REVIEW_DELAY_LEDGERS,
            "review delay exceeds maximum"
        );
        let old_delay: u32 = env
            .storage()
            .instance()
            .get(&DataKey::MinReviewDelay)
            .unwrap_or(0);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey::MinReviewDelay, &delay);

        env.events().publish(
            (Symbol::new(&env, "min_review_delay_updated"), admin.clone()),
            (admin, old_delay, delay),
        );
    }

    /// Get the minimum review delay (in ledger sequences)
    /// Return the minimum review delay (in ledger sequences) required before a
    /// review can be submitted.
    ///
    /// - **Arguments:** none
    /// - **Auth:** Anyone (read-only query; no authorization required)
    /// - **Errors:** None (returns `0` if unset)
    /// - **Events:** None
    pub fn get_min_review_delay(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::MinReviewDelay)
            .unwrap_or(0)
    }

    /// Update the default minimum enrollment duration (in ledger sequences)
    /// that newly-registered courses will require between enroll() and
    /// mark_completed(). Does not retroactively change already-registered
    /// courses (use `set_course_min_completion_ledgers` for per-course
    /// overrides).
    ///
    /// Unit: ledgers, 0 to `MAX_MIN_COMPLETION_LEDGERS` (1,000,000 ≈ 58 days
    /// at 5s/ledger; 17,280 ledgers ≈ 1 day).
    pub fn update_min_completion_ledgers(env: Env, admin: Address, ledgers: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "update_min_completion_ledgers");
        let old_ledgers: u32 = env
            .storage()
            .instance()
            .get(&DataKey2::DefaultMinCompletionLedgers)
            .unwrap_or(0);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        Self::validate_min_completion_ledgers(&env, ledgers);

        env.storage()
            .instance()
            .set(&DataKey2::DefaultMinCompletionLedgers, &ledgers);

        env.events().publish(
            (
                Symbol::new(&env, "min_completion_ledgers_updated"),
                admin.clone(),
            ),
            (admin, old_ledgers, ledgers),
        );
    }

    /// Get the default minimum enrollment duration (in ledger sequences)
    /// Return the default minimum enrollment duration (in ledger sequences)
    /// required between `enroll()` and `mark_completed()` for newly registered courses.
    ///
    /// - **Arguments:** none
    /// - **Auth:** Anyone (read-only query; no authorization required)
    /// - **Errors:** None (returns `0` if unset)
    /// - **Events:** None
    pub fn get_min_completion_ledgers(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey2::DefaultMinCompletionLedgers)
            .unwrap_or(0)
    }

    /// Set the refund window, measured in ledger sequences.
    ///
    /// Unit: ledgers, 0 to `MAX_REFUND_WINDOW_LEDGERS` (172,800 ≈ 10 days at
    /// 5s/ledger; 17,280 ledgers ≈ 1 day).
    ///
    /// # Arguments
    /// - `admin` — registered admin address; it must authorize this call.
    /// - `window` — maximum refund window in ledger sequences.
    ///
    /// # Authorization
    /// Requires an active (unexpired) admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if `admin` is not the registered admin.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `InvalidRefundWindow` (53) if `window` exceeds the maximum refund window.
    ///
    /// # Events
    /// Emits `refund_window_updated` with the admin, old window, and new window.
    pub fn update_refund_window(env: Env, admin: Address, window: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "update_refund_window");
        if window > Self::MAX_REFUND_WINDOW_LEDGERS {
            soroban_sdk::panic_with_error!(&env, Error::InvalidRefundWindow);
        }
        let old_window: u32 = env
            .storage()
            .instance()
            .get(&DataKey::RefundWindow)
            .unwrap_or(Self::DEFAULT_REFUND_WINDOW_LEDGERS);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey::RefundWindow, &window);

        env.events().publish(
            (Symbol::new(&env, "refund_window_updated"), admin.clone()),
            (admin, old_window, window),
        );
    }

    /// Get the refund window (in ledger sequences)
    /// Return the configured refund window (in ledger sequences) during which
    /// students may request a refund after enrollment.
    ///
    /// - **Arguments:** none
    /// - **Auth:** Anyone (read-only query; no authorization required)
    /// - **Errors:** None (returns `DEFAULT_REFUND_WINDOW_LEDGERS` if unset)
    /// - **Events:** None
    pub fn get_refund_window(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::RefundWindow)
            .unwrap_or(Self::DEFAULT_REFUND_WINDOW_LEDGERS)
    }

    /// Configure the refund processing deadline (in ledger sequences).
    /// After this many ledgers elapse from a refund request, the student
    /// may self-approve it via `claim_refund` without admin action. Bounded
    /// to `[MIN_REFUND_PROCESSING_DEADLINE, MAX_REFUND_PROCESSING_DEADLINE]`.
    ///
    /// Unit: ledgers, 10 to 1,000,000 (≈ 50 seconds to 58 days at 5s/ledger;
    /// 17,280 ledgers ≈ 1 day).
    pub fn set_refund_processing_deadline(env: Env, admin: Address, ledgers: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_refund_processing_deadline");
        if ledgers < Self::MIN_REFUND_PROCESSING_DEADLINE
            || ledgers > Self::MAX_REFUND_PROCESSING_DEADLINE
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidRefundDeadline);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey::RefundProcessingDeadline, &ledgers);

        env.events().publish(
            (
                Symbol::new(&env, "refund_processing_deadline_set"),
                admin.clone(),
            ),
            (admin, ledgers),
        );
    }

    /// Get the configured refund processing deadline (in ledger sequences),
    /// or the default if the admin has not set one.
    pub fn get_refund_processing_deadline(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::RefundProcessingDeadline)
            .unwrap_or(Self::DEFAULT_REFUND_PROCESSING_DEADLINE)
    }

    /// Update the revocation challenge period (in ledger sequences).
    /// This is the window during which a certificate holder may dispute
    /// a pending revocation after `revoke_certificate` is called.
    ///
    /// Unit: ledgers, 1 to 1,209,600 (≈ 70 days at 5s/ledger; 17,280 ledgers
    /// ≈ 1 day).
    pub fn set_revocation_challenge_period(env: Env, admin: Address, period: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_revocation_challenge_period");
        if period == 0 || period > 1_209_600 {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage()
            .instance()
            .set(&DataKey::RevocationChallengePeriod, &period);

        env.events().publish(
            (
                Symbol::new(&env, "revocation_period_updated"),
                admin.clone(),
            ),
            (admin, period),
        );
    }

    /// Get the revocation challenge period (in ledger sequences)
    /// Return the challenge period (in ledger sequences) during which a
    /// certificate revocation may be contested.
    ///
    /// - **Arguments:** none
    /// - **Auth:** Anyone (read-only query; no authorization required)
    /// - **Errors:** None (returns `DEFAULT_REVOCATION_CHALLENGE_PERIOD` if unset)
    /// - **Events:** None
    pub fn get_revocation_challenge_period(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::RevocationChallengePeriod)
            .unwrap_or(Self::DEFAULT_REVOCATION_CHALLENGE_PERIOD)
    }

    /// Request a refund for an enrollment within the refund window.
    ///
    /// ## Resubmission policy
    ///
    /// A student may submit a new refund request for a course whose existing
    /// record has status `Rejected`, provided the current ledger sequence is
    /// still inside the refund window (i.e. `current_sequence -
    /// enrolled_at_ledger <= refund_window`).  When allowed, the `Rejected`
    /// record is replaced: status is reset to `Pending`, `requested_at_ledger`
    /// is updated to the current ledger, and the same `refund_requested` event
    /// is emitted as for a fresh request.
    ///
    /// Requests whose existing record has status `Pending` or `Approved` still
    /// block a new request with `"refund request already exists"` — this
    /// prevents double refunds regardless of the window.
    ///
    /// Outside the window, a resubmission after rejection fails with
    /// `"refund window has closed for resubmission"`.
    pub fn request_refund(env: Env, student: Address, course_id: String) {
        student.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if Self::get_course_internal(&env, &course_id).is_none() {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotFound);
        }

        // Check if student is blocked
        if Self::is_student_blocked_internal(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }

        let enrollment = Self::get_enrollment_internal(&env, &student, &course_id);

        if enrollment.completed {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        let refund_window = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::RefundWindow)
            .unwrap_or(1000);

        let elapsed = env
            .ledger()
            .sequence()
            .checked_sub(enrollment.enrolled_at_ledger)
            .unwrap_or(0);

        let key = DataKey::RefundRequest(student.clone(), course_id.clone());

        // Check for an existing record before the window check so we can
        // give a clearer error for the out-of-window resubmission case.
        if let Some(existing) = env
            .storage()
            .persistent()
            .get::<DataKey, RefundRequest>(&key)
        {
            match existing.status {
                // Pending or Approved requests block any new request to
                // prevent double refunds.
                RefundStatus::Pending | RefundStatus::Approved => {
                    soroban_sdk::panic_with_error!(&env, Error::RefundRequestAlreadyExists);
                }
                // A Rejected request can be replaced if still inside the
                // window; outside the window it fails with a clear message.
                RefundStatus::Rejected => {
                    if elapsed > refund_window {
                        soroban_sdk::panic_with_error!(&env, Error::RefundWindowClosed);
                    }
                    // Fall through to overwrite the rejected record below.
                }
                RefundStatus::Cancelled => {
                    if elapsed > refund_window {
                        soroban_sdk::panic_with_error!(&env, Error::RefundWindowExpired);
                    }
                }
            }
        } else {
            // No existing record — apply the normal window guard.
            if elapsed > refund_window {
                soroban_sdk::panic_with_error!(&env, Error::RefundWindowExpired);
            }
        }

        let now = env.ledger().sequence();
        let deadline = now
            .checked_add(
                env.storage()
                    .instance()
                    .get::<DataKey, u32>(&DataKey::RefundProcessingDeadline)
                    .unwrap_or(Self::DEFAULT_REFUND_PROCESSING_DEADLINE),
            )
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

        let request = RefundRequest {
            student: student.clone(),
            course_id: course_id.clone(),
            requested_at_ledger: now,
            deadline_ledger: deadline,
            status: RefundStatus::Pending,
            refund_amount: None,
        };

        Self::persist(&env, &key, &request);

        // Commit the platform-fee share a full refund of this enrollment would
        // need, so it is tracked as a liability and cannot be withdrawn by
        // `withdraw_tokens` while the request is pending.
        Self::commit_refund_reserve(&env, &enrollment.payment_token, enrollment.platform_amount);

        env.events().publish(
            (Symbol::new(&env, "refund_requested"), course_id.clone()),
            (
                student,
                course_id,
                enrollment.amount_paid,
                env.ledger().sequence(),
            ),
        );
    }

    /// Let a student withdraw their own pending refund request. Only the
    /// student who filed the request can call this, and only while the
    /// request is still `Pending`.
    pub fn cancel_refund_request(env: Env, student: Address, course_id: String) {
        student.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if Self::get_course_internal(&env, &course_id).is_none() {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotFound);
        }

        let key = DataKey::RefundRequest(student.clone(), course_id.clone());
        let mut request = env
            .storage()
            .persistent()
            .get::<DataKey, RefundRequest>(&key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::RefundRequestNotFound));

        if request.status != RefundStatus::Pending {
            soroban_sdk::panic_with_error!(&env, Error::RefundRequestNotPending);
        }

        request.status = RefundStatus::Cancelled;
        Self::persist(&env, &key, &request);

        // Release the platform-fee commitment recorded for this request.
        let enrollment = Self::get_enrollment_internal(&env, &student, &course_id);
        Self::release_refund_reserve(&env, &enrollment.payment_token, enrollment.platform_amount);

        env.events().publish(
            (
                Symbol::new(&env, "refund_request_cancelled"),
                course_id.clone(),
            ),
            (student, course_id),
        );
    }

    /// Admin processes a pending refund request (approve or reject).
    ///
    /// Only a request with status `Pending` can be processed.  Calling this
    /// on an `Approved` or `Rejected` record panics with
    /// `"refund request is not pending"`.
    ///
    /// When `approved = false` the record is updated to `Rejected` and **no
    /// funds are moved**.  The student may resubmit a new request (resetting
    /// it to `Pending`) as long as they are still inside the refund window —
    /// see `request_refund` for the full resubmission policy.
    pub fn process_refund(
        env: Env,
        admin: Address,
        student: Address,
        course_id: String,
        approved: bool,
        refund_amount: Option<i128>,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "process_refund");
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if Self::get_course_internal(&env, &course_id).is_none() {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotFound);
        }

        let key = DataKey::RefundRequest(student.clone(), course_id.clone());
        let mut request = env
            .storage()
            .persistent()
            .get::<DataKey, RefundRequest>(&key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::RefundError));

        if request.status != RefundStatus::Pending {
            soroban_sdk::panic_with_error!(&env, Error::RefundError);
        }

        let (event_refund_amount, event_platform_amount, event_instructor_amount) = if approved {
            let breakdown = Self::apply_refund_approval(&env, &key, &mut request, refund_amount);
            (
                breakdown.refund_amount,
                breakdown.platform_refund,
                breakdown.instructor_refund,
            )
        } else {
            request.status = RefundStatus::Rejected;
            request.refund_amount = None;
            Self::persist(&env, &key, &request);
            // Release the platform-fee commitment recorded for this request.
            let enrollment = Self::get_enrollment_internal(&env, &student, &course_id);
            Self::release_refund_reserve(&env, &enrollment.payment_token, enrollment.platform_amount);
            (0i128, 0i128, 0i128)
        };

        env.events().publish(
            (Symbol::new(&env, "refund_processed"), course_id.clone()),
            (
                student,
                course_id,
                approved,
                admin,
                event_refund_amount,
                event_platform_amount,
                event_instructor_amount,
                env.ledger().sequence(),
            ),
        );
    }

    /// Let a student self-approve a pending refund once the processing
    /// deadline recorded on the request has elapsed, removing the need for
    /// admin action. The deadline is snapshotted at request time, so this
    /// honours whatever `refund_processing_deadline` was configured then.
    pub fn claim_refund(env: Env, student: Address, course_id: String) {
        student.require_auth();
        if Self::get_course_internal(&env, &course_id).is_none() {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotFound);
        }
        if Self::is_student_blocked_internal(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let key = DataKey::RefundRequest(student.clone(), course_id.clone());
        let mut request = env
            .storage()
            .persistent()
            .get::<DataKey, RefundRequest>(&key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::RefundRequestNotFound));

        if request.status != RefundStatus::Pending {
            soroban_sdk::panic_with_error!(&env, Error::RefundRequestNotPending);
        }

        if env.ledger().sequence() < request.deadline_ledger {
            soroban_sdk::panic_with_error!(&env, Error::RefundDeadlineNotElapsed);
        }

        Self::apply_refund_approval(&env, &key, &mut request, None);

        env.events().publish(
            (Symbol::new(&env, "refund_claimed"), course_id.clone()),
            (student, course_id),
        );
    }

    /// Refund the requested amount back to the student (the full payment
    /// when `refund_amount` is `None`), archive the enrollment to history,
    /// decrement the active-enrollment counters, and mark the request
    /// `Approved`. Shared by the admin `process_refund` path and the
    /// student `claim_refund` self-approval path so both pay and account for
    /// the refund exactly once from the pre-funded refund reserve.
    fn apply_refund_approval(
        env: &Env,
        key: &DataKey,
        request: &mut RefundRequest,
        refund_amount: Option<i128>,
    ) -> RefundBreakdown {
        let mut course = Self::get_course_internal(env, &request.course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let enrollment_key =
            DataKey::Enrollment(request.student.clone(), request.course_id.clone());
        let mut enrollment = env
            .storage()
            .persistent()
            .get::<DataKey, Enrollment>(&enrollment_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentNotFound));

        // Re-check: if the enrollment was marked completed after the refund
        // request was filed (e.g. admin called mark_completed while the request
        // was pending), reject the refund. The student received the course value
        // so a refund would be unwarranted. (#316)
        if enrollment.completed {
            soroban_sdk::panic_with_error!(env, Error::EnrollmentStateError);
        }

        // Use the split actually applied at enroll()/re_enroll() time
        // (persisted on the enrollment record) rather than recomputing
        // it from course.platform_fee_percent, which is never consulted
        // at enrollment and may have since diverged from the FeeConfig
        // (and any risk surcharge) that deduct_fee() actually applied.
        let platform_amount = enrollment.platform_amount;
        // `None` refunds the full payment; `Some` refunds that many stroops
        // and splits them between the platform and instructor proportionally.
        let actual_refund_amount = match refund_amount {
            Some(amount) => {
                if amount < 0 || amount > enrollment.amount_paid {
                    soroban_sdk::panic_with_error!(&env, Error::RefundAmountExceedsPaid);
                }
                amount
            }
            None => enrollment.amount_paid,
        };
        if course.total_checkpoints > 0 && enrollment.checkpoints_completed > 0 {
            let remaining_checkpoints = course
                .total_checkpoints
                .saturating_sub(enrollment.checkpoints_completed);
            let max_refundable = enrollment
                .amount_paid
                .checked_mul(remaining_checkpoints as i128)
                .map(|v| v / (course.total_checkpoints as i128))
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
            if actual_refund_amount > max_refundable {
                soroban_sdk::panic_with_error!(env, Error::RefundAmountExceedsPaid);
            }
        }
        let platform_refund = if enrollment.amount_paid == 0 {
            0
        } else {
            actual_refund_amount
                .checked_mul(platform_amount)
                .map(|v| v / enrollment.amount_paid)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow))
        };
        let instructor_refund = actual_refund_amount
            .checked_sub(platform_refund)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));

        let payment_token = enrollment.payment_token.clone();
        let refund_recipient =
            Self::enrollment_payer(env, &request.student, &request.course_id);
        let token_client = token::Client::new(env, &payment_token);
        if platform_refund > 0 {
            Self::pay_platform_refund(env, &payment_token, &refund_recipient, platform_refund);
        }
        // The request is now resolved, so release the platform-fee commitment
        // recorded for it in `request_refund`.
        Self::release_refund_reserve(env, &payment_token, platform_amount);

        // Refund instructor share from contract-held earnings, again using the
        // proportional partial split when a refund amount is requested.
        if instructor_refund > 0 {
            Self::debit_instructor_shares(env, &course, &payment_token, instructor_refund);
            token_client.transfer(
                &env.current_contract_address(),
                &refund_recipient,
                &instructor_refund,
            );
        }

        // Archive the refunded enrollment to EnrollmentHistory before
        // removing the active record, so the refund is auditable on-chain.
        let enrollment_was_paid = enrollment.amount_paid > 0;
        enrollment.is_refunded = true;
        let history_key =
            DataKey::EnrollmentHistory(request.student.clone(), request.course_id.clone());
        let mut history: Vec<Enrollment> = env
            .storage()
            .persistent()
            .get(&history_key)
            .unwrap_or_else(|| Vec::new(env));
        history.push_back(enrollment.clone());
        Self::persist(env, &history_key, &history);
        env.storage().persistent().remove(&enrollment_key);
        Self::clear_enrollment_payer(env, &request.student, &request.course_id);
        env.storage().persistent().remove(&DataKey3::InstallmentState(
            request.student.clone(),
            request.course_id.clone(),
        ));

        let mut stats = Self::read_course_stats(env, &request.course_id, &course);
        if stats.active_enrollments > 0 {
            stats.active_enrollments -= 1;
        }
        if stats.total_enrollments > 0 {
            stats.total_enrollments -= 1;
        }
        stats.total_earned = stats
            .total_earned
            .checked_sub(actual_refund_amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::CounterUnderflow));
        stats.total_refunds = stats
            .total_refunds
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        stats.total_refunded = stats
            .total_refunded
            .checked_add(actual_refund_amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        stats.net_revenue = stats.total_earned;
        Self::record_course_revenue(
            env,
            &mut stats,
            &payment_token,
            0,
            actual_refund_amount,
        );
        Self::write_course_stats(env, &request.course_id, &stats);
        course.active_enrollments = stats.active_enrollments;
        course.total_enrollments = stats.total_enrollments;
        course.total_earned = stats.total_earned;
        course.refund_count = course
            .refund_count
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        course.total_refunded = course
            .total_refunded
            .checked_add(actual_refund_amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(env, &request.course_id, &course);

        if enrollment_was_paid {
            Self::adjust_total_active_enrollments(env, false);
        }

        Self::update_instructor_stats(env, &course.instructor, |s| {
            s.total_students = s.total_students.saturating_sub(1);
        });
        Self::increment_reputation_refund(env, &course.instructor);

        request.status = RefundStatus::Approved;
        request.refund_amount = Some(actual_refund_amount);
        Self::persist(env, key, &*request);

        Self::emit_refund_issued(
            env,
            &request.course_id,
            &request.student,
            actual_refund_amount,
            platform_refund,
            instructor_refund,
        );

        RefundBreakdown {
            refund_amount: actual_refund_amount,
            platform_refund,
            instructor_refund,
        }
    }

    /// Top up the refund reserve for an approved `token`.
    ///
    /// Rejects unapproved tokens before any token contract call.
    ///
    /// Platform fees are forwarded to the treasury at enrollment, so refunding
    /// the platform-fee share needs funds the contract itself holds. The
    /// `funder` (normally the treasury) signs this transfer once, up front;
    /// `process_refund()` and `archive_course()` then pay from the reserve
    /// and need no treasury authorisation.
    pub fn fund_refund_reserve(env: Env, funder: Address, token: Address, amount: i128) {
        Self::require_not_paused(&env);
        funder.require_auth();
        if amount <= 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidRefundReserve);
        }

        if !Self::is_token_approved(env.clone(), token.clone()) {
            soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved);
        }

        let token_client = token::Client::new(&env, &token);
        token_client.transfer(&funder, &env.current_contract_address(), &amount);

        let key = DataKey2::RefundReserve(token.clone());
        let balance: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        let new_balance = balance
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(&env, &key, &new_balance);

        env.events().publish(
            (Symbol::new(&env, "refund_reserve_funded"), token),
            (funder, amount, new_balance),
        );
    }

    /// Get the contract-held refund reserve available for `token`.
    /// Return the total token amount currently reserved for pending refunds
    /// for `token`.
    ///
    /// - **Arguments:** `token` — address of the payment token
    /// - **Auth:** Anyone (read-only query; no authorization required)
    /// - **Errors:** None (returns `0` if unset)
    /// - **Events:** None
    pub fn get_refund_reserve(env: Env, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey2::RefundReserve(token))
            .unwrap_or(0)
    }

    /// Get the platform-fee refunds currently committed to pending refund
    /// requests for `token`.
    pub fn get_committed_refund_reserve(env: Env, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey2::CommittedRefundReserve(token))
            .unwrap_or(0)
    }

    /// Configure the strict completion-rate threshold and the fraction of fees
    /// rebated, both in basis points. Zero rebate disables the incentive.
    pub fn set_completion_rebate(env: Env, admin: Address, threshold_bps: u32, rebate_bps: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_completion_rebate");
        if threshold_bps > 10_000 || rebate_bps > 10_000 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidFeeConfig);
        }
        env.storage().instance().set(
            &DataKey3::CompletionRebateConfig,
            &(threshold_bps, rebate_bps),
        );
        env.events().publish(
            (Symbol::new(&env, "completion_rebate_config"),),
            (admin, threshold_bps, rebate_bps),
        );
    }

    pub fn get_completion_rebate(env: Env) -> (u32, u32) {
        env.storage()
            .instance()
            .get(&DataKey3::CompletionRebateConfig)
            .unwrap_or((10_000, 0))
    }

    fn accrue_platform_fee(
        env: &Env,
        course_id: &String,
        course: &Course,
        token: &Address,
        amount: i128,
    ) {
        let key = DataKey2::PlatformFeesAccumulated(token.clone());
        let total: i128 = env.storage().instance().get(&key).unwrap_or(0);
        let total = total
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        let contributions_key =
            DataKey3::InstructorFeeContributions(token.clone(), course.instructor.clone());
        let prior: i128 = env
            .storage()
            .persistent()
            .get(&contributions_key)
            .unwrap_or(0);
        if prior == 0 {
            let queue_key = DataKey3::InstructorFeeQueueBounds(token.clone());
            let (head, tail): (u64, u64) =
                env.storage().instance().get(&queue_key).unwrap_or((0, 0));
            let next = tail
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
            Self::persist(
                env,
                &DataKey3::InstructorFeeQueue(token.clone(), tail),
                &course.instructor,
            );
            env.storage().instance().set(&queue_key, &(head, next));
        }
        let instructor_total = prior
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        Self::persist(env, &contributions_key, &instructor_total);
        let attributed_key = DataKey3::AttributedPlatformFees(token.clone());
        let attributed: i128 = env.storage().instance().get(&attributed_key).unwrap_or(0);
        let attributed = attributed
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        env.storage().instance().set(&attributed_key, &attributed);
        env.storage().instance().set(&key, &total);
        Self::increment_platform_fees_collected(env, token, amount);
        env.events().publish(
            (Symbol::new(env, "platform_fee_accrued"), course_id.clone()),
            (token.clone(), amount, total, env.ledger().sequence()),
        );
    }

    /// Return outstanding platform fees for `token`, including fees awaiting
    /// subsequent calls after a partial sweep.
    pub fn get_platform_fees_accumulated(env: Env, token: Address) -> i128 {
        env.storage()
            .instance()
            .get(&DataKey2::PlatformFeesAccumulated(token))
            .unwrap_or(0)
    }

    /// Pay completion rebates from attributed platform fees, then transfer the
    /// remaining fees in the batch to treasury. Processes at most 32 instructors;
    /// call again while `get_platform_fees_accumulated` is nonzero.
    ///
    /// This is permissionless: anyone may call it, and the funds always go to
    /// configured recipients (never to `caller`). Callers pay the gas for the
    /// cross-contract transfer, which benefits the platform by reducing per-
    /// enrollment overhead.
    ///
    /// Panics if there are no fees to sweep (to avoid a no-op transfer).
    pub fn sweep_platform_fees(env: Env, caller: Address, token: Address) {
        Self::require_not_paused(&env);
        caller.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let acc_key = DataKey2::PlatformFeesAccumulated(token.clone());
        let amount: i128 = env.storage().instance().get(&acc_key).unwrap_or(0);
        if amount == 0 {
            soroban_sdk::panic_with_error!(&env, Error::NoPlatformFeesToSweep);
        }

        let token_client = token::Client::new(&env, &token);
        // Never substitute instructor earnings, refund reserves or arbitration
        // liabilities for fees if funds were withdrawn through another path.
        let available = token_client
            .balance(&env.current_contract_address())
            .saturating_sub(Self::get_total_liabilities_internal(&env, &token));
        if available < amount {
            soroban_sdk::panic_with_error!(&env, Error::InvalidWithdrawal);
        }
        let queue_key = DataKey3::InstructorFeeQueueBounds(token.clone());
        let (mut head, tail): (u64, u64) =
            env.storage().instance().get(&queue_key).unwrap_or((0, 0));
        let attributed_key = DataKey3::AttributedPlatformFees(token.clone());
        let attributed: i128 = env.storage().instance().get(&attributed_key).unwrap_or(0);
        // Legacy fees with no attribution belong entirely to treasury.
        let mut treasury_amount = amount
            .checked_sub(attributed)
            .filter(|v| *v >= 0)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        let mut consumed = 0i128;
        let mut payouts: Map<Address, (i128, i128, u32, u32)> = Map::new(&env);
        let (threshold_bps, rebate_bps) = Self::get_completion_rebate(env.clone());
        // Bound both storage reads and token transfers per transaction. Further
        // calls resume at the persisted queue head without forfeiting any fees.
        for _ in 0..32 {
            if head == tail {
                break;
            }
            let entry_key = DataKey3::InstructorFeeQueue(token.clone(), head);
            let instructor: Address = env.storage().persistent().get(&entry_key).unwrap();
            let contribution_key =
                DataKey3::InstructorFeeContributions(token.clone(), instructor.clone());
            let fees: i128 = env.storage().persistent().get(&contribution_key).unwrap();
            let stats = Self::get_instructor_stats(env.clone(), instructor.clone());
            let rebate = completion_rebate::rebate_amount(
                fees,
                stats.total_students,
                stats.total_completions,
                threshold_bps,
                rebate_bps,
            );
            consumed = consumed
                .checked_add(fees)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
            treasury_amount = treasury_amount
                .checked_add(fees - rebate)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
            payouts.set(
                instructor,
                (fees, rebate, stats.total_students, stats.total_completions),
            );
            env.storage().persistent().remove(&entry_key);
            env.storage().persistent().remove(&contribution_key);
            head += 1;
        }
        let remaining = attributed
            .checked_sub(consumed)
            .filter(|v| *v >= 0)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        env.storage().instance().set(&attributed_key, &remaining);
        env.storage().instance().set(&acc_key, &remaining);
        if head == tail {
            env.storage().instance().remove(&queue_key);
        } else {
            env.storage().instance().set(&queue_key, &(head, tail));
        }
        // All accounting is committed before outbound transfers; a transfer
        // failure rolls the entire invocation back, including queue progress.
        for (instructor, (fees, rebate, students, completions)) in payouts.iter() {
            if rebate > 0 {
                token_client.transfer(&env.current_contract_address(), &instructor, &rebate);
                Self::decrement_platform_fees_collected(&env, &token, rebate);
                env.events().publish(
                    (Symbol::new(&env, "completion_fee_rebate"), instructor),
                    (token.clone(), fees, rebate, students, completions),
                );
            }
        }
        let treasury = Self::read_treasury(&env);
        let recipients = Self::get_treasury_split(env.clone());
        let mut paid = 0i128;
        for i in 0..recipients.len() {
            let recipient = recipients.get(i).unwrap();
            let payout = if i + 1 == recipients.len() {
                treasury_amount - paid
            } else {
                Self::treasury_share_amount(treasury_amount, recipient.share_bps)
            };
            if payout > 0 {
                token_client.transfer(&env.current_contract_address(), &recipient.address, &payout);
            }
            paid += payout;
            env.events().publish(
                (Symbol::new(&env, "treasury_share_paid"), token.clone()),
                (recipient.address, payout),
            );
        }
        env.events().publish(
            (Symbol::new(&env, "platform_fees_swept"), token.clone()),
            (treasury, token, treasury_amount, env.ledger().sequence()),
        );
    }

    /// Pay the platform-fee share of a refund to `student` out of the
    /// contract-held refund reserve for `token`.
    fn pay_platform_refund(env: &Env, token: &Address, student: &Address, amount: i128) {
        let key = DataKey2::RefundReserve(token.clone());
        let balance: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        if balance < amount {
            soroban_sdk::panic_with_error!(&env, Error::InsufficientRefundReserve);
        }
        Self::persist(env, &key, &(balance - amount));
        token::Client::new(env, token).transfer(&env.current_contract_address(), student, &amount);
        Self::decrement_platform_fees_collected(env, token, amount);
    }

    /// Add `amount` of platform-fee refunds to the committed reserve for
    /// `token`. Called when a refund request is filed so outstanding requests
    /// are accounted for as liabilities.
    fn commit_refund_reserve(env: &Env, token: &Address, amount: i128) {
        if amount <= 0 {
            return;
        }
        let key = DataKey2::CommittedRefundReserve(token.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        let updated = current
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        Self::persist(env, &key, &updated);

        if current == 0 {
            let tokens_key = DataKey2::PlatformFeeTokens;
            let mut tokens: Vec<Address> = env
                .storage()
                .persistent()
                .get(&tokens_key)
                .unwrap_or_else(|| Vec::new(env));
            if !tokens.contains(token) {
                tokens.push_back(token.clone());
                Self::persist(env, &tokens_key, &tokens);
            }
        }
    }

    /// Release up to `amount` of previously committed refund reserve for
    /// `token`. Called once a refund request is resolved, cancelled or
    /// rejected so the commitment no longer blocks withdrawals.
    fn release_refund_reserve(env: &Env, token: &Address, amount: i128) {
        if amount <= 0 {
            return;
        }
        let key = DataKey2::CommittedRefundReserve(token.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        let updated = current.saturating_sub(amount);
        if updated == 0 {
            env.storage().persistent().remove(&key);
        } else {
            Self::persist(env, &key, &updated);
        }
    }




    /// Get a refund request record by student and course ID
    /// Return the refund request record for `(student, course_id)`, if any.
    ///
    /// - **Arguments:** `student` — student address; `course_id` — course identifier
    /// - **Auth:** Anyone (read-only query; no authorization required)
    /// - **Errors:** None (returns `None` if no request exists)
    /// - **Events:** None
    pub fn get_refund_request(
        env: Env,
        student: Address,
        course_id: String,
    ) -> Option<RefundRequest> {
        env.storage()
            .persistent()
            .get(&DataKey::RefundRequest(student, course_id))
    }

    /// Get the number of courses an instructor has registered.
    ///
    /// - **Arguments:** `instructor` — instructor address
    /// - **Auth:** Anyone (read-only query; no authorization required)
    /// - **Errors:** None (returns `0` if none registered)
    /// - **Events:** None
    pub fn get_instructor_course_count(env: Env, instructor: Address) -> u32 {
        Self::read_instructor_course_count(&env, &instructor)
    }

    /// Get a page of course IDs an instructor has registered.
    ///
    /// The index is append-only: pausing, unpausing, or archiving a course
    /// changes only its `Course.status` and never removes it from the index,
    /// so it always reflects every course the instructor has ever registered.
    ///
    /// - `offset` — zero-based index of the first course to return
    /// - `limit`  — page size, clamped to `MAX_PAGE_SIZE`
    ///
    /// Returns an empty page when `offset` is past the instructor's last course.
    pub fn get_courses_by_instructor(
        env: Env,
        instructor: Address,
        offset: u32,
        limit: u32,
    ) -> Vec<String> {
        let count_key = DataKey2::InstructorCourseCountPersistent(instructor.clone());
        Self::extend_persistent_ttl_if_exists(&env, &count_key);
        let total = Self::instructor_course_index_count(&env, &instructor);

        let limit = limit.min(Self::MAX_PAGE_SIZE);
        let start = offset.min(total);
        let end = start.saturating_add(limit).min(total);

        let mut page = Vec::new(&env);
        for i in start..end {
            let index_key = DataKey2::InstructorCourseIndex(instructor.clone(), i);
            Self::extend_persistent_ttl_if_exists(&env, &index_key);
            if let Some(course_id) = env
                .storage()
                .persistent()
                .get::<DataKey2, String>(&index_key)
            {
                page.push_back(course_id);
            }
        }
        page
    }

    /// Get an instructor's on-chain reputation stats — total students
    /// enrolled, total completions, and total certificates issued across
    /// all of their courses. Gives students an on-chain signal of an
    /// instructor's track record. A completion rate can be derived off
    /// this as `total_completions / total_students`.
    ///
    /// Returns zeroed stats if the instructor has no recorded activity yet.
    pub fn get_instructor_stats(env: Env, instructor: Address) -> InstructorStatsView {
        let stats: InstructorStats = env
            .storage()
            .persistent()
            .get(&DataKey::InstructorStats(instructor.clone()))
            .unwrap_or(InstructorStats {
                total_students: 0,
                total_completions: 0,
                total_certificates: 0,
            });
        InstructorStatsView {
            total_students: stats.total_students,
            total_completions: stats.total_completions,
            total_certificates: stats.total_certificates,
            verification_level: Self::instructor_verification_level(&env, &instructor),
        }
    }

    /// Primary admin grants/updates a badge. Level zero revokes it.
    /// Levels are admin-defined labels; they do not grant contract permissions.
    pub fn verify_instructor(env: Env, instructor: Address, level: u32) {
        let admin = Self::get_admin(env.clone());
        admin.require_auth();
        Self::require_admin(&env, &admin, "verify_instructor");
        let previous_level = Self::instructor_verification_level(&env, &instructor);
        let key = InstructorVerificationKey::InstructorVerificationLevel(instructor.clone());
        if level == 0 {
            env.storage().persistent().remove(&key);
        } else {
            Self::persist(&env, &key, &level);
        }
        env.events().publish(
            (Symbol::new(&env, "instructor_verified"), instructor),
            (previous_level, level),
        );
    }

    /// Compute an instructor's reputation score from stored stats.
    ///
    /// This getter is read-only: it does not write storage, extend TTLs, or
    /// require authorization. Instructors with no completions, refunds, lost
    /// disputes, or ratings return a zeroed [`InstructorReputation`] with
    /// `score = 0`. The score never panics and never divides by zero.
    ///
    /// The exact formula is documented on
    /// [`compute_instructor_reputation_score`].
    pub fn get_instructor_reputation(env: Env, instructor: Address) -> InstructorReputation {
        let stats = Self::read_instructor_reputation_stats(&env, &instructor);
        InstructorReputation {
            score: compute_instructor_reputation_score(&stats),
            completions: stats.completions,
            refunds: stats.refunds,
            disputes_lost: stats.disputes_lost,
            rating_sum: stats.rating_sum,
            rating_count: stats.rating_count,
        }
    }

    fn instructor_verification_level(env: &Env, instructor: &Address) -> u32 {
        env.storage()
            .persistent()
            .get(&InstructorVerificationKey::InstructorVerificationLevel(instructor.clone()))
            .unwrap_or(0)
    }

    /// Get a page from the global list of instructors who have registered courses.
    /// This list is permissionlessly readable.
    ///
    /// - `offset` — zero-based index of the first instructor to return
    /// - `limit` — requested page size, clamped to `MAX_PAGE_SIZE`
    ///
    /// Returns an empty page if `offset` is past the final instructor.
    pub fn get_all_instructors(env: Env, offset: u32, limit: u32) -> Vec<Address> {
        let total = Self::instructor_registry_count(&env);
        let start = offset.min(total);
        let end = start
            .saturating_add(limit.min(Self::MAX_PAGE_SIZE))
            .min(total);
        let mut page = Vec::new(&env);
        for index in start..end {
            let key = DataKey3::InstructorRegistryIndex(index);
            Self::extend_persistent_ttl_if_exists(&env, &key);
            if let Some(instructor) = env.storage().persistent().get::<DataKey3, Address>(&key) {
                page.push_back(instructor);
            }
        }
        page
    }

    /// Get the total number of registered instructors.
    ///
    /// Permissionless, matching `get_all_instructors` and the other read-only
    /// registry getters.
    pub fn get_instructor_count(env: Env) -> u32 {
        Self::instructor_registry_count(&env)
    }

    // ----------------------------------------------------------
    // CONTRACT UPGRADE
    // ----------------------------------------------------------
    //
    // Upgrades are two-step and time-locked:
    //   1. `propose_upgrade`  — both admins sign, recording the new Wasm
    //      hash and an `effective_ledger` at least `UpgradeTimelock`
    //      ledgers in the future.
    //   2. `upgrade_contract` — both admins sign again, after
    //      `effective_ledger` has passed, to actually swap the code.
    // This gives observers a mandatory window to review a pending upgrade
    // (and, if compromised, react) before it can take effect. A pending
    // upgrade can be withdrawn at any time via `cancel_upgrade`.
    //
    // Enrollment, certificate, and all other contract storage is untouched
    // by an upgrade — only the executable Wasm code is replaced, so
    // existing data survives across versions.

    /// Propose a contract code upgrade. Requires both admin signatures.
    ///
    /// `new_wasm_hash` must reference Wasm already uploaded on-chain via
    /// `env.deployer().upload_contract_wasm()`. The upgrade cannot be
    /// executed via `upgrade_contract` until `UpgradeTimelock` ledgers have
    /// elapsed, giving the community a governance review window.
    ///
    /// Proposing again while an upgrade is already pending replaces it
    /// (and resets the time-lock) rather than stacking proposals.
    pub fn propose_upgrade(env: Env, admin1: Address, admin2: Address, new_wasm_hash: BytesN<32>) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let timelock = Self::get_upgrade_timelock(env.clone());
        if !(Self::MIN_UPGRADE_TIMELOCK_LEDGERS..=Self::MAX_UPGRADE_TIMELOCK_LEDGERS)
            .contains(&timelock)
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }
        let proposed_at_ledger = env.ledger().sequence();
        let effective_ledger = proposed_at_ledger
            .checked_add(timelock)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

        let pending = PendingUpgrade {
            new_wasm_hash: new_wasm_hash.clone(),
            proposed_at_ledger,
            effective_ledger,
        };
        env.storage()
            .instance()
            .set(&DataKey::PendingUpgrade, &pending);

        env.events().publish(
            (Symbol::new(&env, "upgrade_proposed"), new_wasm_hash.clone()),
            (
                new_wasm_hash,
                admin1,
                admin2,
                proposed_at_ledger,
                effective_ledger,
            ),
        );
    }

    /// Cancel the pending contract upgrade proposal.
    ///
    /// # Arguments
    /// - `admin1` — one of the two distinct registered admins; must authorize this call.
    /// - `admin2` — the other registered admin; must authorize this call.
    ///
    /// # Authorization
    /// Requires signatures from both registered admins and an unexpired admin role.
    ///
    /// # Errors
    /// - `Unauthorized` (2) if the addresses are identical or are not the two admins.
    /// - `AdminExpired` (3) if the admin role has expired.
    /// - `UpgradeError` (49) if no upgrade proposal is pending.
    ///
    /// # Events
    /// Emits `upgrade_cancelled` with the proposed Wasm hash, both admins, and ledger.
    pub fn cancel_upgrade(env: Env, admin1: Address, admin2: Address) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);

        let pending: PendingUpgrade = env
            .storage()
            .instance()
            .get(&DataKey::PendingUpgrade)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::UpgradeError));

        env.storage().instance().remove(&DataKey::PendingUpgrade);

        env.events().publish(
            (
                Symbol::new(&env, "upgrade_cancelled"),
                pending.new_wasm_hash.clone(),
            ),
            (
                pending.new_wasm_hash,
                admin1,
                admin2,
                env.ledger().sequence(),
            ),
        );
    }

    /// Execute a pending upgrade once its time-lock has elapsed. Requires
    /// both admin signatures. Replaces this contract's executable Wasm —
    /// all persistent and instance storage (enrollments, certificates,
    /// courses, admin config, etc.) is preserved across the upgrade.
    pub fn upgrade_contract(env: Env, admin1: Address, admin2: Address) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);

        let pending: PendingUpgrade = env
            .storage()
            .instance()
            .get(&DataKey::PendingUpgrade)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::UpgradeError));

        if env.ledger().sequence() < pending.effective_ledger {
            soroban_sdk::panic_with_error!(&env, Error::UpgradeError);
        }

        env.storage().instance().remove(&DataKey::PendingUpgrade);

        env.events().publish(
            (
                Symbol::new(&env, "upgrade_executed"),
                pending.new_wasm_hash.clone(),
            ),
            (
                pending.new_wasm_hash.clone(),
                admin1,
                admin2,
                env.ledger().sequence(),
            ),
        );

        env.deployer()
            .update_current_contract_wasm(pending.new_wasm_hash);
    }

    /// Configure the upgrade governance time-lock, bounded to 17,280–1,000,000 ledgers.
    /// Requires both admin signatures. Does not affect an already-pending
    /// upgrade's `effective_ledger` — propose a new upgrade to apply a
    /// changed time-lock.
    ///
    /// Unit: ledgers (17,280–1,000,000 ≈ 1–58 days at 5s/ledger).
    pub fn set_upgrade_timelock(env: Env, admin1: Address, admin2: Address, ledgers: u32) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);

        if !(Self::MIN_UPGRADE_TIMELOCK_LEDGERS..=Self::MAX_UPGRADE_TIMELOCK_LEDGERS)
            .contains(&ledgers)
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAdminConfig);
        }

        env.storage()
            .instance()
            .set(&DataKey::UpgradeTimelock, &ledgers);

        env.events().publish(
            (
                Symbol::new(&env, "upgrade_timelock_updated"),
                admin1.clone(),
            ),
            (admin1, admin2, ledgers),
        );
    }

    /// Get the currently configured upgrade time-lock, in ledger sequences.
    /// Return the timelock delay (in ledger sequences) required before a
    /// scheduled contract upgrade can be executed.
    ///
    /// - **Arguments:** none
    /// - **Auth:** Anyone (read-only query; no authorization required)
    /// - **Errors:** None (returns `DEFAULT_UPGRADE_TIMELOCK_LEDGERS` if unset)
    /// - **Events:** None
    pub fn get_upgrade_timelock(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::UpgradeTimelock)
            .unwrap_or(Self::DEFAULT_UPGRADE_TIMELOCK_LEDGERS)
    }

    /// Get the currently pending upgrade proposal, if any.
    pub fn get_pending_upgrade(env: Env) -> Option<PendingUpgrade> {
        env.storage().instance().get(&DataKey::PendingUpgrade)
    }

    // =========================================================================
    // Generic timelocked admin action queue (#979)
    // =========================================================================

    /// Queue a sensitive admin action behind the shared admin-action timelock.
    /// Returns the new action ID (monotonically increasing from 1).
    pub fn queue_admin_action(env: Env, admin: Address, action: AdminAction) -> u64 {
        admin.require_auth();
        Self::require_either_admin(&env, &admin);

        Self::validate_admin_action(&env, &action);

        let next_id: u64 = env
            .storage()
            .persistent()
            .get::<DataKey4, u64>(&DataKey4::AdminActionCount)
            .unwrap_or(0)
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

        let now = env.ledger().sequence();
        let timelock = Self::get_admin_action_timelock(env.clone());
        let effective_ledger = now
            .saturating_add(timelock);

        let queued = QueuedAdminAction {
            id: next_id,
            action: action.clone(),
            proposed_by: admin.clone(),
            proposed_at_ledger: now,
            effective_ledger,
        };
        Self::persist(&env, &DataKey4::AdminAction(next_id), &queued);
        Self::persist(&env, &DataKey4::AdminActionCount, &next_id);

        let ids_key = DataKey4::AdminActionIds;
        let mut ids: Vec<u64> = env
            .storage()
            .persistent()
            .get(&ids_key)
            .unwrap_or_else(|| Vec::new(&env));
        ids.push_back(next_id);
        Self::persist(&env, &ids_key, &ids);

        env.events().publish(
            (
                Symbol::new(&env, "admin_action_queued"),
                next_id,
            ),
            (next_id, action, admin, now, effective_ledger),
        );

        next_id
    }

    /// Alias for [`queue_admin_action`].
    pub fn propose_admin_action(env: Env, admin: Address, action: AdminAction) -> u64 {
        Self::queue_admin_action(env, admin, action)
    }

    /// Alias for [`queue_admin_action`].
    pub fn schedule_admin_action(env: Env, admin: Address, action: AdminAction) -> u64 {
        Self::queue_admin_action(env, admin, action)
    }

    /// Alias for [`queue_admin_action`].
    pub fn queue_action(env: Env, admin: Address, action: AdminAction) -> u64 {
        Self::queue_admin_action(env, admin, action)
    }

    /// Convenience wrapper queueing a default platform fee update (percent).
    pub fn queue_fee_change(env: Env, admin: Address, new_fee_pct: u32) -> u64 {
        Self::queue_admin_action(
            env,
            admin,
            AdminAction {
                kind: AdminActionKind::DefaultFee,
                value: new_fee_pct as i128,
                address: None,
            },
        )
    }

    /// Convenience wrapper queueing a treasury address update.
    pub fn queue_treasury_change(env: Env, admin: Address, new_treasury: Address) -> u64 {
        Self::queue_admin_action(
            env,
            admin,
            AdminAction {
                kind: AdminActionKind::Treasury,
                value: 0,
                address: Some(new_treasury),
            },
        )
    }

    /// Convenience wrapper queueing a total per-instructor course limit update.
    pub fn queue_max_courses_limit(env: Env, admin: Address, new_max: u32) -> u64 {
        Self::queue_admin_action(
            env,
            admin,
            AdminAction {
                kind: AdminActionKind::MaxCoursesLimit,
                value: new_max as i128,
                address: None,
            },
        )
    }

    /// Convenience wrapper queueing a pending-course limit update.
    pub fn queue_max_pending_limit(env: Env, admin: Address, new_max: u32) -> u64 {
        Self::queue_admin_action(
            env,
            admin,
            AdminAction {
                kind: AdminActionKind::MaxPendingLimit,
                value: new_max as i128,
                address: None,
            },
        )
    }

    /// Convenience wrapper queueing a default minimum completion duration.
    pub fn queue_min_completion_ledgers(env: Env, admin: Address, ledgers: u32) -> u64 {
        Self::queue_admin_action(
            env,
            admin,
            AdminAction {
                kind: AdminActionKind::MinCompletionLedgers,
                value: ledgers as i128,
                address: None,
            },
        )
    }

    /// Convenience wrapper queueing a refund window update.
    pub fn queue_refund_window(env: Env, admin: Address, window: u32) -> u64 {
        Self::queue_admin_action(
            env,
            admin,
            AdminAction {
                kind: AdminActionKind::RefundWindow,
                value: window as i128,
                address: None,
            },
        )
    }

    /// Execute a queued admin action once its timelock has elapsed.
    pub fn execute_admin_action(env: Env, admin: Address, action_id: u64) {
        admin.require_auth();
        Self::require_either_admin(&env, &admin);

        let key = DataKey4::AdminAction(action_id);
        let queued: QueuedAdminAction = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));

        let now = env.ledger().sequence();
        if now < queued.effective_ledger {
            soroban_sdk::panic_with_error!(&env, Error::GovernanceWindowNotElapsed);
        }

        Self::validate_admin_action(&env, &queued.action);
        Self::apply_admin_action(&env, &queued.action, &admin);

        env.storage().persistent().remove(&key);
        Self::remove_admin_action_id(&env, action_id);

        env.events().publish(
            (
                Symbol::new(&env, "admin_action_executed"),
                action_id,
            ),
            (action_id, queued.action, admin, now),
        );
    }

    /// Alias for [`execute_admin_action`].
    pub fn execute_queued_action(env: Env, admin: Address, action_id: u64) {
        Self::execute_admin_action(env, admin, action_id)
    }

    /// Alias for [`execute_admin_action`].
    pub fn execute_action(env: Env, admin: Address, action_id: u64) {
        Self::execute_admin_action(env, admin, action_id)
    }

    /// Cancel a queued admin action. Either registered admin may cancel.
    pub fn cancel_admin_action(env: Env, admin: Address, action_id: u64) {
        admin.require_auth();
        Self::require_either_admin(&env, &admin);

        let key = DataKey4::AdminAction(action_id);
        let queued: QueuedAdminAction = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));

        env.storage().persistent().remove(&key);
        Self::remove_admin_action_id(&env, action_id);

        env.events().publish(
            (
                Symbol::new(&env, "admin_action_cancelled"),
                action_id,
            ),
            (action_id, queued.action, admin, env.ledger().sequence()),
        );
    }

    /// Alias for [`cancel_admin_action`].
    pub fn cancel_queued_action(env: Env, admin: Address, action_id: u64) {
        Self::cancel_admin_action(env, admin, action_id)
    }

    /// Alias for [`cancel_admin_action`].
    pub fn cancel_action(env: Env, admin: Address, action_id: u64) {
        Self::cancel_admin_action(env, admin, action_id)
    }

    /// Get a queued admin action by ID, or `None` if unknown/executed/cancelled.
    pub fn get_queued_admin_action(env: Env, action_id: u64) -> Option<QueuedAdminAction> {
        env.storage()
            .persistent()
            .get(&DataKey4::AdminAction(action_id))
    }

    /// Alias for [`get_queued_admin_action`].
    pub fn get_admin_action(env: Env, action_id: u64) -> Option<QueuedAdminAction> {
        Self::get_queued_admin_action(env, action_id)
    }

    /// Alias for [`get_queued_admin_action`].
    pub fn get_queued_action(env: Env, action_id: u64) -> Option<QueuedAdminAction> {
        Self::get_queued_admin_action(env, action_id)
    }

    /// List all currently queued (pending) admin actions in queue order.
    pub fn list_queued_admin_actions(env: Env) -> Vec<QueuedAdminAction> {
        let ids: Vec<u64> = env
            .storage()
            .persistent()
            .get(&DataKey4::AdminActionIds)
            .unwrap_or_else(|| Vec::new(&env));
        let mut result = Vec::new(&env);
        for id in ids.iter() {
            if let Some(action) = env
                .storage()
                .persistent()
                .get::<DataKey4, QueuedAdminAction>(&DataKey4::AdminAction(id))
            {
                result.push_back(action);
            }
        }
        result
    }

    /// Alias for [`list_queued_admin_actions`].
    pub fn list_admin_actions(env: Env) -> Vec<QueuedAdminAction> {
        Self::list_queued_admin_actions(env)
    }

    /// Alias for [`list_queued_admin_actions`].
    pub fn list_queued_actions(env: Env) -> Vec<QueuedAdminAction> {
        Self::list_queued_admin_actions(env)
    }

    /// Alias for [`list_queued_admin_actions`].
    pub fn get_pending_admin_actions(env: Env) -> Vec<QueuedAdminAction> {
        Self::list_queued_admin_actions(env)
    }

    /// Alias for [`list_queued_admin_actions`].
    pub fn list_pending_admin_actions(env: Env) -> Vec<QueuedAdminAction> {
        Self::list_queued_admin_actions(env)
    }

    /// Alias for [`list_queued_admin_actions`].
    pub fn get_queued_admin_actions(env: Env) -> Vec<QueuedAdminAction> {
        Self::list_queued_admin_actions(env)
    }

    /// Get the shared timelock delay for queued admin actions.
    pub fn get_admin_action_timelock(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey4::AdminActionTimelock)
            .unwrap_or_else(|| Self::get_upgrade_timelock(env))
    }

    /// Alias for [`get_admin_action_timelock`].
    pub fn get_action_timelock(env: Env) -> u32 {
        Self::get_admin_action_timelock(env)
    }

    /// Configure the shared timelock delay for queued admin actions.
    pub fn set_admin_action_timelock(env: Env, admin: Address, ledgers: u32) {
        admin.require_auth();
        Self::require_either_admin(&env, &admin);
        if ledgers > Self::MAX_UPGRADE_TIMELOCK_LEDGERS {
            soroban_sdk::panic_with_error!(&env, Error::InvalidFeeConfig);
        }
        env.storage()
            .instance()
            .set(&DataKey4::AdminActionTimelock, &ledgers);
        env.events().publish(
            (
                Symbol::new(&env, "admin_action_timelock_updated"),
                admin.clone(),
            ),
            (admin, ledgers),
        );
    }

    /// Alias for [`set_admin_action_timelock`].
    pub fn set_action_timelock(env: Env, admin: Address, ledgers: u32) {
        Self::set_admin_action_timelock(env, admin, ledgers)
    }

    /// Configure the shared admin-action timelock with both admins, matching
    /// the upgrade timelock authorisation convention.
    pub fn set_admin_action_delay(env: Env, admin1: Address, admin2: Address, ledgers: u32) {
        admin1.require_auth();
        admin2.require_auth();
        Self::require_multi_admin(&env, &admin1, &admin2);
        if ledgers > Self::MAX_UPGRADE_TIMELOCK_LEDGERS {
            soroban_sdk::panic_with_error!(&env, Error::InvalidFeeConfig);
        }
        env.storage()
            .instance()
            .set(&DataKey4::AdminActionTimelock, &ledgers);
        env.events().publish(
            (
                Symbol::new(&env, "admin_action_timelock_updated"),
                admin1.clone(),
            ),
            (admin1, ledgers),
        );
    }

    fn remove_admin_action_id(env: &Env, action_id: u64) {
        let ids_key = DataKey4::AdminActionIds;
        if let Some(ids) = env
            .storage()
            .persistent()
            .get::<DataKey4, Vec<u64>>(&ids_key)
        {
            let mut remaining = Vec::new(env);
            for id in ids.iter() {
                if id != action_id {
                    remaining.push_back(id);
                }
            }
            Self::persist(env, &ids_key, &remaining);
        }
    }

    fn validate_admin_action(env: &Env, action: &AdminAction) {
        match action.kind {
            AdminActionKind::DefaultFee => {
                if action.value < 0 || action.value > 100 {
                    soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
                }
                Self::validate_fee_bps_with_risk(
                    env,
                    (action.value as u32) * 100,
                    &Self::risk_fee_config(env),
                );
            }
            AdminActionKind::Treasury => {
                let Some(ref address) = action.address else {
                    soroban_sdk::panic_with_error!(env, Error::InvalidTreasury);
                };
                Self::validate_admin_treasury_address(env, address);
            }
            AdminActionKind::MaxPendingLimit | AdminActionKind::MaxCoursesLimit => {
                if action.value <= 0 || action.value > u32::MAX as i128 {
                    soroban_sdk::panic_with_error!(env, Error::InvalidMaxCoursesLimit);
                }
            }
            AdminActionKind::MinCompletionLedgers => {
                if action.value < 0 || action.value > Self::MAX_MIN_COMPLETION_LEDGERS as i128 {
                    soroban_sdk::panic_with_error!(env, Error::InvalidCourseInput);
                }
            }
            AdminActionKind::RefundWindow => {
                if action.value < 0 || action.value > Self::MAX_REFUND_WINDOW_LEDGERS as i128 {
                    soroban_sdk::panic_with_error!(env, Error::InvalidRefundWindow);
                }
            }
        }
    }

    fn validate_admin_treasury_address(env: &Env, address: &Address) {
        if *address == env.current_contract_address() {
            soroban_sdk::panic_with_error!(env, Error::InvalidTreasury);
        }
        if Self::is_admin(env, address) {
            soroban_sdk::panic_with_error!(env, Error::InvalidTreasury);
        }
        if let Some(secondary) = env
            .storage()
            .instance()
            .get::<DataKey, Address>(&DataKey::SecondaryAdmin)
        {
            if *address == secondary {
                soroban_sdk::panic_with_error!(env, Error::InvalidTreasury);
            }
        }
        let current = Self::read_treasury(env);
        if *address == current {
            soroban_sdk::panic_with_error!(env, Error::InvalidTreasury);
        }
    }

    fn apply_admin_action(env: &Env, action: &AdminAction, executor: &Address) {
        let now = env.ledger().sequence();
        match action.kind {
            AdminActionKind::DefaultFee => {
                let new_fee = action.value as u32;
                let old_fee: u32 = env
                    .storage()
                    .instance()
                    .get(&DataKey::DefaultFee)
                    .unwrap_or(0);
                env.storage()
                    .instance()
                    .set(&DataKey::DefaultFee, &new_fee);
                env.events().publish(
                    (Symbol::new(env, "default_fee_updated"), executor.clone()),
                    (executor.clone(), now, old_fee, new_fee),
                );
            }
            AdminActionKind::Treasury => {
                let new_treasury = action
                    .address
                    .clone()
                    .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::InvalidTreasury));
                let old_treasury = Self::read_treasury(env);
                env.storage()
                    .instance()
                    .remove(&DataKey::PendingTreasury);
                env.storage()
                    .instance()
                    .remove(&DataKey2::PendingTreasurySplit);
                env.storage()
                    .instance()
                    .set(&DataKey::Treasury, &new_treasury);
                env.events().publish(
                    (Symbol::new(env, "treasury_updated"), new_treasury.clone()),
                    (
                        old_treasury,
                        new_treasury,
                        executor.clone(),
                        executor.clone(),
                        now,
                        now,
                    ),
                );
            }
            AdminActionKind::MaxPendingLimit => {
                let new_max = action.value as u32;
                let old_max: u32 = env
                    .storage()
                    .instance()
                    .get(&DataKey2::MaxPendingCoursesPerInstructor)
                    .unwrap_or_else(|| Self::get_max_courses_limit(env.clone()));
                env.storage()
                    .instance()
                    .set(&DataKey2::MaxPendingCoursesPerInstructor, &new_max);
                env.events().publish(
                    (Symbol::new(env, "max_pending_limit_updated"), executor.clone()),
                    (executor.clone(), old_max, new_max, now),
                );
            }
            AdminActionKind::MaxCoursesLimit => {
                let new_max = action.value as u32;
                let old_max: u32 = env
                    .storage()
                    .instance()
                    .get(&DataKey::MaxCoursesPerInstructor)
                    .unwrap_or(50);
                env.storage()
                    .instance()
                    .set(&DataKey::MaxCoursesPerInstructor, &new_max);
                env.events().publish(
                    (Symbol::new(env, "max_courses_limit_updated"), executor.clone()),
                    (executor.clone(), old_max, new_max),
                );
            }
            AdminActionKind::MinCompletionLedgers => {
                let new_ledgers = action.value as u32;
                let old_ledgers: u32 = env
                    .storage()
                    .instance()
                    .get(&DataKey2::DefaultMinCompletionLedgers)
                    .unwrap_or(0);
                env.storage()
                    .instance()
                    .set(&DataKey2::DefaultMinCompletionLedgers, &new_ledgers);
                env.events().publish(
                    (Symbol::new(env, "min_completion_ledgers_updated"), executor.clone()),
                    (executor.clone(), old_ledgers, new_ledgers),
                );
            }
            AdminActionKind::RefundWindow => {
                let new_window = action.value as u32;
                let old_window: u32 = env
                    .storage()
                    .instance()
                    .get(&DataKey::RefundWindow)
                    .unwrap_or(Self::DEFAULT_REFUND_WINDOW_LEDGERS);
                env.storage()
                    .instance()
                    .set(&DataKey::RefundWindow, &new_window);
                env.events().publish(
                    (Symbol::new(env, "refund_window_updated"), executor.clone()),
                    (executor.clone(), old_window, new_window),
                );
            }
        }
    }

    // ----------------------------------------------------------
    // READ-ONLY QUERIES
    // ----------------------------------------------------------

    /// Get a course record by ID.
    /// Extends the course's persistent storage TTL on every read so that
    /// actively queried courses never expire silently due to read-only traffic.
    pub fn get_course(env: Env, course_id: String) -> Option<Course> {
        let key = DataKey::Course(course_id.clone());
        // Extend TTL whenever the entry exists, regardless of whether we return
        // Some or None — the has() check is cheap and the extend is a no-op when
        // the entry is absent.
        if env.storage().persistent().has(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
            let stats_key = DataKey2::CourseStats(course_id.clone());
            if env.storage().persistent().has(&stats_key) {
                env.storage().persistent().extend_ttl(
                    &stats_key,
                    Self::PERSISTENT_TTL_THRESHOLD,
                    Self::PERSISTENT_TTL_EXTEND_TO,
                );
            }
        }
        Self::get_course_internal(&env, &course_id)
    }

    /// Get the review note hash attached to the latest approval or rejection
    /// of a course, if one was provided.
    pub fn get_course_review_note_hash(env: Env, course_id: String) -> Option<BytesN<32>> {
        let key = DataKey2::CourseReviewNoteHash(course_id);
        if env.storage().persistent().has(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
        env.storage().persistent().get(&key)
    }

    /// Get enrollment, completion, refund, and per-token revenue statistics
    /// for one course in a single permissionless read.
    pub fn get_course_stats(env: Env, course_id: String) -> CourseStats {
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let key = DataKey2::CourseStats(course_id.clone());
        if env.storage().persistent().has(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
        Self::read_course_stats(&env, &course_id, &course)
    }

    /// Return all platform-wide dashboard counters in one read-only call.
    /// Course status totals, active enrollments, and live certificates are
    /// maintained incrementally; fee totals are net of platform-fee refunds.
    pub fn get_platform_stats(env: Env) -> PlatformStats {
        let fees_key = DataKey2::PlatformFeeTokens;
        let tokens: Vec<Address> = env
            .storage()
            .persistent()
            .get(&fees_key)
            .unwrap_or_else(|| Vec::new(&env));
        let mut fees_by_token = Vec::new(&env);
        for token in tokens.iter() {
            fees_by_token.push_back(PlatformFeeStats {
                total_fees: env
                    .storage()
                    .instance()
                    .get(&DataKey2::PlatformFeesCollected(token.clone()))
                    .unwrap_or(0),
                token,
            });
        }

        PlatformStats {
            pending_courses: Self::course_status_count(&env, CourseStatus::Pending),
            active_courses: Self::course_status_count(&env, CourseStatus::Active),
            paused_courses: Self::course_status_count(&env, CourseStatus::Paused),
            archived_courses: Self::course_status_count(&env, CourseStatus::Archived),
            rejected_courses: Self::course_status_count(&env, CourseStatus::Rejected),
            total_active_enrollments: Self::read_total_active_enrollments(&env),
            total_certificates: env
                .storage()
                .persistent()
                .get(&DataKey2::TotalCertificates)
                .unwrap_or(0),
            fees_by_token,
        }
    }

    /// Get the `CourseTerms` snapshot for a specific `(course_id, version)` (#371).
    /// Returns `None` if the course or requested version does not exist.
    pub fn get_course_terms(env: Env, course_id: String, version: u32) -> Option<CourseTerms> {
        Self::get_course_internal(&env, &course_id)?;
        let key = DataKey2::CourseTerms(course_id, version);
        if env.storage().persistent().has(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
        env.storage().persistent().get(&key)
    }

    /// Get an enrollment record for a student + course pair.
    ///
    /// This record is permissionlessly readable. The `caller` argument is
    /// retained for client compatibility and is ignored.
    ///
    /// Returns `Some(Enrollment)` if the record exists and has not expired.
    /// Returns `None` if:
    /// - The student has never enrolled in this course
    /// - The enrollment record has exceeded its TTL and been garbage collected
    ///
    /// To check only existence without retrieving data, use `is_enrolled()`.
    /// Configure the number of progress checkpoints required for a course (#971).
    pub fn set_course_checkpoints(
        env: Env,
        caller: Address,
        course_id: String,
        total_checkpoints: u32,
    ) {
        caller.require_auth();
        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if course.instructor != caller {
            Self::require_admin(&env, &caller, "set_course_checkpoints");
        }
        course.total_checkpoints = total_checkpoints;
        Self::persist(&env, &DataKey::Course(course_id), &course);
    }

    /// Record a monotonic student progress checkpoint (#971). Instructor only.
    pub fn record_checkpoint(
        env: Env,
        instructor: Address,
        student: Address,
        course_id: String,
        checkpoint_index: u32,
    ) {
        instructor.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if course.instructor != instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if course.total_checkpoints == 0 || checkpoint_index >= course.total_checkpoints {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCheckpoint);
        }
        let key = DataKey::Enrollment(student.clone(), course_id.clone());
        let mut enrollment: Enrollment = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentNotFound));
        if enrollment.is_refunded {
            soroban_sdk::panic_with_error!(&env, Error::RefundError);
        }
        if checkpoint_index != enrollment.checkpoints_completed {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCheckpoint);
        }
        enrollment.checkpoints_completed += 1;
        Self::persist(&env, &key, &enrollment);
        env.events().publish(
            (Symbol::new(&env, "checkpoint_recorded"), course_id),
            (student, checkpoint_index, enrollment.checkpoints_completed),
        );
    }

    pub fn get_enrollment(
        env: Env,
        caller: Address,
        student: Address,
        course_id: String,
    ) -> Option<Enrollment> {
        let _ = caller;

        env.storage()
            .persistent()
            .get(&DataKey::Enrollment(student, course_id))
    }

    /// Resolve a human-readable enrollment reference (as returned in
    /// `Enrollment::enrollment_ref`) back to its enrollment.
    ///
    /// Returns `None` for unknown references. If the student has since
    /// re-enrolled, the archived attempt that carried the reference is
    /// returned from the enrollment history.
    ///
    /// Only enrollments created after this index was introduced resolve:
    /// earlier ones were never indexed and cannot be backfilled on-chain.
    pub fn get_enrollment_by_ref(env: Env, enrollment_ref: String) -> Option<Enrollment> {
        let (student, course_id): (Address, String) = env
            .storage()
            .persistent()
            .get(&DataKey::EnrollmentByRef(enrollment_ref.clone()))?;

        let current: Option<Enrollment> = env
            .storage()
            .persistent()
            .get(&DataKey::Enrollment(student.clone(), course_id.clone()));
        if let Some(enrollment) = current {
            if enrollment.enrollment_ref == enrollment_ref {
                return Some(enrollment);
            }
        }

        let history: Vec<Enrollment> = env
            .storage()
            .persistent()
            .get(&DataKey::EnrollmentHistory(student, course_id))
            .unwrap_or_else(|| Vec::new(&env));
        history
            .iter()
            .find(|enrollment| enrollment.enrollment_ref == enrollment_ref)
    }

    /// Get the archived enrollment history (past completed or expired
    /// attempts) for a student/course pair, populated by `re_enroll()`.
    /// This history is permissionlessly readable. The `caller` argument is
    /// retained for client compatibility and is ignored.
    /// Returns `None` when no archived history exists.
    pub fn get_enrollment_history(
        env: Env,
        caller: Address,
        student: Address,
        course_id: String,
    ) -> Option<Vec<Enrollment>> {
        let _ = caller;

        env.storage()
            .persistent()
            .get(&DataKey::EnrollmentHistory(student, course_id))
    }

    /// Get a certificate by ID.
    ///
    /// Certificate records are permissionlessly readable. The `caller`
    /// argument is retained for client compatibility and is ignored.
    pub fn get_certificate(env: Env, caller: Address, certificate_id: String) -> Certificate {
        let _ = caller;
        env.storage()
            .persistent()
            .get::<DataKey, Certificate>(&DataKey::Certificate(certificate_id))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CertificateError))
    }

    /// Return public verification data for a certificate in one read call.
    ///
    /// Returns `None` when the certificate does not exist. The issuer is the
    /// contract deployment address recorded at issuance.
    pub fn get_certificate_proof(
        env: Env,
        certificate_id: String,
    ) -> Option<CertificateProof> {
        let certificate_key = DataKey::Certificate(certificate_id.clone());
        let cert = env
            .storage()
            .persistent()
            .get::<DataKey, Certificate>(&certificate_key)?;
        let status = Self::certificate_status_for(&env, &certificate_id, &certificate_key, &cert);

        Some(CertificateProof {
            issuer: cert.issued_by,
            course: cert.course_id,
            student: cert.student,
            issued_at_ledger: cert.issued_at_ledger,
            status,
        })
    }

    /// Return a page of certificate IDs issued for a course, in issuance order.
    ///
    /// `limit` is clamped to `MAX_PAGE_SIZE`; use successive offsets to read
    /// larger lists. Returns an empty list when `offset` is past the end.
    pub fn get_course_certificates_page(
        env: Env,
        course_id: String,
        offset: u32,
        limit: u32,
    ) -> Vec<String> {
        let legacy: Vec<String> = env
            .storage()
            .persistent()
            .get(&DataKey::CourseCertificates(course_id.clone()))
            .unwrap_or_else(|| Vec::new(&env));
        let indexed_count: u32 = env
            .storage()
            .persistent()
            .get(&DataKey3::CourseCertificateCount(course_id.clone()))
            .unwrap_or(0);
        let total = legacy.len().saturating_add(indexed_count);
        let start = offset.min(total);
        let end = start.saturating_add(limit.min(Self::MAX_PAGE_SIZE)).min(total);
        let mut page = Vec::new(&env);
        for i in start..end {
            if i < legacy.len() {
                page.push_back(legacy.get(i).unwrap());
            } else {
                page.push_back(
                    env.storage()
                        .persistent()
                        .get(&DataKey3::CourseCertificateIndex(
                            course_id.clone(),
                            i - legacy.len(),
                        ))
                        .unwrap_or_else(|| panic!("course certificate index entry missing")),
                );
            }
        }
        page
    }

    /// Permissionlessly emit `certificate_expiring` events for unrevoked
    /// certificates of `course_id` that expire within `within_ledgers`
    /// ledgers (#965).
    ///
    /// Scans a page of the course certificate index starting at `offset`,
    /// with `limit` clamped to `MAX_PAGE_SIZE`. Certificates with no expiry
    /// or with an expiry beyond `current_ledger + within_ledgers` are
    /// skipped. This function performs no state writes beyond publishing
    /// events and returns the number of events emitted.
    pub fn emit_expiring_certificates(
        env: Env,
        course_id: String,
        within_ledgers: u32,
        offset: u32,
        limit: u32,
    ) -> u32 {
        let now = env.ledger().sequence();
        let horizon = now.saturating_add(within_ledgers);
        let page = Self::get_course_certificates_page(
            env.clone(),
            course_id.clone(),
            offset,
            limit,
        );
        let mut emitted: u32 = 0;
        for certificate_id in page.iter() {
            let key = DataKey::Certificate(certificate_id.clone());
            let Some(certificate) = env
                .storage()
                .persistent()
                .get::<DataKey, Certificate>(&key)
            else {
                continue;
            };
            if certificate.revoked {
                continue;
            }
            let Some(expires_at) = certificate.expires_at_ledger else {
                continue;
            };
            if expires_at <= now || expires_at > horizon {
                continue;
            }
            let remaining = expires_at - now;
            env.events().publish(
                (
                    Symbol::new(&env, "certificate_expiring"),
                    certificate_id.clone(),
                ),
                (
                    certificate_id.clone(),
                    certificate.course_id,
                    certificate.student,
                    expires_at,
                    remaining,
                ),
            );
            emitted = emitted.saturating_add(1);
        }
        emitted
    }

    /// Return a page of certificate IDs issued to a student, in issuance order.
    ///
    /// `limit` is clamped to `MAX_PAGE_SIZE`; use successive offsets to read
    /// larger lists. Returns an empty list when `offset` is past the end.
    pub fn get_student_certificates_page(
        env: Env,
        student: Address,
        offset: u32,
        limit: u32,
    ) -> Vec<String> {
        let legacy: Vec<String> = env
            .storage()
            .persistent()
            .get(&DataKey2::StudentCertificates(student.clone()))
            .unwrap_or_else(|| Vec::new(&env));
        let indexed_count: u32 = env
            .storage()
            .persistent()
            .get(&DataKey3::StudentCertificateCount(student.clone()))
            .unwrap_or(0);
        let total = legacy.len().saturating_add(indexed_count);
        let start = offset.min(total);
        let end = start.saturating_add(limit.min(Self::MAX_PAGE_SIZE)).min(total);
        let mut page = Vec::new(&env);
        for i in start..end {
            if i < legacy.len() {
                page.push_back(legacy.get(i).unwrap());
            } else {
                page.push_back(
                    env.storage()
                        .persistent()
                        .get(&DataKey3::StudentCertificateIndex(
                            student.clone(),
                            i - legacy.len(),
                        ))
                        .unwrap_or_else(|| panic!("student certificate index entry missing")),
                );
            }
        }
        page
    }

    /// Deprecated: use `get_course_certificates_page()` to avoid loading an
    /// unbounded certificate list into a single response.
    pub fn get_course_certificates(env: Env, course_id: String) -> Vec<String> {
        let mut certificates = Vec::new(&env);
        let mut offset = 0;
        loop {
            let page = Self::get_course_certificates_page(
                env.clone(),
                course_id.clone(),
                offset,
                Self::MAX_PAGE_SIZE,
            );
            let page_len = page.len();
            for i in 0..page_len {
                certificates.push_back(page.get(i).unwrap());
            }
            if page_len < Self::MAX_PAGE_SIZE {
                break;
            }
            offset = offset
                .checked_add(page_len)
                .unwrap_or_else(|| panic!("certificate list offset overflow"));
        }
        certificates
    }

    /// Number of certificates ever issued (indexed) for a course (#415).
    pub fn get_course_certificate_count(env: Env, course_id: String) -> u32 {
        let legacy: Vec<String> = env
            .storage()
            .persistent()
            .get(&DataKey::CourseCertificates(course_id.clone()))
            .unwrap_or_else(|| Vec::new(&env));
        let indexed: u32 = env
            .storage()
            .persistent()
            .get(&DataKey3::CourseCertificateCount(course_id))
            .unwrap_or(0);
        legacy.len().saturating_add(indexed)
    }

    /// Paginated view of all certificate IDs issued to `student` in issuance order (#414).
    ///
    /// Includes revoked certificates (which remain flagged on-chain on their
    /// `Certificate` record). `limit` is clamped to `MAX_PAGE_SIZE` (50);
    /// `limit == 0` or an out-of-range `offset` returns an empty `Vec`.
    pub fn get_certificates_by_student(
        env: Env,
        student: Address,
        offset: u32,
        limit: u32,
    ) -> Vec<String> {
        let all: Vec<String> = env
            .storage()
            .persistent()
            .get(&DataKey2::StudentCertificates(student))
            .unwrap_or_else(|| Vec::new(&env));
        let total = all.len();
        let mut page: Vec<String> = Vec::new(&env);
        if limit == 0 || offset >= total {
            return page;
        }
        let end = total.min(offset.saturating_add(limit.min(Self::MAX_PAGE_SIZE)));
        let mut i = offset;
        while i < end {
            page.push_back(all.get(i).unwrap_or_else(|| {
                soroban_sdk::panic_with_error!(&env, Error::InconsistentState)
            }));
            i += 1;
        }
        page
    }
    /// Paginated dashboard overview of a student's enrollments (#996).
    ///
    /// Returns one `StudentOverviewEntry` per course the student has ever
    /// enrolled in, in first-enrollment order, so a frontend can render
    /// the student's courses with a single call per page instead of one
    /// call per course. Each entry is derived from that enrollment's own
    /// record alone (status, binary progress, certificate ID, ledgers) —
    /// no `Course` or `Certificate` record is read. The one exception is
    /// an archived enrollment (refunded, or removed by
    /// `expire_enrollment`): its active record is gone, so the entry is
    /// derived from the latest `EnrollmentHistory` record instead and
    /// reports `Refunded`/`Expired` accordingly. An indexed course with
    /// neither record (e.g. TTL-expired storage) reports
    /// `EnrollmentStatus::None` with zeroed fields.
    ///
    /// The index is append-only and only covers enrollments made after
    /// it was introduced; earlier enrollments are not backfilled.
    ///
    /// - `student` — whose enrollments to list
    /// - `offset`  — zero-based index of the first entry to return
    /// - `limit`   — page size, clamped to `MAX_PAGE_SIZE` (50)
    ///
    /// Returns an empty page when `limit == 0`, the student has no
    /// indexed enrollments, or `offset` is past the last entry.
    pub fn get_student_overview(
        env: Env,
        student: Address,
        offset: u32,
        limit: u32,
    ) -> Vec<StudentOverviewEntry> {
        let count_key = DataKey3::StudentCourseCount(student.clone());
        Self::extend_persistent_ttl_if_exists(&env, &count_key);
        let total: u32 = env
            .storage()
            .persistent()
            .get(&count_key)
            .unwrap_or(0);

        let limit = limit.min(Self::MAX_PAGE_SIZE);
        let start = offset.min(total);
        let end = start.saturating_add(limit).min(total);

        let mut page = Vec::new(&env);
        for i in start..end {
            let index_key = DataKey3::StudentCourseIndex(student.clone(), i);
            Self::extend_persistent_ttl_if_exists(&env, &index_key);
            let Some(course_id) = env
                .storage()
                .persistent()
                .get::<DataKey3, String>(&index_key)
            else {
                continue;
            };

            let enrollment_key = DataKey::Enrollment(student.clone(), course_id.clone());
            Self::extend_persistent_ttl_if_exists(&env, &enrollment_key);
            // One enrollment-record read per entry; only an archived
            // enrollment (no active record) falls back to its history.
            let enrollment = env
                .storage()
                .persistent()
                .get::<DataKey, Enrollment>(&enrollment_key)
                .or_else(|| {
                    env.storage()
                        .persistent()
                        .get::<DataKey, Vec<Enrollment>>(&DataKey::EnrollmentHistory(
                            student.clone(),
                            course_id.clone(),
                        ))
                        .and_then(|history| history.last())
                });

            let entry = match enrollment {
                Some(enrollment) => {
                    let expired = match enrollment.enrollment_expiry_ledgers {
                        Some(expiry_ledgers) => {
                            env.ledger().sequence()
                                >= enrollment
                                    .enrolled_at_ledger
                                    .saturating_add(expiry_ledgers)
                        }
                        None => false,
                    };
                    let status = if enrollment.is_refunded {
                        EnrollmentStatus::Refunded
                    } else if enrollment.completed {
                        EnrollmentStatus::Completed
                    } else if expired {
                        EnrollmentStatus::Expired
                    } else {
                        EnrollmentStatus::Active
                    };
                    StudentOverviewEntry {
                        course_id,
                        status,
                        progress_bps: if enrollment.completed && !enrollment.is_refunded {
                            10_000
                        } else {
                            0
                        },
                        certificate_id: enrollment.certificate_id,
                        enrolled_at_ledger: enrollment.enrolled_at_ledger,
                        completed_at_ledger: enrollment.completed_at_ledger,
                    }
                }
                None => StudentOverviewEntry {
                    course_id,
                    status: EnrollmentStatus::None,
                    progress_bps: 0,
                    certificate_id: None,
                    enrolled_at_ledger: 0,
                    completed_at_ledger: None,
                },
            };
            page.push_back(entry);
        }
        page
    }

    /// Return the verification status of a certificate without exposing private
    /// certificate data.
    ///
    /// A challenged revocation reports `Disputed` and remains unresolved until
    /// an admin calls `resolve_revocation_challenge()`.
    pub fn get_certificate_status(env: Env, certificate_id: String) -> CertificateStatusView {
        let status = Self::get_certificate_state(env.clone(), certificate_id.clone());
        let cert = env
            .storage()
            .persistent()
            .get::<DataKey, Certificate>(&DataKey::Certificate(certificate_id.clone()));
        let revocation = cert.filter(|cert| cert.revoked).map(|cert| {
            let key = DataKey3::CertificateRevocationDetails(certificate_id);
            Self::extend_persistent_ttl_if_exists(&env, &key);
            env.storage()
                .persistent()
                .get(&key)
                .unwrap_or_else(|| RevocationDetails {
                    reason: cert
                        .revocation_reason
                        .map(|text| Self::classify_revocation(&env, &text))
                        .unwrap_or(RevocationReason::Other),
                    note_hash: None,
                })
        });
        CertificateStatusView { status, revocation }
    }

    /// Legacy enum-only verification state; existing verification semantics are unchanged.
    pub fn get_certificate_state(env: Env, certificate_id: String) -> CertificateStatus {
        let certificate_key = DataKey::Certificate(certificate_id.clone());
        let Some(cert) = env
            .storage()
            .persistent()
            .get::<DataKey, Certificate>(&certificate_key)
        else {
            return CertificateStatus::NotFound;
        };
        Self::certificate_status_for(&env, &certificate_id, &certificate_key, &cert)
    }

    fn certificate_status_for(
        env: &Env,
        certificate_id: &String,
        certificate_key: &DataKey,
        cert: &Certificate,
    ) -> CertificateStatus {
        Self::extend_persistent_ttl_if_exists(env, certificate_key);
        let challenge_key = DataKey2::RevocationChallenge(certificate_id.clone());
        Self::extend_persistent_ttl_if_exists(env, &challenge_key);

        let current_ledger = env.ledger().sequence();
        if cert
            .expires_at_ledger
            .is_some_and(|expiry| current_ledger >= expiry)
        {
            return CertificateStatus::Expired;
        }

        if cert.revoked {
            if env.storage().persistent().has(&challenge_key) {
                return CertificateStatus::Disputed;
            }

            if cert
                .revocation_deadline
                .is_some_and(|deadline| current_ledger < deadline)
            {
                return CertificateStatus::Valid;
            }
            return CertificateStatus::Revoked;
        }

        if cert.revoked {
            match cert.revocation_deadline {
                Some(deadline) if env.ledger().sequence() < deadline => {}
                _ => return CertificateStatus::Revoked,
            }
        }
        CertificateStatus::Valid
    }

    /// Verify that a certificate is valid and has no unresolved revocation.
    pub fn verify_certificate(env: Env, certificate_id: String) -> bool {
        let key = DataKey::Certificate(certificate_id.clone());
        let is_valid =
            Self::get_certificate_state(env.clone(), certificate_id) == CertificateStatus::Valid;
        if is_valid {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
        is_valid
    }

    /// Verify both the validity and the ownership of a certificate without
    /// returning any private certificate data (#420).
    ///
    /// A third party can use this to confirm that a presented certificate is
    /// valid *and* belongs to the student presenting it, without the auth that
    /// `get_certificate()` requires. Returns `false` for unknown, revoked,
    /// expired or mismatched certificates.
    pub fn verify_certificate_for(env: Env, certificate_id: String, student: Address) -> bool {
        let key = DataKey::Certificate(certificate_id.clone());
        let Some(cert) = env.storage().persistent().get::<DataKey, Certificate>(&key) else {
            return false;
        };
        cert.student == student
            && Self::get_certificate_state(env, certificate_id) == CertificateStatus::Valid
    }

    /// Permissionlessly extend the persistent storage TTL of an existing
    /// certificate entry.
    ///
    /// Anyone (student, issuer, verifier, or keeper) can call this function
    /// to keep a certificate live in persistent state and prevent archival
    /// after the initial ~6.3M-ledger (~1 year) TTL window.
    ///
    /// Panics with `Error::CertificateError` if the certificate does not exist
    /// in live persistent storage.
    pub fn extend_certificate_ttl(env: Env, certificate_id: String) {
        Self::require_not_paused(&env);
        let key = DataKey::Certificate(certificate_id.clone());
        let challenge_key = DataKey2::RevocationChallenge(certificate_id);
        if !env.storage().persistent().has(&key) {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        env.storage().persistent().extend_ttl(
            &key,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );
        Self::extend_persistent_ttl_if_exists(&env, &challenge_key);
    }

    /// Return a page of registered course IDs from the on-chain catalog.
    ///
    /// `limit` is silently clamped to `MAX_PAGE_SIZE` so every call has a
    /// predictable, safe upper bound on work performed. Clients should page
    /// through larger catalogs with successive `offset` values.
    ///
    /// # Arguments
    /// - `offset` — zero-based index of the first course to return
    /// - `limit`  — requested page size; values above `MAX_PAGE_SIZE` are clamped
    ///
    /// Returns an empty list when `offset` is beyond the end of the catalog.
    pub fn list_courses(env: Env, offset: u32, limit: u32) -> Vec<String> {
        let count_key = DataKey2::CourseCount;
        Self::extend_persistent_ttl_if_exists(&env, &count_key);
        let total = Self::course_catalog_count(&env);

        let start = offset.min(total);
        let limit = limit.min(Self::MAX_PAGE_SIZE);
        // Saturating add: an oversized caller `limit` (e.g. u32::MAX) must
        // clamp to the catalog end rather than trap on arithmetic overflow.
        let end = start.saturating_add(limit).min(total);

        let mut page = Vec::new(&env);
        for i in start..end {
            let index_key = DataKey2::CourseIndex(i);
            Self::extend_persistent_ttl_if_exists(&env, &index_key);
            if let Some(course_id) = env
                .storage()
                .persistent()
                .get::<DataKey2, String>(&index_key)
            {
                page.push_back(course_id);
            }
        }
        page
    }

    /// Return a page of course IDs whose current status equals `status`.
    ///
    /// Lets clients page through only enrollable (`Active`) courses without
    /// fetching every course record. `offset` is the zero-based index into the
    /// *filtered* result set (not the full catalog), and `limit` is clamped to
    /// `MAX_PAGE_SIZE`, so the returned page is always bounded. Scanning stops
    /// as soon as the page is full.
    ///
    /// Returns an empty list when `offset` is beyond the last matching course.
    ///
    /// # Performance warning
    ///
    /// This function scans the **entire course catalog** from the beginning on
    /// every call because there is no per-status index. For large catalogs the
    /// read cost grows proportionally to the total number of registered courses
    /// (not just the matching ones) and may approach the per-transaction read
    /// limit. For production use at scale, maintain a filtered index off-chain
    /// using the `course_registered`, `course_approved`, `course_archived`, and
    /// related events, and query individual records with `get_course`.
    pub fn list_courses_by_status(
        env: Env,
        status: CourseStatus,
        offset: u32,
        limit: u32,
    ) -> Vec<String> {
        let count_key = DataKey2::CourseCount;
        Self::extend_persistent_ttl_if_exists(&env, &count_key);
        let total = Self::course_catalog_count(&env);

        let limit = limit.min(Self::MAX_PAGE_SIZE);
        let mut page = Vec::new(&env);
        if limit == 0 {
            return page;
        }

        let mut matched: u32 = 0;
        for i in 0..total {
            let index_key = DataKey2::CourseIndex(i);
            Self::extend_persistent_ttl_if_exists(&env, &index_key);
            let Some(course_id) = env
                .storage()
                .persistent()
                .get::<DataKey2, String>(&index_key)
            else {
                continue;
            };
            let course: Option<Course> = env
                .storage()
                .persistent()
                .get(&DataKey::Course(course_id.clone()));
            if let Some(course) = course {
                if course.status == status {
                    if matched >= offset {
                        page.push_back(course_id);
                        if page.len() >= limit {
                            break;
                        }
                    }
                    matched += 1;
                }
            }
        }
        page
    }

    /// Get the current platform fee percentage.
    ///
    /// This value is permissionlessly readable. The `admin` argument is
    /// retained for client compatibility and is ignored.
    pub fn get_platform_fee(env: Env, admin: Address) -> u32 {
        let _ = admin;
        Self::default_fee_pct(&env)
    }

    // ----------------------------------------------------------
    // INTERNAL HELPERS
    // ----------------------------------------------------------

    fn default_fee_pct(env: &Env) -> u32 {
        env.storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::DefaultFee)
            .unwrap_or(Self::DEFAULT_FEE_PCT)
    }

    /// Emit the shared per-student refund event used by both
    /// `process_refund()`, `claim_refund()` and `archive_course()`.
    fn emit_refund_issued(
        env: &Env,
        course_id: &String,
        student: &Address,
        amount: i128,
        platform_amount: i128,
        instructor_amount: i128,
    ) {
        env.events().publish(
            (Symbol::new(env, "refund_issued"), course_id.clone()),
            (
                student.clone(),
                course_id.clone(),
                amount,
                platform_amount,
                instructor_amount,
                env.ledger().sequence(),
            ),
        );
    }

    /// Ensure `instructor` is present in the global instructor registry
    /// (#997), using the indexed registry (`InstructorRegistryIndex(u32)`,
    /// `InstructorRegistryMembership`, `InstructorRegistryCount`, #901).
    ///
    /// Returns `true` when this call created the registry entry.
    fn ensure_instructor_indexed(env: &Env, instructor: &Address) -> bool {
        let membership_key = DataKey3::InstructorRegistryMembership(instructor.clone());
        Self::extend_persistent_ttl_if_exists(env, &membership_key);
        if env
            .storage()
            .persistent()
            .get::<DataKey3, bool>(&membership_key)
            .unwrap_or(false)
        {
            return false;
        }
        let registry_count = Self::instructor_registry_count(env);
        Self::persist(env, &DataKey3::InstructorRegistryIndex(registry_count), instructor);
        Self::persist(env, &membership_key, &true);
        Self::persist(
            env,
            &DataKey3::InstructorRegistryCount,
            &registry_count.saturating_add(1),
        );
        true
    }




    /// Number of instructors in the indexed global registry (#901).
    ///
    /// The legacy `InstructorRegistry` Vec is migrated once on first access.
    /// The old vector is then removed; all normal reads and registrations use
    /// fixed-size indexed entries and a per-address membership key.
    fn instructor_registry_count(env: &Env) -> u32 {
        let count_key = DataKey3::InstructorRegistryCount;
        Self::extend_persistent_ttl_if_exists(env, &count_key);
        if let Some(count) = env.storage().persistent().get::<DataKey3, u32>(&count_key) {
            return count;
        }

        let legacy_key = DataKey::InstructorRegistry;
        let legacy: Vec<Address> = env
            .storage()
            .persistent()
            .get(&legacy_key)
            .unwrap_or_else(|| Vec::new(env));
        for (index, instructor) in legacy.iter().enumerate() {
            Self::persist(
                env,
                &DataKey3::InstructorRegistryIndex(index as u32),
                &instructor,
            );
            Self::persist(
                env,
                &DataKey3::InstructorRegistryMembership(instructor.clone()),
                &true,
            );
        }
        let count = legacy.len();
        Self::persist(env, &count_key, &count);
        env.storage().persistent().remove(&legacy_key);
        count
    }

    /// Number of courses registered by `instructor` in the indexed list (#396).
    ///
    /// Migrates a legacy `InstructorCourseList` Vec on first access so the
    /// stored count and the indexed entries stay in sync.
    fn instructor_course_index_count(env: &Env, instructor: &Address) -> u32 {
        let legacy_key = DataKey::InstructorCourseList(instructor.clone());
        if let Some(legacy) = env
            .storage()
            .persistent()
            .get::<DataKey, Vec<String>>(&legacy_key)
        {
            for (i, course_id) in legacy.iter().enumerate() {
                Self::persist(
                    env,
                    &DataKey2::InstructorCourseIndex(instructor.clone(), i as u32),
                    &course_id,
                );
            }
            let count_key = DataKey2::InstructorCourseCountPersistent(instructor.clone());
            if Self::read_instructor_course_count(env, instructor) < legacy.len() {
                Self::persist(env, &count_key, &legacy.len());
            }
            env.storage().persistent().remove(&legacy_key);
        }
        Self::read_instructor_course_count(env, instructor)
    }



    fn record_course_revenue(
        env: &Env,
        stats: &mut CourseStats,
        token: &Address,
        gross_delta: i128,
        refund_delta: i128,
    ) {
        let mut updated = Vec::new(env);
        let mut found = false;
        for revenue in stats.revenue_by_token.iter() {
            if revenue.token == *token {
                found = true;
                let gross = revenue.gross.checked_add(gross_delta).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow)
                });
                let refunded = revenue.refunded.checked_add(refund_delta).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow)
                });
                let net = gross.checked_sub(refunded).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(env, Error::CounterUnderflow)
                });
                updated.push_back(CourseRevenue {
                    token: revenue.token,
                    gross,
                    refunded,
                    net,
                });
            } else {
                updated.push_back(revenue);
            }
        }
        if !found {
            updated.push_back(CourseRevenue {
                token: token.clone(),
                gross: gross_delta,
                refunded: refund_delta,
                net: gross_delta.checked_sub(refund_delta).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(env, Error::CounterUnderflow)
                }),
            });
        }
        stats.revenue_by_token = updated;
    }




    fn get_course_internal(env: &Env, course_id: &String) -> Option<Course> {
        if let Some(course) = env
            .storage()
            .persistent()
            .get::<DataKey, Course>(&DataKey::Course(course_id.clone()))
        {
            return Some(Self::merge_course_stats(env, course_id, course));
        }
        env.storage()
            .persistent()
            .get::<DataKey, Course>(&DataKey::ArchivedCourse(course_id.clone()))
            .map(|course| Self::merge_course_stats(env, course_id, course))
    }











    fn is_enrollment_expired(env: &Env, _course: &Course, enrollment: &Enrollment) -> bool {
        match enrollment.enrollment_expiry_ledgers {
            Some(expiry_ledgers) => {
                let expiry_at = enrollment
                    .enrolled_at_ledger
                    .checked_add(expiry_ledgers)
                    .unwrap_or(u32::MAX);
                env.ledger().sequence() >= expiry_at
            }
            None => false,
        }
    }

    fn is_enrollment_expired_internal(
        env: &Env,
        _course: &Course,
        enrollment: &Enrollment,
    ) -> bool {
        if let Some(expiry_ledgers) = enrollment.enrollment_expiry_ledgers {
            let expiry_at = enrollment
                .enrolled_at_ledger
                .checked_add(expiry_ledgers)
                .unwrap_or(u32::MAX);
            return env.ledger().sequence() >= expiry_at;
        }
        false
    }

    fn validate_moderation_reason(env: &Env, reason: &String) {
        if reason.is_empty() {
            soroban_sdk::panic_with_error!(env, Error::InvalidModerationReason);
        }
        if reason.len() > Self::MAX_MODERATION_REASON_LEN {
            soroban_sdk::panic_with_error!(env, Error::InvalidModerationReason);
        }
    }

    fn is_instructor_frozen_internal(env: &Env, instructor: &Address) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::InstructorBlocked(instructor.clone()))
            .unwrap_or(false)
    }

    /// Returns `true` if the lead instructor or any configured co-instructor
    /// on `course` is currently frozen. Enrollment and re-enrollment reject
    /// courses when any revenue recipient on the instructor side is frozen so
    /// frozen co-instructors cannot accrue new earnings. (#343)
    fn is_any_course_instructor_frozen(env: &Env, course: &Course) -> bool {
        if Self::is_instructor_frozen_internal(env, &course.instructor) {
            return true;
        }
        for co_instructor in course.co_instructors.iter() {
            if Self::is_instructor_frozen_internal(env, &co_instructor.address) {
                return true;
            }
        }
        false
    }

    fn is_student_blocked_internal(env: &Env, student: &Address) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::StudentBlocked(student.clone()))
            .unwrap_or(false)
    }

    fn course_fee_override_bps(env: &Env, course_id: &String) -> Option<u32> {
        let key = DataKey2::CourseFeeOverrideBps(course_id.clone());
        let storage = env.storage().persistent();
        if let Some(bps) = storage.get::<_, u32>(&key) {
            storage.extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
            return Some(bps);
        }

        // Legacy courses store zero when the live token rate applies.
        Self::get_course_internal(env, course_id).and_then(|course| {
            (course.platform_fee_percent != 0)
                .then(|| course.platform_fee_percent.saturating_mul(100))
        })
    }




    /// Add `course_id` to the student's append-only enrollment index
    /// (#996) the first time they enroll in it. Later enrollments in the
    /// same course (re-enroll after completion/expiry, or enroll again
    /// after a refund) hit the dedupe marker and leave the index — and
    /// therefore the overview ordering — unchanged.
    fn index_student_course(env: &Env, student: &Address, course_id: &String) {
        let marker_key = DataKey3::StudentCourseIndexed(student.clone(), course_id.clone());
        if env.storage().persistent().has(&marker_key) {
            return;
        }
        let count_key = DataKey3::StudentCourseCount(student.clone());
        let count: u32 = env
            .storage()
            .persistent()
            .get(&count_key)
            .unwrap_or(0);
        Self::persist(
            env,
            &DataKey3::StudentCourseIndex(student.clone(), count),
            course_id,
        );
        Self::persist(
            env,
            &count_key,
            &count
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow)),
        );
        Self::persist(env, &marker_key, &true);
    }


    fn is_btc_eth_token_internal(env: &Env, token: &Address) -> bool {
        env.storage()
            .instance()
            .get(&DataKey2::BtcEthToken(token.clone()))
            .unwrap_or(false)
    }

    // Split quotient/remainder avoids amount * bps overflowing for large i128 balances.
    fn treasury_share_amount(amount: i128, bps: u32) -> i128 {
        (amount / 10000) * i128::from(bps) + ((amount % 10000) * i128::from(bps)) / 10000
    }

    /// Return the current effective treasury address.
    ///
    /// If a `PendingTreasury` update exists and its `effective_ledger` has
    /// been reached, the update is applied atomically (promoting the pending
    /// address to `DataKey::Treasury` and clearing `DataKey::PendingTreasury`)
    /// and the new address is returned.  Otherwise the already-stored
    /// `DataKey::Treasury` address is returned unchanged.
    ///
    /// Every code path that needs the treasury address must call this helper
    /// instead of reading `DataKey::Treasury` directly, so the promotion is
    /// never missed and there is exactly one place that owns the transition
    /// logic.
    fn effective_treasury(env: &Env) -> Address {
        Self::read_treasury(env)
    }

    fn read_treasury(env: &Env) -> Address {
        let current: Address = env
            .storage()
            .instance()
            .get(&DataKey::Treasury)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidTreasury));

        if let Some(pending) = env
            .storage()
            .instance()
            .get::<DataKey, TreasuryUpdate>(&DataKey::PendingTreasury)
        {
            if env.ledger().sequence() >= pending.effective_ledger {
                let new_treasury = pending.address.clone();
                env.storage()
                    .instance()
                    .set(&DataKey::Treasury, &new_treasury);
                env.storage().instance().remove(&DataKey::PendingTreasury);
                if let Some(split) = env
                    .storage()
                    .instance()
                    .get::<DataKey2, Vec<TreasuryShare>>(&DataKey2::PendingTreasurySplit)
                {
                    env.storage()
                        .instance()
                        .set(&DataKey2::TreasurySplit, &split);
                } else {
                    env.storage().instance().remove(&DataKey2::TreasurySplit);
                }
                env.storage()
                    .instance()
                    .remove(&DataKey2::PendingTreasurySplit);

                env.events().publish(
                    (Symbol::new(env, "treasury_activated"), new_treasury.clone()),
                    (new_treasury.clone(), env.ledger().sequence()),
                );

                return new_treasury;
            }
        }

        current
    }

    fn is_admin(env: &Env, caller: &Address) -> bool {
        let admin: Option<Address> = env.storage().instance().get(&DataKey::Admin);
        admin.map(|a| a == *caller).unwrap_or(false)
    }

    fn is_moderator(env: &Env, caller: &Address) -> bool {
        let moderator: Option<Address> = env.storage().instance().get(&DataKey::Moderator);
        moderator.map(|m| m == *caller).unwrap_or(false)
    }

    fn require_moderator_or_admin_or_approver(env: &Env, caller: &Address, operation: &str) {
        if Self::is_approver(env, caller) {
            return;
        }
        Self::require_moderator_or_admin(env, caller, operation);
    }

    fn require_moderator_or_admin(env: &Env, caller: &Address, _operation: &str) {
        let is_admin = Self::is_admin(env, caller);
        let is_moderator = Self::is_moderator(env, caller);
        if !is_admin && !is_moderator {
            soroban_sdk::panic_with_error!(env, Error::Unauthorized);
        }

        if is_admin {
            if let Some(expires_at) = env
                .storage()
                .instance()
                .get::<DataKey, u32>(&DataKey::AdminExpiresAt)
            {
                if env.ledger().sequence() >= expires_at {
                    soroban_sdk::panic_with_error!(env, Error::AdminExpired);
                }
            }
            return;
        }

        if is_moderator {
            return;
        }

        if let Some(expires_at) = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::AdminExpiresAt)
        {
            if env.ledger().sequence() >= expires_at {
                soroban_sdk::panic_with_error!(env, Error::AdminExpired);
            }
        }
    }

    /// Check if an address is an approved approver
    fn is_approver(env: &Env, caller: &Address) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::Approver(caller.clone()))
            .unwrap_or(false)
    }

    /// Check if caller is either admin or approver
    fn is_admin_or_approver(env: &Env, caller: &Address) -> bool {
        Self::is_admin(env, caller) || Self::is_approver(env, caller)
    }

    fn require_admin(env: &Env, caller: &Address, _operation: &str) {
        if !Self::is_admin(env, caller) {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        // Check if admin role has expired
        if let Some(expires_at) = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::AdminExpiresAt)
        {
            if env.ledger().sequence() >= expires_at {
                soroban_sdk::panic_with_error!(&env, Error::AdminExpired);
            }
        }
    }

    fn require_either_admin(env: &Env, caller: &Address) {
        let primary = Self::is_admin(env, caller);
        let secondary = env
            .storage()
            .instance()
            .get::<DataKey, Address>(&DataKey::SecondaryAdmin)
            .map(|admin| admin == *caller)
            .unwrap_or(false);
        if !primary && !secondary {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if let Some(expires_at) = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::AdminExpiresAt)
        {
            if env.ledger().sequence() >= expires_at {
                soroban_sdk::panic_with_error!(&env, Error::AdminExpired);
            }
        }
    }

    fn require_not_paused(env: &Env) {
        if env
            .storage()
            .instance()
            .get(&DataKey::PlatformPaused)
            .unwrap_or(false)
        {
            soroban_sdk::panic_with_error!(env, Error::PlatformPaused);
        }
    }

    /// Require that caller is either admin or an approved approver
    fn require_admin_or_approver(env: &Env, caller: &Address, _operation: &str) {
        if !Self::is_admin_or_approver(env, caller) {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        // Check if admin role has expired (approvers don't expire)
        if Self::is_admin(env, caller) {
            if let Some(expires_at) = env
                .storage()
                .instance()
                .get::<DataKey, u32>(&DataKey::AdminExpiresAt)
            {
                if env.ledger().sequence() >= expires_at {
                    soroban_sdk::panic_with_error!(&env, Error::AdminExpired);
                }
            }
        }
    }

    fn store_review_note_hash(
        env: &Env,
        course_id: &String,
        review_note_hash: &Option<BytesN<32>>,
    ) {
        let key = DataKey2::CourseReviewNoteHash(course_id.clone());
        match review_note_hash {
            Some(hash) => Self::persist(env, &key, hash),
            None => {
                env.storage().persistent().remove(&key);
            }
        }
    }

    fn require_co_permission(
        env: &Env,
        caller: &Address,
        course_id: &String,
        course: &Course,
        required: u32,
    ) {
        if !course.co_instructors.iter().any(|co| &co.address == caller)
            || Self::get_co_permissions(env.clone(), course_id.clone(), caller.clone()) & required == 0
        {
            soroban_sdk::panic_with_error!(env, Error::Unauthorized);
        }
        if Self::is_instructor_frozen_internal(env, caller)
            || Self::is_instructor_frozen_internal(env, &course.instructor)
        {
            soroban_sdk::panic_with_error!(env, Error::InstructorFrozen);
        }
    }

    /// Validate that a minimum completion duration lies within platform bounds
    /// (`0..=MAX_MIN_COMPLETION_LEDGERS`).
    fn validate_min_completion_ledgers(env: &Env, ledgers: u32) {
        if ledgers > Self::MAX_MIN_COMPLETION_LEDGERS {
            soroban_sdk::panic_with_error!(env, Error::InvalidCourseInput);
        }
    }

    /// Require that caller is the course instructor or the platform admin.
    /// Fails with `Error::Unauthorized` otherwise and enforces the
    /// `Error::AdminExpired` rule when the caller is an admin.
    fn require_admin_or_instructor(env: &Env, caller: &Address, course: &Course) {
        let is_admin = Self::is_admin(env, caller);
        let is_instructor = caller == &course.instructor;

        if !is_admin && !is_instructor {
            soroban_sdk::panic_with_error!(env, Error::Unauthorized);
        }

        // Check if admin role has expired
        if is_admin {
            if let Some(expires_at) = env
                .storage()
                .instance()
                .get::<DataKey, u32>(&DataKey::AdminExpiresAt)
            {
                if env.ledger().sequence() >= expires_at {
                    soroban_sdk::panic_with_error!(env, Error::AdminExpired);
                }
            }
        }
    }

    fn require_multi_admin_identity(env: &Env, caller1: &Address, caller2: &Address) {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::InconsistentState));
        let secondary_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::SecondaryAdmin)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::InconsistentState));

        if caller1 == caller2 {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if (*caller1 == admin && *caller2 == secondary_admin)
            || (*caller1 == secondary_admin && *caller2 == admin)
        {
            // ok
        } else {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
    }

    fn require_multi_admin(env: &Env, caller1: &Address, caller2: &Address) {
        Self::require_multi_admin_identity(env, caller1, caller2);

        // Check if admin role has expired
        if let Some(expires_at) = env
            .storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::AdminExpiresAt)
        {
            if env.ledger().sequence() >= expires_at {
                soroban_sdk::panic_with_error!(&env, Error::AdminExpired);
            }
        }
    }


    /// Copy a Soroban `String` into a host `Bytes` value.
    fn soroban_string_to_bytes(env: &Env, value: &String) -> soroban_sdk::Bytes {
        let len = value.len() as usize;
        let mut buf = [0u8; 256];
        let copy_len = len.min(buf.len());
        value.copy_into_slice(&mut buf[..copy_len]);
        soroban_sdk::Bytes::from_slice(env, &buf[..copy_len])
    }

    fn generate_arbitration_case_id(env: &Env, course_id: &String) -> String {
        let _ = course_id; // course context is embedded via the ArbitrationCase storage key
        let key = DataKey2::ArbitrationCaseCounter;
        let counter: u32 = env.storage().persistent().get(&key).unwrap_or(1);
        let next_counter = counter
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        Self::persist(env, &key, &next_counter);

        let counter_digits = Self::counter_to_string(env, counter);
        let course_len = course_id.len() as usize;
        let counter_len = counter_digits.len() as usize;
        const SEPARATOR: &[u8] = b"-arb-";
        let total_len = course_len + SEPARATOR.len() + counter_len;

        let mut buf = [0u8; (Self::MAX_COURSE_ID_LEN as usize) + 5 + 10];
        if total_len > buf.len() {
            soroban_sdk::panic_with_error!(env, Error::InvalidCourseInput);
        }
        course_id.copy_into_slice(&mut buf[..course_len]);
        buf[course_len..course_len + SEPARATOR.len()].copy_from_slice(SEPARATOR);
        counter_digits.copy_into_slice(&mut buf[course_len + SEPARATOR.len()..total_len]);

        String::from_bytes(env, &buf[..total_len])
    }

    /// Record `enrollment_ref -> (student, course_id)` so the reference can be
    /// resolved by `get_enrollment_by_ref()`.
    fn index_enrollment_ref(
        env: &Env,
        enrollment_ref: &String,
        student: &Address,
        course_id: &String,
    ) {
        Self::persist(
            env,
            &DataKey::EnrollmentByRef(enrollment_ref.clone()),
            &(student.clone(), course_id.clone()),
        );
    }

    /// Generate a unique enrollment reference.
    fn generate_enrollment_ref(env: &Env) -> String {
        let key = DataKey::EnrollmentRefCounter;
        let counter: u32 = env
            .storage()
            .persistent()
            .get(&key)
            .or_else(|| env.storage().instance().get(&key))
            .unwrap_or(1);
        let next = counter
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        Self::persist(env, &key, &next);
        Self::counter_to_string(env, counter)
    }

    /// Split `total_amount` across the course's co-instructors according to
    /// their configured basis-point shares, then credit the remainder to the
    /// lead instructor. Returns the amount credited to the lead instructor.
    fn credit_instructor_shares(
        env: &Env,
        course: &Course,
        token: &Address,
        total_amount: i128,
    ) -> i128 {
        if total_amount <= 0 {
            return 0;
        }

        let mut distributed: i128 = 0;
        for co_instructor in course.co_instructors.iter() {
            if co_instructor.share_bps == 0 {
                continue;
            }

            let share_amount = total_amount
                .checked_mul(co_instructor.share_bps as i128)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow))
                / Self::MAX_SHARE_BPS as i128;

            if share_amount > 0 {
                Self::credit_instructor_earnings(
                    env,
                    &co_instructor.address,
                    token,
                    share_amount,
                );
                distributed = distributed.checked_add(share_amount).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                });
            }
        }

        if let Some(organization) = Self::read_organization_share(env, &course.id) {
            if organization.share_bps > 0 {
                let share_amount = total_amount
                    .checked_mul(organization.share_bps as i128)
                    .unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    })
                    / Self::MAX_SHARE_BPS as i128;
                if share_amount > 0 {
                    Self::credit_instructor_earnings(
                        env,
                        &organization.address,
                        &course.token,
                        share_amount,
                    );
                    distributed = distributed.checked_add(share_amount).unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    });
                }
            }
        }

        let lead_share = total_amount
            .checked_sub(distributed)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));

        if lead_share > 0 {
            Self::credit_instructor_earnings(env, &course.instructor, token, lead_share);
        }

        lead_share
    }

    /// Read-only mirror of the split performed by `credit_instructor_shares`.
    /// Returns every instructor payout for `total_amount` (lead instructor
    /// first, then co-instructors) so `student_enrolled` can carry the full
    /// breakdown as the single canonical enrollment event (#366).
    fn payout_breakdown(env: &Env, course: &Course, total_amount: i128) -> Vec<(Address, i128)> {
        let mut payouts: Vec<(Address, i128)> = Vec::new(env);
        if total_amount <= 0 {
            return payouts;
        }

        let mut distributed: i128 = 0;
        for co_instructor in course.co_instructors.iter() {
            if co_instructor.share_bps == 0 {
                continue;
            }
            let share_amount = total_amount
                .checked_mul(co_instructor.share_bps as i128)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow))
                / Self::MAX_SHARE_BPS as i128;
            if share_amount > 0 {
                payouts.push_back((co_instructor.address.clone(), share_amount));
                distributed = distributed.checked_add(share_amount).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                });
            }
        }

        if let Some(organization) = Self::read_organization_share(env, &course.id) {
            if organization.share_bps > 0 {
                let share_amount = total_amount
                    .checked_mul(organization.share_bps as i128)
                    .unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    })
                    / Self::MAX_SHARE_BPS as i128;
                if share_amount > 0 {
                    payouts.push_back((organization.address, share_amount));
                    distributed = distributed.checked_add(share_amount).unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    });
                }
            }
        }

        let lead_share = total_amount
            .checked_sub(distributed)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));
        if lead_share > 0 {
            payouts.push_front((course.instructor.clone(), lead_share));
        }
        payouts
    }
    /// Debit `total_amount` from the course's instructor split, taking each
    /// co-instructor's pro-rata share first and the remainder from the lead
    /// instructor. Used by refund paths so every recipient that was credited
    /// at enrollment is debited by the same amount.
    fn debit_instructor_shares(
        env: &Env,
        course: &Course,
        token: &Address,
        total_amount: i128,
    ) {
        if total_amount <= 0 {
            return;
        }

        let mut debited: i128 = 0;
        for co_instructor in course.co_instructors.iter() {
            if co_instructor.share_bps == 0 {
                continue;
            }

            let share_amount = total_amount
                .checked_mul(co_instructor.share_bps as i128)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow))
                / Self::MAX_SHARE_BPS as i128;

            if share_amount > 0 {
                Self::debit_instructor_earnings(
                    env,
                    &co_instructor.address,
                    token,
                    share_amount,
                );
                debited = debited.checked_add(share_amount).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                });
            }
        }

        if let Some(organization) = Self::read_organization_share(env, &course.id) {
            if organization.share_bps > 0 {
                let share_amount = total_amount
                    .checked_mul(organization.share_bps as i128)
                    .unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    })
                    / Self::MAX_SHARE_BPS as i128;
                if share_amount > 0 {
                    Self::debit_instructor_earnings(
                        env,
                        &organization.address,
                        &course.token,
                        share_amount,
                    );
                    debited = debited.checked_add(share_amount).unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    });
                }
            }
        }

        let lead_share = total_amount
            .checked_sub(debited)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));

        if lead_share > 0 {
            Self::debit_instructor_earnings(env, &course.instructor, token, lead_share);
        }
    }

    fn credit_instructor_earnings(env: &Env, instructor: &Address, token: &Address, amount: i128) {
        let key = DataKey::InstructorEarnings(instructor.clone(), token.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        let new_balance = current
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(env, &key, &new_balance);
        if new_balance > 0 {
            Self::add_instructor_earning_token(env, instructor, token);
        }
        // Update the token-scoped lifetime net earnings accumulator. The
        // counter is per-token so amounts denominated in different assets are
        // never added together (#645).
        let lifetime_key = DataKey::InstructorLifetimeEarnings(instructor.clone(), token.clone());
        let current_lifetime: i128 = env.storage().persistent().get(&lifetime_key).unwrap_or(0);
        let new_lifetime = current_lifetime
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(env, &lifetime_key, &new_lifetime);

        // Track total outstanding instructor earnings for this token across all instructors
        let outstanding_key = DataKey2::TotalInstructorEarnings(token.clone());
        let current_outstanding: i128 = env.storage().instance().get(&outstanding_key).unwrap_or(0);
        let new_outstanding = current_outstanding
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        env.storage()
            .instance()
            .set(&outstanding_key, &new_outstanding);
    }

    /// Migrate a course record written before newer Course fields were added.
    ///
    /// Call once for each course ID after upgrading. Both active and archived
    /// records are handled; repeating the call for a migrated course is safe.
    pub fn migrate_course_storage(env: Env, admin: Address, course_id: String) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "migrate_course_storage");

        let keys = [
            DataKey::Course(course_id.clone()),
            DataKey::ArchivedCourse(course_id.clone()),
        ];
        let mut found = false;
        for key in keys.iter() {
            if env.storage().persistent().has(key) {
                found = true;
                Self::migrate_course_record(&env, key);
            }
        }
        if !found {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotFound);
        }
    }


    /// Read an instructor's total course count.
    ///
    /// Reads the authoritative persistent counter first. For pre-migration
    /// deployments, falls back to the second-generation DataKey2 legacy key,
    /// then the original DataKey key. New writes must target the persistent
    /// key only. See `migrate_instructor_counters`.
    fn read_instructor_course_count(env: &Env, instructor: &Address) -> u32 {
        let key = DataKey2::InstructorCourseCountPersistent(instructor.clone());
        if let Some(count) = env.storage().persistent().get::<DataKey2, u32>(&key) {
            return count;
        }
        if let Some(count) = env
            .storage()
            .instance()
            .get::<DataKey2, u32>(&DataKey2::InstructorCourseCountLegacy(instructor.clone()))
        {
            return count;
        }
        env.storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::InstructorCourseCount(instructor.clone()))
            .unwrap_or(0)
    }

    /// Read an instructor's pending course count.
    ///
    /// Reads the authoritative persistent counter first. For pre-migration
    /// deployments, falls back to the second-generation DataKey2 legacy key,
    /// then the original DataKey key. New writes must target the persistent
    /// key only. See `migrate_instructor_counters`.
    fn read_instructor_pending_course_count(env: &Env, instructor: &Address) -> u32 {
        let key = DataKey2::InstructorPendingCountPersistent(instructor.clone());
        if let Some(count) = env.storage().persistent().get::<DataKey2, u32>(&key) {
            return count;
        }
        if let Some(count) = env
            .storage()
            .instance()
            .get::<DataKey2, u32>(&DataKey2::InstructorPendingCountLegacy(instructor.clone()))
        {
            return count;
        }
        env.storage()
            .instance()
            .get::<DataKey, u32>(&DataKey::InstructorPendingCourseCount(instructor.clone()))
            .unwrap_or(0)
    }

    /// Reconcile both generations of legacy instructor counters into the
    /// authoritative persistent keys. Persistent values always win; when a
    /// persistent value is absent, the second-generation DataKey2 legacy key
    /// takes precedence over the original DataKey key.
    ///
    /// Run as admin after upgrading, passing every address returned by
    /// `get_all_instructors` in simulated, transaction-safe batches. Legacy
    /// entries are removed only after the persistent value has been preserved.
    /// Re-running the migration is safe and does not overwrite persistent data.
    pub fn migrate_instructor_counters(env: Env, admin: Address, instructors: Vec<Address>) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "migrate_instructor_counters");

        for instructor in instructors.iter() {
            let course_key = DataKey2::InstructorCourseCountPersistent(instructor.clone());
            if !env.storage().persistent().has(&course_key) {
                let second_generation = DataKey2::InstructorCourseCountLegacy(instructor.clone());
                let legacy_count = env.storage().instance()
                    .get::<DataKey2, u32>(&second_generation)
                    .or_else(|| env.storage().instance().get::<DataKey, u32>(
                        &DataKey::InstructorCourseCount(instructor.clone()),
                    ));
                if let Some(count) = legacy_count {
                    Self::persist(&env, &course_key, &count);
                }
            }
            env.storage().instance()
                .remove(&DataKey2::InstructorCourseCountLegacy(instructor.clone()));
            env.storage().instance()
                .remove(&DataKey::InstructorCourseCount(instructor.clone()));

            let pending_key = DataKey2::InstructorPendingCountPersistent(instructor.clone());
            if !env.storage().persistent().has(&pending_key) {
                let second_generation = DataKey2::InstructorPendingCountLegacy(instructor.clone());
                let legacy_count = env.storage().instance()
                    .get::<DataKey2, u32>(&second_generation)
                    .or_else(|| env.storage().instance().get::<DataKey, u32>(
                        &DataKey::InstructorPendingCourseCount(instructor.clone()),
                    ));
                if let Some(count) = legacy_count {
                    Self::persist(&env, &pending_key, &count);
                }
            }
            env.storage().instance()
                .remove(&DataKey2::InstructorPendingCountLegacy(instructor.clone()));
            env.storage().instance()
                .remove(&DataKey::InstructorPendingCourseCount(instructor.clone()));
        }
    }


    fn refund_enrollment(
        env: &Env,
        course: &mut Course,
        student: &Address,
        refund_amount: Option<i128>,
    ) -> RefundBreakdown {
        let enrollment_key = DataKey::Enrollment(student.clone(), course.id.clone());
        let mut enrollment: Enrollment = env
            .storage()
            .persistent()
            .get(&enrollment_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentNotFound));

        // Use the split actually applied at enrollment time. For partial
        // refunds, preserve that ratio and assign rounding remainder to instructor.
        let actual_refund_amount = match refund_amount {
            Some(amount) => {
                if amount < 0 || amount > enrollment.amount_paid {
                    soroban_sdk::panic_with_error!(&env, Error::RefundAmountExceedsPaid);
                }
                amount
            }
            None => enrollment.amount_paid,
        };
        if course.total_checkpoints > 0 && enrollment.checkpoints_completed > 0 {
            let remaining_checkpoints = course
                .total_checkpoints
                .saturating_sub(enrollment.checkpoints_completed);
            let max_refundable = enrollment
                .amount_paid
                .checked_mul(remaining_checkpoints as i128)
                .map(|v| v / (course.total_checkpoints as i128))
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
            if actual_refund_amount > max_refundable {
                soroban_sdk::panic_with_error!(env, Error::RefundAmountExceedsPaid);
            }
        }
        let platform_refund = if enrollment.amount_paid == 0 {
            0
        } else {
            actual_refund_amount
                .checked_mul(enrollment.platform_amount)
                .map(|value| value / enrollment.amount_paid)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow))
        };
        let instructor_refund = actual_refund_amount
            .checked_sub(platform_refund)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));

        let payment_token = enrollment.payment_token.clone();
        let refund_recipient = Self::enrollment_payer(env, student, &course.id);
        let token_client = token::Client::new(env, &payment_token);
        if platform_refund > 0 {
            Self::pay_platform_refund(env, &payment_token, &refund_recipient, platform_refund);
        }
        if instructor_refund > 0 {
            Self::debit_instructor_shares(env, course, &payment_token, instructor_refund);
            token_client.transfer(
                &env.current_contract_address(),
                &refund_recipient,
                &instructor_refund,
            );
        }

        // Release any platform-fee commitment held by a pending refund request
        // for this enrollment (see `request_refund`). The archive path resolves
        // the request to `Approved` without re-releasing, so this is the only
        // place that frees the commitment for an archived enrollment.
        let request_key = DataKey::RefundRequest(student.clone(), course.id.clone());
        let has_pending_request = env
            .storage()
            .persistent()
            .get::<DataKey, RefundRequest>(&request_key)
            .map(|req| req.status == RefundStatus::Pending)
            .unwrap_or(false);
        if has_pending_request {
            Self::release_refund_reserve(env, &payment_token, enrollment.platform_amount);
        }

        let enrollment_was_paid = enrollment.amount_paid > 0;
        enrollment.is_refunded = true;
        let history_key = DataKey::EnrollmentHistory(student.clone(), course.id.clone());
        let mut history: Vec<Enrollment> = env
            .storage()
            .persistent()
            .get(&history_key)
            .unwrap_or_else(|| Vec::new(env));
        history.push_back(enrollment.clone());
        Self::persist(&env, &history_key, &history);
        env.storage().persistent().remove(&enrollment_key);
        Self::clear_enrollment_payer(env, student, &course.id);
        env.storage().persistent().remove(&DataKey3::InstallmentState(
            student.clone(),
            course.id.clone(),
        ));

        let mut stats = Self::read_course_stats(env, &course.id, course);
        if stats.active_enrollments > 0 {
            stats.active_enrollments -= 1;
            Self::write_course_stats(env, &course.id, &stats);
        }

        if enrollment_was_paid {
            Self::adjust_total_active_enrollments(env, false);
        }

        RefundBreakdown {
            refund_amount: actual_refund_amount,
            platform_refund,
            instructor_refund,
        }
    }

    /// Add to the per-token arbitration fee reserve.
    fn credit_arbitration_fees_held(env: &Env, token: &Address, amount: i128) {
        let key = DataKey2::ArbitrationFeesHeld(token.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        let new_balance = current
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(env, &key, &new_balance);
    }

    /// Release from the per-token arbitration fee reserve.
    fn debit_arbitration_fees_held(env: &Env, token: &Address, amount: i128) {
        let key = DataKey2::ArbitrationFeesHeld(token.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        if amount > current {
            soroban_sdk::panic_with_error!(&env, Error::InconsistentState);
        }
        let new_balance = current - amount;
        if new_balance == 0 {
            env.storage().persistent().remove(&key);
        } else {
            Self::persist(env, &key, &new_balance);
        }
    }

    /// Load an instructor's reputation stats, apply `f`, and persist the result.
    fn update_instructor_stats<F: FnOnce(&mut InstructorStats)>(
        env: &Env,
        instructor: &Address,
        f: F,
    ) {
        let key = DataKey::InstructorStats(instructor.clone());
        let mut stats: InstructorStats =
            env.storage()
                .persistent()
                .get(&key)
                .unwrap_or(InstructorStats {
                    total_students: 0,
                    total_completions: 0,
                    total_certificates: 0,
                });
        f(&mut stats);
       Self::persist(&env, &key, &stats);
    }

    /// Load reputation counters, defaulting to zeros when none are stored.
    fn read_instructor_reputation_stats(
        env: &Env,
        instructor: &Address,
    ) -> InstructorReputationStats {
        env.storage()
            .persistent()
            .get(&DataKey3::InstructorReputationStats(instructor.clone()))
            .unwrap_or_else(empty_instructor_reputation_stats)
    }

    /// Load reputation stats, apply `f`, and persist the result with TTL renewal.
    fn update_instructor_reputation_stats<F: FnOnce(&mut InstructorReputationStats)>(
        env: &Env,
        instructor: &Address,
        f: F,
    ) {
        let key = DataKey3::InstructorReputationStats(instructor.clone());
        let mut stats = Self::read_instructor_reputation_stats(env, instructor);
        f(&mut stats);
        Self::persist(env, &key, &stats);
    }

    fn increment_reputation_completion(env: &Env, instructor: &Address) {
        Self::update_instructor_reputation_stats(env, instructor, |s| {
            s.completions = s
                .completions
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        });
    }

    fn increment_reputation_refund(env: &Env, instructor: &Address) {
        Self::update_instructor_reputation_stats(env, instructor, |s| {
            s.refunds = s
                .refunds
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        });
    }

    fn increment_reputation_dispute_lost(env: &Env, instructor: &Address) {
        Self::update_instructor_reputation_stats(env, instructor, |s| {
            s.disputes_lost = s
                .disputes_lost
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        });
    }

    fn record_reputation_rating(env: &Env, instructor: &Address, stars: u32) {
        Self::update_instructor_reputation_stats(env, instructor, |s| {
            s.rating_count = s
                .rating_count
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
            s.rating_sum = s
                .rating_sum
                .checked_add(stars)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        });
    }

    // ============================================================
    // FEE & RISK MANAGEMENT
    // ============================================================

    /// Admin configures revenue tiers. Thresholds must strictly increase and
    /// fee rates must be non-increasing as lifetime revenue grows.
    pub fn set_instructor_fee_tiers(
        env: Env,
        admin: Address,
        tiers: Vec<InstructorFeeTier>,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_instructor_fee_tiers");
        if tiers.len() > 16 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidFeeConfig);
        }
        let mut previous_threshold = -1i128;
        let mut previous_fee = 10001u32;
        for tier in tiers.iter() {
            if tier.minimum_lifetime_revenue < 0
                || tier.minimum_lifetime_revenue <= previous_threshold
                || tier.fee_bps > 10000
                || tier.fee_bps > previous_fee
            {
                soroban_sdk::panic_with_error!(&env, Error::InvalidFeeConfig);
            }
            previous_threshold = tier.minimum_lifetime_revenue;
            previous_fee = tier.fee_bps;
        }
        env.storage().instance().set(&DataKey2::InstructorFeeTiers, &tiers);
        env.events().publish(
            (Symbol::new(&env, "instructor_fee_tiers_updated"), admin),
            tiers,
        );
    }

    /// Return the tier applicable to an instructor's lifetime revenue in `token`.
    pub fn get_instructor_fee_tier(
        env: Env,
        instructor: Address,
        token: Address,
    ) -> Option<InstructorFeeTier> {
        Self::instructor_fee_tier(&env, &instructor, &token)
    }

    fn instructor_fee_tier(
        env: &Env,
        instructor: &Address,
        token: &Address,
    ) -> Option<InstructorFeeTier> {
        let revenue: i128 = env.storage().persistent()
            .get(&DataKey::InstructorLifetimeEarnings(instructor.clone(), token.clone()))
            .unwrap_or(0);
        let tiers: Vec<InstructorFeeTier> = env.storage().instance()
            .get(&DataKey2::InstructorFeeTiers).unwrap_or(Vec::new(env));
        let mut selected = None;
        for tier in tiers.iter() {
            if revenue >= tier.minimum_lifetime_revenue {
                selected = Some(tier);
            } else {
                break;
            }
        }
        selected
    }

    /// Set an instructor's zero-fee promotion. The deadline is exclusive;
    /// None cancels it. All enrollment fees (including risk/floors) are waived.
    pub fn set_instructor_fee_holiday(
        env: Env,
        admin: Address,
        instructor: Address,
        until_ledger: Option<u32>,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_instructor_fee_holiday");
        if let Some(deadline) = until_ledger {
            if deadline <= env.ledger().sequence() {
                soroban_sdk::panic_with_error!(&env, Error::InvalidFeeConfig);
            }
        }
        let key = DataKey2::InstructorFeeHoliday(instructor.clone());
        match until_ledger {
            Some(deadline) => Self::persist(&env, &key, &deadline),
            None => env.storage().persistent().remove(&key),
        }
        env.events().publish(
            (Symbol::new(&env, "fee_holiday_set"), instructor),
            (admin, until_ledger),
        );
    }

    /// Return the active exclusive deadline, or None once expired/cancelled.
    pub fn get_instructor_fee_holiday(env: Env, instructor: Address) -> Option<u32> {
        let key = DataKey2::InstructorFeeHoliday(instructor);
        let deadline: Option<u32> = env.storage().persistent().get(&key);
        match deadline {
            Some(deadline) if env.ledger().sequence() < deadline => {
                Self::extend_persistent_ttl_if_exists(&env, &key);
                Some(deadline)
            }
            _ => None,
        }
    }

    /// Admin sets or updates the per-token fee configuration.
    /// `fee_bps` (0-10000): e.g. 2000 = 20%, 500 = 5%, 0 = free.
    pub fn set_fee_config(env: Env, admin: Address, token: Address, fee_bps: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_fee_config");

        if fee_bps > 10000 {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }
        Self::validate_fee_bps_with_risk(&env, fee_bps, &Self::risk_fee_config(&env));

        // Reject tokens that are not on the approved list — a per-token fee
        // override for an unapproved token would be dead configuration that
        // is easy to mistake for a live one.
        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(token.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved);
        }
        let old_fee_bps: Option<u32> = env
            .storage()
            .instance()
            .get::<DataKey, FeeConfig>(&DataKey::FeeConfig(token.clone()))
            .map(|c| c.fee_bps);

        let config = FeeConfig { fee_bps };
        env.storage()
            .instance()
            .set(&DataKey::FeeConfig(token.clone()), &config);

        env.events().publish(
            (Symbol::new(&env, "fee_config_updated"), admin.clone()),
            (token, old_fee_bps, fee_bps),
        );
    }

    /// Admin removes the per-token fee configuration override so the token
    /// goes back to following the platform default fee (`DefaultFee`).
    /// Removing a non-existent override is a no-op.
    pub fn remove_fee_config(env: Env, admin: Address, token: Address) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "remove_fee_config");

        env.storage()
            .instance()
            .remove(&DataKey::FeeConfig(token.clone()));

        env.events().publish(
            (Symbol::new(&env, "fee_config_removed"), admin.clone()),
            (admin, token, env.ledger().sequence()),
        );
    }

    /// Get the per-token fee configuration. Returns the platform default
    /// (converted to bps) if no per-token override has been set.
    pub fn get_fee_config(env: Env, token: Address) -> FeeConfig {
        // Prefer a per-token override; fall back to the platform default
        // fee percentage (stored as `DefaultFee`) converted to basis points.
        if let Some(cfg) = env
            .storage()
            .instance()
            .get::<DataKey, FeeConfig>(&DataKey::FeeConfig(token))
        {
            cfg
        } else {
            let default_pct: u32 = Self::default_fee_pct(&env);
            let fee_bps = match default_pct.checked_mul(100) {
                Some(value) => value,
                None => soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig),
            };
            FeeConfig { fee_bps }
        }
    }

    /// Admin sets the arbitration fee configuration for a token — the minimum
    /// fee (in the token's stroops) required to escalate a dispute to
    /// arbitration. Fees are configured per token so tokens with different
    /// decimals and values can each have an appropriate fee.
    pub fn set_arbitration_fee_config(
        env: Env,
        admin: Address,
        token: Address,
        fee_per_case: i128,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_arbitration_fee_config");

        if fee_per_case < 0 {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }

        let config = ArbitrationFeeConfig { fee_per_case };
        env.storage()
            .instance()
            .set(&DataKey2::ArbitrationFeeConfig(token.clone()), &config);

        env.events().publish(
            (
                Symbol::new(&env, "arbitration_fee_config_updated"),
                admin.clone(),
            ),
            (token, fee_per_case),
        );
    }

    /// Get the arbitration fee configuration for a token.
    pub fn get_arbitration_fee_config(env: Env, token: Address) -> ArbitrationFeeConfig {
        env.storage()
            .instance()
            .get(&DataKey2::ArbitrationFeeConfig(token))
            .unwrap_or(ArbitrationFeeConfig { fee_per_case: 0 })
    }

    /// Get the total arbitration fees currently held by the contract for a token.
    /// These funds are reserved for pending arbitration cases and are not
    /// available for instructor withdrawals or emergency sweeps.
    pub fn get_arbitration_fees_held(env: Env, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey2::ArbitrationFeesHeld(token))
            .unwrap_or(0)
    }

    /// Admin enables or disables risk-based fee surcharge pricing.
    pub fn set_risk_config_enabled(env: Env, admin: Address, enabled: bool) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_risk_config_enabled");
        env.storage()
            .instance()
            .set(&DataKey::RiskConfigEnabled, &enabled);

        env.events().publish(
            (Symbol::new(&env, "risk_config_toggled"), admin.clone()),
            (admin, enabled, env.ledger().sequence()),
        );
    }

    /// Check if risk-based fee pricing is enabled.
    pub fn is_risk_config_enabled(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::RiskConfigEnabled)
            .unwrap_or(false)
    }

    /// Returns `true` if the platform is currently paused, `false` otherwise.
    ///
    /// `PlatformPaused` is set by `__constructor` and toggled by `pause_platform()` /
    /// `unpause_platform()`. This view lets callers discover the paused state
    /// without attempting an enrollment or reading raw storage.
    pub fn is_platform_paused(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::PlatformPaused)
            .unwrap_or(false)
    }

    /// Admin sets the risk fee configuration — parameters that determine
    /// surcharges based on payment size, customer history, and currency.
    ///
    /// # Panics
    /// - If `large_payment_threshold` is negative
    /// - If any surcharge exceeds 10000 bps (100%)
    /// - If the platform default fee plus all three surcharges exceeds
    ///   10000 bps, i.e. the worst case where every surcharge applies. A
    ///   per-token fee override is not known here, so `compute_fee_breakdown`
    ///   still caps the effective fee at 10000 bps at payment time.
    pub fn set_risk_fee_config(
        env: Env,
        admin: Address,
        large_payment_surcharge_bps: u32,
        large_payment_threshold: i128,
        new_customer_surcharge_bps: u32,
        btc_eth_surcharge_bps: u32,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_risk_fee_config");

        if large_payment_threshold < 0 {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }
        if large_payment_surcharge_bps > Self::MAX_FEE_BPS {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }
        if new_customer_surcharge_bps > Self::MAX_FEE_BPS {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }
        if btc_eth_surcharge_bps > Self::MAX_FEE_BPS {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }

        let default_fee_bps: u32 = Self::default_fee_pct(&env) * 100;

        let config = RiskFeeConfig {
            large_payment_surcharge_bps,
            large_payment_threshold,
            new_customer_surcharge_bps,
            btc_eth_surcharge_bps,
        };
        Self::validate_fee_bps_with_risk(&env, default_fee_bps, &config);
        env.storage()
            .instance()
            .set(&DataKey::RiskFeeConfig, &config);

        env.events().publish(
            (Symbol::new(&env, "risk_fee_config_updated"), admin.clone()),
            (
                large_payment_surcharge_bps,
                large_payment_threshold,
                new_customer_surcharge_bps,
                btc_eth_surcharge_bps,
            ),
        );
    }

    /// Get the current risk fee configuration.
    ///
    /// Returns the stored configuration, or the default configuration when
    /// none has been set. Risk scoring and fee deduction use this same value,
    /// so quotes and charges always agree.
    pub fn get_risk_fee_config(env: Env) -> RiskFeeConfig {
        Self::risk_fee_config(&env)
    }

    /// Internal accessor for the stored `RiskFeeConfig`, falling back to the
    /// default configuration when none has been set.
    fn risk_fee_config(env: &Env) -> RiskFeeConfig {
        env.storage()
            .instance()
            .get(&DataKey::RiskFeeConfig)
            .unwrap_or(RiskFeeConfig {
                large_payment_surcharge_bps: 0,
                large_payment_threshold: 1_000_000_000_000, // $100k
                new_customer_surcharge_bps: 0,
                btc_eth_surcharge_bps: 0,
            })
    }

    fn validate_fee_bps_with_risk(env: &Env, base_fee_bps: u32, risk: &RiskFeeConfig) {
        let worst_case_bps = base_fee_bps
            .checked_add(risk.large_payment_surcharge_bps)
            .and_then(|total| total.checked_add(risk.new_customer_surcharge_bps))
            .and_then(|total| total.checked_add(risk.btc_eth_surcharge_bps))
            .unwrap_or(u32::MAX);
        if worst_case_bps > Self::MAX_FEE_BPS {
            soroban_sdk::panic_with_error!(env, Error::InvalidFeeConfig);
        }
    }

    /// Calculate a risk score and surcharge for a student's payment in `token`.
    ///
    /// The `is_new_customer` / `is_btc_eth` risk flags are derived from
    /// on-chain state via `resolve_risk_flags()` — the same helper that
    /// enroll()/re_enroll() use — rather than trusted from the caller, so
    /// the preview always matches what enrollment actually charges.
    ///
    /// # Arguments
    /// - `student` — the student who would make the payment
    /// - `token` — the payment token address
    /// - `payment_amount` — the payment amount in stroops
    ///
    /// Returns a `RiskScore` with score (0-100) and surcharge_bps to add.
    /// Disabled risk pricing yields zero; otherwise the stored or default config applies.
    pub fn calculate_risk_score(
        env: Env,
        student: Address,
        token: Address,
        payment_amount: i128,
    ) -> RiskScore {
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(&env, &student, &token);
        Self::risk_score_internal(&env, payment_amount, is_new_customer, is_btc_eth)
    }

    /// Calculate the effective fee for a student's payment, applying
    /// risk-based surcharges. This generic quote has no instructor context;
    /// use `quote_enrollment()` to include instructor fee holidays.
    ///
    /// # Arguments
    /// - `student` — the student who would make the payment
    /// - `token` — the token address (for per-token fee config)
    /// - `payment_amount` — the payment amount in stroops
    ///
    /// Returns a `RiskFeeApplied` struct with the full fee breakdown.
    pub fn get_effective_fee_for_payment(
        env: Env,
        student: Address,
        token: Address,
        payment_amount: i128,
    ) -> RiskFeeApplied {
        if payment_amount < 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPrice);
        }
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(&env, &student, &token);
        Self::compute_fee_breakdown(
            &env,
            &token,
            payment_amount,
            None,
            None,
            student,
            is_new_customer,
            is_btc_eth,
            None,
        )
    }

    /// Single source of truth for the `(is_new_customer, is_btc_eth)` risk
    /// flags applied to a student's payment in `token`. Used by both
    /// `get_effective_fee_for_payment` and enroll()/re_enroll(), so a quote
    /// can never diverge from the actual charge.
    ///
    fn resolve_risk_flags(env: &Env, student: &Address, token: &Address) -> (bool, bool) {
        (
            Self::get_student_enrollment_count_internal(env, student) == 0,
            Self::is_btc_eth_token_internal(env, token),
        )
    }

    /// Computes the risk score and total surcharge (bps) for a payment.
    /// Surcharges only apply when risk pricing is enabled and a
    /// `RiskFeeConfig` is available (stored override or the default).
    fn risk_score_internal(
        env: &Env,
        payment_amount: i128,
        is_new_customer: bool,
        is_btc_eth: bool,
    ) -> RiskScore {
        let enabled: bool = env
            .storage()
            .instance()
            .get(&DataKey::RiskConfigEnabled)
            .unwrap_or(false);
        // Same config source as `get_risk_fee_config()`: stored override,
        // otherwise the default, so quotes and charges stay in sync.
        let config: Option<RiskFeeConfig> = Some(Self::get_risk_fee_config(env.clone()));

        let (score, surcharge_bps) = risk_surcharge(
            enabled,
            config.as_ref(),
            payment_amount,
            is_new_customer,
            is_btc_eth,
        );

        RiskScore {
            score,
            surcharge_bps,
        }
    }

    /// Computes the full fee breakdown for a payment: per-token base fee
    /// (falling back to `DefaultFee`) plus any risk surcharge, capped at
    /// 100%. Shared by `deduct_fee()` and `get_effective_fee_for_payment()`.
    ///
    /// A course fee floor applies after computing the live fee.
    fn compute_fee_breakdown(
        env: &Env,
        token: &Address,
        payment_amount: i128,
        course_fee_override_bps: Option<u32>,
        _course_id: Option<String>,
        _student: Address,
        is_new_customer: bool,
        is_btc_eth: bool,
        instructor: Option<&Address>,
    ) -> RiskFeeApplied {
        let configured_fee_bps = Self::get_fee_config(env.clone(), token.clone()).fee_bps;
        let base_fee_bps = instructor
            .and_then(|instructor| Self::instructor_fee_tier(env, instructor, token))
            .map(|tier| tier.fee_bps)
            .unwrap_or(configured_fee_bps);

        if payment_amount <= 0 {
            return RiskFeeApplied {
                payment_amount,
                base_fee_bps,
                risk_surcharge_bps: 0,
                effective_fee_bps: base_fee_bps,
                platform_fee: 0,
            };
        }

        let risk_surcharge_bps =
            Self::risk_score_internal(env, payment_amount, is_new_customer, is_btc_eth)
                .surcharge_bps;

        // Cap at 100% (10000 bps)
        let effective_fee_bps = base_fee_bps.saturating_add(risk_surcharge_bps).min(10000);

        // Compute platform fee: amount * effective_bps / 10000. Both the
        // quote and the charge use this helper, so overflow always panics
        // with the same message instead of silently quoting a zero fee.
        let mut platform_fee = Self::compute_fee_amount(env, payment_amount, effective_fee_bps);
        if let Some(override_bps) = course_fee_override_bps {
            platform_fee =
                platform_fee.max(Self::compute_fee_amount(env, payment_amount, override_bps));
        }

        RiskFeeApplied {
            payment_amount,
            base_fee_bps,
            risk_surcharge_bps,
            effective_fee_bps,
            platform_fee,
        }
    }

    /// Single overflow-checked fee multiplication: `amount * fee_bps / 10000`.
    /// Panicking (rather than falling back to zero) keeps quotes honest: if a
    /// charge cannot be computed, the quote must fail too.
    fn compute_fee_amount(env: &Env, amount: i128, fee_bps: u32) -> i128 {
        amount
            .checked_mul(fee_bps as i128)
            .map(|v| v / 10000)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow))
    }

    /// Compute and deduct the platform fee from a payment amount.
    /// Uses per-token fee configuration if set, otherwise falls back to
    /// the global `DefaultFee`. Applies risk-based surcharges when the
    /// risk pricing config is enabled.
    ///
    /// # Arguments
    /// - `env`        — the contract environment
    /// - `token`      — the payment token address
    /// - `amount`     — the total payment amount (in stroops)
    /// - `course_fee_override_bps` — the course's fee waiver or positive fee floor
    /// - `is_new_customer` — whether the student has no prior enrollments
    /// - `is_btc_eth` — whether the token is BTC/ETH (higher volatility)
    ///
    /// Returns `(net_amount, fee_amount)` where `net_amount + fee_amount == amount`.
    fn deduct_fee(
        env: &Env,
        token: &Address,
        amount: i128,
        course_fee_override_bps: Option<u32>,
        course_id: Option<String>,
        student: Address,
        is_new_customer: bool,
        is_btc_eth: bool,
        instructor: Option<&Address>,
    ) -> (i128, i128) {
        let (net_amount, platform_fee, breakdown) = Self::calculate_enrollment_split(
            env,
            token,
            amount,
            course_fee_override_bps,
            course_id,
            student,
            is_new_customer,
            is_btc_eth,
            instructor,
        );

        if let Some(breakdown) = breakdown {
            // Publish RiskFeeApplied event when a risk surcharge was applied.
            if breakdown.risk_surcharge_bps > 0 {
                env.events().publish(
                    (
                        Symbol::new(env, "risk_fee_applied"),
                        token.clone(),
                    ),
                    breakdown,
                );
            }
        }

        (net_amount, platform_fee)
    }

    fn calculate_enrollment_split(
        env: &Env,
        token: &Address,
        amount: i128,
        course_fee_override_bps: Option<u32>,
        course_id: Option<String>,
        student: Address,
        is_new_customer: bool,
        is_btc_eth: bool,
        instructor: Option<&Address>,
    ) -> (i128, i128, Option<RiskFeeApplied>) {
        if amount <= 0 {
            return (0, 0, None);
        }
        if course_fee_override_bps == Some(0) {
            return (amount, 0, None);
        }

        if instructor
            .and_then(|address| Self::get_instructor_fee_holiday(env.clone(), address.clone()))
            .is_some()
        {
            return (amount, 0, None);
        }

        let breakdown = Self::compute_fee_breakdown(
            env,
            token,
            amount,
            course_fee_override_bps,
            course_id,
            student,
            is_new_customer,
            is_btc_eth,
            instructor,
        );
        let platform_fee = breakdown.platform_fee;
        let net_amount = amount - platform_fee;

        (net_amount, platform_fee, Some(breakdown))
    }

    /// Escalate a dispute to arbitration. The caller must pay the
    /// arbitration fee (set via `set_arbitration_fee_config`).
    /// The fee is transferred from the caller to the contract and held
    /// until the arbitration is resolved. The generated unique case ID is
    /// included in the escalation event. Enrolled students and the
    /// instructor may escalate disputes while a course is Active, Paused,
    /// or Archived.
    pub fn escalate_to_arbitration(env: Env, caller: Address, course_id: String) {
        Self::require_not_paused(&env);
        caller.require_auth();

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let config: ArbitrationFeeConfig =
            Self::get_arbitration_fee_config(env.clone(), course.token.clone());

        if config.fee_per_case <= 0 {
            soroban_sdk::panic_with_error!(&env, Error::ArbitrationCaseNotOpen);
        }

        // Only an enrolled student (current or historical) or the course
        // instructor may open a dispute on a course.
        let is_instructor = caller == course.instructor;
        let is_current_student = env
            .storage()
            .persistent()
            .has(&DataKey::Enrollment(caller.clone(), course_id.clone()));
        let is_historical_student = env.storage().persistent().has(&DataKey::EnrollmentHistory(
            caller.clone(),
            course_id.clone(),
        ));

        if !is_instructor && !is_current_student && !is_historical_student {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }

        if course.status != CourseStatus::Active
            && course.status != CourseStatus::Paused
            && course.status != CourseStatus::Archived
        {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotActive);
        }

        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(course.token.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved);
        }

        // Reject duplicate open cases for the same (caller, course_id) pair.
        let case_key = ArbitrationCaseKey {
            caller: caller.clone(),
            course_id: course_id.clone(),
        };
        if env.storage().persistent().has(&case_key) {
            let existing: ArbitrationCase = env
                .storage()
                .persistent()
                .get(&case_key)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            if existing.status == DisputeStatus::Open {
                soroban_sdk::panic_with_error!(&env, Error::ArbitrationCaseNotOpen);
            }
        }

        let token_client = token::Client::new(&env, &course.token);
        token_client.transfer(
            &caller,
            &env.current_contract_address(),
            &config.fee_per_case,
        );

        // Track the fee separately from instructor earnings and platform funds
        // so it can be released only through arbitration resolution.
        Self::credit_arbitration_fees_held(&env, &course.token, config.fee_per_case);

        let case_id = Self::generate_arbitration_case_id(&env, &course_id);
        let opened_at_ledger = env.ledger().sequence();
        let resolution_deadline_ledger =
            opened_at_ledger.saturating_add(Self::ARBITRATION_RESOLUTION_DEADLINE_LEDGERS);

        let record = ArbitrationCase {
            case_id: case_id.clone(),
            caller: caller.clone(),
            course_id: course_id.clone(),
            instructor: course.instructor.clone(),
            token: course.token.clone(),
            fee_paid: config.fee_per_case,
            opened_at_ledger,
            resolution_deadline_ledger,
            status: DisputeStatus::Open,
        };

        Self::persist(&env, &case_key, &record);

        // Track total outstanding arbitration fees for this token
        let arb_key = DataKey2::TotalArbitrationFees(course.token.clone());
        let current_arb: i128 = env.storage().instance().get(&arb_key).unwrap_or(0);
        let new_arb = current_arb
            .checked_add(config.fee_per_case)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        env.storage().instance().set(&arb_key, &new_arb);

        env.events().publish(
            (
                Symbol::new(&env, "dispute_escalated"),
                course_id.clone(),
                case_id,
            ),
            (caller, course_id, config.fee_per_case),
        );
    }

    /// Retrieve a persistent arbitration case record.
    ///
    /// Returns `None` if no case has been opened for this (caller, course_id) pair.
    pub fn get_arbitration_case(
        env: Env,
        caller: Address,
        course_id: String,
    ) -> Option<ArbitrationCase> {
        env.storage()
            .persistent()
            .get(&ArbitrationCaseKey { caller, course_id })
    }

    /// Admin function to resolve an open arbitration case and disburse the fee.
    ///
    /// - `for_student = true`  — refund the fee to the original caller (student won).
    /// - `for_student = false` — transfer the fee to the course instructor (instructor won).
    ///
    /// Panics if the case does not exist or is not `Open`.
    pub fn resolve_arbitration(
        env: Env,
        admin: Address,
        caller: Address,
        course_id: String,
        for_student: bool,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "resolve_arbitration");
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if Self::get_course_internal(&env, &course_id).is_none() {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotFound);
        }

        let case_key = ArbitrationCaseKey {
            caller: caller.clone(),
            course_id: course_id.clone(),
        };
        let mut case: ArbitrationCase = env
            .storage()
            .persistent()
            .get(&case_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArbitrationCaseNotFound));

        if case.status != DisputeStatus::Open {
            soroban_sdk::panic_with_error!(&env, Error::ArbitrationCaseNotOpen);
        }

        let token_client = token::Client::new(&env, &case.token);

        // Release the reserved fee from tracked arbitration funds before
        // paying it out, so held balances always match open cases.
        Self::release_arbitration_fee(&env, &case.token, case.fee_paid);

        if for_student {
            // Refund the fee to the student who escalated.
            token_client.transfer(
                &env.current_contract_address(),
                &case.caller,
                &case.fee_paid,
            );
            case.status = DisputeStatus::ResolvedForStudent;
        } else {
            // Pay the fee to the instructor.
            token_client.transfer(
                &env.current_contract_address(),
                &case.instructor,
                &case.fee_paid,
            );
            case.status = DisputeStatus::ResolvedForInstructor;
        }

        // A student-win resolution is a lost dispute for the course instructor
        // and lowers that instructor's reputation score.
        if for_student {
            Self::increment_reputation_dispute_lost(&env, &case.instructor);
        }

        Self::persist(&env, &case_key, &case);

        env.events().publish(
            (Symbol::new(&env, "arbitration_resolved"), course_id.clone()),
            (caller, course_id, for_student, admin),
        );
    }

    /// Permissionlessly close an open arbitration case after its resolution
    /// deadline has passed.
    ///
    /// Default outcome: the escrowed arbitration fee is refunded to `case.caller`
    /// so funds cannot remain locked indefinitely if no arbitrator acts.
    pub fn close_stale_arbitration(env: Env, caller: Address, course_id: String) {
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let case_key = ArbitrationCaseKey {
            caller: caller.clone(),
            course_id: course_id.clone(),
        };
        let mut case: ArbitrationCase = env
            .storage()
            .persistent()
            .get(&case_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArbitrationError));

        if case.status != DisputeStatus::Open {
            soroban_sdk::panic_with_error!(&env, Error::ArbitrationError);
        }

        if env.ledger().sequence() < case.resolution_deadline_ledger {
            soroban_sdk::panic_with_error!(&env, Error::ArbitrationError);
        }

        Self::release_arbitration_fee(&env, &case.token, case.fee_paid);

        let token_client = token::Client::new(&env, &case.token);
        token_client.transfer(
            &env.current_contract_address(),
            &case.caller,
            &case.fee_paid,
        );
        case.status = DisputeStatus::ClosedStale;

        Self::persist(&env, &case_key, &case);

        env.events().publish(
            (
                Symbol::new(&env, "arbitration_stale_closed"),
                course_id.clone(),
            ),
            (caller, course_id, case.fee_paid, env.ledger().sequence()),
        );
    }

    fn release_arbitration_fee(env: &Env, token: &Address, fee_paid: i128) {
        Self::debit_arbitration_fees_held(env, token, fee_paid);

        let arb_key = DataKey2::TotalArbitrationFees(token.clone());
        let current_arb: i128 = env.storage().instance().get(&arb_key).unwrap_or(0);
        let new_arb = current_arb.saturating_sub(fee_paid);
        if new_arb == 0 {
            env.storage().instance().remove(&arb_key);
        } else {
            env.storage().instance().set(&arb_key, &new_arb);
        }
    }

    /// Return the current circuit-breaker failure count for `course_id` and emit an event.
    pub fn get_course_failure_count(env: Env, course_id: String) -> u32 {
        let count: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::CourseFailureCount(course_id.clone()))
            .unwrap_or(0);
        env.events().publish(
            (
                Symbol::new(&env, "circuit_breaker_checked"),
                course_id.clone(),
            ),
            (course_id, count, env.ledger().sequence()),
        );
        count
    }

    /// Admin function to reset a course's circuit-breaker failure counter without unpausing it.
    pub fn reset_circuit_breaker(env: Env, admin: Address, course_id: String) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "reset_circuit_breaker");
        Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let failure_key = DataKey::CourseFailureCount(course_id.clone());
        let previous_count: u32 = env.storage().persistent().get(&failure_key).unwrap_or(0);
        Self::persist(&env, &failure_key, &0u32);

        env.events().publish(
            (Symbol::new(&env, "circuit_breaker_reset"), course_id.clone()),
            (course_id, admin, previous_count, env.ledger().sequence()),
        );
    }


    // ----------------------------------------------------------
    // WAITLIST MANAGEMENT
    // ----------------------------------------------------------

    /// Student joins the waitlist for a course that has reached capacity.
    /// When a spot opens up (via refund or enrollment expiry), the first
    /// eligible waitlisted student is dequeued and notified via a
    /// `waitlist_promoted` event so they can self-enroll.
    ///
    /// # Arguments
    /// - `student`   — student's address (must sign)
    /// - `course_id` — the course to join waitlist for
    pub fn join_waitlist(env: Env, student: Address, course_id: String) {
        Self::require_not_paused(&env);
        student.require_auth();

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if Self::is_student_blocked_internal(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }

        if Self::is_admin(&env, &student) {
            soroban_sdk::panic_with_error!(&env, Error::EntryRestricted);
        }

        if student == course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::EntryRestricted);
        }

        if course.status != CourseStatus::Active {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotActive);
        }

        // Cannot join waitlist if already enrolled
        if env
            .storage()
            .persistent()
            .has(&DataKey::Enrollment(student.clone(), course_id.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::AlreadyEnrolled);
        }

        // Check if course is at capacity
        if let Some(cap) = course.max_capacity {
            let count = match course.capacity_mode {
                CapacityMode::Lifetime => course.total_enrollments,
                CapacityMode::Concurrent => course.active_enrollments,
            };
            if count < cap {
                soroban_sdk::panic_with_error!(&env, Error::WaitlistNotAtCapacity);
            }
        } else {
            soroban_sdk::panic_with_error!(&env, Error::WaitlistNotAtCapacity);
        }

        let waitlist_key = DataKey::CourseWaitlist(course_id.clone());
        let mut waitlist: Vec<Address> = env
            .storage()
            .persistent()
            .get(&waitlist_key)
            .unwrap_or_else(|| Vec::new(&env));

        // Check if student is already on waitlist
        for i in 0..waitlist.len() {
            let entry = waitlist
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            if entry == student {
                soroban_sdk::panic_with_error!(&env, Error::WaitlistAlreadyJoined);
            }
        }

        if waitlist.len() >= Self::MAX_WAITLIST_ENTRIES {
            soroban_sdk::panic_with_error!(&env, Error::WaitlistFull);
        }

        waitlist.push_back(student.clone());
        Self::persist(&env, &waitlist_key, &waitlist);

        env.events().publish(
            (Symbol::new(&env, "waitlist_joined"), course_id.clone()),
            (student, course_id),
        );
    }

    /// Student leaves the waitlist for a course.
    ///
    /// # Arguments
    /// - `student`   — student's address (must sign)
    /// - `course_id` — the course to leave waitlist for
    pub fn leave_waitlist(env: Env, student: Address, course_id: String) {
        Self::require_not_paused(&env);
        student.require_auth();

        if Self::get_course_internal(&env, &course_id).is_none() {
            soroban_sdk::panic_with_error!(&env, Error::CourseNotFound);
        }

        let waitlist_key = DataKey::CourseWaitlist(course_id.clone());
        let waitlist: Vec<Address> = env
            .storage()
            .persistent()
            .get(&waitlist_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::WaitlistEntryNotFound));

        let mut found_index: Option<u32> = None;
        for i in 0..waitlist.len() {
            let entry = waitlist
                .get(i)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InconsistentState));
            if entry == student {
                found_index = Some(i);
                break;
            }
        }

        let Some(found_idx) = found_index else {
            soroban_sdk::panic_with_error!(&env, Error::WaitlistEntryNotFound);
        };

        // Remove student from waitlist by creating a new vec without them
        let mut new_waitlist = Vec::new(&env);
        for i in 0..waitlist.len() {
            if i != found_idx {
                new_waitlist.push_back(waitlist.get(i).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::InconsistentState)
                }));
            }
        }

        if !new_waitlist.is_empty() {
            Self::persist(&env, &waitlist_key, &new_waitlist);
        } else {
            env.storage().persistent().remove(&waitlist_key);
        }

        env.events().publish(
            (Symbol::new(&env, "waitlist_left"), course_id.clone()),
            (student, course_id),
        );
    }

    /// Get the waitlist for a course.
    ///
    /// # Arguments
    /// - `course_id` — the course to get waitlist for
    ///
    /// # Returns
    /// Ordered list of student addresses on the waitlist (first = next to be promoted)
    /// Returns `None` if the course or its waitlist does not exist.
    pub fn get_waitlist(env: Env, course_id: String) -> Option<Vec<Address>> {
        Self::get_course_internal(&env, &course_id)?;
        let waitlist_key = DataKey::CourseWaitlist(course_id);
        env.storage().persistent().get(&waitlist_key)
    }

    /// Internal helper to notify the first eligible waitlisted student
    /// (`waitlist_promoted` event) when capacity opens via a refund or enrollment
    /// expiry so they can self-enroll.
    fn promote_from_waitlist(env: &Env, course_id: &String) {
        let waitlist_key = DataKey::CourseWaitlist(course_id.clone());
        let waitlist: Option<Vec<Address>> = env.storage().persistent().get(&waitlist_key);

        if let Some(list) = waitlist {
            if !list.is_empty() {
                // Skip stale entries: students who are already enrolled, blocked,
                // or whose enrollment record was otherwise cleaned up. Collect
                // remaining (non-stale, not-yet-promoted) entries.
                let mut remaining = Vec::new(env);
                let mut promoted: Option<Address> = None;

                for i in 0..list.len() {
                    let candidate = list.get(i).unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(env, Error::InconsistentState)
                    });

                    if promoted.is_some() {
                        // Already found someone to promote; keep the rest.
                        remaining.push_back(candidate);
                        continue;
                    }

                    let already_enrolled = env
                        .storage()
                        .persistent()
                        .has(&DataKey::Enrollment(candidate.clone(), course_id.clone()));
                    let is_blocked = Self::is_student_blocked_internal(env, &candidate);

                    if already_enrolled || is_blocked {
                        // Stale entry — drop it silently.
                        continue;
                    }

                    // This candidate gets the slot.
                    promoted = Some(candidate);
                }

                if !remaining.is_empty() {
                    Self::persist(env, &waitlist_key, &remaining);
                } else {
                    env.storage().persistent().remove(&waitlist_key);
                }

                // Emit a notification event so the student can self-enroll.
                // Directly calling enroll_internal here would attempt a token
                // transfer that the student has not authorised in this transaction
                // (#684), and would also fail for blocked students, low balances
                // and Paused courses (which archive_course requires).
                if let Some(next_student) = promoted {
                    env.events().publish(
                        (Symbol::new(env, "waitlist_promoted"), course_id.clone()),
                        (next_student, course_id.clone()),
                    );
                }
            }
        }
    }

    // =========================================================================
    // Issue #1037: Course end-of-life notice (scheduled archive)
    // =========================================================================

    /// Minimum advance notice required before a scheduled archive may execute
    /// (~1 day at 5 seconds per ledger).
    const MIN_ARCHIVE_NOTICE_LEDGERS: u32 = 17_280;

    /// Schedule a course for end-of-life archival at `at_ledger`.
    ///
    /// Either the course instructor or a platform admin may schedule archival,
    /// giving students at least `MIN_ARCHIVE_NOTICE_LEDGERS` to finish.
    pub fn schedule_archive(env: Env, caller: Address, course_id: String, at_ledger: u32) {
        caller.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        let is_instructor = caller == course.instructor;
        if !is_instructor {
            Self::require_admin(&env, &caller, "schedule_archive");
        }

        let now = env.ledger().sequence();
        let min_ledger = now
            .checked_add(Self::MIN_ARCHIVE_NOTICE_LEDGERS)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        if at_ledger < min_ledger {
            soroban_sdk::panic_with_error!(&env, Error::GovernanceWindowNotElapsed);
        }

        let key = DataKey3::ScheduledArchive(course_id.clone());
        Self::persist(&env, &key, &at_ledger);

        env.events().publish(
            (Symbol::new(&env, "archive_scheduled"), course_id.clone()),
            (course_id, at_ledger, caller),
        );
    }

    /// Return the scheduled archive ledger sequence for a course, if any.
    pub fn get_scheduled_archive(env: Env, course_id: String) -> Option<u32> {
        let key = DataKey3::ScheduledArchive(course_id);
        env.storage().persistent().get(&key)
    }

    /// Permissionlessly archive a course once its scheduled end-of-life ledger
    /// has been reached.
    pub fn execute_scheduled_archive(env: Env, course_id: String) {
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let schedule_key = DataKey3::ScheduledArchive(course_id.clone());
        let at_ledger: u32 = env
            .storage()
            .persistent()
            .get(&schedule_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let now = env.ledger().sequence();
        if now < at_ledger {
            soroban_sdk::panic_with_error!(&env, Error::GovernanceWindowNotElapsed);
        }

        let mut course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if course.status == CourseStatus::Archived {
            env.storage().persistent().remove(&schedule_key);
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        let pre_archive_status = course.status.clone();
        course.status = CourseStatus::Archived;
        course.archived_at_ledger = Some(now);
        course.last_updated_ledger = now;

        env.storage().persistent().remove(&schedule_key);
        env.storage()
            .persistent()
            .remove(&DataKey2::HighValueCourseApproval(course_id.clone()));

        Self::persist(&env, &DataKey::ArchivedCourse(course_id.clone()), &course);
        env.storage()
            .persistent()
            .remove(&DataKey::Course(course_id.clone()));

        let count_key = DataKey2::InstructorCourseCountPersistent(course.instructor.clone());
        let count = Self::read_instructor_course_count(&env, &course.instructor);
        let new_count = count
            .checked_sub(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));
        Self::persist(&env, &count_key, &new_count);

        if pre_archive_status == CourseStatus::Pending {
            let pending_key = DataKey2::InstructorPendingCountPersistent(course.instructor.clone());
            let pending_count =
                Self::read_instructor_pending_course_count(&env, &course.instructor);
            let new_pending_count = pending_count
                .checked_sub(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CounterUnderflow));
            Self::persist(&env, &pending_key, &new_pending_count);
        }

        env.events().publish(
            (Symbol::new(&env, "course_archived"), course_id.clone()),
            (course_id, at_ledger, now),
        );
    }

    // =========================================================================
    // Issue #1038: Multi-language certificate titles
    // =========================================================================

    /// Maximum number of localized `(language, title)` pairs per certificate.
    const MAX_LOCALIZED_TITLES: u32 = 10;
    const MIN_LANG_CODE_LEN: u32 = 2;
    const MAX_LANG_CODE_LEN: u32 = 12;

    /// Validate a list of localized certificate titles:
    /// bounded count, valid BCP-47-style ASCII language codes, non-empty bounded
    /// titles, and no duplicate language codes.
    fn validate_localized_titles(env: &Env, titles: &Vec<LocalizedTitle>) {
        if titles.len() > Self::MAX_LOCALIZED_TITLES {
            soroban_sdk::panic_with_error!(env, Error::InvalidCertificateInput);
        }

        let mut seen: Vec<String> = Vec::new(env);
        for entry in titles.iter() {
            let lang_len = entry.lang.len();
            if lang_len < Self::MIN_LANG_CODE_LEN || lang_len > Self::MAX_LANG_CODE_LEN {
                soroban_sdk::panic_with_error!(env, Error::InvalidCertificateInput);
            }

            let mut buf = [0u8; 12];
            let slice = &mut buf[..lang_len as usize];
            entry.lang.copy_into_slice(slice);
            for &b in slice.iter() {
                if !(b.is_ascii_alphanumeric() || b == b'-') {
                    soroban_sdk::panic_with_error!(env, Error::InvalidCertificateInput);
                }
            }

            if entry.title.len() == 0 || entry.title.len() > Self::MAX_COURSE_TITLE_LEN {
                soroban_sdk::panic_with_error!(env, Error::InvalidCertificateInput);
            }

            for existing in seen.iter() {
                if existing == entry.lang {
                    soroban_sdk::panic_with_error!(env, Error::InvalidCertificateInput);
                }
            }
            seen.push_back(entry.lang);
        }
    }

    /// Set bounded localized `(language, title)` pairs on an existing certificate.
    pub fn set_certificate_titles(
        env: Env,
        admin: Address,
        certificate_id: String,
        titles: Vec<LocalizedTitle>,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_certificate_titles");
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        if !env
            .storage()
            .persistent()
            .has(&DataKey::Certificate(certificate_id.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::CertificateError);
        }

        Self::validate_localized_titles(&env, &titles);

        let key = DataKey3::CertificateLocalizedTitles(certificate_id.clone());
        Self::persist(&env, &key, &titles);

        env.events().publish(
            (Symbol::new(&env, "cert_titles_set"), certificate_id.clone()),
            (certificate_id, titles.len()),
        );
    }

    /// Return the localized titles stored for a certificate, or an empty vector.
    pub fn get_certificate_titles(env: Env, certificate_id: String) -> Vec<LocalizedTitle> {
        let key = DataKey3::CertificateLocalizedTitles(certificate_id);
        env.storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// Verify a certificate and return its validity along with its primary and
    /// localized titles.
    pub fn verify_certificate_with_titles(
        env: Env,
        certificate_id: String,
    ) -> CertificateVerification {
        let cert_key = DataKey::Certificate(certificate_id.clone());
        let cert_opt: Option<Certificate> = env.storage().persistent().get(&cert_key);
        let valid = Self::verify_certificate(env.clone(), certificate_id.clone());
        let localized_titles = Self::get_certificate_titles(env, certificate_id);
        let (course_title, metadata_hash, metadata_uri) = match cert_opt {
            Some(cert) => (
                Some(cert.course_title),
                cert.metadata_hash,
                cert.metadata_uri,
            ),
            None => (None, None, None),
        };

        CertificateVerification {
            valid,
            course_title,
            localized_titles,
            metadata_hash,
            metadata_uri,
        }
    }

    /// Alias for `verify_certificate_with_titles` exposing metadata fields.
    pub fn verify_certificate_with_metadata(
        env: Env,
        certificate_id: String,
    ) -> CertificateVerification {
        Self::verify_certificate_with_titles(env, certificate_id)
    }

    /// Alias for `verify_certificate_with_titles` exposing metadata fields.
    pub fn verify_certificate_details(
        env: Env,
        certificate_id: String,
    ) -> CertificateVerification {
        Self::verify_certificate_with_titles(env, certificate_id)
    }

    /// Alias for `verify_certificate_with_titles` exposing metadata fields.
    pub fn verify_certificate_metadata(
        env: Env,
        certificate_id: String,
    ) -> CertificateVerification {
        Self::verify_certificate_with_titles(env, certificate_id)
    }

    // =========================================================================
    // Issue #1039: Off-chain signature (SEP-10/SEP-53) completion receipts
    // =========================================================================

    /// Register or rotate the instructor's Ed25519 public key used to verify
    /// off-chain completion receipts.
    pub fn register_instructor_signing_key(
        env: Env,
        instructor: Address,
        public_key: BytesN<32>,
    ) {
        instructor.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let key = DataKey3::InstructorSigningKey(instructor.clone());
        Self::persist(&env, &key, &public_key);

        env.events().publish(
            (Symbol::new(&env, "signing_key_set"), instructor.clone()),
            (instructor, public_key),
        );
    }

    /// Retrieve an instructor's registered Ed25519 signing key, if any.
    pub fn get_instructor_signing_key(env: Env, instructor: Address) -> Option<BytesN<32>> {
        let key = DataKey3::InstructorSigningKey(instructor);
        env.storage().persistent().get(&key)
    }

    /// Revoke an instructor's registered Ed25519 signing key.
    pub fn revoke_instructor_signing_key(env: Env, instructor: Address) {
        instructor.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let key = DataKey3::InstructorSigningKey(instructor.clone());
        env.storage().persistent().remove(&key);

        env.events().publish(
            (Symbol::new(&env, "signing_key_revoked"), instructor.clone()),
            instructor,
        );
    }

    /// Build the canonical domain-separated payload verified for a completion receipt.
    fn string_to_bytes(env: &Env, value: &String) -> Bytes {
        let len = value.len() as usize;
        let mut buf = [0u8; 256];
        let copy_len = len.min(buf.len());
        value.copy_into_slice(&mut buf[..copy_len]);
        Bytes::from_slice(env, &buf[..copy_len])
    }

    fn build_completion_receipt_payload(env: &Env, receipt: &CompletionReceipt) -> Bytes {
        let mut payload = Bytes::from_slice(env, b"Stellar Signed Message:\n");
        payload.append(&Self::string_to_bytes(env, &env.current_contract_address().to_string()));
        payload.append(&Bytes::from_slice(env, b"|"));
        payload.append(&Self::string_to_bytes(env, &receipt.student.to_string()));
        payload.append(&Bytes::from_slice(env, b"|"));
        payload.append(&Self::string_to_bytes(env, &receipt.course_id));
        payload.append(&Bytes::from_slice(env, b"|"));
        payload.append(&Self::string_to_bytes(env, &receipt.instructor.to_string()));
        payload.append(&Bytes::from_slice(env, b"|"));
        payload.extend_from_array(&receipt.nonce.to_be_bytes());
        payload.append(&Bytes::from_slice(env, b"|"));
        payload.extend_from_array(&receipt.expires_at_ledger.to_be_bytes());
        payload.append(&Bytes::from_slice(env, b"|"));
        match &receipt.evidence_hash {
            Some(hash) => {
                payload.push_back(1u8);
                payload.append(&Bytes::from_slice(env, hash.to_array().as_slice()));
            }
            None => {
                payload.push_back(0u8);
            }
        }
        payload
    }

    /// Submit an off-chain Ed25519-signed completion receipt.
    ///
    /// Anyone may submit the receipt; authenticity is checked against the
    /// course instructor's registered signing key and replay protection is
    /// enforced via `(instructor, nonce)`.
    pub fn submit_completion_receipt(
        env: Env,
        submitter: Address,
        receipt: CompletionReceipt,
        signature: BytesN<64>,
    ) {
        submitter.require_auth();
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let now = env.ledger().sequence();
        if now > receipt.expires_at_ledger {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentExpiryError);
        }

        let nonce_key = DataKey3::UsedCompletionNonce(receipt.instructor.clone(), receipt.nonce);
        if env.storage().persistent().has(&nonce_key) {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        let pubkey: BytesN<32> = env
            .storage()
            .persistent()
            .get(&DataKey3::InstructorSigningKey(receipt.instructor.clone()))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::Unauthorized));

        let mut course = Self::get_course_internal(&env, &receipt.course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if course.instructor != receipt.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        // Verify the Ed25519 signature over the canonical domain-separated payload.
        // Panics if verification fails.
        let payload = Self::build_completion_receipt_payload(&env, &receipt);
        env.crypto().ed25519_verify(&pubkey, &payload, &signature);

        // Consume nonce for replay protection before mutating enrollment state.
        Self::persist(&env, &nonce_key, &true);

        if Self::is_student_blocked_internal(&env, &receipt.student) {
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
        }

        let mut enrollment =
            Self::get_enrollment_internal(&env, &receipt.student, &receipt.course_id);

        if enrollment.is_refunded {
            soroban_sdk::panic_with_error!(&env, Error::RefundError);
        }

        let refund_key =
            DataKey::RefundRequest(receipt.student.clone(), receipt.course_id.clone());
        if let Some(request) = env
            .storage()
            .persistent()
            .get::<DataKey, RefundRequest>(&refund_key)
        {
            if request.status == RefundStatus::Pending {
                soroban_sdk::panic_with_error!(&env, Error::RefundError);
            }
        }

        let elapsed = now.checked_sub(enrollment.enrolled_at_ledger).unwrap_or(0);
        if elapsed < course.min_completion_ledgers {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        if enrollment.course_id != receipt.course_id || enrollment.completed {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentStateError);
        }

        if Self::is_enrollment_expired(&env, &course, &enrollment) {
            soroban_sdk::panic_with_error!(&env, Error::EnrollmentExpiryError);
        }

        enrollment.completed = true;
        enrollment.evidence_hash = receipt.evidence_hash.clone();
        enrollment.completed_at_ledger = Some(now);

        Self::persist(
            &env,
            &DataKey::Enrollment(receipt.student.clone(), receipt.course_id.clone()),
            &enrollment,
        );

        let mut stats = Self::read_course_stats(&env, &receipt.course_id, &course);
        if stats.active_enrollments > 0 {
            stats.active_enrollments -= 1;
            Self::write_course_stats(&env, &receipt.course_id, &stats);
        }
        course.last_updated_ledger = now;
        Self::persist_course(&env, &receipt.course_id, &course);

        if enrollment.amount_paid > 0 {
            Self::adjust_total_active_enrollments(&env, false);
        }

        Self::update_instructor_stats(&env, &course.instructor, |s| {
            s.total_completions = s
                .total_completions
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        });

        env.events().publish(
            (Symbol::new(&env, "course_completed"), receipt.course_id.clone()),
            (
                receipt.course_id,
                receipt.student,
                submitter,
                receipt.evidence_hash,
                now,
            ),
        );
    }

    // ----------------------------------------------------------
    // REFERRAL REWARDS (#956)
    // ----------------------------------------------------------

    /// Configure the share of the platform fee (in basis points) credited to
    /// a referrer when an enrollment supplies one. Defaults to 2,000 bps (20%).
    pub fn set_referral_share_bps(env: Env, admin: Address, share_bps: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_referral_share_bps");
        if share_bps > 10_000 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidFeeConfig);
        }
        env.storage()
            .instance()
            .set(&DataKey3::ReferralShareBps, &share_bps);
        env.events().publish(
            (Symbol::new(&env, "referral_share_updated"), admin),
            (share_bps, env.ledger().sequence()),
        );
    }

    /// Alias for `set_referral_share_bps`.
    pub fn set_referral_share(env: Env, admin: Address, share_bps: u32) {
        Self::set_referral_share_bps(env, admin, share_bps);
    }

    /// Return the configured referral share in basis points of the platform fee.
    pub fn get_referral_share_bps(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey3::ReferralShareBps)
            .unwrap_or(2_000u32)
    }

    fn credit_referral_earnings(env: &Env, referrer: &Address, token: &Address, amount: i128) {
        if amount <= 0 {
            return;
        }
        let key = DataKey3::ReferralEarnings(referrer.clone(), token.clone());
        let balance: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        let new_balance = balance
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        Self::persist(env, &key, &new_balance);

        let total_key = DataKey3::ReferralTotalEarnings(token.clone());
        let total: i128 = env.storage().instance().get(&total_key).unwrap_or(0);
        let new_total = total
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        env.storage().instance().set(&total_key, &new_total);

        env.events().publish(
            (Symbol::new(env, "referral_reward_credited"), referrer.clone()),
            (referrer.clone(), token.clone(), amount, env.ledger().sequence()),
        );
    }

    /// Withdrawable referral earnings for `(referrer, token)`.
    pub fn get_referral_earnings(env: Env, referrer: Address, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey3::ReferralEarnings(referrer, token))
            .unwrap_or(0)
    }

    /// Withdraw a positive amount of referral earnings to `destination`
    /// (defaults to the referrer).
    pub fn withdraw_referral_earnings(
        env: Env,
        referrer: Address,
        token: Address,
        amount: i128,
        destination: Option<Address>,
    ) {
        referrer.require_auth();
        if amount <= 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidWithdrawal);
        }
        Self::withdraw_referral_earnings_internal(&env, &referrer, &token, amount, destination);
    }

    /// Withdraw all referral earnings for `(referrer, token)`.
    pub fn withdraw_all_referral_earnings(
        env: Env,
        referrer: Address,
        token: Address,
        destination: Option<Address>,
    ) {
        referrer.require_auth();
        let balance: i128 = env
            .storage()
            .persistent()
            .get(&DataKey3::ReferralEarnings(referrer.clone(), token.clone()))
            .unwrap_or(0);
        if balance > 0 {
            Self::withdraw_referral_earnings_internal(&env, &referrer, &token, balance, destination);
        }
    }

    fn withdraw_referral_earnings_internal(
        env: &Env,
        referrer: &Address,
        token: &Address,
        amount: i128,
        destination: Option<Address>,
    ) {
        let recipient = destination.unwrap_or_else(|| referrer.clone());
        if recipient == env.current_contract_address() {
            soroban_sdk::panic_with_error!(env, Error::InvalidWithdrawal);
        }
        let key = DataKey3::ReferralEarnings(referrer.clone(), token.clone());
        let balance: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        if amount > balance {
            soroban_sdk::panic_with_error!(env, Error::InvalidWithdrawal);
        }
        let new_balance = balance
            .checked_sub(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        if new_balance == 0 {
            env.storage().persistent().remove(&key);
        } else {
            Self::persist(env, &key, &new_balance);
        }

        let total_key = DataKey3::ReferralTotalEarnings(token.clone());
        let total: i128 = env.storage().instance().get(&total_key).unwrap_or(0);
        let new_total = total.saturating_sub(amount);
        if new_total == 0 {
            env.storage().instance().remove(&total_key);
        } else {
            env.storage().instance().set(&total_key, &new_total);
        }

        token::Client::new(env, token).transfer(
            &env.current_contract_address(),
            &recipient,
            &amount,
        );

        env.events().publish(
            (Symbol::new(env, "referral_earnings_withdrawn"), referrer.clone()),
            (
                referrer.clone(),
                token.clone(),
                amount,
                recipient,
                env.ledger().sequence(),
            ),
        );
    }

    // ----------------------------------------------------------
    // SUBSCRIPTION ACCESS (#957)
    // ----------------------------------------------------------

    fn subscription_plan_token(env: &Env, instructor: &Address) -> Address {
        let count = Self::instructor_course_index_count(env, instructor);
        for i in 0..count {
            let key = DataKey2::InstructorCourseIndex(instructor.clone(), i);
            if let Some(course_id) = env.storage().persistent().get::<DataKey2, String>(&key) {
                if let Some(course) = Self::get_course_internal(env, &course_id) {
                    return course.token;
                }
            }
        }
        let legacy_key = DataKey::InstructorCourseList(instructor.clone());
        if let Some(list) = env.storage().persistent().get::<DataKey, Vec<String>>(&legacy_key) {
            if let Some(course_id) = list.get(0) {
                if let Some(course) = Self::get_course_internal(env, &course_id) {
                    return course.token;
                }
            }
        }
        let tokens: Vec<Address> = env
            .storage()
            .instance()
            .get(&DataKey2::ApprovedTokenList)
            .unwrap_or_else(|| Vec::new(env));
        if let Some(token) = tokens.get(0) {
            return token;
        }
        soroban_sdk::panic_with_error!(env, Error::TokenNotApproved)
    }

    /// Create a subscription plan granting access to all of an instructor's
    /// courses. Returns the new plan ID.
    pub fn create_subscription_plan(
        env: Env,
        instructor: Address,
        price: i128,
        period_ledgers: u32,
    ) -> u32 {
        instructor.require_auth();
        if price < 0 || period_ledgers == 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidSubscriptionPlan);
        }
        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }
        let token = Self::subscription_plan_token(&env, &instructor);
        let counter_key = DataKey3::SubscriptionPlanCounter;
        let id: u32 = env.storage().persistent().get(&counter_key).unwrap_or(1);
        let next = id
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(&env, &counter_key, &next);

        let plan = SubscriptionPlan {
            id,
            instructor: instructor.clone(),
            token,
            price,
            period_ledgers,
        };
        Self::persist(&env, &DataKey3::SubscriptionPlan(id), &plan);
        env.events().publish(
            (Symbol::new(&env, "subscription_plan_created"), instructor.clone()),
            (id, price, period_ledgers, env.ledger().sequence()),
        );
        id
    }

    pub fn get_subscription_plan(env: Env, plan_id: u32) -> Option<SubscriptionPlan> {
        env.storage()
            .persistent()
            .get(&DataKey3::SubscriptionPlan(plan_id))
    }

    fn active_subscription(
        env: &Env,
        student: &Address,
        instructor: &Address,
    ) -> Option<Subscription> {
        let sub: Option<Subscription> = env
            .storage()
            .persistent()
            .get(&DataKey3::Subscription(student.clone(), instructor.clone()));
        sub.filter(|s| env.ledger().sequence() < s.expires_at_ledger)
    }

    pub fn get_subscription(
        env: Env,
        student: Address,
        instructor: Address,
    ) -> Option<Subscription> {
        env.storage()
            .persistent()
            .get(&DataKey3::Subscription(student, instructor))
    }

    /// Subscribe a student to an instructor's plan. If the student already has
    /// an active subscription for that instructor, the new period is added to
    /// the current expiry. Revenue is split between the platform fee and the
    /// instructor just like an enrollment.
    pub fn subscribe(env: Env, student: Address, plan_id: u32) -> bool {
        student.require_auth();
        let plan: SubscriptionPlan = env
            .storage()
            .persistent()
            .get(&DataKey3::SubscriptionPlan(plan_id))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidSubscriptionPlan));

        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(plan.token.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved);
        }

        if plan.price > 0 {
            let (instructor_amount, platform_amount) = Self::deduct_fee(
                &env,
                &plan.token,
                plan.price,
                None,
                None,
                student.clone(),
                false,
                false,
                Some(&plan.instructor),
            );
            let token_client = token::Client::new(&env, &plan.token);
            if token_client
                .try_transfer(&student, &env.current_contract_address(), &plan.price)
                .is_err()
            {
                soroban_sdk::panic_with_error!(&env, Error::InsufficientBalance);
            }
            if platform_amount > 0 {
                let treasury = Self::effective_treasury(&env);
                token_client.transfer(
                    &env.current_contract_address(),
                    &treasury,
                    &platform_amount,
                );
                Self::increment_platform_fees_collected(&env, &plan.token, platform_amount);
            }
            if instructor_amount > 0 {
                Self::credit_instructor_earnings(
                    &env,
                    &plan.instructor,
                    &plan.token,
                    instructor_amount,
                );
            }
        }

        let now = env.ledger().sequence();
        let key = DataKey3::Subscription(student.clone(), plan.instructor.clone());
        let existing: Option<Subscription> = env.storage().persistent().get(&key);
        let (started_at, base_expiry) = match existing {
            Some(ref sub) if now < sub.expires_at_ledger => {
                (sub.started_at_ledger, sub.expires_at_ledger)
            }
            _ => (now, now),
        };
        let expires_at = base_expiry
            .checked_add(plan.period_ledgers)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        let sub = Subscription {
            student: student.clone(),
            instructor: plan.instructor.clone(),
            plan_id,
            started_at_ledger: started_at,
            expires_at_ledger: expires_at,
        };
        Self::persist(&env, &key, &sub);
        env.events().publish(
            (
                Symbol::new(&env, "subscription_started"),
                student.clone(),
                plan.instructor.clone(),
            ),
            (plan_id, expires_at, env.ledger().sequence()),
        );
        true
    }

    // ----------------------------------------------------------
    // COHORT WINDOWS (#958)
    // ----------------------------------------------------------

    /// Add a cohort to a course. Enrollment opens at
    /// `cohort_start_ledger - enrollment_lead_ledgers` and closes at
    /// `cohort_start_ledger`; completion is gated on `cohort_end_ledger`.
    pub fn create_cohort(
        env: Env,
        caller: Address,
        course_id: String,
        cohort_id: String,
        cohort_start_ledger: u32,
        cohort_end_ledger: u32,
        enrollment_lead_ledgers: u32,
    ) -> bool {
        caller.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        Self::require_admin_or_instructor(&env, &caller, &course);
        if caller == course.instructor && Self::is_instructor_frozen_internal(&env, &course.instructor)
        {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        if cohort_id.is_empty()
            || cohort_id.len() > Self::MAX_COURSE_ID_LEN
            || cohort_end_ledger <= cohort_start_ledger
            || enrollment_lead_ledgers == 0
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCohort);
        }
        let opens_at = cohort_start_ledger
            .checked_sub(enrollment_lead_ledgers)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::InvalidCohort));
        let key = DataKey3::CourseCohorts(course_id.clone());
        let mut cohorts: Vec<CourseCohort> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(&env));
        for c in cohorts.iter() {
            if c.cohort_id == cohort_id {
                soroban_sdk::panic_with_error!(&env, Error::InvalidCohort);
            }
        }
        let cohort = CourseCohort {
            cohort_id: cohort_id.clone(),
            cohort_start_ledger,
            cohort_end_ledger,
            enrollment_opens_at_ledger: opens_at,
        };
        cohorts.push_back(cohort);
        Self::persist(&env, &key, &cohorts);
        env.events().publish(
            (Symbol::new(&env, "cohort_created"), course_id.clone()),
            (
                cohort_id,
                cohort_start_ledger,
                cohort_end_ledger,
                enrollment_lead_ledgers,
                env.ledger().sequence(),
            ),
        );
        true
    }

    /// Alias for `create_cohort`.
    pub fn add_cohort(
        env: Env,
        caller: Address,
        course_id: String,
        cohort_id: String,
        cohort_start_ledger: u32,
        cohort_end_ledger: u32,
        enrollment_lead_ledgers: u32,
    ) -> bool {
        Self::create_cohort(
            env,
            caller,
            course_id,
            cohort_id,
            cohort_start_ledger,
            cohort_end_ledger,
            enrollment_lead_ledgers,
        )
    }

    pub fn get_course_cohorts(env: Env, course_id: String) -> Vec<CourseCohort> {
        env.storage()
            .persistent()
            .get(&DataKey3::CourseCohorts(course_id))
            .unwrap_or_else(|| Vec::new(&env))
    }

    fn find_course_cohort(
        env: &Env,
        course_id: &String,
        cohort_id: &String,
    ) -> Option<CourseCohort> {
        let cohorts: Vec<CourseCohort> = env
            .storage()
            .persistent()
            .get(&DataKey3::CourseCohorts(course_id.clone()))
            .unwrap_or_else(|| Vec::new(env));
        for i in 0..cohorts.len() {
            let c = cohorts.get(i).unwrap();
            if c.cohort_id == *cohort_id {
                return Some(c);
            }
        }
        None
    }

    fn resolve_cohort_for_enrollment(env: &Env, course_id: &String) -> Option<String> {
        let cohorts: Vec<CourseCohort> = env
            .storage()
            .persistent()
            .get(&DataKey3::CourseCohorts(course_id.clone()))
            .unwrap_or_else(|| Vec::new(env));
        if cohorts.is_empty() {
            return None;
        }
        let now = env.ledger().sequence();
        for i in 0..cohorts.len() {
            let c = cohorts.get(i).unwrap();
            if now >= c.enrollment_opens_at_ledger && now < c.cohort_start_ledger {
                return Some(c.cohort_id);
            }
        }
        soroban_sdk::panic_with_error!(env, Error::OutsideCohortWindow)
    }

    // ----------------------------------------------------------
    // ENROLLMENT TRANSFER (#959)
    // ----------------------------------------------------------

    /// Configure whether an instructor's course permits enrollment transfers
    /// and the maximum number of ledgers after enrollment during which a
    /// transfer is allowed.
    pub fn set_transfer_policy(
        env: Env,
        caller: Address,
        course_id: String,
        enabled: bool,
        max_progress_ledgers: u32,
    ) {
        caller.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        Self::require_admin_or_instructor(&env, &caller, &course);
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        let policy = TransferPolicy {
            enabled,
            max_progress_ledgers,
        };
        Self::persist(&env, &DataKey3::TransferPolicy(course_id.clone()), &policy);
        env.events().publish(
            (Symbol::new(&env, "transfer_policy_updated"), course_id.clone()),
            (enabled, max_progress_ledgers, env.ledger().sequence()),
        );
    }

    /// Alias for `set_transfer_policy`.
    pub fn set_enrollment_transfer_policy(
        env: Env,
        caller: Address,
        course_id: String,
        enabled: bool,
        max_progress_ledgers: u32,
    ) {
        Self::set_transfer_policy(env, caller, course_id, enabled, max_progress_ledgers);
    }

    pub fn get_transfer_policy(env: Env, course_id: String) -> Option<TransferPolicy> {
        env.storage()
            .persistent()
            .get(&DataKey3::TransferPolicy(course_id))
    }

    /// Transfer an incomplete, unrefunded enrollment from one student to
    /// another, subject to the course instructor's opt-in policy.
    pub fn transfer_enrollment(
        env: Env,
        from: Address,
        to: Address,
        course_id: String,
    ) -> bool {
        from.require_auth();
        if from == to {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCourseTransfer);
        }
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        let policy: TransferPolicy = env
            .storage()
            .persistent()
            .get(&DataKey3::TransferPolicy(course_id.clone()))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::TransferNotAllowed));
        if !policy.enabled {
            soroban_sdk::panic_with_error!(&env, Error::TransferNotAllowed);
        }

        let from_key = DataKey::Enrollment(from.clone(), course_id.clone());
        let mut enrollment: Enrollment = env
            .storage()
            .persistent()
            .get(&from_key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentNotFound));
        if enrollment.completed || enrollment.is_refunded {
            soroban_sdk::panic_with_error!(&env, Error::TransferNotAllowed);
        }
        let elapsed = env
            .ledger()
            .sequence()
            .checked_sub(enrollment.enrolled_at_ledger)
            .unwrap_or(0);
        if elapsed > policy.max_progress_ledgers {
            soroban_sdk::panic_with_error!(&env, Error::TransferNotAllowed);
        }
        if let Some(request) = env
            .storage()
            .persistent()
            .get::<DataKey, RefundRequest>(&DataKey::RefundRequest(from.clone(), course_id.clone()))
        {
            if request.status == RefundStatus::Pending {
                soroban_sdk::panic_with_error!(&env, Error::TransferNotAllowed);
            }
        }
        if Self::is_student_blocked_internal(&env, &to)
            || to == course.instructor
            || Self::is_admin(&env, &to)
            || to == env.current_contract_address()
        {
            soroban_sdk::panic_with_error!(&env, Error::EntryRestricted);
        }
        let to_key = DataKey::Enrollment(to.clone(), course_id.clone());
        if env.storage().persistent().has(&to_key) {
            soroban_sdk::panic_with_error!(&env, Error::AlreadyEnrolled);
        }

        env.storage().persistent().remove(&from_key);
        enrollment.student = to.clone();
        Self::persist(&env, &to_key, &enrollment);

        let from_count = Self::get_student_enrollment_count_internal(&env, &from);
        let from_key_count = DataKey2::StudentEnrollmentCount(from.clone());
        if from_count <= 1 {
            env.storage().persistent().remove(&from_key_count);
        } else {
            Self::persist(&env, &from_key_count, &(from_count - 1));
        }
        Self::increment_student_enrollment_count(&env, &to);

        env.events().publish(
            (Symbol::new(&env, "enrollment_transferred"), course_id.clone()),
            (
                from,
                to,
                course_id,
                env.ledger().sequence(),
            ),
        );
        true
    }

    // ----------------------------------------------------------
    // AUTOMATED INSTRUCTOR PAYOUTS (#969)
    // ----------------------------------------------------------

    /// Register or update an automated payout configuration for `instructor`
    /// and `token`.
    ///
    /// The first call activates immediately and indexes the pair for
    /// permissionless batch processing. Changing the payout address on an
    /// existing configuration does not take effect immediately: the new
    /// address is stored as a pending change with an `effective_ledger`
    /// `PAYOUT_ADDRESS_CHANGE_DELAY_LEDGERS` in the future. Keep the old
    /// address active until the delay elapses.
    pub fn set_payout_config(
        env: Env,
        instructor: Address,
        token: Address,
        payout_address: Address,
        threshold: i128,
    ) {
        Self::require_not_paused(&env);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        instructor.require_auth();

        if Self::is_instructor_frozen_internal(&env, &instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }
        if threshold < 0 {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPayoutThreshold);
        }
        if payout_address == env.current_contract_address() {
            soroban_sdk::panic_with_error!(&env, Error::InvalidPayoutAddress);
        }
        if !env
            .storage()
            .instance()
            .has(&DataKey::ApprovedToken(token.clone()))
        {
            soroban_sdk::panic_with_error!(&env, Error::TokenNotApproved);
        }

        let ledger_seq = env.ledger().sequence();
        let config_key = DataKey3::PayoutConfig(instructor.clone(), token.clone());
        let pending_key = DataKey3::PendingPayoutAddress(instructor.clone(), token.clone());

        if let Some(mut config) = env
            .storage()
            .persistent()
            .get::<DataKey3, PayoutConfig>(&config_key)
        {
            let previous_address = config.payout_address.clone();
            let address_changed = payout_address != previous_address;
            config.threshold = threshold;
            Self::persist(&env, &config_key, &config);

            if address_changed {
                let effective_ledger = ledger_seq
                    .checked_add(Self::PAYOUT_ADDRESS_CHANGE_DELAY_LEDGERS)
                    .unwrap_or_else(|| {
                        soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                    });
                let pending = PendingPayoutAddressChange {
                    new_address: payout_address.clone(),
                    effective_ledger,
                };
                Self::persist(&env, &pending_key, &pending);
                env.events().publish(
                    (
                        Symbol::new(&env, "payout_address_change_requested"),
                        instructor.clone(),
                    ),
                    (
                        instructor.clone(),
                        instructor.clone(),
                        ledger_seq,
                        token.clone(),
                        previous_address,
                        payout_address.clone(),
                        effective_ledger,
                    ),
                );
            } else {
                if env.storage().persistent().has(&pending_key) {
                    env.storage().persistent().remove(&pending_key);
                }
                env.events().publish(
                    (Symbol::new(&env, "payout_config_updated"), instructor.clone()),
                    (
                        instructor.clone(),
                        instructor,
                        ledger_seq,
                        token,
                        payout_address,
                        threshold,
                    ),
                );
            }
            return;
        }

        let config = PayoutConfig {
            instructor: instructor.clone(),
            token: token.clone(),
            payout_address: payout_address.clone(),
            threshold,
        };
        Self::persist(&env, &config_key, &config);

        let count_key = DataKey3::PayoutConfigCount;
        Self::extend_persistent_ttl_if_exists(&env, &count_key);
        let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
        let next_count = count
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(
            &env,
            &DataKey3::PayoutConfigIndex(count),
            &(instructor.clone(), token.clone()),
        );
        Self::persist(&env, &count_key, &next_count);

        env.events().publish(
            (Symbol::new(&env, "payout_config_registered"), instructor.clone()),
            (
                instructor.clone(),
                instructor,
                ledger_seq,
                token,
                payout_address,
                threshold,
            ),
        );
    }

    /// Read the active payout configuration for an `(instructor, token)` pair.
    /// Pending address changes are not applied by this read; inspect
    /// `get_pending_payout_address` for delayed changes.
    pub fn get_payout_config(
        env: Env,
        instructor: Address,
        token: Address,
    ) -> Option<PayoutConfig> {
        let key = DataKey3::PayoutConfig(instructor, token);
        Self::extend_persistent_ttl_if_exists(&env, &key);
        env.storage().persistent().get(&key)
    }

    /// Read the pending payout address change if it has not matured yet.
    pub fn get_pending_payout_address(
        env: Env,
        instructor: Address,
        token: Address,
    ) -> Option<PendingPayoutAddressChange> {
        let key = DataKey3::PendingPayoutAddress(instructor, token);
        Self::extend_persistent_ttl_if_exists(&env, &key);
        env.storage()
            .persistent()
            .get::<DataKey3, PendingPayoutAddressChange>(&key)
            .filter(|pending| env.ledger().sequence() < pending.effective_ledger)
    }

    /// Return the number of indexed payout configurations.
    pub fn get_payout_config_count(env: Env) -> u32 {
        Self::read_payout_config_count(&env)
    }

    /// Apply a matured payout address change. Permissionless; fails when no
    /// change is pending or the delay has not elapsed.
    pub fn finalize_payout_address_change(
        env: Env,
        instructor: Address,
        token: Address,
    ) -> PayoutConfig {
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        let pending_key = DataKey3::PendingPayoutAddress(instructor.clone(), token.clone());
        let pending = env
            .storage()
            .persistent()
            .get::<DataKey3, PendingPayoutAddressChange>(&pending_key)
            .unwrap_or_else(|| {
                soroban_sdk::panic_with_error!(&env, Error::PayoutAddressChangeNotFound)
            });
        if env.ledger().sequence() < pending.effective_ledger {
            soroban_sdk::panic_with_error!(&env, Error::PayoutAddressChangeNotReady);
        }
        Self::apply_matured_payout_address_change(&env, &instructor, &token)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::PayoutConfigNotFound))
    }

    /// Process a paginated slice of configured payouts.
    ///
    /// Permissionless. For each `(instructor, token)` entry in
    /// `[offset, offset + min(limit, MAX_PAGE_SIZE))` whose withdrawable
    /// balance is positive and at least the configured threshold, the full
    /// balance is transferred to the configured payout address. A failed
    /// token transfer leaves the balance intact and emits `payout_failed`;
    /// processing continues to the next entry.
    pub fn process_payouts(env: Env, offset: u32, limit: u32) -> PayoutBatchResult {
        Self::require_not_paused(&env);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);

        let total = Self::read_payout_config_count(&env);
        let page_limit = limit.min(Self::MAX_PAGE_SIZE);
        let start = offset.min(total);
        let end = start.saturating_add(page_limit).min(total);

        let mut processed: u32 = 0;
        let mut failed: u32 = 0;
        let mut skipped: u32 = 0;
        let mut total_paid: i128 = 0;

        for index in start..end {
            let index_key = DataKey3::PayoutConfigIndex(index);
            Self::extend_persistent_ttl_if_exists(&env, &index_key);
            let pair: Option<(Address, Address)> = env.storage().persistent().get(&index_key);
            let (instructor, token) = match pair {
                Some(pair) => pair,
                None => {
                    skipped = skipped.saturating_add(1);
                    continue;
                }
            };

            let config = match Self::apply_matured_payout_address_change(&env, &instructor, &token)
            {
                Some(config) => config,
                None => {
                    skipped = skipped.saturating_add(1);
                    continue;
                }
            };

            if Self::is_instructor_frozen_internal(&env, &instructor) {
                skipped = skipped.saturating_add(1);
                continue;
            }

            let earnings_key = DataKey::InstructorEarnings(instructor.clone(), token.clone());
            let balance: i128 = env.storage().persistent().get(&earnings_key).unwrap_or(0);
            if balance <= 0 || balance < config.threshold {
                skipped = skipped.saturating_add(1);
                continue;
            }

            let recipient = config.payout_address.clone();
            let source = env.current_contract_address();
            let token_client = token::Client::new(&env, &token);

            env.storage().persistent().remove(&earnings_key);
            Self::remove_instructor_earning_token(&env, &instructor, &token);

            let outstanding_key = DataKey2::TotalInstructorEarnings(token.clone());
            let current_outstanding: i128 =
                env.storage().instance().get(&outstanding_key).unwrap_or(0);
            let new_outstanding = current_outstanding.saturating_sub(balance);
            if new_outstanding == 0 {
                env.storage().instance().remove(&outstanding_key);
            } else {
                env.storage()
                    .instance()
                    .set(&outstanding_key, &new_outstanding);
            }

            let transfer_ok = matches!(
                token_client.try_transfer(&source, &recipient, &balance),
                Ok(Ok(()))
            );
            let ledger_seq = env.ledger().sequence();

            if !transfer_ok {
                Self::persist(&env, &earnings_key, &balance);
                Self::add_instructor_earning_token(&env, &instructor, &token);
                if current_outstanding == 0 {
                    env.storage().instance().remove(&outstanding_key);
                } else {
                    env.storage()
                        .instance()
                        .set(&outstanding_key, &current_outstanding);
                }
                failed = failed.saturating_add(1);
                env.events().publish(
                    (Symbol::new(&env, "payout_failed"), instructor.clone()),
                    (
                        instructor,
                        source,
                        ledger_seq,
                        token,
                        recipient,
                        balance,
                    ),
                );
                continue;
            }

            processed = processed.saturating_add(1);
            total_paid = total_paid.checked_add(balance).unwrap_or_else(|| {
                soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
            });
            env.events().publish(
                (Symbol::new(&env, "payout_processed"), instructor.clone()),
                (
                    instructor,
                    source,
                    ledger_seq,
                    token,
                    recipient,
                    balance,
                ),
            );
        }

        PayoutBatchResult {
            processed,
            failed,
            skipped,
            total_paid,
        }
    }

    fn read_payout_config_count(env: &Env) -> u32 {
        let key = DataKey3::PayoutConfigCount;
        Self::extend_persistent_ttl_if_exists(env, &key);
        env.storage().persistent().get(&key).unwrap_or(0)
    }

    fn apply_matured_payout_address_change(
        env: &Env,
        instructor: &Address,
        token: &Address,
    ) -> Option<PayoutConfig> {
        let config_key = DataKey3::PayoutConfig(instructor.clone(), token.clone());
        let mut config: PayoutConfig = env.storage().persistent().get(&config_key)?;
        let pending_key = DataKey3::PendingPayoutAddress(instructor.clone(), token.clone());

        if let Some(pending) = env
            .storage()
            .persistent()
            .get::<DataKey3, PendingPayoutAddressChange>(&pending_key)
        {
            if env.ledger().sequence() >= pending.effective_ledger {
                config.payout_address = pending.new_address.clone();
                Self::persist(env, &config_key, &config);
                env.storage().persistent().remove(&pending_key);
                let ledger_seq = env.ledger().sequence();
                env.events().publish(
                    (
                        Symbol::new(env, "payout_address_updated"),
                        instructor.clone(),
                    ),
                    (
                        instructor.clone(),
                        env.current_contract_address(),
                        ledger_seq,
                        token.clone(),
                        pending.new_address,
                        pending.effective_ledger,
                    ),
                );
            }
        }

        Some(config)
    }

    // ----------------------------------------------------------
    // ORGANISATION REVENUE SHARING (#970)
    // ----------------------------------------------------------

    /// Configure an organisation revenue share for a course.
    ///
    /// The organisation receives `share_bps` of the instructor portion of each
    /// enrollment, but is not added to `course.co_instructors`, so it cannot
    /// edit course content or metadata and receives no co-instructor
    /// permissions. Its shares count toward the same 10 000 bps cap as
    /// co-instructor shares and are locked once enrollments exist. Passing
    /// `share_bps == 0` removes an existing organisation share.
    pub fn set_course_organization(
        env: Env,
        caller: Address,
        course_id: String,
        organization: Address,
        share_bps: u32,
    ) {
        Self::require_not_paused(&env);
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        caller.require_auth();

        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        let is_admin = Self::is_admin(&env, &caller);
        if !is_admin && caller != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        }
        if !is_admin && Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }
        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        if course.total_enrollments > 0 {
            soroban_sdk::panic_with_error!(&env, Error::InstructorState);
        }
        if share_bps > Self::MAX_SHARE_BPS {
            soroban_sdk::panic_with_error!(&env, Error::CoInstructorShareTooLarge);
        }

        let key = DataKey3::OrganizationShare(course_id.clone());
        let ledger_seq = env.ledger().sequence();

        if share_bps == 0 {
            env.storage().persistent().remove(&key);
            env.events().publish(
                (Symbol::new(&env, "organization_share_updated"), course_id.clone()),
                (
                    course_id,
                    caller,
                    ledger_seq,
                    organization,
                    share_bps,
                ),
            );
            return;
        }

        let admin: Option<Address> = env.storage().instance().get(&DataKey::Admin);
        let secondary_admin: Option<Address> =
            env.storage().instance().get(&DataKey::SecondaryAdmin);
        let treasury = Self::read_treasury(&env);

        if organization == course.instructor
            || organization == env.current_contract_address()
            || admin.as_ref() == Some(&organization)
            || secondary_admin.as_ref() == Some(&organization)
            || organization == treasury
        {
            soroban_sdk::panic_with_error!(&env, Error::InvalidCoInstructorAddress);
        }

        let mut total_share_bps = share_bps;
        for co_instructor in course.co_instructors.iter() {
            if co_instructor.address == organization {
                soroban_sdk::panic_with_error!(&env, Error::DuplicateCoInstructor);
            }
            total_share_bps = total_share_bps
                .checked_add(co_instructor.share_bps)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        }

        let pending_list_key = DataKey2::PendingCoInstructorList(course_id.clone());
        if let Some(pending_list) = env
            .storage()
            .persistent()
            .get::<DataKey2, Vec<Address>>(&pending_list_key)
        {
            for i in 0..pending_list.len() {
                let pending_address = pending_list.get(i).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::InconsistentState)
                });
                if pending_address == organization {
                    soroban_sdk::panic_with_error!(&env, Error::DuplicateCoInstructor);
                }
                let invitation_key =
                    DataKey2::PendingCoInstructor(course_id.clone(), pending_address);
                if let Some(invitation) = env
                    .storage()
                    .persistent()
                    .get::<DataKey2, PendingCoInstructorInvitation>(&invitation_key)
                {
                    total_share_bps =
                        total_share_bps
                            .checked_add(invitation.share_bps)
                            .unwrap_or_else(|| {
                                soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                            });
                }
            }
        }

        if total_share_bps > Self::MAX_SHARE_BPS {
            soroban_sdk::panic_with_error!(&env, Error::CoInstructorSharesExceedTotal);
        }

        let organization_share = OrganizationShare {
            address: organization.clone(),
            share_bps,
        };
        Self::persist(&env, &key, &organization_share);
        env.events().publish(
            (Symbol::new(&env, "organization_share_updated"), course_id.clone()),
            (
                course_id,
                caller,
                ledger_seq,
                organization,
                share_bps,
            ),
        );
    }

    /// Read the organisation revenue share configured for a course.
    pub fn get_course_organization(env: Env, course_id: String) -> Option<OrganizationShare> {
        Self::read_organization_share(&env, &course_id)
    }

    fn read_organization_share(env: &Env, course_id: &String) -> Option<OrganizationShare> {
        let key = DataKey3::OrganizationShare(course_id.clone());
        Self::extend_persistent_ttl_if_exists(env, &key);
        env.storage().persistent().get(&key)
    }

    // ----------------------------------------------------------
    // THIRD-PARTY COMPLETION VERIFIERS (#972)
    // ----------------------------------------------------------

    /// Register a third-party verifier allowed to call `mark_completed` for
    /// this course. Only the lead instructor or an admin may manage the list.
    pub fn add_course_verifier(
        env: Env,
        caller: Address,
        course_id: String,
        verifier: Address,
    ) {
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        caller.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if Self::is_admin(&env, &caller) {
            Self::require_admin(&env, &caller, "add_course_verifier");
        } else if caller != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        } else if Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }
        if verifier == env.current_contract_address() || verifier == course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::InvalidVerifierAddress);
        }

        let key = DataKey3::CourseVerifiers(course_id.clone());
        let mut verifiers: Vec<Address> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(&env));
        if verifiers.contains(&verifier) {
            soroban_sdk::panic_with_error!(&env, Error::DuplicateVerifier);
        }
        if verifiers.len() >= Self::MAX_COURSE_VERIFIERS {
            soroban_sdk::panic_with_error!(&env, Error::VerifierLimitExceeded);
        }
        verifiers.push_back(verifier.clone());
        Self::persist(&env, &key, &verifiers);

        let ledger_seq = env.ledger().sequence();
        env.events().publish(
            (Symbol::new(&env, "verifier_added"), course_id.clone()),
            (course_id, caller, ledger_seq, verifier),
        );
    }

    /// Remove a third-party verifier from a course. Only the lead instructor
    /// or an admin may remove verifiers.
    pub fn remove_course_verifier(
        env: Env,
        caller: Address,
        course_id: String,
        verifier: Address,
    ) {
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        caller.require_auth();
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        if Self::is_admin(&env, &caller) {
            Self::require_admin(&env, &caller, "remove_course_verifier");
        } else if caller != course.instructor {
            soroban_sdk::panic_with_error!(&env, Error::Unauthorized);
        } else if Self::is_instructor_frozen_internal(&env, &course.instructor) {
            soroban_sdk::panic_with_error!(&env, Error::InstructorFrozen);
        }

        if course.status == CourseStatus::Archived {
            soroban_sdk::panic_with_error!(&env, Error::ArchivedCourseImmutable);
        }

        let key = DataKey3::CourseVerifiers(course_id.clone());
        let verifiers: Vec<Address> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(&env));
        let mut position: Option<u32> = None;
        for i in 0..verifiers.len() {
            if verifiers.get(i) == Some(verifier.clone()) {
                position = Some(i);
                break;
            }
        }
        let position = position.unwrap_or_else(|| {
            soroban_sdk::panic_with_error!(&env, Error::VerifierNotFound)
        });
        let mut updated = verifiers;
        updated.remove(position);
        if updated.is_empty() {
            env.storage().persistent().remove(&key);
        } else {
            Self::persist(&env, &key, &updated);
        }

        let ledger_seq = env.ledger().sequence();
        env.events().publish(
            (Symbol::new(&env, "verifier_removed"), course_id.clone()),
            (course_id, caller, ledger_seq, verifier),
        );
    }

    /// List all third-party verifiers registered for a course.
    pub fn get_course_verifiers(env: Env, course_id: String) -> Vec<Address> {
        let key = DataKey3::CourseVerifiers(course_id);
        Self::extend_persistent_ttl_if_exists(&env, &key);
        env.storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// Return whether `verifier` is registered for `course_id`.
    pub fn is_course_verifier(env: Env, course_id: String, verifier: Address) -> bool {
        let key = DataKey3::CourseVerifiers(course_id);
        Self::extend_persistent_ttl_if_exists(&env, &key);
        env.storage()
            .persistent()
            .get::<DataKey3, Vec<Address>>(&key)
            .map(|verifiers| verifiers.contains(&verifier))
            .unwrap_or(false)
    }

    // ----------------------------------------------------------
    // PLATFORM-WIDE ANNOUNCEMENTS (#973)
    // ----------------------------------------------------------

    /// Publish a platform-wide announcement. Only the primary admin may call
    /// this. The latest `MAX_ANNOUNCEMENTS` announcements are retained in a
    /// bounded on-chain list; older entries are discarded as new ones are
    /// posted.
    pub fn post_announcement(
        env: Env,
        admin: Address,
        hash: BytesN<32>,
        severity: u32,
        expires_at: u32,
    ) {
        env.storage()
            .instance()
            .extend_ttl(Self::INSTANCE_TTL_THRESHOLD, Self::INSTANCE_TTL_EXTEND_TO);
        admin.require_auth();
        Self::require_admin(&env, &admin, "post_announcement");

        if hash.to_array().iter().all(|&b| b == 0) {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAnnouncement);
        }
        let ledger_seq = env.ledger().sequence();
        if expires_at <= ledger_seq {
            soroban_sdk::panic_with_error!(&env, Error::InvalidAnnouncement);
        }

        let announcement = Announcement {
            hash: hash.clone(),
            severity,
            expires_at_ledger: expires_at,
            posted_at_ledger: ledger_seq,
        };

        let key = DataKey3::Announcements;
        let stored: Vec<Announcement> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(&env));
        let max = Self::MAX_ANNOUNCEMENTS;
        let skip = if stored.len() >= max {
            stored.len() - (max - 1)
        } else {
            0
        };
        let mut updated: Vec<Announcement> = Vec::new(&env);
        for i in skip..stored.len() {
            if let Some(entry) = stored.get(i) {
                updated.push_back(entry);
            }
        }
        updated.push_back(announcement);
        Self::persist(&env, &key, &updated);

        let event_hash = hash.clone();
        env.events().publish(
            (Symbol::new(&env, "announcement_posted"), event_hash.clone()),
            (event_hash, admin, ledger_seq, severity, expires_at),
        );
    }

    /// Return the retained announcements, oldest to newest (bounded by
    /// `MAX_ANNOUNCEMENTS`).
    pub fn get_announcements(env: Env) -> Vec<Announcement> {
        let key = DataKey3::Announcements;
        Self::extend_persistent_ttl_if_exists(&env, &key);
        env.storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(&env))
    }

    /// Return retained announcements that have not expired, oldest to newest.
    pub fn get_active_announcements(env: Env) -> Vec<Announcement> {
        let stored = Self::get_announcements(env.clone());
        let ledger_seq = env.ledger().sequence();
        let mut active: Vec<Announcement> = Vec::new(&env);
        for i in 0..stored.len() {
            if let Some(entry) = stored.get(i) {
                if entry.expires_at_ledger > ledger_seq {
                    active.push_back(entry);
                }
            }
        }
        active
    }

    /// Return up to `limit` announcements, newest first.
    pub fn get_latest_announcements(env: Env, limit: u32) -> Vec<Announcement> {
        let stored = Self::get_announcements(env.clone());
        let count = limit.min(stored.len());
        let mut latest: Vec<Announcement> = Vec::new(&env);
        for i in 0..count {
            let index = stored.len() - 1 - i;
            if let Some(entry) = stored.get(index) {
                latest.push_back(entry);
            }
        }
        latest
    }

    /// Find a retained announcement by its content hash.
    pub fn get_announcement(env: Env, hash: BytesN<32>) -> Option<Announcement> {
        let stored = Self::get_announcements(env);
        for i in 0..stored.len() {
            if let Some(entry) = stored.get(i) {
                if entry.hash == hash {
                    return Some(entry);
                }
            }
        }
        None
    }

}

}

mod test;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod course_storage_migration_tests;

#[cfg(test)]
mod storage_key_encoding_tests;

#[cfg(test)]
mod instructor_counter_migration_tests;

#[cfg(test)]
mod instructor_verification_tests;

#[cfg(test)]
mod instructor_registry_migration_tests;

#[cfg(test)]
mod data_key_encoding_tests;

#[cfg(test)]
mod feature_tests;
