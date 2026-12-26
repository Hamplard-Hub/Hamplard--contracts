use soroban_sdk::{contractimpl, token, Address, BytesN, Env, String, Symbol, Vec};

use super::*;

#[contractimpl]
impl HamplardContract {
    /// Quote the payment split for enrolling a student in a course.
    ///
    /// Returns `(price, platform_fee, instructor_share)` using the course's
    /// token fee configuration, registration-time fee floor, and current risk
    /// settings.
    pub fn quote_enrollment(env: Env, course_id: String, student: Address) -> (i128, i128, i128) {
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(&env, &student, &course.token);
        let (instructor_share, platform_fee, _) = Self::calculate_enrollment_split(
            &env,
            &course.token,
            course.price,
            Self::course_fee_override_bps(&env, &course_id),
            is_new_customer,
            is_btc_eth,
        );

        (course.price, platform_fee, instructor_share)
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
    pub fn enroll(env: Env, student: Address, course_id: String, max_price: i128) -> bool {
        student.require_auth();
        Self::enroll_internal(&env, &student, &course_id, max_price)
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
            let id = course_ids.get(i).unwrap();
            if seen.contains_key(id.clone()) {
                soroban_sdk::panic_with_error!(&env, Error::DuplicateCourseInBatch);
            }
            seen.set(id, true);
        }

        // Validate every course before any mutation, reading each record once (#706)
        for i in 0..course_ids.len() {
            let course_id = course_ids.get(i).unwrap();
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
            let course_id = course_ids.get(i).unwrap();
            Self::enroll_internal(&env, &student, &course_id, max_price);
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


    /// #706 — Callers read the `Course` once and pass it in so validation does
    /// not load the same record again.
    fn validate_enrollment(env: &Env, student: &Address, course_id: &String, course: &Course) {
        Self::validate_enrollment_for(env, student, course_id, course, true);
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
        require_not_enrolled: bool,
    ) {
        if env
            .storage()
            .instance()
            .get(&DataKey::PlatformPaused)
            .unwrap_or(false)
        {
            Self::emit_enrollment_failed(env, student, course_id, "PLATFORM_PAUSED");
            soroban_sdk::panic_with_error!(&env, Error::PlatformPaused);
        }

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
            soroban_sdk::panic_with_error!(&env, Error::StudentBlocked);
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

        // Free courses do not consume the paid-enrollment platform cap.
        if course.price > 0 {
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
            let prereq_id = course.prerequisite_course_ids.get(i).unwrap();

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

    fn enroll_internal(
        env: &Env,
        student: &Address,
        course_id: &String,
        max_price: i128,
    ) -> bool {
        Self::validate_enrollment(env, student, course_id);

        let mut course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        // #361 — Guard against a price change between the price the student
        // approved and execution: revert before any payment is attempted when
        // the current price exceeds the student's stated maximum.
        Self::assert_price_within_limit(env, course.price, max_price);

        let token_client = token::Client::new(env, &course.token);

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

        // Shared payment + fee split with re_enroll() (#359).
        let Some((actual_amount_paid, platform_amount, instructor_amount)) =
            Self::collect_enrollment_payment(env, student, course_id, &course)
        else {
            return false;
        };
        let treasury = Self::effective_treasury(env);

        // Transfer succeeded — reset the circuit-breaker failure counter.
        // Also check whether the pre-incremented count crossed the threshold:
        // if CIRCUIT_BREAKER_THRESHOLD consecutive calls all failed before this
        // success, the course will have been paused by a prior invocation, so
        // this success can still proceed (the course status check in
        // validate_enrollment would have rejected it if it were Paused).
        Self::persist(&env, &failure_key, &0u32);

        // If the pre-incremented failure count hit the threshold (meaning this
        // successful call was preceded by CIRCUIT_BREAKER_THRESHOLD-1 failures),
        // check whether we should auto-pause. In practice the course would already
        // be Paused from the last failing invocation reaching the threshold, but
        // we guard here for completeness. The real auto-pause path fires in the
        // failure branch below — reached only when the transfer above panics and
        // Soroban reverts this transaction, leaving the incremented counter in
        // storage. On the *next* call, new_failure_count will equal the threshold
        // and we auto-pause before even attempting a transfer.
        if new_failure_count >= Self::CIRCUIT_BREAKER_THRESHOLD
            && course.status == CourseStatus::Active
        {
            course.status = CourseStatus::Paused;
            course.last_updated_ledger = env.ledger().sequence();
            Self::persist_course(&env, &course_id, &course);
            env.events().publish(
                (
                    Symbol::new(&env, "course_circuit_breaker_tripped"),
                    course_id.clone(),
                ),
                (
                    course_id.clone(),
                    new_failure_count,
                    env.ledger().sequence(),
                ),
            );
        }

        // Record enrollment
        let enrollment_ref = Self::generate_enrollment_ref(&env, &student, &course_id);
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
        };

        Self::persist(
            &env,
            &DataKey::Enrollment(student.clone(), course_id.clone()),
            &enrollment,
        );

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
            .checked_add(course.price)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);
        Self::write_course_stats(&env, &course_id, &stats);

        // Platform-wide counter — written once (#641).
        let total_active = Self::read_total_active_enrollments(env);
        Self::write_total_active_enrollments(
            env,
            total_active
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)),
        );

        Self::update_instructor_stats(env, &course.instructor, |s| {
            s.total_students = s
                .total_students
                .checked_add(1)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        });

        Self::increment_student_enrollment_count(env, student);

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
    fn enroll_internal_validated(env: &Env, student: &Address, course_id: &String) -> i128 {
        let mut course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
    fn enroll_internal_validated(
        env: &Env,
        student: &Address,
        course_id: &String,
        max_price: i128,
    ) -> i128 {
        let mut course = Self::get_course_internal(env, course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));

        // #361 — See enroll_internal().
        Self::assert_price_within_limit(env, course.price, max_price);

        let token_client = token::Client::new(env, &course.token);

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

        let (instructor_amount, platform_amount) = Self::deduct_fee(
            env,
            &course.token,
            course.price,
            course_fee_override_bps,
            false,
            false,
        );

        // Fetch treasury, applying any pending treasury update if effective
        let treasury = Self::read_treasury(env);
        let mut treasury: Address = env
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
                treasury = pending.address.clone();
                env.storage().instance().set(&DataKey::Treasury, &treasury);
                env.storage().instance().remove(&DataKey::PendingTreasury);
            }
        }
        let treasury: Address = Self::read_treasury(&env);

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

