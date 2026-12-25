use super::{
    ApproverAssignment, CapacityMode, CoInstructor, Course, CourseStats, CourseStatus, CourseTerms,
    Enrollment, Error, HamplardContract, InstructorStats, PausedBy,
};
use soroban_sdk::{
    contracttype, Address, BytesN, Env, IntoVal, Map, String, Symbol, TryFromVal, Val, Vec,
};

// STORAGE KEYS
// ============================================================

#[contracttype]
pub enum DataKey {
    /// Course record by course ID
    Course(String),
    /// Enrollment record by (student_address, course_id)
    Enrollment(Address, String),
    /// Certificate record by certificate ID
    Certificate(String),
    /// Admin address — set at init, can approve courses and issue certificates
    Admin,
    /// Moderator address — set by admin, can perform day-to-day moderation
    Moderator,
    /// Secondary admin address for multi-sig operations
    SecondaryAdmin,
    /// Optional ledger sequence when the admin role expires
    AdminExpiresAt,
    /// Platform treasury address — receives the platform fee share
    Treasury,
    /// Platform default fee percentage (overrideable per course)
    DefaultFee,
    /// Pending platform treasury address and effective ledger sequence
    PendingTreasury,
    /// Whitelisted token contract address (used to validate course tokens)
    ApprovedToken(Address),
    /// Pending new admin address — must call accept_admin() to take effect
    PendingAdmin,
    /// Pending new secondary admin address
    PendingSecondaryAdmin,
    /// Platform paused state flag
    PlatformPaused,
    /// Withdrawable instructor earnings per (instructor, token) pair (in stroops)
    InstructorEarnings(Address, Address),
    /// Legacy per-instructor lifetime earnings accumulator. Retained for
    /// storage-layout compatibility only; lifetime earnings are tracked
    /// token-scoped in `InstructorLifetimeEarnings` (#645).
    InstructorTotalEarnings(Address),
    /// Lifetime net earnings per (instructor, token) pair (in stroops).
    /// Withdrawals do not reduce this counter; refunds do. Keeping the key
    /// token-scoped prevents mixing amounts denominated in different tokens.
    InstructorLifetimeEarnings(Address, Address),
    /// Number of courses registered by an instructor
    InstructorCourseCount(Address),
    /// Number of currently pending courses for an instructor
    InstructorPendingCourseCount(Address),
    /// Ordered list of course IDs registered by a specific instructor
    /// (append-only — course status changes never remove an entry).
    InstructorCourseList(Address),
    /// Maximum number of courses an instructor can register
    MaxCoursesPerInstructor,
    /// Minimum ledger sequences required between course registration and approval
    MinReviewDelay,
    /// Refund window delay in ledger sequences
    RefundWindow,
    /// Admin-configurable processing deadline (in ledger sequences) for a
    /// pending refund request. Once it elapses the student may self-approve
    /// the refund via `claim_refund` without admin action.
    RefundProcessingDeadline,
    /// Refund request record by (student_address, course_id)
    RefundRequest(Address, String),
    /// Blocklist of instructor addresses who are frozen
    InstructorBlocked(Address),
    /// Ordered list of all registered course IDs (on-chain catalog)
    CourseList,
    /// Archived past `Enrollment` records for a (student, course_id) pair,
    /// preserved when a completed or expired student re-enrolls via
    /// `re_enroll()`.
    EnrollmentHistory(Address, String),
    /// Aggregate reputation stats for an instructor (total students,
    /// completions, certificates issued) — see `InstructorStats`.
    InstructorStats(Address),
    /// Blocklist of student addresses who are banned from the platform
    StudentBlocked(Address),
    /// Per-token fee configuration (maps token address → FeeConfig)
    FeeConfig(Address),
    /// Risk fee configuration for surcharge pricing
    RiskFeeConfig,
    /// Flag indicating whether risk-based fee pricing is enabled
    RiskConfigEnabled,
    /// Persistent total active enrollments; legacy deployments used instance storage.
    /// Total active paid enrollments across all courses platform-wide.
    /// Free-course enrollments are excluded so they cannot consume paid
    /// platform capacity.
    TotalActiveEnrollments,
    /// Maximum total active paid enrollments allowed platform-wide.
    /// Free-course enrollments do not count against this cap.
    PlatformEnrollmentCap,
    /// A proposed contract Wasm upgrade awaiting its time-lock, if any.
    PendingUpgrade,
    /// Configurable time-lock (in ledger sequences) that must elapse
    /// between an upgrade proposal and its execution.
    UpgradeTimelock,
    /// Waitlist for a course - ordered list of student addresses waiting for enrollment
    CourseWaitlist(String),
    /// Global registry of all instructor addresses who have registered courses
    InstructorRegistry,
    /// Archived course records by course ID, stored to enforce cooldown
    /// period before the same course ID can be re-registered.
    ArchivedCourse(String),
    /// Configurable challenge period (in ledger sequences) after which
    /// a pending certificate revocation becomes permanent.
    RevocationChallengePeriod,
    /// Ordered (append-only) list of certificate IDs issued for a course.
    /// Populated by `issue_certificate` and consumed by course-wide bulk
    /// operations such as `bulk_revoke_course_certificates()`.
    CourseCertificates(String),
    /// Legacy reverse-lookup key, retained for storage-key compatibility.
    /// New enrollments do not write this key; `issue_certificate` accepts the
    /// student and course ID directly.
    EnrollmentByRef(String),
    /// Counter for generating unique enrollment references
    EnrollmentRefCounter,
    /// Global registry of approver addresses with course approval authority
    Approver(Address),
    /// Ledger sequence when init() was called — used to enforce
    /// a governance window before approve_course() can be called.
    InitLedger,
    /// Ledger sequence of the last successful transfer_admin() call.
    /// Used to enforce a minimum cooldown between consecutive admin key
    /// rotations, preventing rapid-rotation attacks after a compromise.
    LastAdminTransferLedger,
    /// Legacy per-course failure-counter key retained for storage compatibility.
    CourseFailureCount(String),
}

