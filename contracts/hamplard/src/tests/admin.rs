#![cfg(test)]

use super::*;
extern crate std;

// ============================================================
// ISSUE #3: TWO-STEP ADMIN TRANSFER
// ============================================================

#[test]
fn test_two_step_admin_transfer_success() {
    let (env, contract_id, _, admin, sec_admin, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let new_admin = Address::generate(&env);

    // Step 1: propose
    let new_sec = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &new_admin, &new_sec);

    // Step 2: new admin accepts
    client.accept_admin(&new_admin, &new_sec);

    // New admin can now exercise admin privileges
    client.update_default_fee(&new_admin, &15u32);
    assert_eq!(client.get_platform_fee(&new_admin), 15);
}

#[test]
fn test_admin_transfer_clears_the_previous_moderator() {
    let (env, contract_id, token_id, admin, sec_admin, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let moderator = Address::generate(&env);
    let course_id = String::from_str(&env, "COURSE-MODERATOR-ROTATION");

    client.set_moderator(&admin, &moderator);
    client.register_course(
        &instructor,
        &course_id,
        &100_000_000i128,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    let new_admin = Address::generate(&env);
    let new_sec_admin = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &new_admin, &new_sec_admin);
    client.accept_admin(&new_admin, &new_sec_admin);

    assert_eq!(client.get_moderator(), None);
    assert!(client
        .try_approve_course(&moderator, &course_id)
        .is_err());
}

#[test]
fn test_admin_can_revoke_the_moderator_explicitly() {
    let (env, contract_id, _, admin, _, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let moderator = Address::generate(&env);

    client.set_moderator(&admin, &moderator);
    assert_eq!(client.get_moderator(), Some(moderator));

    client.revoke_moderator(&admin);

    assert_eq!(client.get_moderator(), None);
}

#[test]
#[should_panic(expected = "Error(Contract, #4)")]
fn test_accept_admin_without_proposal_fails() {
    let (env, contract_id, _, _, sec_admin, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let random = Address::generate(&env);
    // No transfer_admin() called — must panic
    let new_sec = Address::generate(&env);
    client.accept_admin(&random, &new_sec);
}

#[test]
#[should_panic(expected = "Error(Contract, #4)")]
fn test_accept_admin_wrong_address_fails() {
    let (env, contract_id, _, admin, sec_admin, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let new_admin = Address::generate(&env);
    let wrong_addr = Address::generate(&env);

    let new_sec = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &new_admin, &new_sec);

    // A different address tries to accept — must panic
    let new_sec = Address::generate(&env);
    client.accept_admin(&wrong_addr, &new_sec);
}

#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn test_old_admin_loses_access_after_transfer_completes() {
    let (env, contract_id, _, admin, sec_admin, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let new_admin = Address::generate(&env);

    let new_sec = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &new_admin, &new_sec);
    client.accept_admin(&new_admin, &new_sec);

    // Old admin must no longer have admin privileges
    client.update_default_fee(&admin, &10u32);
}

// ============================================================
// ISSUE #66: OLD ADMIN REJECTION FOR ALL ADMIN-ONLY FUNCTIONS
// ============================================================

#[test]
fn test_old_admin_rejected_for_all_admin_only_functions_after_transfer() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Set up a course + enrollment + certificate + refund request so every
    // admin-only function has something valid to operate on.
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-OLD-ADMIN"),
        &500_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    let course_id = String::from_str(&env, "COURSE-OLD-ADMIN");
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    // Complete the admin transfer before exercising any admin-only function.
    let new_admin = Address::generate(&env);
    let new_sec_admin = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &new_admin, &new_sec_admin);
    client.accept_admin(&new_admin, &new_sec_admin);

    // approve_course — old admin must be rejected
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.approve_course(&admin, &course_id);
    }));
    assert!(res.is_err(), "old admin must be rejected by approve_course");

    // New admin approves for real so downstream calls have an active course.
    client.approve_course(&new_admin, &course_id);
    client.enroll(&student, &course_id, &i128::MAX);

    // mark_completed — old admin must be rejected
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.mark_completed(
            &admin,
            &student,
            &course_id,
            &Some(evidence_hash(&env, "evidence")),
        );
    }));
    assert!(res.is_err(), "old admin must be rejected by mark_completed");

    client.mark_completed(
        &new_admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence")),
    );

    // issue_certificate — old admin must be rejected
    let cert_id = String::from_str(&env, "CERT-OLD-ADMIN");
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.issue_certificate(
            &admin,
            &student,
            &String::from_str(&env, "COURSE-OLD-ADMIN"),
            &cert_id,
            &String::from_str(&env, "Old Admin Course"),
            &get_enrollment_ref(&env, &client, &student, "COURSE-OLD-ADMIN"),
            &None,
            &None,
        );
    }));
    assert!(
        res.is_err(),
        "old admin must be rejected by issue_certificate"
    );

    client.issue_certificate(
        &new_admin,
        &student,
        &String::from_str(&env, "COURSE-OLD-ADMIN"),
        &cert_id,
        &String::from_str(&env, "Old Admin Course"),
        &get_enrollment_ref(&env, &client, &student, "COURSE-OLD-ADMIN"),
        &None,
        &None,
    );

    // revoke_certificate — old admin must be rejected
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.revoke_certificate(&admin, &cert_id, &String::from_str(&env, "TEST_REASON"));
    }));
    assert!(
        res.is_err(),
        "old admin must be rejected by revoke_certificate"
    );

    // pause_platform — old admin must be rejected
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.pause_platform(&admin);
    }));
    assert!(res.is_err(), "old admin must be rejected by pause_platform");

    // withdraw_tokens — old admin must be rejected
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.withdraw_tokens(&admin, &sec_admin, &token_id, &1i128, &admin);
    }));
    assert!(
        res.is_err(),
        "old admin must be rejected by withdraw_tokens"
    );

    // freeze_instructor — old admin must be rejected
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.freeze_instructor(&admin, &instructor, &String::from_str(&env, "test reason"));
    }));
    assert!(
        res.is_err(),
        "old admin must be rejected by freeze_instructor"
    );

    // process_refund — old admin must be rejected
    let refund_student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&refund_student, &100_000_000_000);
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-OLD-ADMIN-REFUND"),
        &500_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    let refund_course_id = String::from_str(&env, "COURSE-OLD-ADMIN-REFUND");
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });
    client.approve_course(&new_admin, &refund_course_id);
    client.enroll(&refund_student, &refund_course_id, &i128::MAX);
    client.request_refund(&refund_student, &refund_course_id);

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.process_refund(&admin, &refund_student, &refund_course_id, &true, &None);
        client.process_refund(&admin, &refund_student, &refund_course_id, &true, &None);
        client.process_refund(&admin, &refund_student, &refund_course_id, &true, &None);
        client.process_refund(&admin, &refund_student, &refund_course_id, &true, &None);
        client.process_refund(
            &admin,
            &refund_student,
            &refund_course_id,
            &true,
            &None::<i128>,
        );
        client.process_refund(&admin, &refund_student, &refund_course_id, &true, &None);
    }));
    assert!(res.is_err(), "old admin must be rejected by process_refund");

    // archive_course (multi-sig) — old admin+secondary pair must be rejected
    client.pause_course(&new_admin, &course_id);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.archive_course(&admin, &sec_admin, &course_id, &None);
    }));
    assert!(
        res.is_err(),
        "old admin+secondary pair must be rejected by archive_course"
    );
}

