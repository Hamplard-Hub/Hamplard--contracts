use super::*;

#[test]
fn test_archive_course_with_refunds() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);

    let token_client = token::Client::new(&env, &token_id);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    asset_client.mint(&student_a, &1_000_000_000);
    asset_client.mint(&student_b, &1_000_000_000);

    let price = 500_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REFUND",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-REFUND");

    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);

    assert_eq!(token_client.balance(&student_a), 500_000_000);
    assert_eq!(token_client.balance(&student_b), 500_000_000);

    let platform_fee_total = price * 20 / 100 * 2; // 200_000_000
    let instructor_fee_total = (price - (price * 20 / 100)) * 2; // 800_000_000

    assert_eq!(token_client.balance(&treasury), platform_fee_total);
    assert_eq!(token_client.balance(&instructor), 0);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        instructor_fee_total,
    );

    // Pause first — required before archiving
    // The treasury pre-funds the refund reserve with the fees it collected.
    client.fund_refund_reserve(&treasury, &token_id, &platform_fee_total);

    client.pause_course(&admin, &course_id);

    // Archive and refund both students
    let mut refund_students = soroban_sdk::Vec::new(&env);
    refund_students.push_back(student_a.clone());
    refund_students.push_back(student_b.clone());

    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(refund_students));

    // Verify refund occurred
    assert_eq!(token_client.balance(&student_a), 1_000_000_000);
    assert_eq!(token_client.balance(&student_b), 1_000_000_000);
    assert_eq!(token_client.balance(&treasury), 0);
    assert_eq!(token_client.balance(&instructor), 0);
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Archived);
    assert_eq!(course.active_enrollments, 0);
    assert_eq!(course.total_enrollments, 0);

    assert!(!client.is_enrolled(&student_a, &course_id));
    assert!(!client.is_enrolled(&student_b, &course_id));
}

#[test]
fn test_archive_course_emits_refund_issued_per_student() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    asset_client.mint(&student_a, &1_000_000_000);
    asset_client.mint(&student_b, &1_000_000_000);

    let price = 500_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "course-refund-events",
        price,
    );
    let course_id = String::from_str(&env, "course-refund-events");
    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);
    client.pause_course(&admin, &course_id);

    fund_refund_reserve_for_test(&env, &client, &token_id, price * 20 / 100 * 2);
    let refund_students = Vec::from_array(&env, [student_a.clone(), student_b.clone()]);
    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(refund_students));

    let expected_platform = price * 20 / 100;
    let expected_instructor = price - expected_platform;
    let mut refund_events = 0u32;
    let mut saw_a = false;
    let mut saw_b = false;

    for (contract, topics, data) in env.events().all().iter() {
        if contract != contract_id {
            continue;
        }
        let sym: Symbol = topics.get(0).unwrap().try_into_val(&env).unwrap();
        if sym != Symbol::new(&env, "refund_issued") {
            continue;
        }
        refund_events += 1;
        let (
            event_student,
            event_course_id,
            event_amount,
            event_platform,
            event_instructor,
            _event_ledger,
        ): (Address, String, i128, i128, i128, u32) = data.try_into_val(&env).unwrap();
        assert_eq!(event_course_id, course_id);
        assert_eq!(event_amount, price);
        assert_eq!(event_platform, expected_platform);
        assert_eq!(event_instructor, expected_instructor);
        if event_student == student_a {
            saw_a = true;
        } else if event_student == student_b {
            saw_b = true;
        }
    }

    assert_eq!(
        refund_events, 2,
        "one refund_issued event per refunded student"
    );
    assert!(saw_a);
    assert!(saw_b);
}

#[test]
fn test_archive_course_incremental_refunds() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, 10_000_000_000);

    let mut students: std::vec::Vec<Address> = std::vec::Vec::new();
    for _ in 0..5 {
        let s = Address::generate(&env);
        token::StellarAssetClient::new(&env, &token_id).mint(&s, &1_000_000_000);
        students.push(s);
    }

    let price = 500_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-INCREMENTAL-REFUND",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-INCREMENTAL-REFUND");

    for student in &students {
        client.enroll(student, &course_id, &i128::MAX);
    }

    fund_refund_reserve_for_test(&env, &client, &token_id, price * 20 / 100 * 5);
    client.pause_course(&admin, &course_id);

    // First refund batch: 2 of 5 students
    let mut batch1 = soroban_sdk::Vec::new(&env);
    batch1.push_back(students[0].clone());
    batch1.push_back(students[1].clone());

    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(batch1));

    // Course should still be Paused because 3 active enrollments remain
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Paused);
    assert_eq!(course.active_enrollments, 3);

    // Second refund batch: remaining 3 students
    let mut batch2 = soroban_sdk::Vec::new(&env);
    for i in 2..5 {
        batch2.push_back(students[i].clone());
    }
    client.archive_course(&admin, &sec_admin, &course_id, &Some(batch2));

    // Now the course should be Archived
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Archived);
    assert_eq!(course.active_enrollments, 0);

    for student in &students {
        assert!(!client.is_enrolled(student, &course_id));
    }
}

#[test]
#[should_panic(expected = "Error(Contract, #24)")]
fn test_archive_course_rejects_oversized_refund_list() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let price = 500_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-OVERFLOW-REFUND",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-OVERFLOW-REFUND");

    client.pause_course(&admin, &course_id);

    let mut too_many = soroban_sdk::Vec::new(&env);
    for _ in 0..(HamplardContract::MAX_STUDENTS_TO_REFUND + 1) {
        let s = Address::generate(&env);
        too_many.push_back(s);
    }

    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(too_many));
}

#[test]
fn test_refund_releases_capacity_for_new_student() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CAP-REFUND",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-CAP-REFUND");
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);

    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    asset_client.mint(&student_a, &1_000_000_000);
    asset_client.mint(&student_b, &1_000_000_000);

    client.enroll(&student_a, &course_id, &i128::MAX);
    assert_eq!(client.get_course(&course_id).unwrap().total_enrollments, 1);

    client.request_refund(&student_a, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student_a, &course_id, &true, &None);

    let after_refund = client.get_course(&course_id).unwrap();
    assert_eq!(after_refund.total_enrollments, 0);
    assert_eq!(after_refund.active_enrollments, 0);

    client.enroll(&student_b, &course_id, &i128::MAX);
    let after_enroll = client.get_course(&course_id).unwrap();
    assert_eq!(after_enroll.total_enrollments, 1);
    assert_eq!(after_enroll.active_enrollments, 1);
}

#[test]
fn test_refund_lifecycle() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, 10_000_000_000);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REFUND",
        1_000_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-REFUND");

    // Configure refund window to 10 ledgers
    client.update_refund_window(&admin, &10u32);
    assert_eq!(client.get_refund_window(), 10u32);

    // Enroll
    client.enroll(&student, &course_id, &i128::MAX);
    assert!(client.is_enrolled(&student, &course_id));

    // Request refund
    client.request_refund(&student, &course_id);

    let request = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(request.status, RefundStatus::Pending);

    // Approve refund
    let initial_balance = token::Client::new(&env, &token_id).balance(&student);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    let final_balance = token::Client::new(&env, &token_id).balance(&student);
    assert_eq!(final_balance - initial_balance, 1_000_000_000);
    assert!(!client.is_enrolled(&student, &course_id));

    let request_approved = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(request_approved.status, RefundStatus::Approved);
}

