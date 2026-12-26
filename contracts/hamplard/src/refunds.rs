use super::*;

#[contractimpl]

impl HamplardContract {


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
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        Self::commit_refund_reserve(&env, &course.token, enrollment.platform_amount);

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
        let course = Self::get_course_internal(&env, &course_id)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
        Self::release_refund_reserve(&env, &course.token, enrollment.platform_amount);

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
            let course = Self::get_course_internal(&env, &course_id)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&env, Error::CourseNotFound));
            Self::release_refund_reserve(&env, &course.token, enrollment.platform_amount);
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

 }

impl HamplardContract {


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

        let refund_recipient =
            Self::enrollment_payer(env, &request.student, &request.course_id);
        let token_client = token::Client::new(env, &course.token);
        if platform_refund > 0 {
            Self::pay_platform_refund(env, &course.token, &refund_recipient, platform_refund);
        }
        // The request is now resolved, so release the platform-fee commitment
        // recorded for it in `request_refund`.
        Self::release_refund_reserve(env, &course.token, platform_amount);

        // Refund instructor share from contract-held earnings, again using the
        // proportional partial split when a refund amount is requested.
        if instructor_refund > 0 {
            Self::debit_instructor_shares(env, &course, instructor_refund);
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
        env.storage().persistent().remove(&DataKey2::InstallmentState(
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
            &course.token,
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


    /// Pay the platform-fee share of a refund to `student` out of the
    /// contract-held refund reserve for `token`.
    pub(crate) fn pay_platform_refund(env: &Env, token: &Address, student: &Address, amount: i128) {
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
    pub(crate) fn release_refund_reserve(env: &Env, token: &Address, amount: i128) {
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

}