// ============================================================
// ISSUE #43: ADMIN TRANSFER EVENT
// ============================================================

#[test]
fn test_admin_transferred_event_emitted_once_with_full_schema() {
    let (env, contract_id, _, admin, sec_admin, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let new_admin = Address::generate(&env);
    let new_sec = Address::generate(&env);

    client.transfer_admin(&admin, &sec_admin, &new_admin, &new_sec);

    let ledger_before = env.ledger().sequence();
    client.accept_admin(&new_admin, &new_sec);

    let events = env.events().all();
    let mut transfer_events = 0u32;
    for (contract, topics, data) in events.iter() {
        if contract != contract_id {
            continue;
        }
        let topic0 = topics.get(0).unwrap();
        let sym: Symbol = topic0.try_into_val(&env).unwrap();
        if sym == Symbol::new(&env, "admin_transferred") {
            transfer_events += 1;
            let (prev, new, prev_sec, new_sec_ev, seq): (Address, Address, Address, Address, u32) =
                data.try_into_val(&env).unwrap();
            assert_eq!(prev, admin);
            assert_eq!(new, new_admin);
            assert_eq!(prev_sec, sec_admin);
            assert_eq!(new_sec_ev, new_sec);
            assert!(seq >= ledger_before);
        }
    }
    assert_eq!(transfer_events, 1);
}
// ============================================================
// ADMIN EXPIRY TESTS (#126)
// ============================================================

#[test]
fn test_admin_operations_succeed_before_expiry() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Set admin expiry one minimum recovery window in the future.
    let current_ledger = env.ledger().sequence();
    client.set_admin_expiry(&admin, &sec_admin, &Some(current_ledger + 17_280));

    // Admin operations should succeed before expiry
    client.update_default_fee(&admin, &25u32);
    assert_eq!(client.get_platform_fee(&admin), 25);
}