#[test]
#[should_panic(expected = "Error(Contract, #45)")]
fn test_refund_request_outside_window_fails() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REFUND-EXP",
        1_000_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-REFUND-EXP");
    client.update_refund_window(&admin, &5u32);

    client.enroll(&student, &course_id, &i128::MAX);

    // Advance ledger sequence by 6
    env.ledger().with_mut(|l| {
        l.sequence_number += 6;
    });

    client.request_refund(&student, &course_id);
}

#[test]
fn test_refund_rejection() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REJECT",
        1_000_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-REJECT");
    client.enroll(&student, &course_id, &i128::MAX);

    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &false, &None);

    let request = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(request.status, RefundStatus::Rejected);
    assert!(client.is_enrolled(&student, &course_id));
}

#[test]
fn test_process_refund_event_includes_admin() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, 10_000_000_000);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REFUND-ATTR",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REFUND-ATTR");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    let (
        event_student,
        event_course_id,
        event_approved,
        event_admin,
        event_refund_amount,
        event_platform_amount,
        event_instructor_amount,
        event_ledger,
    ): (Address, String, bool, Address, i128, i128, i128, u32) =
        last_event_val(&env, &contract_id, "refund_processed")
            .try_into_val(&env)
            .unwrap();
    assert_eq!(event_student, student);
    assert_eq!(event_course_id, course_id);
    assert!(event_approved);
    assert_eq!(event_admin, admin);
    assert_eq!(event_refund_amount, 500_000_000);
    assert_eq!(
        event_platform_amount + event_instructor_amount,
        event_refund_amount
    );
    assert_eq!(event_ledger, env.ledger().sequence());
}

#[test]
fn test_process_refund_emits_refund_issued_with_split() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    let price = 1_000_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REFUND-EVENT-SPLIT",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-REFUND-EVENT-SPLIT");
    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    let (
        event_student,
        event_course_id,
        event_amount,
        event_platform,
        event_instructor,
        _event_ledger,
    ): (Address, String, i128, i128, i128, u32) =
        last_event_val(&env, &contract_id, "refund_issued")
            .try_into_val(&env)
            .unwrap();

    let expected_platform = price * 20 / 100;
    assert_eq!(event_student, student);
    assert_eq!(event_course_id, course_id);
    assert_eq!(event_amount, price);
    assert_eq!(event_platform, expected_platform);
    assert_eq!(event_instructor, price - expected_platform);
}

#[test]
fn test_enrollment_status_refunded_after_refund_archive() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATUS-REFUNDED",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATUS-REFUNDED");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    assert!(!client.is_enrolled(&student, &course_id));
    assert_eq!(
        client.get_enrollment_status(&student, &course_id),
        EnrollmentStatus::Refunded
    );
}

// ============================================================
// FEATURE: configurable refund window at init time
// ============================================================

#[test]
fn test_init_sets_refund_window() {
    // Verifies that the refund_window_ledgers passed to init() is stored and
    // readable immediately — no separate update_refund_window() call needed.
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let sec_admin = Address::generate(&env);
    let treasury = Address::generate(&env);

    // Use a non-default window so we can distinguish from the fallback 1000
    let contract_id = env.register(
        HamplardContract,
        (
            &admin, &sec_admin, &treasury, &20u32, &50u32, &500u32, &17_280u32,
        ),
    );
    let token_admin = Address::generate(&env);
    let token_id = env
        .register_stellar_asset_contract_v2(token_admin)
        .address();

    let client = HamplardContractClient::new(&env, &contract_id);

    assert_eq!(client.get_refund_window(), 500u32);
}

#[test]
fn test_refund_request_within_window_succeeds() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    // Window is 1000 ledgers (set by setup() via init)
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WINDOW-IN",
        200_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-WINDOW-IN");

    client.enroll(&student, &course_id, &i128::MAX);

    // Advance well within the window
    env.ledger().with_mut(|l| {
        l.sequence_number += 500;
    });

    // Must succeed — 500 elapsed ≤ 1000 window
    client.request_refund(&student, &course_id);

    let request = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(request.status, RefundStatus::Pending);
}

#[test]
fn test_refund_request_at_window_boundary_succeeds() {
    // A request submitted exactly at enrolled_at + window must still succeed
    // (window is inclusive: elapsed == window is allowed, elapsed > window is rejected).
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    client.update_refund_window(&admin, &10u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WINDOW-BOUND",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-WINDOW-BOUND");

    client.enroll(&student, &course_id, &i128::MAX);
    let enrolled_at = env.ledger().sequence();

    // Advance to exactly enrolled_at + window
    env.ledger().with_mut(|l| {
        l.sequence_number = enrolled_at + 10;
    });

    // elapsed == window → still allowed
    client.request_refund(&student, &course_id);

    let request = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(request.status, RefundStatus::Pending);
}

#[test]
#[should_panic(expected = "Error(Contract, #45)")]
fn test_refund_request_one_ledger_past_window_rejected() {
    // A request at elapsed == window + 1 must be rejected.
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    client.update_refund_window(&admin, &10u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WINDOW-PAST",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-WINDOW-PAST");

    client.enroll(&student, &course_id, &i128::MAX);
    let enrolled_at = env.ledger().sequence();

    // One ledger beyond the window
    env.ledger().with_mut(|l| {
        l.sequence_number = enrolled_at + 11;
    });

    client.request_refund(&student, &course_id);
}

#[test]
#[should_panic(expected = "Error(Contract, #45)")]
fn test_refund_request_far_past_window_rejected() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    // Very small window so it's easy to exceed
    client.update_refund_window(&admin, &5u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WINDOW-FAR",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-WINDOW-FAR");

    client.enroll(&student, &course_id, &i128::MAX);

    // Advance far past the window while keeping the instance accessible.
    env.ledger().with_mut(|l| {
        l.sequence_number += 1_000;
    });

    client.request_refund(&student, &course_id);
}

#[test]
fn test_admin_can_extend_refund_window_after_init() {
    // Confirms that update_refund_window() still works post-init and
    // immediately affects subsequent request_refund() calls.
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    // Shrink window to 5 first
    client.update_refund_window(&admin, &5u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WINDOW-EXT",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-WINDOW-EXT");

    client.enroll(&student, &course_id, &i128::MAX);
    let enrolled_at = env.ledger().sequence();

    // Advance 6 ledgers — would exceed the old window of 5
    env.ledger().with_mut(|l| {
        l.sequence_number = enrolled_at + 6;
    });

    // Admin extends window to 20 before the student requests
    client.update_refund_window(&admin, &20u32);
    assert_eq!(client.get_refund_window(), 20u32);

    // Now 6 elapsed ≤ 20 window — must succeed
    client.request_refund(&student, &course_id);

    let request = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(request.status, RefundStatus::Pending);
}

#[test]
fn test_refund_window_zero_rejects_all_requests() {
    // When the window is 0, any elapsed ledger (≥ 1) is beyond the window.
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    client.update_refund_window(&admin, &0u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WINDOW-ZERO",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-WINDOW-ZERO");

    client.enroll(&student, &course_id, &i128::MAX);
    // Even a single ledger advance places elapsed > 0 == window
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.request_refund(&student, &course_id);
    }));
    assert!(
        result.is_err(),
        "window=0 should reject any refund request after enrollment ledger"
    );
}