/// Overflow keys split out to avoid the #[contracttype] variant-count limit.
#[contracttype]
pub enum DataKey2 {
    /// Maximum pending courses per instructor limit
    MaxPendingCoursesPerInstructor,
    /// Default minimum ledger sequences required between enroll() and
    /// mark_completed() for newly-registered courses (admin-configurable).
    DefaultMinCompletionLedgers,
    /// Tokens classified as BTC/ETH-denominated for risk-surcharge pricing.
    BtcEthToken(Address),
    /// Pending admin review of a challenged certificate revocation.
    RevocationChallenge(String),
    /// Ordered list of all whitelisted token addresses.
    /// Maintained in sync with `ApprovedToken(Address)` entries so that
    /// `get_approved_tokens()` can enumerate them without an index scan.
    ApprovedTokenList,
    /// Lifetime enrollment count per student (new-customer risk flag).
    StudentEnrollmentCount(Address),
    /// Second-generation legacy instance key for the per-instructor course
    /// count. Read only as a fallback after the authoritative persistent key
    /// and before the original DataKey::InstructorCourseCount key.
    InstructorCourseCountLegacy(Address),
    /// Second-generation legacy instance key for the per-instructor pending
    /// count. Read only as a fallback after the authoritative persistent key
    /// and before DataKey::InstructorPendingCourseCount.
    InstructorPendingCountLegacy(Address),
    /// AUTHORITATIVE per-instructor course count. All reads must go through
    /// read_instructor_course_count so legacy deployments remain supported.
    InstructorCourseCountPersistent(Address),
    /// AUTHORITATIVE per-instructor pending course count. All reads must go
    /// through read_instructor_pending_course_count.
    InstructorPendingCountPersistent(Address),
    /// Threshold price (in stroops) above which a course is "high-value"
    /// and requires co-signature from two different admins to approve
    HighValueCourseThreshold,
    /// Stores the first approver's address for a high-value course pending co-signature
    HighValueCourseApproval(String),
    /// Total outstanding un-withdrawn instructor earnings for a token (in stroops)
    TotalInstructorEarnings(Address),
    /// Total outstanding arbitration fees held for a token (in stroops)
    TotalArbitrationFees(Address),
    /// Arbitration fee configuration, keyed by the settlement token.
    ArbitrationFeeConfig(Address),
    /// Arbitration fees currently held by the contract for a given token.
    /// These funds are reserved for pending arbitration cases and are not
    /// available for instructor withdrawals or emergency sweeps.
    ArbitrationFeesHeld(Address),
    InstructorFeeTiers,
    /// Bounded admin-supplied reason for freezing an instructor.
    InstructorBlockReason(Address),
    /// Bounded admin-supplied reason for blocking a student.
    StudentBlockReason(Address),
    /// Contract-held reserve, per token, that funds the platform-fee share of
    /// refunds so they never need a signature from the treasury account
    RefundReserve(Address),
    /// Platform-fee refunds committed to pending refund requests, per token
    /// (in stroops). Incremented when a refund request is filed and released
    /// when it is resolved, so `get_total_liabilities` protects the funds
    /// outstanding requests will need from `withdraw_tokens`.
    CommittedRefundReserve(Address),
    /// Explicit fee override in basis points for an unarchived course.
    CourseFeeOverrideBps(String),
    /// Snapshot of course terms keyed by `(course_id, version)` (#371).
    CourseTerms(String, u32),
    /// Keyed by course ID, registration ledger, and coupon code hash.
    CourseCoupon(String, u32, BytesN<32>),
    /// Per-instructor set of token addresses in which the instructor currently
    /// holds a non-zero withdrawable earnings balance.
    InstructorEarningTokens(Address),
    /// Net cumulative platform fees collected for a token (incremented on
    /// enrollment fee collection, decremented on refunds).
    PlatformFeesCollected(Address),
    /// Ordered (append-only) list of certificate IDs issued to a student (#414).
    /// Populated by `issue_certificate` and read by `get_certificates_by_student`.
    StudentCertificates(Address),
    /// Course ID at position `u32` in the on-chain catalog (#395). Each index
    /// is its own persistent entry so registration never rewrites the list.
    CourseIndex(u32),
    /// Number of indexed entries in the on-chain catalog (#395).
    CourseCount,
    /// Incremental number of courses currently in each lifecycle status.
    CourseStatusCount(CourseStatus),
    /// Incremental number of currently live (not revoked) certificates.
    TotalCertificates,
    /// Append-only list of tokens that have accrued platform fees.
    PlatformFeeTokens,
    /// Course ID at position `u32` in an instructor's course list (#396).
    InstructorCourseIndex(Address, u32),
    /// Cached token decimals for approved tokens.
    ApprovedTokenDecimals(Address),
    /// Pending co-instructor invitation for a course.
    PendingCoInstructor(String, Address),
    /// List of pending co-instructor addresses for a course.
    PendingCoInstructorList(String),
    /// Accumulated platform fees for a token (swept to treasury).
    PlatformFeesAccumulated(Address),
    /// Expiration ledger for pending admin transfer.
    PendingAdminExpiresAt,
    /// Course statistics (total enrollments, active enrollments, etc.).
    CourseStats(String),
    /// Counter for generating unique arbitration case IDs.
    ArbitrationCaseCounter,
    /// Exclusive ledger deadline for an instructor promotion.
    InstructorFeeHoliday(Address),
    TreasurySplit,
    PendingTreasurySplit,
    /// Immutable certificate template snapshot keyed by `(course_id, version)`.
    CertificateTemplate(String, u32),
    /// Latest registered certificate template version for a course (0/absent = none).
    CertificateTemplateVersion(String),
    /// Optional 32-byte review note hash recorded by an approver or admin
    /// on `approve_course_with_note` or `reject_course_with_note`.
    CourseReviewNoteHash(String),
    /// Counter for generating unique dispute IDs
    DisputeCounter,
    /// Dispute record by dispute ID
    QualityDispute(String),
    /// Disputes indexed by (student, course_id) for fast lookup
    StudentCourseDispute(Address, String),
    /// Preview enrollment configuration by course ID
    PreviewConfig(String),
}