#[test]
#[should_panic(expected = "Error(Contract, #3)")]
fn test_admin_operations_blocked_after_expiry() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Set admin expiry one minimum recovery window in the future.
    let current_ledger = env.ledger().sequence();
    client.set_admin_expiry(&admin, &sec_admin, &Some(current_ledger + 17_280));

    // Advance ledger past expiry
    env.ledger().with_mut(|l| {
        l.sequence_number += 17_281;
    });

    // Admin operations should be blocked after expiry
    client.update_default_fee(&admin, &30u32);
}

#[test]
fn test_remove_admin_expiry() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Set admin expiry
    let current_ledger = env.ledger().sequence();
    client.set_admin_expiry(&admin, &sec_admin, &Some(current_ledger + 17_280));
    assert_eq!(client.get_admin_expiry(), Some(current_ledger + 17_280));

    // Remove expiry
    client.set_admin_expiry(&admin, &sec_admin, &None);
    assert_eq!(client.get_admin_expiry(), None);

    // Admin operations should succeed after removing expiry, even far in the future
    env.ledger().with_mut(|l| {
        l.sequence_number += 1000;
    });
    client.update_default_fee(&admin, &35u32);
    assert_eq!(client.get_platform_fee(&admin), 35);
}
// ============================================================
// ISSUE #176 — transfer_admin cooldown between consecutive calls
// ============================================================

#[test]
#[should_panic(expected = "Error(Contract, #4)")]
fn test_transfer_admin_cooldown_blocks_rapid_rotation() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let a1 = Address::generate(&env);
    let s1 = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &a1, &s1);
    // Immediate second call — cooldown not elapsed; must panic.
    let a2 = Address::generate(&env);
    let s2 = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &a2, &s2);
}

#[test]
fn test_transfer_admin_succeeds_after_cooldown() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let a1 = Address::generate(&env);
    let s1 = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &a1, &s1);
    // Advance past MIN_ADMIN_TRANSFER_COOLDOWN (17_280 ledgers).
    env.ledger().with_mut(|li| {
        li.sequence_number += 17_281;
    });
    let a2 = Address::generate(&env);
    let s2 = Address::generate(&env);
    client.transfer_admin(&admin, &sec_admin, &a2, &s2);
}

#[test]
fn test_transfer_admin_first_call_never_blocked() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let a = Address::generate(&env);
    let s = Address::generate(&env);
    // First-ever call — no LastAdminTransferLedger stored; must succeed.
    client.transfer_admin(&admin, &sec_admin, &a, &s);
}

#[test]
fn test_paused_course_can_be_unpaused_by_instructor() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "CB-UNPAUSE",
        100_000_000,
    );
    // Manually pause the course to verify the instructor can restore it.
    env.as_contract(&contract_id, || {
        let mut course: Course = env
            .storage()
            .persistent()
            .get(&DataKey::Course(String::from_str(&env, "CB-UNPAUSE")))
            .unwrap();
        course.status = CourseStatus::Paused;
        env.storage().persistent().set(
            &DataKey::Course(String::from_str(&env, "CB-UNPAUSE")),
            &course,
        );
    });
    // Instructor (owner) manually unpauses.
    client.unpause_course(&instructor, &String::from_str(&env, "CB-UNPAUSE"));
    let course = client
        .get_course(&String::from_str(&env, "CB-UNPAUSE"))
        .unwrap();
    assert_eq!(course.status, CourseStatus::Active);
}