#[test]
fn test_platform_counter_decrements_on_refund() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, 10_000_000_000);

    client.set_platform_enrollment_cap(&admin, &Some(2));

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-001",
        100_000_000,
    );

    let student1 = Address::generate(&env);
    let student2 = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student1, &1_000_000_000);
    token::StellarAssetClient::new(&env, &token_id).mint(&student2, &1_000_000_000);

    client.enroll(&student1, &String::from_str(&env, "COURSE-001"), &i128::MAX);
    client.enroll(&student2, &String::from_str(&env, "COURSE-001"), &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 2);

    // Request and approve refund
    client.request_refund(&student1, &String::from_str(&env, "COURSE-001"));
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(
        &admin,
        &student1,
        &String::from_str(&env, "COURSE-001"),
        &true,
        &None,
    );

    // Counter should decrement
    assert_eq!(client.get_total_active_enrollments(), 1);

    // New enrollment should now succeed
    let student3 = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student3, &1_000_000_000);
    client.enroll(&student3, &String::from_str(&env, "COURSE-001"), &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 2);
}

#[test]
fn test_free_enrollment_completion_and_refund_do_not_decrement_paid_counter() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "FREE-COURSE-002",
        0,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "PAID-COURSE-002",
        100_000_000,
    );

    let free_id = String::from_str(&env, "FREE-COURSE-002");
    let paid_id = String::from_str(&env, "PAID-COURSE-002");
    let paid = Address::generate(&env);
    let free_completed = Address::generate(&env);
    let free_refunded = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&paid, &1_000_000_000);

    client.enroll(&paid, &paid_id, &i128::MAX);
    client.enroll(&free_completed, &free_id, &i128::MAX);
    client.enroll(&free_refunded, &free_id, &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 1);

    client.mark_completed(
        &admin,
        &free_completed,
        &free_id,
        &Some(evidence_hash(&env, "free-course-proof")),
    );
    assert_eq!(client.get_total_active_enrollments(), 1);

    client.request_refund(&free_refunded, &free_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &free_refunded, &free_id, &true, &None);
    assert_eq!(client.get_total_active_enrollments(), 1);
}

#[test]
fn test_withdraw_tokens_preserves_refund_reserve() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let reserve = 10_000_000i128;
    let surplus = 500_000_000i128;

    fund_refund_reserve_for_test(&env, &client, &token_id, reserve);
    token::StellarAssetClient::new(&env, &token_id).mint(&contract_id, &surplus);

    assert_eq!(client.get_total_liabilities(&token_id), reserve);
    assert_eq!(client.get_surplus_balance(&token_id), surplus);

    let destination = Address::generate(&env);
    assert!(client
        .try_withdraw_tokens(
            &admin,
            &sec_admin,
            &token_id,
            &(surplus + 1),
            &destination,
        )
        .is_err());

    client.withdraw_tokens(&admin, &sec_admin, &token_id, &surplus, &destination);

    assert_eq!(token_client.balance(&destination), surplus);
    assert_eq!(token_client.balance(&contract_id), reserve);
    assert_eq!(client.get_refund_reserve(&token_id), reserve);
}

// ============================================================
// REFUND ENROLLMENT ARCHIVAL  (#254)
// ============================================================

/// #254 — process_refund() must archive the refunded enrollment to
/// EnrollmentHistory with is_refunded=true before removing the active record.
#[test]
fn test_process_refund_archives_enrollment_to_history() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, 10_000_000_000);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REFUND-ARCHIVE",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REFUND-ARCHIVE");

    // Capture the amount paid at enrollment.
    client.enroll(&student, &course_id, &i128::MAX);
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    let amount_paid = enrollment.amount_paid;
    assert!(amount_paid > 0);

    // Request and approve the refund.
    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    // The active enrollment must no longer exist.
    assert!(
        client
            .get_enrollment(&student, &student, &course_id)
            .is_none(),
        "active enrollment must be removed after refund"
    );

    // The history must contain exactly one entry with is_refunded=true.
    let history = client.get_enrollment_history(&admin, &student, &course_id);

    assert_eq!(
        history.len(),
        1,
        "history must contain exactly one archived entry"
    );
    let archived = history.get(0).unwrap();
    assert!(
        archived.is_refunded,
        "archived enrollment must have is_refunded=true"
    );
    assert_eq!(
        archived.amount_paid, amount_paid,
        "archived enrollment must preserve the original amount_paid"
    );
    assert_eq!(archived.student, student);
    assert_eq!(archived.course_id, course_id);
}

/// #335 — archive_course() must archive refunded enrollments to
/// EnrollmentHistory with is_refunded=true before removing the active record.
#[test]
fn test_archive_course_refund_archives_enrollment_to_history() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let price = 1_000_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-ARCHIVE-REFUND-HISTORY",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-ARCHIVE-REFUND-HISTORY");

    // Capture the amount paid at enrollment.
    client.enroll(&student, &course_id, &i128::MAX);
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    let amount_paid = enrollment.amount_paid;
    assert!(amount_paid > 0);

    // Pre-fund refund reserve and pause course before archiving.
    let platform_fee = price * 20 / 100;
    client.fund_refund_reserve(&treasury, &token_id, &platform_fee);
    client.pause_course(&admin, &course_id);

    let mut refund_students = soroban_sdk::Vec::new(&env);
    refund_students.push_back(student.clone());

    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(refund_students));

    // The active enrollment must no longer exist and is_enrolled() must be false.
    assert!(!client.is_enrolled(&student, &course_id));
    assert!(
        client
            .get_enrollment(&student, &student, &course_id)
            .is_none(),
        "active enrollment must be removed after archive_course refund"
    );
    assert_eq!(
        client.get_enrollment_status(&student, &course_id),
        EnrollmentStatus::Refunded,
        "enrollment status must report Refunded from EnrollmentHistory"
    );

    // The history must be queryable on-chain and contain one entry with is_refunded=true.
    let history = client.get_enrollment_history(&student, &student, &course_id);
    assert_eq!(
        history.len(),
        1,
        "history must contain exactly one archived entry"
    );
    let archived = history.get(0).unwrap();
    assert!(
        archived.is_refunded,
        "archived enrollment must have is_refunded=true"
    );
    assert_eq!(
        archived.amount_paid, amount_paid,
        "archived enrollment must preserve the original amount_paid"
    );
    assert_eq!(archived.student, student);
    assert_eq!(archived.course_id, course_id);
}

// ============================================================
// REFUND PROCESSING DEADLINE — student self-approval past deadline
// ============================================================

/// The processing deadline must be captured on the request at creation
/// time, so the struct exposes a deterministic `deadline_ledger` the
/// student can rely on.
#[test]
fn test_refund_request_records_deadline_ledger() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    client.set_refund_processing_deadline(&admin, &100u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-DEADLINE",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-DEADLINE");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);

    let request = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(request.status, RefundStatus::Pending);
    assert_eq!(
        request.deadline_ledger,
        request.requested_at_ledger + 100,
        "deadline_ledger must equal requested_at_ledger + configured deadline",
    );
}