        // Pre-increment: if the transfer below panics, this increment is committed
        // because Soroban reverts the *caller's* transaction, not the storage writes
        // that already landed in a prior successful invocation. The counter therefore
        // accumulates across failed calls to the same course.
        let new_failure_count = failure_count
            .checked_add(1)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        Self::persist(&env, &failure_key, &new_failure_count);

        let actual_amount_paid = if course.price > 0 {
            // Verify actual transfer amount by checking balance before and after.
            // If the token rejects the payment, emit the failure trace and exit
            // without mutating enrollment state.
            let balance_before = token_client.balance(&env.current_contract_address());
            if token_client
                .try_transfer(student, &env.current_contract_address(), &course.price)
                .is_err()
            {
                Self::emit_enrollment_failed(env, student, course_id, "INSUFFICIENT_BALANCE");
                soroban_sdk::panic_with_error!(&env, Error::InsufficientBalance);
            }
            let balance_after = token_client.balance(&env.current_contract_address());

            let actual_received = balance_after
                .checked_sub(balance_before)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));

            if actual_received != course.price {
                Self::emit_enrollment_failed(env, student, course_id, "TRANSFER_AMOUNT_MISMATCH");
                soroban_sdk::panic_with_error!(&env, Error::TransferAmountMismatch);
            }

            // #368 — Accumulate the platform fee in-contract instead of
            // pushing it to the treasury on every enrollment.  The fee is
            // swept to the treasury in a single call to sweep_platform_fees().
            if platform_amount > 0 {
                let acc_key = DataKey2::PlatformFeesAccumulated(course.token.clone());
                let current: i128 = env.storage().instance().get(&acc_key).unwrap_or(0);
                let new_total = current.checked_add(platform_amount).unwrap_or_else(|| {
                    soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow)
                });
                env.storage().instance().set(&acc_key, &new_total);
                Self::increment_platform_fees_collected(env, &course.token, platform_amount);
                env.events().publish(
                    (Symbol::new(&env, "platform_fee_accrued"), course_id.clone()),
                    (
                        course.token.clone(),
                        platform_amount,
                        new_total,
                        env.ledger().sequence(),
                    ),
                );
            }

            // Credit instructor earnings — pull-based withdrawal model.
            // Co-instructors receive their configured share first; the lead
            // instructor receives the remainder.
            if instructor_amount > 0 {
                Self::credit_instructor_shares(env, &course, instructor_amount);
            }

            actual_received
        } else {
            0
        };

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
        };

        Self::persist(
            &env,
            &DataKey::Enrollment(student.clone(), course_id.clone()),
            &enrollment,
        );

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
            .checked_add(course.price)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
        course.last_updated_ledger = env.ledger().sequence();
        Self::persist_course(&env, &course_id, &course);
        Self::write_course_stats(&env, &course_id, &stats);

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

        // Emit enrollment receipt event with complete payment breakdown
        env.events().publish(
            (Symbol::new(env, "student_enrolled"), course_id.clone()),
            (
                student.clone(),
                course_id.clone(),
                course.price,
                platform_amount,
                instructor_amount,
                env.ledger().sequence(),
                treasury.clone(),
                Self::payout_breakdown(env, &course, instructor_amount),
            ),
        );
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
    ) -> Option<(i128, i128, i128)> {
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(env, student, &course.token);
        let (instructor_amount, platform_amount) = Self::deduct_fee(
            env,
            &course.token,
            course.price,
            None,
            is_new_customer,
            is_btc_eth,
        );

        if course.price == 0 {
            return Some((0, platform_amount, instructor_amount));
        }

        let token_client = token::Client::new(env, &course.token);
        let balance_before = token_client.balance(&env.current_contract_address());
        if token_client
            .try_transfer(student, &env.current_contract_address(), &course.price)
            .is_err()
        {
            Self::emit_enrollment_failed(env, student, course_id, "INSUFFICIENT_BALANCE");
            return None;
        }
        let balance_after = token_client.balance(&env.current_contract_address());
        let amount_paid = balance_after
            .checked_sub(balance_before)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
        if amount_paid != course.price {
            Self::emit_enrollment_failed(env, student, course_id, "TRANSFER_AMOUNT_MISMATCH");
            return None;
        }

        if platform_amount > 0 {
            let treasury = Self::effective_treasury(env);
            token_client.transfer(&env.current_contract_address(), &treasury, &platform_amount);
            Self::increment_platform_fees_collected(env, &course.token, platform_amount);
        }
        if instructor_amount > 0 {
            Self::credit_instructor_shares(env, course, instructor_amount);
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
        student.require_auth();

        let course = Self::get_course_internal(&env, &course_id)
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
        Self::validate_enrollment_for(&env, &student, &course_id, &course, false);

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
            Self::collect_enrollment_payment(&env, &student, &course_id, &course)
        else {
            return false;
        };
        let treasury = Self::effective_treasury(&env);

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
        };

        Self::persist(&env, &enrollment_key, &new_enrollment);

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
            .checked_add(course.price)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::ArithmeticOverflow));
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
        Self::require_admin(&env, &admin, "mark_completed");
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

        enrollment.completed = true;
        enrollment.evidence_hash = evidence_hash.clone();
        enrollment.completed_at_ledger = Some(env.ledger().sequence()); // Issue 166

        Self::persist(
            &env,
            &DataKey::Enrollment(student.clone(), course_id.clone()),
            &enrollment,
        );

        // Update active enrollments count on course
        let mut stats = Self::read_course_stats(&env, &course_id, &course);
        if stats.active_enrollments > 0 {
            stats.active_enrollments -= 1;
            Self::write_course_stats(&env, &course_id, &stats);
        }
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

    /// Permissionlessly clean up an expired, never-completed enrollment.
    ///
    /// The expired enrollment is archived to `EnrollmentHistory`, then removed
    /// from active storage. `course.active_enrollments` and the platform-wide
    /// Paid-enrollment counters are decremented exactly once; a second call
    /// fails because the active enrollment no longer exists.
    ///
    /// If students are on the course waitlist, the next eligible student is
    /// dequeued and notified via a `waitlist_ready` event so they can
    /// self-enroll (matching the waitlist notification model used by refunds).
    ///
    /// Refunds are explicitly out of scope: this function only releases the
    /// active-enrollment counters.
    pub fn expire_enrollment(env: Env, student: Address, course_id: String) {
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
        env.storage().persistent().set(&history_key, &history);
        env.storage().persistent().extend_ttl(
            &history_key,
            Self::PERSISTENT_TTL_THRESHOLD,
            Self::PERSISTENT_TTL_EXTEND_TO,
        );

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

    /// Get the archived enrollment history (past completed or expired
    /// attempts) for a student/course pair, populated by `re_enroll()`.
    /// This history is permissionlessly readable. The `caller` argument is
    /// retained for client compatibility and is ignored.
    pub fn get_enrollment_history(
        env: Env,
        caller: Address,
        student: Address,
        course_id: String,
    ) -> Vec<Enrollment> {
        let _ = caller;

        env.storage()
            .persistent()
            .get(&DataKey::EnrollmentHistory(student, course_id))
            .unwrap_or_else(|| Vec::new(&env))
    }


    /// Check whether a student has an active enrollment record for a course.
    ///
    /// This is a storage-presence check: it returns `true` for completed and
    /// expired enrollments as long as their record still exists, and `false`
    /// after a refund removes the record. Use `get_enrollment_status()` when
    /// the lifecycle state matters.
    pub fn is_enrolled(env: Env, student: Address, course_id: String) -> bool {
        env.storage()
            .persistent()
            .has(&DataKey::Enrollment(student, course_id))
    }

    /// Return the lifecycle status of a student's enrollment in a course.
    ///
    /// Active and completed records take precedence over history. If no active
    /// record exists, archived refunded records are checked so a refunded
    /// enrollment is reported as `Refunded` rather than `None`.
    pub fn get_enrollment_status(
        env: Env,
        student: Address,
        course_id: String,
    ) -> EnrollmentStatus {
        if let Some(enrollment) = env
            .storage()
            .persistent()
            .get::<DataKey, Enrollment>(&DataKey::Enrollment(student.clone(), course_id.clone()))
        {
            if enrollment.is_refunded {
                return EnrollmentStatus::Refunded;
            }
            if enrollment.completed {
                return EnrollmentStatus::Completed;
            }
            if let Some(course) = Self::get_course_internal(&env, &course_id) {
                if Self::is_enrollment_expired_internal(&env, &course, &enrollment) {
                    return EnrollmentStatus::Expired;
                }
            }
            if Self::refresh_installment_overdue(&env, &student, &course_id) {
                return EnrollmentStatus::Suspended;
            }
            return EnrollmentStatus::Active;
        }

        if let Some(history) = env
            .storage()
            .persistent()
            .get::<DataKey, Vec<Enrollment>>(&DataKey::EnrollmentHistory(student, course_id))
        {
            let mut i = history.len();
            while i > 0 {
                i -= 1;
                if let Some(entry) = history.get(i) {
                    if entry.is_refunded {
                        return EnrollmentStatus::Refunded;
                    }
                }
            }
        }

        EnrollmentStatus::None
    }

    /// Check whether a student has completed a course.
    ///
    /// Returns:
    /// - `None`        — student has no enrollment record for this course
    /// - `Some(false)` — enrolled but not yet completed
    /// - `Some(true)`  — enrollment exists and is marked completed
    pub fn has_completed(env: Env, student: Address, course_id: String) -> Option<bool> {
        if let Some(enrollment) = env
            .storage()
            .persistent()
            .get::<DataKey, Enrollment>(&DataKey::Enrollment(student, course_id))
        {
            if enrollment.completed {
                return Some(true);
            }
            // Not yet completed — expired and active-but-incomplete both
            // report `Some(false)`.
            Some(false)
        } else {
            None
        }
    }
}
