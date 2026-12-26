use crate::*;

#[contractimpl]
impl HamplardContract {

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
}

impl HamplardContract {

    pub(super) fn is_admin(env: &Env, caller: &Address) -> bool {
        let admin: Option<Address> = env.storage().instance().get(&DataKey::Admin);
        admin.map(|a| a == *caller).unwrap_or(false)
    }


    pub(super) fn is_moderator(env: &Env, caller: &Address) -> bool {
        let moderator: Option<Address> = env.storage().instance().get(&DataKey::Moderator);
        moderator.map(|m| m == *caller).unwrap_or(false)
    }


    pub(super) fn require_moderator_or_admin_or_approver(env: &Env, caller: &Address, operation: &str) {
        if Self::is_approver(env, caller) {
            return;
        }
        Self::require_moderator_or_admin(env, caller, operation);
    }


    pub(super) fn require_moderator_or_admin(env: &Env, caller: &Address, _operation: &str) {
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
    pub(super) fn is_approver(env: &Env, caller: &Address) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::Approver(caller.clone()))
            .unwrap_or(false)
    }


    /// Check if caller is either admin or approver
    pub(super) fn is_admin_or_approver(env: &Env, caller: &Address) -> bool {
        Self::is_admin(env, caller) || Self::is_approver(env, caller)
    }


    pub(super) fn require_admin(env: &Env, caller: &Address, _operation: &str) {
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


    /// Require that caller is either admin or an approved approver
    pub(super) fn require_admin_or_approver(env: &Env, caller: &Address, _operation: &str) {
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


    /// Require that caller is the course instructor or the platform admin.
    /// Fails with `Error::Unauthorized` otherwise and enforces the
    /// `Error::AdminExpired` rule when the caller is an admin.
    pub(super) fn require_admin_or_instructor(env: &Env, caller: &Address, course: &Course) {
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


    pub(super) fn require_multi_admin_identity(env: &Env, caller1: &Address, caller2: &Address) {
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


    pub(super) fn require_multi_admin(env: &Env, caller1: &Address, caller2: &Address) {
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
}