/// Once the deadline elapses the student can resolve the request without
/// the admin: the full payment is returned, the enrollment is removed, and
/// the request is marked Approved.
#[test]
fn test_claim_refund_after_deadline_succeeds() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    // Smallest legal deadline so we can step past it quickly.
    client.set_refund_processing_deadline(&admin, &10u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CLAIM",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-CLAIM");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, 200_000_000);

    // Advance past the snapshotted deadline (requested_at + 10).
    env.ledger().with_mut(|l| {
        l.sequence_number += 11;
    });

    let initial_balance = token::Client::new(&env, &token_id).balance(&student);
    env.mock_all_auths_allowing_non_root_auth();
    client.claim_refund(&student, &course_id);

    let (
        event_student,
        event_course_id,
        event_amount,
        event_platform,
        event_instructor,
        _event_ledger,
    ): (Address, String, i128, i128, i128, u32) =
        last_event_val(&env, &contract_id, "refund_issued")
            .try_into_val(&env)
            .unwrap();
    assert_eq!(event_student, student);
    assert_eq!(event_course_id, course_id);
    assert_eq!(event_amount, 1_000_000_000);
    assert_eq!(event_platform + event_instructor, event_amount);

    let final_balance = token::Client::new(&env, &token_id).balance(&student);
    assert_eq!(final_balance - initial_balance, 1_000_000_000);
    assert!(!client.is_enrolled(&student, &course_id));

    let request = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(request.status, RefundStatus::Approved);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 0);
    assert_eq!(course.refund_count, 1);
    assert_eq!(course.total_refunded, 1_000_000_000);

}

#[test]
fn test_blocked_student_cannot_claim_refund() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);
    client.set_refund_processing_deadline(&admin, &10u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CLAIM-BLOCKED",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-CLAIM-BLOCKED");
    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, 200_000_000);
    let balance_before_claim = token::Client::new(&env, &token_id).balance(&student);
    client.block_student(&admin, &student, &String::from_str(&env, "policy violation"));
    env.ledger().with_mut(|ledger| ledger.sequence_number += 11);

    assert!(client.try_claim_refund(&student, &course_id).is_err());
    assert!(client.is_enrolled(&student, &course_id));
    assert_eq!(
        token::Client::new(&env, &token_id).balance(&student),
        balance_before_claim
    );
    assert_eq!(client.get_refund_reserve(&token_id), 200_000_000);
    assert_eq!(
        client.get_refund_request(&student, &course_id).unwrap().status,
        RefundStatus::Pending
    );
}

/// Before the deadline elapses the student cannot self-approve — the admin
/// still has its window to act.
#[test]
#[should_panic(expected = "deadline has not elapsed")]
fn test_claim_refund_before_deadline_rejected() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    client.set_refund_processing_deadline(&admin, &100u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CLAIM-EARLY",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-CLAIM-EARLY");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);

    // Only partway toward the deadline.
    env.ledger().with_mut(|l| {
        l.sequence_number += 5;
    });

    client.claim_refund(&student, &course_id);
}

/// A request the admin already resolved cannot be claimed again — not by
/// the student, not even past the deadline.
#[test]
#[should_panic(expected = "refund request is not pending")]
fn test_claim_refund_on_already_resolved_rejected() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    client.set_refund_processing_deadline(&admin, &10u32);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CLAIM-DONE",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-CLAIM-DONE");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);

    // Admin resolves first.
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    // Well past the deadline — still must not be re-resolvable.
    env.ledger().with_mut(|l| {
        l.sequence_number += 100;
    });
    client.claim_refund(&student, &course_id);
}

/// The deadline parameter is admin-configurable within bounds. Values
/// below the minimum are rejected.
#[test]
#[should_panic(expected = "out of bounds")]
fn test_set_refund_processing_deadline_below_min_rejected() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_refund_processing_deadline(&admin, &9u32);
}

/// Values above the maximum are rejected.
#[test]
#[should_panic(expected = "out of bounds")]
fn test_set_refund_processing_deadline_above_max_rejected() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_refund_processing_deadline(&admin, &1_000_001u32);
}

/// When the admin has not configured a deadline, the default applies and
/// is exposed through the getter.
#[test]
fn test_refund_processing_deadline_defaults_when_unset() {
    let (env, contract_id, _token_id, _admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    assert_eq!(client.get_refund_processing_deadline(), 17_280u32);
}

#[test]
fn test_refund_debits_each_co_instructor_share() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CO-REFUND",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-CO-REFUND");

    let co_instructor_a = Address::generate(&env);
    let co_instructor_b = Address::generate(&env);
    set_co_instructor_split(
        &env,
        &client,
        &instructor,
        "COURSE-CO-REFUND",
        &[
            (co_instructor_a.clone(), 3_000),
            (co_instructor_b.clone(), 2_000),
        ],
    );

    // Both co-instructors must accept before they receive earnings.
    client.accept_co_instructor(&co_instructor_a, &course_id);
    client.accept_co_instructor(&co_instructor_b, &course_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);
    client.enroll(&student, &course_id, &i128::MAX);

    assert_eq!(
        client.get_instructor_earnings(&co_instructor_a, &token_id),
        240_000_000
    );
    assert_eq!(
        client.get_instructor_earnings(&co_instructor_b, &token_id),
        160_000_000
    );
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        400_000_000
    );

    client.request_refund(&student, &course_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, 200_000_000);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    assert_eq!(
        client.get_instructor_earnings(&co_instructor_a, &token_id),
        0
    );
    assert_eq!(
        client.get_instructor_earnings(&co_instructor_b, &token_id),
        0
    );
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);

    let archive_student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&archive_student, &1_000_000_000);
    client.enroll(&archive_student, &course_id, &i128::MAX);
    fund_refund_reserve_for_test(&env, &client, &token_id, 200_000_000);
    client.pause_course(&admin, &course_id);
    let students = soroban_sdk::vec![&env, archive_student];
    client.archive_course(&admin, &_sec_admin, &course_id, &Some(students));

    assert_eq!(
        client.get_instructor_earnings(&co_instructor_a, &token_id),
        0
    );
    assert_eq!(
        client.get_instructor_earnings(&co_instructor_b, &token_id),
        0
    );
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);
}

#[test]
fn test_set_co_instructors_unlocked_after_all_enrollments_refunded() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CO-UNLOCK",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-CO-UNLOCK");

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000);
    client.enroll(&student, &course_id, &i128::MAX);

    // Locked while a non-refunded enrollment exists.
    let co_a = Address::generate(&env);
    let mut addrs = Vec::new(&env);
    addrs.push_back(co_a.clone());
    let mut shares = Vec::new(&env);
    shares.push_back(2_000);
    assert!(client
        .try_set_co_instructors(&instructor, &course_id, &addrs, &shares)
        .is_err());

    // Refund the only enrollment.
    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    // Once all enrollments are refunded, co-instructors can be reconfigured.
    let co_b = Address::generate(&env);
    set_co_instructor_split(
        &env,
        &client,
        &instructor,
        "COURSE-CO-UNLOCK",
        &[(co_b.clone(), 2_500)],
    );

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 0);
    assert_eq!(course.co_instructors.len(), 1);
    assert_eq!(course.co_instructors.get(0).unwrap().address, co_b);
    assert_eq!(course.co_instructors.get(0).unwrap().share_bps, 2_500);
}

// COURSE REFUND STATS (#351): total_refunded / refund_count

#[test]
fn test_new_course_has_zero_refund_stats() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATS-ZERO",
        500_000_000,
    );
    let course = client
        .get_course(&String::from_str(&env, "COURSE-STATS-ZERO"))
        .unwrap();
    assert_eq!(course.total_refunded, 0);
    assert_eq!(course.refund_count, 0);
}