/// Overflow keys split out to avoid the #[contracttype] variant-count limit (DataKey3).
#[contracttype]
pub enum DataKey3 {
    /// Preview enrollment record by (student, course_id)
    PreviewEnrollment(Address, String),
    /// Warning count per instructor for quality disputes
    InstructorWarningCount(Address),
    /// Index of courses by category for discovery
    CoursesByCategory(String),
    /// Index of courses by language for filtering
    CoursesByLanguage(String),
    /// Configurable validity window (in ledgers) for pending co-instructor
    /// invitations.
    CoInstructorInviteExpiry,
    /// Instructor address at position `u32` in the global registry (#901).
    InstructorRegistryIndex(u32),
    /// Number of indexed entries in the global instructor registry (#901).
    InstructorRegistryCount,
    /// O(1) membership check for the global instructor registry (#901).
    InstructorRegistryMembership(Address),
    ReferralShareBps,
    ReferralEarnings(Address, Address),
    ReferralTotalEarnings(Address),
    SubscriptionPlan(u32),
    SubscriptionPlanCounter,
    Subscription(Address, Address),
    CourseCohorts(String),
    TransferPolicy(String),
    /// Bundled course offering keyed by bundle ID.
    Bundle(String),
    /// Monotonic scholarship pool counter.
    ScholarshipPoolCounter,
    /// Sponsor-funded scholarship pool keyed by pool ID.
    ScholarshipPool(String),
    /// Whether a student has already claimed a given scholarship pool.
    ScholarshipClaimed(String, Address),
    /// Original payer for an enrollment when different from the student.
    EnrollmentPayer(Address, String),
    /// Installment configuration for a course.
    InstallmentPlan(String),
    /// Per-enrollment installment payment state.
    InstallmentState(Address, String),
    /// Maps a course ID to the latest scholarship pool created for it.
    ScholarshipPoolAlias(String),
    /// Incremental reputation counters for an instructor (#978).
    InstructorReputationStats(Address),
    /// Aggregate star-rating counters for a course (#978).
    CourseRatingStats(String),
    /// Star rating submitted by a student for a course (#978).
    StudentCourseRating(Address, String),
    /// Aggregate rating (count + star sum) for a course (#962).
    CourseRating(String),
    /// Optional permission bits for an accepted course co-instructor (#1133).
    CoPermissions(String, Address),
    CompletionRebateConfig,
    /// Unswept platform fees attributed to each instructor, by token.
    InstructorFeeContributions(Address, Address),
    InstructorFeeQueue(Address, u64),
    InstructorFeeQueueBounds(Address),
    AttributedPlatformFees(Address),
    CertificateRevocationDetails(String),
    /// Off-chain instructor profile commitment set by
    /// `register_instructor()` before (or after) publishing a course (#997).
    InstructorProfile(Address),
    /// Course ID at position `u32` in a student's enrollment list (#996),
    /// in first-enrollment order. Append-only: refunds, expiry, and
    /// re-enrollment never remove or duplicate an entry, so
    /// `get_student_overview` can page a student's courses without
    /// scanning the catalog.
    StudentCourseIndex(Address, u32),
    /// Number of indexed entries in a student's enrollment list (#996).
    StudentCourseCount(Address),
    /// Dedupe marker: present once `course_id` is in the student's
    /// enrollment index (#996), so re-enrolling never duplicates it.
    StudentCourseIndexed(Address, String),
}