#[test]
fn test_process_refund_full_updates_course_refund_stats() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    asset_client.mint(&student_a, &10_000_000_000);
    asset_client.mint(&student_b, &10_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATS-FULL",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATS-FULL");

    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);

    // Refund only student_a; student_b stays enrolled.
    client.request_refund(&student_a, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student_a, &course_id, &true, &None);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.refund_count, 1);
    assert_eq!(course.total_refunded, 1_000_000_000);
    assert_eq!(course.active_enrollments, 1);

    // A second refund accumulates on top of the first.
    client.request_refund(&student_b, &course_id);
    client.process_refund(&admin, &student_b, &course_id, &true, &None);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.refund_count, 2);
    assert_eq!(course.total_refunded, 2_000_000_000);
}

#[test]
fn test_process_refund_partial_adds_only_refunded_amount() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATS-PARTIAL",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATS-PARTIAL");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &Some(400_000_000));

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.refund_count, 1);
    assert_eq!(course.total_refunded, 400_000_000);
}

#[test]
fn test_process_refund_rejection_leaves_refund_stats_unchanged() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATS-REJECT",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATS-REJECT");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &false, &None);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.refund_count, 0);
    assert_eq!(course.total_refunded, 0);
    assert_eq!(course.active_enrollments, 1);
}

#[test]
fn test_archive_course_refunds_update_course_refund_stats() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    asset_client.mint(&student_a, &1_000_000_000);
    asset_client.mint(&student_b, &1_000_000_000);

    let price = 500_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATS-ARCHIVE",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-STATS-ARCHIVE");

    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);
    client.pause_course(&admin, &course_id);

    fund_refund_reserve_for_test(&env, &client, &token_id, price * 20 / 100 * 2);
    let mut refund_students = soroban_sdk::Vec::new(&env);
    refund_students.push_back(student_a.clone());
    refund_students.push_back(student_b.clone());

    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(refund_students));

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Archived);
    assert_eq!(course.refund_count, 2);
    assert_eq!(course.total_refunded, price * 2);
}

#[test]
fn test_archive_course_incremental_batches_accumulate_refund_stats() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let mut students: std::vec::Vec<Address> = std::vec::Vec::new();
    for _ in 0..5 {
        let s = Address::generate(&env);
        token::StellarAssetClient::new(&env, &token_id).mint(&s, &1_000_000_000);
        students.push(s);
    }

    let price = 500_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATS-BATCHES",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-STATS-BATCHES");

    for student in &students {
        client.enroll(student, &course_id, &i128::MAX);
    }
    fund_refund_reserve_for_test(&env, &client, &token_id, price * 20 / 100 * 5);
    client.pause_course(&admin, &course_id);

    let mut batch1 = soroban_sdk::Vec::new(&env);
    batch1.push_back(students[0].clone());
    batch1.push_back(students[1].clone());

    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(batch1));

    // Course stays Paused; stats from the first batch must be persisted.
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Paused);
    assert_eq!(course.refund_count, 2);
    assert_eq!(course.total_refunded, price * 2);

    let mut batch2 = soroban_sdk::Vec::new(&env);
    for i in 2..5 {
        batch2.push_back(students[i].clone());
    }
    client.archive_course(&admin, &sec_admin, &course_id, &Some(batch2));

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Archived);
    assert_eq!(course.refund_count, 5);
    assert_eq!(course.total_refunded, price * 5);
}

#[test]
fn test_archive_course_without_refunds_leaves_refund_stats_zero() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATS-NOREFUND",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATS-NOREFUND");
    client.pause_course(&admin, &course_id);

    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &None);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Archived);
    assert_eq!(course.refund_count, 0);
    assert_eq!(course.total_refunded, 0);
}

#[test]
fn test_targeted_auth_refund_and_arbitration_entrypoints() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-AUTH-REFUND",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-AUTH-REFUND");
    client.enroll(&student, &course_id, &i128::MAX);

    invoke_with_auth!(
        &env,
        &client,
        &contract_id,
        &student,
        "request_refund",
        (student.clone(), course_id.clone()),
        request_refund(&student, &course_id)
    );
    assert_only_auths(&env, &[student.clone()]);

    let platform_amount = 100_000_000i128 * 20 / 100;
    let process_invoke = MockAuthInvoke {
        contract: &contract_id,
        fn_name: "process_refund",
        args: (
            admin.clone(),
            student.clone(),
            course_id.clone(),
            true,
            None::<i128>,
        )
            .into_val(&env),
        sub_invokes: &[],
    };
    let admin_auth = MockAuth {
        address: &admin,
        invoke: &process_invoke,
    };
    // Current refund model draws the platform share from the treasury, so the
    // treasury must sign in addition to the admin. Tracking: #309.
    let admin_only_result = client
        .mock_auths(&[admin_auth])
        .try_process_refund(&admin, &student, &course_id, &true, &None);
    assert!(
        admin_only_result.is_err(),
        "treasury auth must be required while the treasury funds refunds"
    );

    let treasury_transfer = MockAuthInvoke {
        contract: &token_id,
        fn_name: "transfer",
        args: (treasury.clone(), student.clone(), platform_amount).into_val(&env),
        sub_invokes: &[],
    };
    let process_invoke = MockAuthInvoke {
        contract: &contract_id,
        fn_name: "process_refund",
        args: (
            admin.clone(),
            student.clone(),
            course_id.clone(),
            true,
            None::<i128>,
        )
            .into_val(&env),
        sub_invokes: &[],
    };
    let admin_auth = MockAuth {
        address: &admin,
        invoke: &process_invoke,
    };
    let treasury_auth = MockAuth {
        address: &treasury,
        invoke: &treasury_transfer,
    };

    client
        .mock_auths(&[admin_auth, treasury_auth])
        .process_refund(&admin, &student, &course_id, &true, &None);

    assert_only_auths(&env, &[admin.clone(), treasury.clone()]);
    assert_eq!(
        token::Client::new(&env, &token_id).balance(&student),
        1_000_000_000
    );

    let arbitration_student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&arbitration_student, &1_000_000_000);
    let arbitration_course_id = String::from_str(&env, "COURSE-AUTH-ARBITRATION");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-AUTH-ARBITRATION",
        100_000_000,
    );
    invoke_with_auth!(
        &env,
        &client,
        &contract_id,
        &admin,
        "set_arbitration_fee_config",
        (admin.clone(), token_id.clone(), 1000i128),
        set_arbitration_fee_config(&admin, &token_id, &1000i128)
    );
    assert_only_auths(&env, &[admin.clone()]);

    let fee_transfer = MockAuthInvoke {
        contract: &token_id,
        fn_name: "transfer",
        args: (arbitration_student.clone(), contract_id.clone(), 1000i128).into_val(&env),
        sub_invokes: &[],
    };
    let escalate_invoke = MockAuthInvoke {
        contract: &contract_id,
        fn_name: "escalate_to_arbitration",
        args: (arbitration_student.clone(), arbitration_course_id.clone()).into_val(&env),
        sub_invokes: &[fee_transfer],
    };
    let escalate_auth = MockAuth {
        address: &arbitration_student,
        invoke: &escalate_invoke,
    };

    client
        .mock_auths(&[escalate_auth])
        .escalate_to_arbitration(&arbitration_student, &arbitration_course_id);

    assert_only_auths(&env, &[arbitration_student.clone()]);

    invoke_with_auth!(
        &env,
        &client,
        &contract_id,
        &admin,
        "resolve_arbitration",
        (
            admin.clone(),
            arbitration_student.clone(),
            arbitration_course_id.clone(),
            true
        ),
        resolve_arbitration(&admin, &arbitration_student, &arbitration_course_id, &true)
    );
    assert_only_auths(&env, &[admin.clone()]);
}

#[test]
fn test_targeted_auth_archive_with_refunds_requires_both_admins_and_treasury() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    asset_client.mint(&student_a, &1_000_000_000);
    asset_client.mint(&student_b, &1_000_000_000);

    let price = 100_000_000i128;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-AUTH-ARCHIVE-REFUND",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-AUTH-ARCHIVE-REFUND");
    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);
    client.pause_course(&admin, &course_id);

    let platform_amount = price * 20 / 100;
    let transfer_a = MockAuthInvoke {
        contract: &token_id,
        fn_name: "transfer",
        args: (treasury.clone(), student_a.clone(), platform_amount).into_val(&env),
        sub_invokes: &[],
    };
    let transfer_b = MockAuthInvoke {
        contract: &token_id,
        fn_name: "transfer",
        args: (treasury.clone(), student_b.clone(), platform_amount).into_val(&env),
        sub_invokes: &[],
    };
    let students = Vec::from_array(&env, [student_a.clone(), student_b.clone()]);
    let archive_invoke = MockAuthInvoke {
        contract: &contract_id,
        fn_name: "archive_course",
        args: (
            admin.clone(),
            sec_admin.clone(),
            course_id.clone(),
            Some(students.clone()),
        )
            .into_val(&env),
        sub_invokes: &[],
    };
    let admin_auth = MockAuth {
        address: &admin,
        invoke: &archive_invoke,
    };
    let sec_admin_auth = MockAuth {
        address: &sec_admin,
        invoke: &archive_invoke,
    };
    let treasury_auth_a = MockAuth {
        address: &treasury,
        invoke: &transfer_a,
    };
    let treasury_auth_b = MockAuth {
        address: &treasury,
        invoke: &transfer_b,
    };

    client
        .mock_auths(&[admin_auth, sec_admin_auth, treasury_auth_a, treasury_auth_b])
        .archive_course(&admin, &sec_admin, &course_id, &Some(students));

    let auths = env.auths();
    for expected in [&admin, &sec_admin, &treasury] {
        assert!(
            auths.iter().any(|(address, _)| address == expected),
            "missing expected auth for {:?}",
            expected
        );
    }
    assert_eq!(
        token::Client::new(&env, &token_id).balance(&student_a),
        1_000_000_000
    );
    assert_eq!(
        token::Client::new(&env, &token_id).balance(&student_b),
        1_000_000_000
    );
    assert_eq!(
        client.get_course(&course_id).unwrap().status,
        CourseStatus::Archived
    );
}

// ============================================================
// REFUNDS REVERSE THE FEE SPLIT ACTUALLY CHARGED (#308)
// ============================================================

/// Per-token fee of 12% plus a 5% large-payment risk surcharge: 17% in total,
/// which differs from the 20% platform default / `course.platform_fee_percent`.
fn setup_custom_fee_split(
    price: i128,
) -> (Env, Address, Address, Address, Address, Address, Address) {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_fee_config(&admin, &token_id, &1200u32);
    client.set_risk_config_enabled(&admin, &true);
    client.set_risk_fee_config(&admin, &500u32, &500_000_000i128, &0u32, &0u32);
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-SPLIT",
        price,
    );
    (
        env,
        contract_id,
        token_id,
        admin,
        sec_admin,
        treasury,
        instructor,
    )
}

#[test]
fn test_process_refund_reverses_exact_split_with_fee_config_and_risk() {
    let price: i128 = 1_000_000_000;
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) =
        setup_custom_fee_split(price);
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let course_id = String::from_str(&env, "COURSE-SPLIT");

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);

    client.enroll(&student, &course_id, &i128::MAX);

    let platform_charged = price * 17 / 100;
    let instructor_charged = price - platform_charged;
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.platform_amount, platform_charged);
    assert_eq!(enrollment.instructor_amount, instructor_charged);
    assert_eq!(token_client.balance(&treasury), platform_charged);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        instructor_charged
    );

    // The per-token fee changes after enrollment; the refund must not care.
    client.set_fee_config(&admin, &token_id, &4000u32);

    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    assert_eq!(token_client.balance(&student), price);
    assert_eq!(token_client.balance(&treasury), 0);
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);
}

#[test]
fn test_process_refund_partial_uses_charged_split_ratio() {
    let price: i128 = 1_000_000_000;
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) =
        setup_custom_fee_split(price);
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let course_id = String::from_str(&env, "COURSE-SPLIT");

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);
    client.enroll(&student, &course_id, &i128::MAX);

    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    // Refund half: half of the 17% platform share, half of the 83% instructor share.
    client.process_refund(&admin, &student, &course_id, &true, &Some(price / 2));

    assert_eq!(token_client.balance(&student), price / 2);
    assert_eq!(
        token_client.balance(&treasury),
        price * 17 / 100 - price * 17 / 200
    );
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        price * 83 / 100 - (price / 2 - price * 17 / 200)
    );
}

#[test]
fn test_archive_course_refund_reverses_exact_split_with_fee_config_and_risk() {
    let price: i128 = 1_000_000_000;
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) =
        setup_custom_fee_split(price);
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let course_id = String::from_str(&env, "COURSE-SPLIT");

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);
    client.enroll(&student, &course_id, &i128::MAX);
    assert_eq!(token_client.balance(&treasury), price * 17 / 100);

    client.pause_course(&admin, &course_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, price * 17 / 100);
    let mut students = soroban_sdk::Vec::new(&env);
    students.push_back(student.clone());
    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(students));

    assert_eq!(token_client.balance(&student), price);
    assert_eq!(token_client.balance(&treasury), price * 17 / 100);
    assert_eq!(client.get_refund_reserve(&token_id), 0);
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);
}

#[test]
fn test_archive_course_refund_resolves_pending_refund_request() {
    let price: i128 = 1_000_000_000;
    let (env, contract_id, token_id, admin, sec_admin, _treasury, _instructor) =
        setup_custom_fee_split(price);
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "COURSE-SPLIT");

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);
    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);

    let pending_req = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(pending_req.status, RefundStatus::Pending);

    client.pause_course(&admin, &course_id);
    fund_refund_reserve_for_test(&env, &client, &token_id, price * 17 / 100);
    let mut students = soroban_sdk::Vec::new(&env);
    students.push_back(student.clone());
    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &Some(students));

    let resolved_req = client.get_refund_request(&student, &course_id).unwrap();
    assert_eq!(resolved_req.status, RefundStatus::Approved);
    assert_eq!(resolved_req.refund_amount, Some(price));
}

#[test]
fn test_re_enroll_then_refund_reverses_exact_split_with_fee_config_and_risk() {
    let price: i128 = 1_000_000_000;
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) =
        setup_custom_fee_split(price);
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let course_id = String::from_str(&env, "COURSE-SPLIT");

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &(price * 2));
    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(&admin, &student, &course_id, &None);
    client.re_enroll(&student, &course_id, &i128::MAX);

    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.platform_amount, price * 17 / 100);
    assert_eq!(enrollment.instructor_amount, price - price * 17 / 100);

    client.request_refund(&student, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.process_refund(&admin, &student, &course_id, &true, &None);

    // Only the re-enrollment payment is returned; the first purchase stays.
    assert_eq!(token_client.balance(&student), price);
    assert_eq!(token_client.balance(&treasury), price * 17 / 100);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        price - price * 17 / 100
    );
}

// ============================================================
// REFUNDS NEED ONLY ADMIN AUTH — NO TREASURY SIGNATURE (#309)
// ============================================================