impl HamplardContract {
    pub(super) fn read_total_active_enrollments(env: &Env) -> u32 {
        let key = DataKey::TotalActiveEnrollments;
        if let Some(count) = env.storage().persistent().get(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
            return count;
        }
        env.storage().instance().get(&key).unwrap_or(0)
    }

    pub(super) fn write_total_active_enrollments(env: &Env, count: u32) {
        let key = DataKey::TotalActiveEnrollments;
        env.storage().persistent().set(&key, &count);
        env.storage().persistent().extend_ttl(
            &key,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );
        if env.storage().instance().has(&key) {
            env.storage().instance().remove(&key);
        }
    }

    /// Apply one paid-enrollment counter mutation, migrating any legacy
    /// instance value on the first write.
    pub(super) fn adjust_total_active_enrollments(env: &Env, increment: bool) {
        let current = Self::read_total_active_enrollments(env);
        let updated = if increment {
            current
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow))
        } else {
            current.saturating_sub(1)
        };
        Self::write_total_active_enrollments(env, updated);
    }

    /// Increment net cumulative platform fees collected for `token`.
    pub(super) fn increment_platform_fees_collected(env: &Env, token: &Address, amount: i128) {
        let key = DataKey2::PlatformFeesCollected(token.clone());
        let current: i128 = env.storage().instance().get(&key).unwrap_or(0);
        let updated = current
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        env.storage().instance().set(&key, &updated);
    }

    /// Decrement net cumulative platform fees collected for `token`.
    pub(super) fn decrement_platform_fees_collected(env: &Env, token: &Address, amount: i128) {
        let key = DataKey2::PlatformFeesCollected(token.clone());
        let current: i128 = env.storage().instance().get(&key).unwrap_or(0);
        let updated = current.saturating_sub(amount);
        if updated == 0 {
            env.storage().instance().remove(&key);
        } else {
            env.storage().instance().set(&key, &updated);
        }
    }

    /// Persist a value and extend its TTL in one step.
    ///
    /// Every persistent write must go through this helper so a key can never
    /// be written without also renewing its TTL.
    pub(super) fn persist<K, V>(env: &Env, key: &K, value: &V)
    where
        K: IntoVal<Env, Val>,
        V: IntoVal<Env, Val>,
    {
        env.storage().persistent().set(key, value);
        env.storage().persistent().extend_ttl(
            key,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );
    }

    /// Extend the persistent storage TTL of `key` if it exists.
    pub(super) fn extend_persistent_ttl_if_exists<K>(env: &Env, key: &K)
    where
        K: IntoVal<Env, Val>,
    {
        if env.storage().persistent().has(key) {
            env.storage().persistent().extend_ttl(
                key,
                Self::PERSISTENT_TTL_THRESHOLD,
                Self::PERSISTENT_TTL_EXTEND_TO,
            );
        }
    }

    /// Number of entries in the indexed on-chain catalog (#395).
    ///
    /// The legacy `CourseList` Vec is migrated once, on first access after an
    /// upgrade, into `CourseIndex(u32)` entries. All later reads and writes
    /// touch only fixed-size entries.
    pub(super) fn course_catalog_count(env: &Env) -> u32 {
        let count_key = DataKey2::CourseCount;
        if let Some(count) = env.storage().persistent().get::<DataKey2, u32>(&count_key) {
            return count;
        }

        let legacy_key = DataKey::CourseList;
        let legacy: Vec<String> = env
            .storage()
            .persistent()
            .get(&legacy_key)
            .unwrap_or_else(|| Vec::new(env));
        for (i, course_id) in legacy.iter().enumerate() {
            Self::persist(env, &DataKey2::CourseIndex(i as u32), &course_id);
        }
        Self::persist(env, &count_key, &legacy.len());
        env.storage().persistent().remove(&legacy_key);
        legacy.len()
    }

    /// Number of courses registered by `instructor` in the indexed list (#396).
    ///
    /// Migrates a legacy `InstructorCourseList` Vec on first access so the
    /// stored count and the indexed entries stay in sync.
    pub(super) fn instructor_course_index_count(env: &Env, instructor: &Address) -> u32 {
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
            let count_key = DataKey::InstructorCourseCountPersistent(instructor.clone());
            if env
                .storage()
                .persistent()
                .get::<DataKey, u32>(&count_key)
                .unwrap_or(0)
                < legacy.len()
            {
                Self::persist(env, &count_key, &legacy.len());
            }
            env.storage().persistent().remove(&legacy_key);
        }
        Self::read_instructor_course_count(env, instructor)
    }

    /// Persist a `CourseTerms` snapshot for `course.version` (#371).
    pub(super) fn save_course_terms(env: &Env, course: &Course) {
        let terms = CourseTerms {
            price: course.price,
            platform_fee_percent: course.platform_fee_percent,
            content_hash: course.content_hash.clone(),
            max_capacity: course.max_capacity,
            capacity_mode: course.capacity_mode.clone(),
        };
        Self::persist(
            env,
            &DataKey2::CourseTerms(course.id.clone(), course.version),
            &terms,
        );
    }

    pub(super) fn persist_course(env: &Env, course_id: &String, course: &Course) {
        Self::persist(env, &DataKey::Course(course_id.clone()), course);
    }

    pub(super) fn read_course_stats(env: &Env, course_id: &String, course: &Course) -> CourseStats {
        env.storage()
            .persistent()
            .get::<DataKey2, CourseStats>(&DataKey2::CourseStats(course_id.clone()))
            .unwrap_or(CourseStats {
                total_enrollments: course.total_enrollments,
                active_enrollments: course.active_enrollments,
                total_earned: course.total_earned,
                total_completions: 0,
                total_refunds: course.refund_count,
                gross_revenue: course
                    .total_earned
                    .checked_add(course.total_refunded)
                    .unwrap_or(course.total_earned),
                total_refunded: course.total_refunded,
                net_revenue: course.total_earned,
                revenue_by_token: {
                    let mut revenue = Vec::new(env);
                    revenue.push_back(CourseRevenue {
                        token: course.token.clone(),
                        gross: course
                            .total_earned
                            .checked_add(course.total_refunded)
                            .unwrap_or(course.total_earned),
                        refunded: course.total_refunded,
                        net: course.total_earned,
                    });
                    revenue
                },
            })
    }

    pub(super) fn write_course_stats(env: &Env, course_id: &String, stats: &CourseStats) {
        Self::persist(env, &DataKey2::CourseStats(course_id.clone()), stats);
    }

    pub(super) fn merge_course_stats(env: &Env, course_id: &String, mut course: Course) -> Course {
        if let Some(stats) = env
            .storage()
            .persistent()
            .get::<DataKey2, CourseStats>(&DataKey2::CourseStats(course_id.clone()))
        {
            course.total_enrollments = stats.total_enrollments;
            course.active_enrollments = stats.active_enrollments;
            course.total_earned = stats.total_earned;
        }
        course
    }

    pub(super) fn get_course_internal(env: &Env, course_id: &String) -> Option<Course> {
        if let Some(course) = env
            .storage()
            .persistent()
            .get::<DataKey, Course>(&DataKey::Course(course_id.clone()))
        {
            return Some(Self::merge_course_stats(env, course_id, course));
        }

        // If not found in active courses, check archived courses
        env.storage()
            .persistent()
            .get::<DataKey, Course>(&DataKey::ArchivedCourse(course_id.clone()))
            .map(|course| Self::merge_course_stats(env, course_id, course))
    }

    pub(super) fn get_enrollment_internal(
        env: &Env,
        student: &Address,
        course_id: &String,
    ) -> Enrollment {
        env.storage()
            .persistent()
            .get(&DataKey::Enrollment(student.clone(), course_id.clone()))
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::EnrollmentNotFound))
    }

    pub(super) fn get_student_enrollment_count_internal(env: &Env, student: &Address) -> u32 {
        env.storage()
            .persistent()
            .get(&DataKey2::StudentEnrollmentCount(student.clone()))
            .unwrap_or(0)
    }

    pub(super) fn increment_student_enrollment_count(env: &Env, student: &Address) {
        let key = DataKey2::StudentEnrollmentCount(student.clone());
        let count = Self::get_student_enrollment_count_internal(env, student)
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(env, &key, &count);
    }

    /// Convert a u32 counter to a Soroban String (decimal representation).
    /// Used for generating unique enrollment references.
    pub(super) fn counter_to_string(env: &Env, n: u32) -> String {
        if n == 0 {
            return String::from_str(env, "0");
        }
        let mut digits = [0u8; 10]; // u32 has at most 10 decimal digits
        let mut len = 0;
        let mut val = n;
        while val > 0 {
            digits[len] = b'0' + (val % 10) as u8;
            val /= 10;
            len += 1;
        }
        // Reverse in place
        let mut i = 0;
        while i < len / 2 {
            let tmp = digits[i];
            digits[i] = digits[len - 1 - i];
            digits[len - 1 - i] = tmp;
            i += 1;
        }
        String::from_bytes(env, &digits[..len])
    }

    pub(super) fn generate_arbitration_case_id(env: &Env, course_id: &String) -> String {
        let key = DataKey2::ArbitrationCaseCounter;
        let counter: u32 = env.storage().persistent().get(&key).unwrap_or(1);
        let next_counter = counter
            .checked_add(1)
            .expect("arbitration case ID counter overflow");
        Self::persist(env, &key, &next_counter);

        let mut bytes = course_id.to_bytes();
        let separator = String::from_str(env, "-arb-").to_bytes();
        for byte in separator.iter() {
            bytes.push_back(byte);
        }
        for byte in Self::counter_to_string(env, counter).to_bytes().iter() {
            bytes.push_back(byte);
        }
        String::from_bytes(env, &bytes)
    }

    /// Generate a unique enrollment reference.
    pub(super) fn generate_enrollment_ref(env: &Env) -> String {
        let key = DataKey::EnrollmentRefCounter;
        let counter: u32 = env
            .storage()
            .persistent()
            .get(&key)
            .or_else(|| env.storage().instance().get(&key))
            .unwrap_or(1);
        env.storage().persistent().set(
            &key,
            &counter
                .checked_add(1)
                .expect("enrollment reference counter overflow"),
        );
        env.storage().persistent().extend_ttl(
            &key,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );

        Self::counter_to_string(env, counter)
    }

    pub(super) fn credit_instructor_earnings(
        env: &Env,
        instructor: &Address,
        token: &Address,
        amount: i128,
    ) {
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
            .unwrap_or_else(|| panic!("overflow computing instructor lifetime earnings"));
        env.storage().persistent().set(&lifetime_key, &new_lifetime);
        env.storage().persistent().extend_ttl(
            &lifetime_key,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );

        // Track total outstanding instructor earnings for this token across all instructors
        let outstanding_key = DataKey2::TotalInstructorEarnings(token.clone());
        let current_outstanding: i128 = env.storage().instance().get(&outstanding_key).unwrap_or(0);
        let new_outstanding = current_outstanding
            .checked_add(amount)
            .unwrap_or_else(|| panic!("overflow computing total outstanding instructor earnings"));
        env.storage()
            .instance()
            .set(&outstanding_key, &new_outstanding);
    }

    pub(super) fn migrate_course_record(env: &Env, key: &DataKey) {
        let stored: Val = env
            .storage()
            .persistent()
            .get(key)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        if Course::try_from_val(env, &stored).is_ok() {
            return;
        }

        let mut fields = Map::<Symbol, Val>::try_from_val(env, &stored)
            .unwrap_or_else(|_| panic!("course record has an unsupported storage layout"));
        let field = Symbol::new(env, "total_refunded");
        if !fields.contains_key(field.clone()) {
            fields.set(field, 0i128.into_val(env));
        }
        let field = Symbol::new(env, "refund_count");
        if !fields.contains_key(field.clone()) {
            fields.set(field, 0u32.into_val(env));
        }
        let field = Symbol::new(env, "capacity_mode");
        if !fields.contains_key(field.clone()) {
            fields.set(field, CapacityMode::Lifetime.into_val(env));
        }
        let field = Symbol::new(env, "categories");
        if !fields.contains_key(field.clone()) {
            fields.set(field, Vec::<String>::new(env).into_val(env));
        }
        let field = Symbol::new(env, "co_instructors");
        if !fields.contains_key(field.clone()) {
            fields.set(field, Vec::<CoInstructor>::new(env).into_val(env));
        }
        let field = Symbol::new(env, "certificates_revoked");
        if !fields.contains_key(field.clone()) {
            fields.set(field, 0u32.into_val(env));
        }
        let field = Symbol::new(env, "paused_by");
        if !fields.contains_key(field.clone()) {
            fields.set(field, PausedBy::None.into_val(env));
        }

        let stored = fields.into_val(env);
        let course = Course::try_from_val(env, &stored)
            .unwrap_or_else(|_| panic!("course record has an unsupported storage layout"));
        Self::persist(env, key, &course);
    }

    /// Read an instructor's total course count.
    ///
    /// Reads the persistent counter, falling back to the legacy instance
    /// entry for instructors whose counters were written before the
    /// storage-layout migration. See `migrate_instructor_counters`.
    pub(super) fn read_instructor_course_count(env: &Env, instructor: &Address) -> u32 {
        let key = DataKey2::InstructorCourseCountPersistent(instructor.clone());
        if let Some(count) = env.storage().persistent().get::<DataKey2, u32>(&key) {
            return count;
        }
        env.storage()
            .instance()
            .get::<DataKey2, u32>(&DataKey2::InstructorCourseCountLegacy(instructor.clone()))
            .unwrap_or(0)
    }

    /// Read an instructor's pending course count.
    ///
    /// Reads the persistent counter, falling back to the legacy instance
    /// entry for instructors whose counters were written before the
    /// storage-layout migration. See `migrate_instructor_counters`.
    pub(super) fn read_instructor_pending_course_count(env: &Env, instructor: &Address) -> u32 {
        let key = DataKey2::InstructorPendingCountPersistent(instructor.clone());
        if let Some(count) = env.storage().persistent().get::<DataKey2, u32>(&key) {
            return count;
        }
        env.storage()
            .instance()
            .get::<DataKey2, u32>(&DataKey2::InstructorPendingCountLegacy(instructor.clone()))
            .unwrap_or(0)
    }

    pub(super) fn debit_instructor_earnings(
        env: &Env,
        instructor: &Address,
        token: &Address,
        amount: i128,
    ) {
        let key = DataKey::InstructorEarnings(instructor.clone(), token.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        if amount > current {
            soroban_sdk::panic_with_error!(&env, Error::InvalidWithdrawal);
        }
        let new_balance = current - amount;
        if new_balance == 0 {
            env.storage().persistent().remove(&key);
            Self::remove_instructor_earning_token(env, instructor, token);
        } else {
            Self::persist(&env, &key, &new_balance);
        }
        // Refunds reduce the token-scoped lifetime net earnings accumulator.
        // Withdrawals never touch this counter (#645).
        let lifetime_key = DataKey::InstructorLifetimeEarnings(instructor.clone(), token.clone());
        let current_lifetime: i128 = env.storage().persistent().get(&lifetime_key).unwrap_or(0);
        let new_lifetime = current_lifetime.saturating_sub(amount);
        if new_lifetime == 0 {
            env.storage().persistent().remove(&lifetime_key);
        } else {
            env.storage().persistent().set(&lifetime_key, &new_lifetime);
        }

        // Decrement the token-scoped lifetime net earnings accumulator. Use a
        // saturating subtraction so refunds for enrollments created before this
        // key existed cannot be blocked by an unmigrated (zero) counter.
        let lifetime_key = DataKey::InstructorLifetimeEarnings(instructor.clone(), token.clone());
        let current_lifetime: i128 = env.storage().persistent().get(&lifetime_key).unwrap_or(0);
        let new_lifetime = current_lifetime.saturating_sub(amount);
        if new_lifetime == 0 {
            env.storage().persistent().remove(&lifetime_key);
        } else {
            Self::persist(&env, &lifetime_key, &new_lifetime);
        }

        // Decrement the token-scoped lifetime net earnings accumulator. Use a
        // saturating subtraction so refunds for enrollments created before this
        // key existed cannot be blocked by an unmigrated (zero) counter.
        let lifetime_key = DataKey::InstructorLifetimeEarnings(instructor.clone(), token.clone());
        let current_lifetime: i128 = env.storage().persistent().get(&lifetime_key).unwrap_or(0);
        let new_lifetime = current_lifetime.saturating_sub(amount);
        if new_lifetime == 0 {
            env.storage().persistent().remove(&lifetime_key);
        } else {
            Self::persist(&env, &lifetime_key, &new_lifetime);
        }

        // Decrement total outstanding instructor earnings for this token
        let outstanding_key = DataKey2::TotalInstructorEarnings(token.clone());
        let current_outstanding: i128 = env.storage().instance().get(&outstanding_key).unwrap_or(0);
        let new_outstanding = current_outstanding.saturating_sub(amount);
        if new_outstanding == 0 {
            env.storage().instance().remove(&outstanding_key);
        } else {
            env.storage()
                .instance()
                .set(&outstanding_key, &new_outstanding);
        }
    }

    /// Ensure `token` is present in `instructor`'s non-zero earning tokens set.
    pub(super) fn add_instructor_earning_token(env: &Env, instructor: &Address, token: &Address) {
        let key = DataKey2::InstructorEarningTokens(instructor.clone());
        let mut tokens: Vec<Address> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| Vec::new(env));
        if !tokens.contains(token) {
            tokens.push_back(token.clone());
            Self::persist(env, &key, &tokens);
        }
    }

    /// Remove `token` from `instructor`'s non-zero earning tokens set.
    pub(super) fn remove_instructor_earning_token(
        env: &Env,
        instructor: &Address,
        token: &Address,
    ) {
        let key = DataKey2::InstructorEarningTokens(instructor.clone());
        if let Some(tokens) = env
            .storage()
            .persistent()
            .get::<DataKey2, Vec<Address>>(&key)
        {
            let mut updated = Vec::new(env);
            for t in tokens.iter() {
                if t != *token {
                    updated.push_back(t);
                }
            }
            if updated.is_empty() {
                env.storage().persistent().remove(&key);
            } else {
                Self::persist(env, &key, &updated);
            }
        }
    }

    /// Add to the per-token arbitration fee reserve.
    pub(super) fn credit_arbitration_fees_held(env: &Env, token: &Address, amount: i128) {
        let key = DataKey2::ArbitrationFeesHeld(token.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        let new_balance = current
            .checked_add(amount)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        env.storage().persistent().set(&key, &new_balance);
        env.storage().persistent().extend_ttl(
            &key,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );
    }

    /// Release from the per-token arbitration fee reserve.
    pub(super) fn debit_arbitration_fees_held(env: &Env, token: &Address, amount: i128) {
        let key = DataKey2::ArbitrationFeesHeld(token.clone());
        let current: i128 = env.storage().persistent().get(&key).unwrap_or(0);
        if amount > current {
            soroban_sdk::panic_with_error!(&env, Error::InconsistentState);
        }
        let new_balance = current - amount;
        if new_balance == 0 {
            env.storage().persistent().remove(&key);
        } else {
            env.storage().persistent().set(&key, &new_balance);
        }
    }

    /// Load an instructor's reputation stats, apply `f`, and persist the result.
    pub(super) fn update_instructor_stats<F: FnOnce(&mut InstructorStats)>(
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
}