/// Enrolled student with a pending refund request on a 20%-fee course.
fn setup_pending_refund(
    price: i128,
) -> (
    Env,
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
) {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-RESERVE",
        price,
    );
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);
    let course_id = String::from_str(&env, "COURSE-RESERVE");
    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);
    (
        env,
        contract_id,
        token_id,
        admin,
        sec_admin,
        treasury,
        instructor,
        student,
    )
}

#[test]
fn test_process_refund_succeeds_with_only_admin_auth() {
    let price: i128 = 1_000_000_000;
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor, student) =
        setup_pending_refund(price);
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let course_id = String::from_str(&env, "COURSE-RESERVE");
    let platform_fee = price * 20 / 100;

    // The treasury funds the reserve once, signing only that call.
    env.mock_auths(&[MockAuth {
        address: &treasury,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "fund_refund_reserve",
            args: (treasury.clone(), token_id.clone(), platform_fee).into_val(&env),
            sub_invokes: &[MockAuthInvoke {
                contract: &token_id,
                fn_name: "transfer",
                args: (treasury.clone(), contract_id.clone(), platform_fee).into_val(&env),
                sub_invokes: &[],
            }],
        },
    }]);
    client.fund_refund_reserve(&treasury, &token_id, &platform_fee);
    assert_eq!(client.get_refund_reserve(&token_id), platform_fee);

    // From here on only the admin authorises anything — not the treasury.
    env.mock_auths(&[MockAuth {
        address: &admin,
        invoke: &MockAuthInvoke {
            contract: &contract_id,
            fn_name: "process_refund",
            args: (
                admin.clone(),
                student.clone(),
                course_id.clone(),
                true,
                None::<i128>,
            )
                .into_val(&env),
            sub_invokes: &[],
        },
    }]);
    client.process_refund(&admin, &student, &course_id, &true, &None);

    assert_eq!(token_client.balance(&student), price);
    assert_eq!(token_client.balance(&treasury), 0);
    assert_eq!(client.get_refund_reserve(&token_id), 0);
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);
    assert!(!client.is_enrolled(&student, &course_id));
}

#[test]
fn test_archive_course_refund_succeeds_with_only_admin_auths() {
    let price: i128 = 1_000_000_000;
    let (env, contract_id, token_id, admin, sec_admin, treasury, _instructor, student) =
        setup_pending_refund(price);
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let course_id = String::from_str(&env, "COURSE-RESERVE");
    let platform_fee = price * 20 / 100;

    fund_refund_reserve_for_test(&env, &client, &token_id, platform_fee);
    client.pause_course(&admin, &course_id);

    let mut students = soroban_sdk::Vec::new(&env);
    students.push_back(student.clone());
    let students_opt = Some(students);
    let args: soroban_sdk::Vec<Val> = (
        admin.clone(),
        sec_admin.clone(),
        course_id.clone(),
        students_opt.clone(),
    )
        .into_val(&env);
    env.mock_auths(&[
        MockAuth {
            address: &admin,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "archive_course",
                args: args.clone(),
                sub_invokes: &[],
            },
        },
        MockAuth {
            address: &sec_admin,
            invoke: &MockAuthInvoke {
                contract: &contract_id,
                fn_name: "archive_course",
                args,
                sub_invokes: &[],
            },
        },
    ]);
    client.archive_course(&admin, &sec_admin, &course_id, &students_opt);

    assert_eq!(token_client.balance(&student), price);
    // The treasury keeps what it collected; the refund came from the reserve.
    assert_eq!(token_client.balance(&treasury), platform_fee);
    assert_eq!(client.get_refund_reserve(&token_id), 0);
}

#[test]
#[should_panic(expected = "insufficient refund reserve")]
fn test_process_refund_requires_funded_refund_reserve() {
    let price: i128 = 1_000_000_000;
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor, student) =
        setup_pending_refund(price);
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "COURSE-RESERVE");

    client.process_refund(&admin, &student, &course_id, &true, &None);
}

#[test]
fn test_fund_refund_reserve_requires_funder_auth() {
    let (env, contract_id, token_id, _admin, _sec_admin, treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    token::StellarAssetClient::new(&env, &token_id).mint(&treasury, &1_000);

    // No authorisation at all: the call must be rejected.
    env.mock_auths(&[]);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.fund_refund_reserve(&treasury, &token_id, &1_000);
    }));
    assert!(res.is_err(), "funding without the funder's auth must fail");
    assert_eq!(client.get_refund_reserve(&token_id), 0);
}

#[test]
#[should_panic(expected = "refund reserve amount must be greater than zero")]
fn test_fund_refund_reserve_rejects_non_positive_amount() {
    let (env, contract_id, token_id, _admin, _sec_admin, treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.fund_refund_reserve(&treasury, &token_id, &0);
}

#[test]
#[should_panic(expected = "cannot mark completed while refund request is pending")]
fn test_mark_completed_rejects_pending_refund_request() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-318-PENDING-REFUND",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-318-PENDING-REFUND");

    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);

    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence")),
    );
}

// ============================================================
// #316 — process_refund rejects enrollments completed after the request
// ============================================================

#[test]
#[should_panic(expected = "Error(Contract, #")]
fn test_process_refund_rejected_when_enrollment_completed_after_request() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);

    let student = Address::generate(&env);
    asset_client.mint(&student, &1_000_000_000);

    let price = 500_000_000i128;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-316",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-316");

    // Student enrolls and immediately files a refund request.
    client.enroll(&student, &course_id, &i128::MAX);
    client.request_refund(&student, &course_id);

    // Retrieve the enrollment reference needed for mark_completed.
    let enrollment_ref = get_enrollment_ref(&env, &client, &student, "COURSE-316");

    // Admin marks the enrollment completed while the refund request is pending.
    // Supply an evidence hash to satisfy the mark_completed guard.
    let hash = evidence_hash(&env, "evidence-316");
    client.mark_completed(&admin, &student, &course_id, &Some(hash));

    // Fund the refund reserve — this call should not be reached.
    fund_refund_reserve_for_test(&env, &client, &token_id, price);

    // Admin attempts to approve the refund — must panic because enrollment
    // is now marked completed.
    client.process_refund(&admin, &student, &course_id, &true, &None);
}

// ============================================================
// #323 — InstructorStats.total_students decremented on refund
// ============================================================

#[test]
fn test_instructor_stats_total_students_decremented_on_process_refund() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);

    let student = Address::generate(&env);
    asset_client.mint(&student, &1_000_000_000);

    let price = 500_000_000i128;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-323A",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-323A");

    // Enroll; total_students should be 1.
    client.enroll(&student, &course_id, &i128::MAX);
    let stats_before = client.get_instructor_stats(&instructor);
    assert_eq!(
        stats_before.total_students, 1,
        "stats should show 1 student after enrollment"
    );

    // Fund the refund reserve so the platform-fee share can be returned.
    fund_refund_reserve_for_test(&env, &client, &token_id, price);

    // Request and approve the refund.
    client.request_refund(&student, &course_id);
    client.process_refund(&admin, &student, &course_id, &true, &None);

    // After refund, total_students must be back to 0.
    let stats_after = client.get_instructor_stats(&instructor);
    assert_eq!(
        stats_after.total_students, 0,
        "total_students should be decremented after refund is approved"
    );
}

#[test]
fn test_instructor_stats_total_students_decremented_on_archive_refund() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);

    let student = Address::generate(&env);
    asset_client.mint(&student, &1_000_000_000);

    let price = 500_000_000i128;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-323B",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-323B");

    // Enroll; total_students should be 1.
    client.enroll(&student, &course_id, &i128::MAX);
    let stats_before = client.get_instructor_stats(&instructor);
    assert_eq!(
        stats_before.total_students, 1,
        "stats should show 1 student after enrollment"
    );

    // Pause course so it can be archived.
    client.pause_course(&admin, &course_id);

    // Fund the refund reserve so the platform-fee share can be returned.
    fund_refund_reserve_for_test(&env, &client, &token_id, price);

    // Archive the course, refunding the enrolled student.
    let students = soroban_sdk::vec![&env, student.clone()];
    client.archive_course(&admin, &sec_admin, &course_id, &Some(students));

    // After archive-refund, total_students must be back to 0.
    let stats_after = client.get_instructor_stats(&instructor);
    assert_eq!(
        stats_after.total_students, 0,
        "total_students should be decremented after archive refund"
    );
}

// ============================================================
// #326 — process_refund / archive_course use the effective treasury
// ============================================================

#[test]
fn test_refund_uses_new_treasury_after_pending_treasury_matures() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);

    let new_treasury = Address::generate(&env);
    let student = Address::generate(&env);
    asset_client.mint(&student, &1_000_000_000);

    let price = 500_000_000i128;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-326",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-326");

    // Enroll student so a refund request can be filed.
    client.enroll(&student, &course_id, &i128::MAX);

    // Schedule treasury update and request the refund before it matures.
    client.update_treasury(&admin, &sec_admin, &new_treasury);
    client.request_refund(&student, &course_id);
    let platform_fee = price * 20 / 100;
    fund_refund_reserve_for_test(&env, &client, &token_id, platform_fee);

    // Fund both treasuries and the refund reserve; the refund must not debit
    // either treasury after the refund reserve is funded.
    asset_client.mint(&treasury, &price);
    asset_client.mint(&new_treasury, &price);
    let old_treasury_balance_before = token_client.balance(&treasury);
    let new_treasury_balance_before = token_client.balance(&new_treasury);

    // Advance past both the treasury delay and the refund processing deadline
    // so the student can self-approve via claim_refund (hits apply_refund_approval).
    env.ledger().with_mut(|l| {
        l.sequence_number += HamplardContract::TREASURY_UPDATE_DELAY_LEDGERS + 10_000;
    });

    // Student self-approves — this takes the apply_refund_approval path.
    client.claim_refund(&student, &course_id);

    // Both treasury balances remain unchanged because the platform share was
    // paid from the reserve.
    assert_eq!(
        token_client.balance(&treasury),
        old_treasury_balance_before,
        "old treasury should not be debited after pending update matures"
    );
    assert_eq!(
        token_client.balance(&new_treasury),
        new_treasury_balance_before,
        "new treasury should not be debited for the platform-fee refund"
    );
}

#[test]
fn test_issue_660_archive_course_none_refund_students_no_payout() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);

    let price = 500_000_000i128;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "course-660-none",
        price,
    );
    let course_id = String::from_str(&env, "course-660-none");

    let student = Address::generate(&env);
    asset_client.mint(&student, &1_000_000_000i128);
    client.enroll(&student, &course_id, &i128::MAX);

    let bal_before = token_client.balance(&student);

    client.pause_course(&admin, &course_id);
    env.mock_all_auths_allowing_non_root_auth();
    client.archive_course(&admin, &sec_admin, &course_id, &None);

    let bal_after = token_client.balance(&student);
    assert_eq!(
        bal_after, bal_before,
        "no refund when refund_students is None"
    );

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(
        course.status,
        CourseStatus::Paused,
        "course remains Paused while active enrollments remain"
    );
    assert_eq!(course.refund_count, 0);
    assert_eq!(course.total_refunded, 0);
    assert_eq!(course.active_enrollments, 1);
}

#[test]
fn test_refund_reserve_approved_funding_accumulates() {
    let (env, contract_id, token_id, _admin, _sec_admin, funder, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    token::StellarAssetClient::new(&env, &token_id).mint(&funder, &1_000);
    client.fund_refund_reserve(&funder, &token_id, &400);
    client.fund_refund_reserve(&funder, &token_id, &600);
    assert_eq!(client.get_refund_reserve(&token_id), 1_000);
    assert_eq!(token::Client::new(&env, &token_id).balance(&funder), 0);
    assert_eq!(
        token::Client::new(&env, &token_id).balance(&contract_id),
        1_000
    );
}

#[test]
fn test_refund_reserve_rejects_unapproved_before_token_call() {
    let (env, contract_id, _token_id, _admin, _sec_admin, funder, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    // This address has no token contract: reaching transfer would yield a host
    // error instead of the precise whitelist error asserted below.
    let unapproved = Address::generate(&env);
    assert_eq!(
        client.try_fund_refund_reserve(&funder, &unapproved, &1),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            HamplardError::TokenNotApproved as u32,
        )))
    );
    assert_eq!(client.get_refund_reserve(&unapproved), 0);
}

#[test]
fn test_refund_reserve_removed_token_preserves_balances() {
    let (env, contract_id, token_id, admin, _sec_admin, funder, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    token::StellarAssetClient::new(&env, &token_id).mint(&funder, &1_000);
    client.fund_refund_reserve(&funder, &token_id, &400);
    client.remove_approved_token(&admin, &token_id);
    assert_eq!(
        client.try_fund_refund_reserve(&funder, &token_id, &600),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            HamplardError::TokenNotApproved as u32,
        )))
    );
    assert_eq!(client.get_refund_reserve(&token_id), 400);
    assert_eq!(token::Client::new(&env, &token_id).balance(&funder), 600);
    assert_eq!(
        token::Client::new(&env, &token_id).balance(&contract_id),
        400
    );
}

#[test]
fn test_refund_reserve_debit_renews_ttl_at_threshold() {
    use soroban_sdk::testutils::storage::Persistent as _;

    for remaining in [0i128, 100] {
        let price = 1_000_000_000;
        let (env, contract_id, token_id, admin, _sec_admin, _treasury, _instructor, student) =
            setup_pending_refund(price);
        let client = HamplardContractClient::new(&env, &contract_id);
        let fee = price * 20 / 100;
        fund_refund_reserve_for_test(&env, &client, &token_id, fee + remaining);
        let key = DataKey2::RefundReserve(token_id.clone());
        let initial_ttl =
            env.as_contract(&contract_id, || env.storage().persistent().get_ttl(&key));
        let advance = initial_ttl - HamplardContract::PERSISTENT_TTL_THRESHOLD;
        env.ledger()
            .with_mut(|ledger| ledger.sequence_number += advance);
        assert_eq!(
            env.as_contract(&contract_id, || env.storage().persistent().get_ttl(&key)),
            HamplardContract::PERSISTENT_TTL_THRESHOLD
        );
        client.process_refund(
            &admin,
            &student,
            &String::from_str(&env, "COURSE-RESERVE"),
            &true,
            &None,
        );
        assert_eq!(client.get_refund_reserve(&token_id), remaining);
        assert_eq!(token::Client::new(&env, &token_id).balance(&student), price);
        assert_eq!(
            env.as_contract(&contract_id, || env.storage().persistent().get_ttl(&key)),
            HamplardContract::PERSISTENT_TTL_EXTEND_TO
        );
    }
}
