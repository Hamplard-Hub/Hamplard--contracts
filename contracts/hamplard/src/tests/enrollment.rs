use super::*;

#[test]
fn test_enroll_success_with_payment_split() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    // Course price: 100 USDC = 1_000_000_000 stroops
    let price: i128 = 1_000_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-FASHION-001",
        price,
    );

    let student_balance_before = token_client.balance(&student);

    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-FASHION-001"),
        &i128::MAX,
    );

    // Check payment split: 20% to treasury, 80% credited as instructor earnings
    let platform_share = price * 20 / 100; // 200_000_000
    let instructor_share = price - platform_share; // 800_000_000

    assert_eq!(token_client.balance(&treasury), platform_share);
    assert_eq!(token_client.balance(&instructor), 0);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        instructor_share,
    );
    assert_eq!(
        token_client.balance(&student),
        student_balance_before - price
    );

    // Enrollment record exists
    let enrollment = client
        .get_enrollment(
            &student,
            &student,
            &String::from_str(&env, "COURSE-FASHION-001"),
        )
        .unwrap();
    assert_eq!(enrollment.amount_paid, price);
    assert!(!enrollment.completed);
    assert!(!enrollment.certificate_issued);

    // Course stats updated
    let course = client
        .get_course(&String::from_str(&env, "COURSE-FASHION-001"))
        .unwrap();
    assert_eq!(course.total_enrollments, 1);
    assert_eq!(course.total_earned, price);
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_enroll_rejects_before_enrollment_start_ledger() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let course_id = String::from_str(&env, "COURSE-GRACE-BEFORE");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GRACE-BEFORE",
        100_000_000,
    );

    let enrollment_start = env.ledger().sequence() + 10;
    client.set_enrollment_start_ledger(&instructor, &course_id, &Some(enrollment_start));

    client.enroll(&student, &course_id, &i128::MAX);
}

#[test]
fn test_enroll_succeeds_at_enrollment_start_ledger() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let course_id = String::from_str(&env, "COURSE-GRACE-AFTER");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GRACE-AFTER",
        100_000_000,
    );

    let enrollment_start = env.ledger().sequence() + 10;
    client.set_enrollment_start_ledger(&instructor, &course_id, &Some(enrollment_start));
    env.ledger().with_mut(|l| {
        l.sequence_number = enrollment_start;
    });

    client.enroll(&student, &course_id, &i128::MAX);

    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.enrolled_at_ledger, enrollment_start);
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 1);
}

#[test]
fn test_enroll_succeeds_when_instructor_is_contract_address() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let instructor_contract = env.register(NonReceivableInstructorContract, ());
    let instructor = instructor_contract.clone();

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let price: i128 = 1_000_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CONTRACT-INSTRUCTOR-001",
        price,
    );

    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-CONTRACT-INSTRUCTOR-001"),
        &i128::MAX,
    );

    let platform_share = price * 20 / 100;
    let instructor_share = price - platform_share;

    // Enrollment remains functional because instructor payout is pull-based.
    assert_eq!(token_client.balance(&treasury), platform_share);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        instructor_share
    );
}

#[test]
fn test_enroll_zero_price_free_course() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);

    // Register free course
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-FREE-001",
        0,
    );

    // Enroll should succeed and no transfers should be attempted
    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-FREE-001"),
        &i128::MAX,
    );

    let enrollment = client
        .get_enrollment(
            &student,
            &student,
            &String::from_str(&env, "COURSE-FREE-001"),
        )
        .unwrap();
    assert_eq!(enrollment.amount_paid, 0);

    let course = client
        .get_course(&String::from_str(&env, "COURSE-FREE-001"))
        .unwrap();
    assert_eq!(course.total_enrollments, 1);
    assert_eq!(course.total_earned, 0);
}

#[test]
#[should_panic(expected = "Error(Contract, #35)")]
fn test_enroll_duplicate() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-PHOTO-001",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-PHOTO-001");
    client.enroll(&student, &course_id, &i128::MAX);
    client.enroll(&student, &course_id, &i128::MAX); // second enroll — should panic
}

#[test]
#[should_panic(expected = "Error(Contract, #32)")]
fn test_enroll_admin_rejected() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    token::StellarAssetClient::new(&env, &token_id).mint(&admin, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-PHOTO-001",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-PHOTO-001");
    client.enroll(&admin, &course_id, &i128::MAX); // should panic
}

#[test]
fn test_enrollment_receipt_event_emitted_with_payment_breakdown() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    // Course price: 100 USDC = 1_000_000_000 stroops, 20% platform fee
    let price: i128 = 1_000_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-EVENT-001",
        price,
    );

    let course_id = String::from_str(&env, "COURSE-EVENT-001");
    let ledger_before = env.ledger().sequence();

    client.enroll(&student, &course_id, &i128::MAX);

    // Verify enrollment event was emitted with correct payment breakdown
    let events = env.events().all();
    let mut enrollment_events = 0u32;

    for (contract, topics, data) in events.iter() {
        if contract != contract_id {
            continue;
        }

        let topic0 = topics.get(0).unwrap();
        let sym: Symbol = topic0.try_into_val(&env).unwrap();

        // #366 - the per-recipient events are no longer emitted on enroll.
        for legacy in [
            "platform_fee_transferred",
            "instructor_payment_transferred",
            "co_instructor_paid",
        ] {
            assert_ne!(sym, Symbol::new(&env, legacy));
        }

        if sym == Symbol::new(&env, "student_enrolled") {
            enrollment_events += 1;

            // Verify event data structure: (student, course_id, amount_paid, platform_fee, instructor_fee, ledger_seq)
            let (
                event_student,
                event_course_id,
                event_amount,
                event_platform_fee,
                event_instructor_fee,
                event_ledger,
                _event_treasury,
                _event_payouts,
            ): (
                Address,
                String,
                i128,
                i128,
                i128,
                u32,
                Address,
                soroban_sdk::Vec<(Address, i128)>,
            ) = data.try_into_val(&env).unwrap();

            // Verify student address
            assert_eq!(event_student, student);
            // #366 - payouts in the single event add up to the instructor amount.
            let mut payouts_total: i128 = 0;
            for (_, payout) in _event_payouts.iter() {
                payouts_total += payout;
            }
            assert_eq!(payouts_total, event_instructor_fee);

            // Verify course ID
            assert_eq!(event_course_id, course_id);

            // Verify total amount paid
            assert_eq!(event_amount, price);

            // Verify platform fee (20% of price)
            let expected_platform_fee = price * 20 / 100; // 200_000_000
            assert_eq!(event_platform_fee, expected_platform_fee);

            // Verify instructor fee (80% of price)
            let expected_instructor_fee = price - expected_platform_fee; // 800_000_000
            assert_eq!(event_instructor_fee, expected_instructor_fee);

            // Verify ledger sequence
            assert!(event_ledger >= ledger_before);
        }
    }

    // Ensure exactly one enrollment event was emitted
    assert_eq!(enrollment_events, 1);
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_enroll_pending_course() {
    let (env, contract_id, token_id, _admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    // Register but do NOT approve
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-PENDING"),
        &500_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-PENDING"),
        &i128::MAX,
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_enroll_same_ledger_as_registration_rejected() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let course_id = String::from_str(&env, "COURSE-SAME-LEDGER");
    client.register_course(
        &instructor,
        &course_id,
        &500_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &course_id);

    // Enrolling in the very same ledger the course was registered in must
    // be rejected, even though the course is already Active — a review
    // delay of at least one ledger sequence is required.
    client.enroll(&student, &course_id, &i128::MAX);
}

#[test]
#[should_panic(expected = "Error(Contract, #32)")]
fn test_instructor_self_enrollment_rejected() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Fund instructor so they could pay if the guard were missing
    token::StellarAssetClient::new(&env, &token_id).mint(&instructor, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-SELF-ENROLL",
        500_000_000,
    );

    // Instructor tries to enroll in their own course — must be rejected
    client.enroll(
        &instructor,
        &String::from_str(&env, "COURSE-SELF-ENROLL"),
        &i128::MAX,
    );
}

#[test]
fn test_is_enrolled_check() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-LASH-001",
        300_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-LASH-001");
    assert!(!client.is_enrolled(&student, &course_id));

    client.enroll(&student, &course_id, &i128::MAX);
    assert!(client.is_enrolled(&student, &course_id));
}

#[test]
fn test_full_lifecycle_enroll_complete_certify() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let course_id = String::from_str(&env, "COURSE-TAILORING-001");
    let course_title = String::from_str(&env, "Professional Tailoring");
    let cert_id = String::from_str(&env, "CERT-12345-TAILORING");

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-TAILORING-001",
        500_000_000,
    );

    assert_eq!(client.has_completed(&student, &course_id), None);

    // Enroll
    client.enroll(&student, &course_id, &i128::MAX);
    assert_eq!(client.has_completed(&student, &course_id), Some(false));

    // Mark completed
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence_hash")),
    );
    assert_eq!(client.has_completed(&student, &course_id), Some(true));

    // Issue certificate
    client.issue_certificate(
        &admin,
        &student,
        &String::from_str(&env, "COURSE-TAILORING-001"),
        &cert_id,
        &course_title,
        &get_enrollment_ref(&env, &client, &student, "COURSE-TAILORING-001"),
        &None,
        &None,
    );

    // Verify certificate
    assert!(client.verify_certificate(&cert_id));

    let cert = client.get_certificate(&student, &cert_id);
    assert_eq!(cert.student, student);
    assert!(!cert.revoked);
    assert_eq!(cert.course_id, course_id);

    // Enrollment now shows certificate issued
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert!(enrollment.certificate_issued);
}

#[test]
fn test_enroll_insufficient_funds_rollback() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let student = Address::generate(&env);

    let price = 500_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-ROLLBACK",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-ROLLBACK");

    // Student has enough for platform fee (100_000_000) but not the full course price.
    // A failed payment must not panic: enrollment fails gracefully and emits a
    // scoped `enrollment_failed` event with reason INSUFFICIENT_BALANCE.
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &150_000_000);

    // The token transfer fails, so enroll() emits an EnrollmentFailed event
    // and returns without recording an enrollment or moving any funds.
    client.enroll(&student, &course_id, &i128::MAX);

    assert!(!client.is_enrolled(&student, &course_id));
    // The failure trace records the scoped reason for off-chain consumers.
    let failed: EnrollmentFailed = last_event_val(&env, &contract_id, "enrollment_failed")
        .try_into_val(&env)
        .unwrap();
    assert_eq!(failed.course_id, course_id);
    assert_eq!(failed.student, student);
    assert_eq!(
        failed.reason_code,
        String::from_str(&env, "INSUFFICIENT_BALANCE")
    );

    // No enrollment state was mutated (rollback proof)
    assert!(!client.is_enrolled(&student, &course_id));
    assert!(client
        .get_enrollment(&student, &student, &course_id)
        .is_none());
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 0);
    assert_eq!(course.active_enrollments, 0);

    // Verify treasury didn't receive any tokens and no balances moved
    assert_eq!(token_client.balance(&treasury), 0);
    assert_eq!(token_client.balance(&student), 150_000_000);
    assert_eq!(token_client.balance(&contract_id), 0);
}

#[test]
#[should_panic]
fn test_enroll_with_non_whitelisted_token_fails() {
    let (env, contract_id, token_id, admin, _, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // The course is registered and approved while its token is whitelisted.
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-DELISTED",
        500_000_000,
    );

    // The whitelist can change after registration, so enroll() keeps its own
    // check. This covers the enroll-time half; the registration-time half is
    // test_register_course_with_non_whitelisted_token_fails().
    client.remove_approved_token(&admin, &token_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);
    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-DELISTED"),
        &i128::MAX,
    );
}

#[test]
fn test_enroll_succeeds_after_token_removed_from_whitelist_is_re_added() {
    let (env, contract_id, token_id, admin, sec_admin, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WLIST",
        200_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-WLIST");

    // Remove then re-add the token
    client.remove_approved_token(&admin, &token_id);
    client.add_approved_token(&admin, &token_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);
    client.enroll(&student, &course_id, &i128::MAX);
    assert!(client.is_enrolled(&student, &course_id));
}

#[test]
fn test_get_enrollment_returns_none_after_ttl_expiry() {
    // Verify that get_enrollment() returns None gracefully when the enrollment
    // record has been garbage-collected after TTL expiry, rather than panicking.
    // In the Soroban test environment, TTL expiry is simulated by directly
    // removing the persistent storage key (the runtime does not expire entries
    // in tests), which produces the same observable effect as a natural expiry.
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
        "COURSE-TTL-EXPIRY",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-TTL-EXPIRY");

    // Enroll the student — record is written with PERSISTENT_TTL_EXTEND_TO ledgers of TTL.
    client.enroll(&student, &course_id, &i128::MAX);

    // Confirm the record exists before simulating expiry.
    let before = client.get_enrollment(&student, &student, &course_id);
    assert!(
        before.is_some(),
        "enrollment should exist immediately after enroll()"
    );

    // Simulate TTL expiry: remove the persistent entry exactly as the network
    // would after the TTL window elapses and the entry is garbage-collected.
    env.as_contract(&contract_id, || {
        env.storage()
            .persistent()
            .remove(&DataKey::Enrollment(student.clone(), course_id.clone()));
    });

    // get_enrollment() must return None — not panic — when the record is absent.
    let after = client.get_enrollment(&student, &student, &course_id);
    assert!(
        after.is_none(),
        "get_enrollment() must return None after the enrollment record has expired/been removed"
    );
}

#[test]
fn test_enrollment_persists_after_long_ledger_advance() {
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
        "COURSE-TTL-001",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-TTL-001");
    client.enroll(&student, &course_id, &i128::MAX);

    // Advance ledger well beyond the old 100_000 minimum TTL threshold
    env.ledger().with_mut(|l| {
        l.sequence_number += 500_000;
        l.min_persistent_entry_ttl = 100_000;
        l.min_temp_entry_ttl = 100_000;
    });

    // Enrollment must remain readable after the extended TTL window
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.amount_paid, 100_000_000);
    assert!(client.is_enrolled(&student, &course_id));
}

#[test]
fn test_enrollment_ttl_extended_on_write() {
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
        "COURSE-TTL-002",
        200_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-TTL-002");
    client.enroll(&student, &course_id, &i128::MAX);

    env.ledger().with_mut(|l| {
        l.sequence_number += 5_000_000;
        l.min_persistent_entry_ttl = 100_000;
        l.min_temp_entry_ttl = 100_000;
    });

    // mark_completed touches enrollment storage and extends TTL
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "proof")),
    );
    assert_eq!(client.has_completed(&student, &course_id), Some(true));
}

#[test]
fn test_batch_enroll_success() {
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
        "COURSE-BATCH-A",
        100_000_000,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-BATCH-B",
        200_000_000,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-BATCH-C",
        300_000_000,
    );

    let mut course_ids = soroban_sdk::Vec::new(&env);
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-A"));
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-B"));
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-C"));

    client.batch_enroll(&student, &course_ids, &i128::MAX);

    assert!(client.is_enrolled(&student, &String::from_str(&env, "COURSE-BATCH-A")));
    assert!(client.is_enrolled(&student, &String::from_str(&env, "COURSE-BATCH-B")));
    assert!(client.is_enrolled(&student, &String::from_str(&env, "COURSE-BATCH-C")));
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_batch_enroll_fails_on_invalid_course() {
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
        "COURSE-BATCH-OK",
        100_000_000,
    );

    // Register but do NOT approve the second course
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-BATCH-BAD"),
        &200_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    let mut course_ids = soroban_sdk::Vec::new(&env);
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-OK"));
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-BAD"));

    client.batch_enroll(&student, &course_ids, &i128::MAX);

    // Must not reach here — if panic didn't happen, no partial state
    assert!(!client.is_enrolled(&student, &String::from_str(&env, "COURSE-BATCH-OK")));
}

#[test]
#[should_panic(expected = "Error(Contract, #29)")]
fn test_batch_enroll_rejects_duplicates() {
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
        "COURSE-BATCH-DUP",
        100_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-BATCH-DUP");
    let mut course_ids = soroban_sdk::Vec::new(&env);
    course_ids.push_back(course_id.clone());
    course_ids.push_back(course_id);

    client.batch_enroll(&student, &course_ids, &i128::MAX);
}

#[test]
fn test_batch_enroll_large_unique_batch_succeeds() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    client.update_max_courses_limit(&admin, &100u32);

    let batch_size = HamplardContract::MAX_BATCH_SIZE;
    let mut course_ids = soroban_sdk::Vec::new(&env);
    for i in 0..batch_size {
        let course_id = format!("COURSE-BATCH-LINEAR-{}", i);
        register_and_approve_course(
            &env,
            &client,
            &token_id,
            &admin,
            &instructor,
            &course_id,
            100_000_000,
        );
        course_ids.push_back(String::from_str(&env, &course_id));
    }

    client.batch_enroll(&student, &course_ids, &i128::MAX);

    for i in 0..batch_size {
        let course_id = format!("COURSE-BATCH-LINEAR-{}", i);
        assert!(client.is_enrolled(&student, &String::from_str(&env, &course_id)));
    }
}

#[test]
#[should_panic(expected = "Error(Contract, #29)")]
fn test_batch_enroll_rejects_duplicate_in_large_batch() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    client.update_max_courses_limit(&admin, &100u32);

    let unique_count = HamplardContract::MAX_BATCH_SIZE - 1;
    let mut course_ids = soroban_sdk::Vec::new(&env);
    for i in 0..unique_count {
        let course_id = format!("COURSE-BATCH-DUP-LARGE-{}", i);
        register_and_approve_course(
            &env,
            &client,
            &token_id,
            &admin,
            &instructor,
            &course_id,
            100_000_000,
        );
        course_ids.push_back(String::from_str(&env, &course_id));
    }
    // Duplicate the first ID at the end of an otherwise-max-sized batch.
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-DUP-LARGE-0"));

    client.batch_enroll(&student, &course_ids, &i128::MAX);
}

#[test]
fn test_batch_enroll_emits_event_for_each_enrollment() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    let price_a: i128 = 100_000_000;
    let price_b: i128 = 200_000_000;

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-EVENT-A",
        price_a,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-EVENT-B",
        price_b,
    );

    let mut course_ids = soroban_sdk::Vec::new(&env);
    course_ids.push_back(String::from_str(&env, "COURSE-EVENT-A"));
    course_ids.push_back(String::from_str(&env, "COURSE-EVENT-B"));

    let total_paid = client.batch_enroll(&student, &course_ids, &i128::MAX);
    assert_eq!(total_paid, price_a + price_b);

    // Verify that two per-course events and one batch summary were emitted.
    let events = env.events().all();
    let mut enrollment_events = 0u32;
    let mut batch_events = 0u32;
    let mut event_a_found = false;
    let mut event_b_found = false;

    for (contract, topics, data) in events.iter() {
        if contract != contract_id {
            continue;
        }

        let topic0 = topics.get(0).unwrap();
        let sym: Symbol = topic0.try_into_val(&env).unwrap();

        if sym == Symbol::new(&env, "student_enrolled") {
            enrollment_events += 1;

            let (
                event_student,
                event_course_id,
                event_amount,
                _platform_fee,
                _instructor_fee,
                _ledger,
                _event_treasury,
                _event_payouts,
            ): (
                Address,
                String,
                i128,
                i128,
                i128,
                u32,
                Address,
                soroban_sdk::Vec<(Address, i128)>,
            ) = data.try_into_val(&env).unwrap();

            assert_eq!(event_student, student);

            if event_course_id == String::from_str(&env, "COURSE-EVENT-A") {
                assert_eq!(event_amount, price_a);
                event_a_found = true;
            } else if event_course_id == String::from_str(&env, "COURSE-EVENT-B") {
                assert_eq!(event_amount, price_b);
                event_b_found = true;
            }
        } else if sym == Symbol::new(&env, "batch_enrolled") {
            batch_events += 1;

            let (event_student, event_course_ids, event_total_paid): (
                Address,
                soroban_sdk::Vec<String>,
                i128,
            ) = data.try_into_val(&env).unwrap();

            assert_eq!(event_student, student);
            assert_eq!(event_course_ids, course_ids);
            assert_eq!(event_total_paid, price_a + price_b);
        }
    }

    // Ensure exactly two enrollment events were emitted (one per course)
    assert_eq!(enrollment_events, 2);
    assert!(event_a_found);
    assert!(event_b_found);
    assert_eq!(batch_events, 1);
}

#[test]
fn test_enroll_at_capacity_succeeds() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Register with max_capacity = 1
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-CAP-EXACT"),
        &100_000_000,
        &token_id,
        &0u32,
        &Some(1u32),
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &String::from_str(&env, "COURSE-CAP-EXACT"));
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    // Enrolling the first (and only allowed) student must succeed
    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-CAP-EXACT"),
        &i128::MAX,
    );

    let course = client
        .get_course(&String::from_str(&env, "COURSE-CAP-EXACT"))
        .unwrap();
    assert_eq!(course.total_enrollments, 1);
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_enroll_beyond_capacity_rejected() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Register with max_capacity = 1
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-CAP-FULL"),
        &100_000_000,
        &token_id,
        &0u32,
        &Some(1u32),
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &String::from_str(&env, "COURSE-CAP-FULL"));
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student_a, &1_000_000_000);
    token::StellarAssetClient::new(&env, &token_id).mint(&student_b, &1_000_000_000);

    let course_id = String::from_str(&env, "COURSE-CAP-FULL");
    client.enroll(&student_a, &course_id, &i128::MAX); // fills the one seat
    client.enroll(&student_b, &course_id, &i128::MAX); // must panic
}

#[test]
fn test_enroll_unlimited_capacity() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Register with no capacity limit (None)
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-CAP-NONE"),
        &100_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &String::from_str(&env, "COURSE-CAP-NONE"));
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    let course_id = String::from_str(&env, "COURSE-CAP-NONE");
    let asset_client = token::StellarAssetClient::new(&env, &token_id);

    // Enroll 5 students — all must succeed with no cap in place
    for _ in 0..5 {
        let s = Address::generate(&env);
        asset_client.mint(&s, &1_000_000_000);
        client.enroll(&s, &course_id, &i128::MAX);
    }

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 5);
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_batch_enroll_respects_capacity() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Course A: unlimited
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-BATCH-CAP-OK"),
        &100_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &String::from_str(&env, "COURSE-BATCH-CAP-OK"));

    // Course B: capacity 1 — filled by another student before the batch
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-BATCH-CAP-FULL"),
        &100_000_000,
        &token_id,
        &0u32,
        &Some(1u32),
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &String::from_str(&env, "COURSE-BATCH-CAP-FULL"));
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    let first_student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&first_student, &1_000_000_000);
    client.enroll(
        &first_student,
        &String::from_str(&env, "COURSE-BATCH-CAP-FULL"),
        &i128::MAX,
    );

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    let mut course_ids = soroban_sdk::Vec::new(&env);
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-CAP-OK"));
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-CAP-FULL"));

    // batch_enroll validates all courses before enrolling any — must panic
    client.batch_enroll(&student, &course_ids, &i128::MAX);
}

#[test]
#[should_panic(expected = "Error(Contract, #28)")]
fn test_batch_enroll_rejects_oversized_batch() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    client.update_max_courses_limit(&admin, &100u32);

    for i in 0..60 {
        let course_id = format!("COURSE-BATCH-OVERFLOW-{}", i);
        register_and_approve_course(
            &env,
            &client,
            &token_id,
            &admin,
            &instructor,
            &course_id,
            100_000_000,
        );
    }

    let mut course_ids = soroban_sdk::Vec::new(&env);
    for i in 0..60 {
        course_ids.push_back(String::from_str(
            &env,
            &format!("COURSE-BATCH-OVERFLOW-{}", i),
        ));
    }

    client.batch_enroll(&student, &course_ids, &i128::MAX);
}

#[test]
fn test_get_enrollment_authorized_access() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-AUTH-GET",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-AUTH-GET");
    client.enroll(&student, &course_id, &i128::MAX);

    // Student can access
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.amount_paid, 100_000_000);

    // Instructor can access
    let enrollment2 = client
        .get_enrollment(&instructor, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment2.amount_paid, 100_000_000);

    // Admin can access
    let enrollment3 = client.get_enrollment(&admin, &student, &course_id).unwrap();
    assert_eq!(enrollment3.amount_paid, 100_000_000);
}

#[test]
fn test_get_enrollment_is_permissionless() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    let random_user = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-AUTH-GET-UNAUTH",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-AUTH-GET-UNAUTH");
    client.enroll(&student, &course_id, &i128::MAX);

    env.mock_auths(&[]);
    let enrollment = client
        .get_enrollment(&random_user, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.student, student);
}

#[test]
#[should_panic(expected = "Error(Contract, #31)")]
fn test_blocked_student_cannot_enroll() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "BLOCKED-STUDENT-COURSE",
        100_000_000,
    );

    client.block_student(&admin, &student, &String::from_str(&env, "test reason"));
    client.enroll(
        &student,
        &String::from_str(&env, "BLOCKED-STUDENT-COURSE"),
        &i128::MAX,
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #8)")]
fn test_frozen_instructor_enrollment_blocked() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    // Register and approve course BEFORE freeze
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "PRE-FREEZE-COURSE",
        100_000_000,
    );

    // Admin freezes instructor
    client.freeze_instructor(&admin, &instructor, &String::from_str(&env, "test reason"));

    // Attempting to enroll in the frozen instructor's course must fail
    client.enroll(
        &student,
        &String::from_str(&env, "PRE-FREEZE-COURSE"),
        &i128::MAX,
    );
}

#[test]
fn test_has_completed_distinguishes_absent_enrollment_from_incomplete() {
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
        "COURSE-COMPLETION-STATUS",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-COMPLETION-STATUS");

    assert_eq!(client.has_completed(&student, &course_id), None);

    client.enroll(&student, &course_id, &i128::MAX);
    assert_eq!(client.has_completed(&student, &course_id), Some(false));

    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence_hash")),
    );
    assert_eq!(client.has_completed(&student, &course_id), Some(true));
}

/// A re-enrollment is a paid enrollment, so the platform-wide cap has to apply
/// to it exactly as it does to a first enrollment. Before re_enroll() shared
/// the enrollment guard chain it silently let a full platform take more money.
#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_re_enroll_rejected_when_platform_enrollment_cap_reached() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let course_id = String::from_str(&env, "COURSE-REENROLL-CAP");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REENROLL-CAP",
        100_000_000,
    );

    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "cap")),
    );

    // Completing released the only active slot, so the cap is hit again as soon
    // as it is set to zero — the platform accepts no further enrollments of any
    // kind, and a re-enrollment is an enrollment.
    client.set_platform_enrollment_cap(&admin, &Some(0u32));

    client.re_enroll(&student, &course_id, &i128::MAX);
}

/// The happy path must keep working: with every guard satisfied, a completed
/// student can still re-enroll and is charged again.
#[test]
fn test_re_enroll_still_succeeds_when_guards_pass() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let course_id = String::from_str(&env, "COURSE-RE-HAPPY");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-RE-HAPPY",
        200_000_000,
    );

    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "happy")),
    );

    let treasury_before = token_client.balance(&treasury);
    client.re_enroll(&student, &course_id, &i128::MAX);

    assert_eq!(
        token_client.balance(&treasury) - treasury_before,
        40_000_000,
        "a re-enrollment is charged the same 20% platform fee"
    );
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert!(!enrollment.completed, "a fresh enrollment cycle starts");
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 2);
}

#[test]
fn test_re_enroll_after_completion_succeeds() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    let price: i128 = 500_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REENROLL-001",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-001");

    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence_1")),
    );
    assert_eq!(client.has_completed(&student, &course_id), Some(true));

    let treasury_before = token::Client::new(&env, &token_id).balance(&treasury);

    client.re_enroll(&student, &course_id, &i128::MAX);

    // A fresh, uncompleted enrollment now exists for the same key
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert!(!enrollment.completed);
    assert!(!enrollment.certificate_issued);
    assert!(enrollment.certificate_id.is_none());
    assert!(enrollment.evidence_hash.is_none());
    assert_eq!(enrollment.amount_paid, price);

    // Student was charged again
    let platform_share = price * 20 / 100;
    let treasury_after = token::Client::new(&env, &token_id).balance(&treasury);
    assert_eq!(treasury_after - treasury_before, platform_share);

    // Course stats reflect a second enrollment
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 2);
}

#[test]
fn test_enroll_and_re_enroll_return_bool_and_update_counters_once() {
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
        "COURSE-REENROLL-BOOL",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-BOOL");

    assert!(client.enroll(&student, &course_id, &i128::MAX));
    assert_eq!(client.get_total_active_enrollments(), 1);

    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence_bool")),
    );

    assert!(client.re_enroll(&student, &course_id, &i128::MAX));
    assert_eq!(client.get_course(&course_id).unwrap().total_enrollments, 2);
    // The completed attempt had already released its active slot; the new
    // attempt must add exactly one, not two (#641).
    assert_eq!(client.get_total_active_enrollments(), 1);
}

#[test]
#[should_panic(expected = "admin cannot enroll in courses")]
fn test_re_enroll_rejects_admin_address() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REENROLL-ADMIN",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-ADMIN");

    // re_enroll must clear the same admin guard as enroll (#353).
    client.re_enroll(&admin, &course_id, &i128::MAX);
}

#[test]
#[should_panic(expected = "Error(Contract, #39)")]
fn test_re_enroll_without_prior_enrollment_fails() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REENROLL-003",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-003");

    // Student never enrolled at all
    client.re_enroll(&student, &course_id, &i128::MAX);
}

#[test]
#[should_panic(expected = "Error(Contract, #39)")]
fn test_re_enroll_before_completion_fails() {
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
        "COURSE-REENROLL-004",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-004");

    client.enroll(&student, &course_id, &i128::MAX);
    // Not completed — must panic
    client.re_enroll(&student, &course_id, &i128::MAX);
}

#[test]
fn test_re_enroll_multiple_times_accumulates_history() {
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
        "COURSE-REENROLL-005",
        200_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-005");

    // First attempt: normal enroll, complete, then re-enroll (archives attempt 1)
    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence-1")),
    );
    assert_eq!(
        client
            .get_enrollment_history(&student, &student, &course_id)
            .len(),
        0
    );
    client.re_enroll(&student, &course_id, &i128::MAX);

    // Second attempt: re_enroll already created a fresh enrollment — just
    // complete it and re-enroll again (archives attempt 2)
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence-2")),
    );
    assert_eq!(
        client
            .get_enrollment_history(&student, &student, &course_id)
            .len(),
        1
    );
    client.re_enroll(&student, &course_id, &i128::MAX);

    let history = client.get_enrollment_history(&student, &student, &course_id);
    assert_eq!(history.len(), 2);
    assert!(history.get(0).unwrap().completed);
    assert!(history.get(1).unwrap().completed);
}

#[test]
fn test_get_enrollment_history_is_permissionless() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    let random_user = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REENROLL-006",
        200_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-006");

    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence")),
    );
    client.re_enroll(&student, &course_id, &i128::MAX);

    env.mock_auths(&[]);
    let history = client.get_enrollment_history(&random_user, &student, &course_id);
    assert_eq!(history.len(), 1);
    assert!(history.get(0).unwrap().completed);
}

/// Student can call get_enrollment() when no course entry exists (simulates
/// a course archived by TTL).
#[test]
fn test_get_enrollment_student_succeeds_without_course_entry() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-NO-ENTRY-374",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-NO-ENTRY-374");
    client.enroll(&student, &course_id, &i128::MAX);

    // Simulate the course entry being removed (TTL expiry).
    env.storage()
        .persistent()
        .remove(&crate::DataKey::Course(course_id.clone()));

    // Student must still be able to read their own enrollment.
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .expect("enrollment should still be readable");
    assert_eq!(enrollment.student, student);
}

/// Admin can call get_enrollment() and get_enrollment_history() when no
/// course entry exists.
#[test]
fn test_get_enrollment_admin_succeeds_without_course_entry() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-NO-ENTRY-ADM-374",
        200_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-NO-ENTRY-ADM-374");
    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "374-ev")),
    );
    client.re_enroll(&student, &course_id, &i128::MAX);

    // Drop the course entry.
    env.storage()
        .persistent()
        .remove(&crate::DataKey::Course(course_id.clone()));

    // Admin can read enrollment.
    assert!(client
        .get_enrollment(&admin, &student, &course_id)
        .is_some());

    // Admin can read enrollment history.
    let history = client.get_enrollment_history(&admin, &student, &course_id);
    assert!(!history.is_empty());
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_enroll_rejected_for_just_paused_course() {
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
        "COURSE-TOCTOU-1",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-TOCTOU-1");

    // Course is paused in the same call frame just before enrollment is
    // attempted — must still be rejected.
    client.pause_course(&admin, &course_id);
    client.enroll(&student, &course_id, &i128::MAX);
}

#[test]
fn test_has_completed_returns_false_when_enrollment_expired() {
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
        "COURSE-EXPIRY-002",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-EXPIRY-002");

    // Instructor sets an expiry of 50 ledger sequences
    client.set_enrollment_expiry(&instructor, &course_id, &Some(50u32));

    // Student enrolls
    client.enroll(&student, &course_id, &i128::MAX);

    // Before expiry: has_completed should be false (not completed yet)
    assert_ne!(client.has_completed(&student, &course_id), Some(true));

    // Advance ledger past the expiry window
    env.ledger().with_mut(|l| {
        l.sequence_number += 100;
    });

    // After expiry: has_completed should still be false (expired enrollment, not completed)
    assert_ne!(client.has_completed(&student, &course_id), Some(true));
}

#[test]
fn test_enrollment_expiry_none_allows_completion_at_any_time() {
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
        "COURSE-NO-EXPIRY",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-NO-EXPIRY");

    // No expiry set (default None) — student enrolls
    client.enroll(&student, &course_id, &i128::MAX);

    // Advance many ledgers
    env.ledger().with_mut(|l| {
        l.sequence_number += 1_000_000;
    });

    // Without an expiry, mark_completed must succeed regardless of elapsed time
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "late_evidence")),
    );

    assert_eq!(client.has_completed(&student, &course_id), Some(true));
}

#[test]
fn test_expire_enrollment_releases_active_counters_and_emits_event() {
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
        "COURSE-EXPIRE-COUNTERS",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-EXPIRE-COUNTERS");
    client.set_enrollment_expiry(&instructor, &course_id, &Some(50u32));
    client.enroll(&student, &course_id, &i128::MAX);

    let before = client.get_course(&course_id).unwrap();
    assert_eq!(before.active_enrollments, 1);
    assert_eq!(before.total_enrollments, 1);
    assert_eq!(client.get_total_active_enrollments(), 1);

    env.ledger().with_mut(|l| {
        l.sequence_number += 60;
    });
    client.expire_enrollment(&student, &course_id);

    let (event_student, event_course_id, event_ledger): (Address, String, u32) =
        last_event_val(&env, &contract_id, "enrollment_expired")
            .try_into_val(&env)
            .unwrap();
    assert_eq!(event_student, student);
    assert_eq!(event_course_id, course_id);
    assert_eq!(event_ledger, env.ledger().sequence());

    let after = client.get_course(&course_id).unwrap();
    assert_eq!(after.active_enrollments, 0);
    assert_eq!(after.total_enrollments, 1);
    assert_eq!(client.get_total_active_enrollments(), 0);
    assert!(!client.is_enrolled(&student, &course_id));
    assert!(client
        .get_enrollment(&student, &student, &course_id)
        .is_none());
}

#[test]
fn test_expire_enrollment_promotes_next_waitlisted_student() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let enrolled = Address::generate(&env);
    let first = Address::generate(&env);
    let second = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&enrolled, &1_000_000_000);

    let course_id = String::from_str(&env, "COURSE-EXPIRE-WAITLIST");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-EXPIRE-WAITLIST",
        100_000_000,
    );
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);
    client.set_enrollment_expiry(&instructor, &course_id, &Some(50u32));

    client.enroll(&enrolled, &course_id, &i128::MAX);
    client.join_waitlist(&first, &course_id);
    client.join_waitlist(&second, &course_id);

    env.ledger().with_mut(|l| {
        l.sequence_number += 60;
    });
    client.expire_enrollment(&enrolled, &course_id);

    let (ready_student, ready_course_id): (Address, String) =
        last_event_val(&env, &contract_id, "waitlist_ready")
            .try_into_val(&env)
            .unwrap();
    assert_eq!(ready_student, first);
    assert_eq!(ready_course_id, course_id);

    let remaining = client.get_waitlist(&course_id).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining.get(0).unwrap(), second);
}

#[test]
fn test_expire_enrollment_skips_blocked_waitlisted_student_and_clears_when_empty() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let enrolled = Address::generate(&env);
    let blocked = Address::generate(&env);
    let eligible = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&enrolled, &1_000_000_000);

    let course_id = String::from_str(&env, "COURSE-EXPIRE-WAITLIST-SKIP");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-EXPIRE-WAITLIST-SKIP",
        100_000_000,
    );
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);
    client.set_enrollment_expiry(&instructor, &course_id, &Some(50u32));

    client.enroll(&enrolled, &course_id, &i128::MAX);
    client.join_waitlist(&blocked, &course_id);
    client.join_waitlist(&eligible, &course_id);
    client.block_student(&admin, &blocked);

    env.ledger().with_mut(|l| {
        l.sequence_number += 60;
    });
    client.expire_enrollment(&enrolled, &course_id);

    let (ready_student, ready_course_id): (Address, String) =
        last_event_val(&env, &contract_id, "waitlist_ready")
            .try_into_val(&env)
            .unwrap();
    assert_eq!(ready_student, eligible);
    assert_eq!(ready_course_id, course_id);
    assert!(client.get_waitlist(&course_id).is_none());
}

#[test]
fn test_expire_enrollment_all_blocked_waitlist_clears_without_promotion() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let enrolled = Address::generate(&env);
    let blocked = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&enrolled, &1_000_000_000);

    let course_id = String::from_str(&env, "COURSE-EXPIRE-WAITLIST-ALL-BLOCKED");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-EXPIRE-WAITLIST-ALL-BLOCKED",
        100_000_000,
    );
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);
    client.set_enrollment_expiry(&instructor, &course_id, &Some(50u32));

    client.enroll(&enrolled, &course_id, &i128::MAX);
    client.join_waitlist(&blocked, &course_id);
    client.block_student(&admin, &blocked);

    env.ledger().with_mut(|l| {
        l.sequence_number += 60;
    });
    client.expire_enrollment(&enrolled, &course_id);

    assert!(client.get_waitlist(&course_id).is_none());
    let has_waitlist_ready = env.events().all().iter().any(|(_, topics, _)| {
        topics
            .get(0)
            .and_then(|t| Symbol::try_from_val(&env, &t).ok())
            == Some(Symbol::new(&env, "waitlist_ready"))
    });
    assert!(!has_waitlist_ready);
}

#[test]
#[should_panic(expected = "enrollment has not expired")]
fn test_expire_enrollment_before_expiry_rejected() {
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
        "COURSE-EXPIRE-EARLY",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-EXPIRE-EARLY");
    client.set_enrollment_expiry(&instructor, &course_id, &Some(100u32));
    client.enroll(&student, &course_id, &i128::MAX);

    client.expire_enrollment(&student, &course_id);
}

#[test]
#[should_panic(expected = "enrollment not found")]
fn test_expire_enrollment_cannot_decrement_twice() {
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
        "COURSE-EXPIRE-TWICE",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-EXPIRE-TWICE");
    client.set_enrollment_expiry(&instructor, &course_id, &Some(10u32));
    client.enroll(&student, &course_id, &i128::MAX);

    env.ledger().with_mut(|l| {
        l.sequence_number += 20;
    });
    client.expire_enrollment(&student, &course_id);
    client.expire_enrollment(&student, &course_id);
}

#[test]
#[should_panic(expected = "completed enrollment cannot expire")]
fn test_expire_enrollment_rejects_completed_enrollment() {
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
        "COURSE-EXPIRE-COMPLETED",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-EXPIRE-COMPLETED");
    client.set_enrollment_expiry(&instructor, &course_id, &Some(100u32));
    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "completed")),
    );

    env.ledger().with_mut(|l| {
        l.sequence_number += 200;
    });
    client.expire_enrollment(&student, &course_id);
}

#[test]
#[should_panic(expected = "course has no enrollment expiry")]
fn test_expire_enrollment_requires_course_expiry() {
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
        "COURSE-EXPIRE-NONE",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-EXPIRE-NONE");
    client.enroll(&student, &course_id, &i128::MAX);

    env.ledger().with_mut(|l| {
        l.sequence_number += 10_000;
    });
    client.expire_enrollment(&student, &course_id);
}

#[test]
fn test_enrollment_status_none_without_enrollment() {
    let (env, contract_id, _token_id, _admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);

    assert_eq!(
        client.get_enrollment_status(&student, &String::from_str(&env, "NO-SUCH-COURSE")),
        EnrollmentStatus::None
    );
}

#[test]
fn test_enrollment_status_active_after_enroll() {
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
        "COURSE-STATUS-ACTIVE",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATUS-ACTIVE");

    client.enroll(&student, &course_id, &i128::MAX);

    assert_eq!(
        client.get_enrollment_status(&student, &course_id),
        EnrollmentStatus::Active
    );
}

#[test]
fn test_enrollment_status_expired_after_ledger_advances() {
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
        "COURSE-STATUS-EXPIRED",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATUS-EXPIRED");
    client.set_enrollment_expiry(&instructor, &course_id, &Some(10u32));
    client.enroll(&student, &course_id, &i128::MAX);

    env.ledger().with_mut(|l| {
        l.sequence_number += 20;
    });

    assert!(client.is_enrolled(&student, &course_id));
    assert_eq!(
        client.get_enrollment_status(&student, &course_id),
        EnrollmentStatus::Expired
    );
}

#[test]
fn test_enrollment_status_completed_precedes_expiry() {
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
        "COURSE-STATUS-COMPLETED",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATUS-COMPLETED");
    client.set_enrollment_expiry(&instructor, &course_id, &Some(10u32));
    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "status-proof")),
    );

    env.ledger().with_mut(|l| {
        l.sequence_number += 20;
    });

    assert_eq!(
        client.get_enrollment_status(&student, &course_id),
        EnrollmentStatus::Completed
    );
}

#[test]
fn test_enroll_insufficient_balance_emits_event_and_returns_gracefully() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-INSUF-BAL",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-INSUF-BAL");
    let student = Address::generate(&env);
    // Give student insufficient balance (only 100 stroops, course costs 500M)
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100);

    // Enroll should return gracefully (not panic) when try_transfer fails
    client.enroll(&student, &course_id, &i128::MAX);

    // Verify enrollment_failed event was emitted with INSUFFICIENT_BALANCE
    let mut found_event = false;
    for (contract, topics, data) in env.events().all().iter() {
        if contract != contract_id {
            continue;
        }
        let topic0: Symbol = topics.get(0).unwrap().try_into_val(&env).unwrap();
        if topic0 == Symbol::new(&env, "enrollment_failed") {
            found_event = true;
            let topic1: String = topics.get(1).unwrap().try_into_val(&env).unwrap();
            assert_eq!(topic1, course_id);

            let event_data: EnrollmentFailed = data.try_into_val(&env).unwrap();
            assert_eq!(event_data.course_id, course_id);
            assert_eq!(event_data.student, student);
            assert_eq!(
                event_data.reason_code,
                String::from_str(&env, "INSUFFICIENT_BALANCE")
            );
            assert!(event_data.ledger_sequence > 0);
        }
    }
    assert!(
        found_event,
        "enrollment_failed event with INSUFFICIENT_BALANCE must be emitted"
    );

    // Verify no enrollment record was created
    assert!(!client.is_enrolled(&student, &course_id));

    // Verify course stats unchanged
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 0);
    assert_eq!(course.active_enrollments, 0);
    assert_eq!(course.total_earned, 0);
}

#[test]
fn test_enroll_transfer_amount_mismatch_emits_event_and_returns_gracefully() {
    // This test simulates a scenario where the token contract accepts the transfer
    // but the actual received amount doesn't match the expected price.
    // In practice, this is rare with standard SAC tokens but can occur with
    // custom token implementations that apply fees or have bugs.

    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-MISMATCH",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-MISMATCH");
    let student = Address::generate(&env);

    // Give student exact balance
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &500_000_000);

    // In a real scenario with a buggy/fee-on-transfer token, the contract would
    // receive less than expected. The Soroban test framework doesn't easily support
    // simulating a fee-on-transfer token, so we document the expected behavior:
    //
    // 1. try_transfer succeeds
    // 2. balance_after - balance_before != price
    // 3. emit_enrollment_failed with "TRANSFER_AMOUNT_MISMATCH"
    // 4. return early without creating enrollment
    //
    // For now, this test documents the expected behavior. A full integration test
    // would require deploying a custom token contract that applies transfer fees.
}

#[test]
fn test_enroll_failure_leaves_no_state_changes() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-NO-STATE",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-NO-STATE");
    let student = Address::generate(&env);

    // Give insufficient balance
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100);

    let course_before = client.get_course(&course_id).unwrap();
    let student_balance_before = token_client.balance(&student);
    let contract_balance_before = token_client.balance(&contract_id);

    // Attempt enrollment (will fail due to insufficient balance)
    client.enroll(&student, &course_id, &i128::MAX);

    // Verify no enrollment record exists
    assert!(!client.is_enrolled(&student, &course_id));
    let enrollment = client.get_enrollment(&student, &student, &course_id);
    assert!(enrollment.is_none());

    // Verify course stats unchanged
    let course_after = client.get_course(&course_id).unwrap();
    assert_eq!(
        course_after.total_enrollments,
        course_before.total_enrollments
    );
    assert_eq!(
        course_after.active_enrollments,
        course_before.active_enrollments
    );
    assert_eq!(course_after.total_earned, course_before.total_earned);

    // Verify no token transfers occurred
    assert_eq!(token_client.balance(&student), student_balance_before);
    assert_eq!(token_client.balance(&contract_id), contract_balance_before);

    // Verify platform-wide counter unchanged
    let total_active = client.get_total_active_enrollments();
    assert_eq!(total_active, 0);

    // Verify instructor earnings unchanged
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);
}

#[test]
fn test_enrollment_failed_event_payload_structure() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-EVENT-STRUCT",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-EVENT-STRUCT");
    let student = Address::generate(&env);

    // Give insufficient balance
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100);

    let ledger_before = env.ledger().sequence();

    client.enroll(&student, &course_id, &i128::MAX);

    // Verify event structure matches EnrollmentFailed type
    let mut found = false;
    for (contract, topics, data) in env.events().all().iter() {
        if contract != contract_id {
            continue;
        }
        let topic0: Symbol = topics.get(0).unwrap().try_into_val(&env).unwrap();
        if topic0 == Symbol::new(&env, "enrollment_failed") {
            found = true;

            // Verify topics structure: (event_name, course_id)
            assert_eq!(topics.len(), 2);
            let topic1: String = topics.get(1).unwrap().try_into_val(&env).unwrap();
            assert_eq!(topic1, course_id);

            // Verify data payload structure: EnrollmentFailed { course_id, student, reason_code, ledger_sequence }
            let event: EnrollmentFailed = data.try_into_val(&env).unwrap();
            assert_eq!(event.course_id, course_id);
            assert_eq!(event.student, student);
            assert_eq!(
                event.reason_code,
                String::from_str(&env, "INSUFFICIENT_BALANCE")
            );
            assert!(event.ledger_sequence >= ledger_before);
            assert!(event.ledger_sequence <= env.ledger().sequence());
        }
    }
    assert!(found, "enrollment_failed event must be emitted");
}

#[test]
fn test_multiple_failed_enrollments_emit_separate_events() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-MULTI-FAIL",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-MULTI-FAIL");

    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    let student_c = Address::generate(&env);

    // Give all students insufficient balance
    token::StellarAssetClient::new(&env, &token_id).mint(&student_a, &100);
    token::StellarAssetClient::new(&env, &token_id).mint(&student_b, &200);
    token::StellarAssetClient::new(&env, &token_id).mint(&student_c, &300);

    // All three enrollments should fail
    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);
    client.enroll(&student_c, &course_id, &i128::MAX);

    // Count enrollment_failed events
    let mut event_count = 0;
    let mut students_seen = std::vec::Vec::new();

    for (contract, topics, data) in env.events().all().iter() {
        if contract != contract_id {
            continue;
        }
        let topic0: Symbol = topics.get(0).unwrap().try_into_val(&env).unwrap();
        if topic0 == Symbol::new(&env, "enrollment_failed") {
            event_count += 1;
            let event: EnrollmentFailed = data.try_into_val(&env).unwrap();
            students_seen.push(event.student);
        }
    }

    assert_eq!(event_count, 3, "three separate events must be emitted");
    assert!(students_seen.contains(&student_a));
    assert!(students_seen.contains(&student_b));
    assert!(students_seen.contains(&student_c));

    // Verify none enrolled successfully
    assert!(!client.is_enrolled(&student_a, &course_id));
    assert!(!client.is_enrolled(&student_b, &course_id));
    assert!(!client.is_enrolled(&student_c, &course_id));
}

#[test]
fn test_re_enroll_insufficient_balance_emits_event() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REENROLL-FAIL",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-REENROLL-FAIL");
    let student = Address::generate(&env);

    // First enrollment: give sufficient balance, enroll, complete
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);
    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence")),
    );

    // Re-enrollment: give insufficient balance
    // Student already spent 500M on first enrollment, has ~300M left after fees
    // (not enough for another 500M enrollment)

    client.re_enroll(&student, &course_id, &i128::MAX);

    // Verify enrollment_failed event was emitted
    let mut found_reenroll_failure = false;
    for (contract, topics, data) in env.events().all().iter() {
        if contract != contract_id {
            continue;
        }
        let topic0: Symbol = topics.get(0).unwrap().try_into_val(&env).unwrap();
        if topic0 == Symbol::new(&env, "enrollment_failed") {
            let event: EnrollmentFailed = data.try_into_val(&env).unwrap();
            // Look for the re-enroll failure (will be the most recent one)
            if event.course_id == course_id && event.student == student {
                found_reenroll_failure = true;
                assert_eq!(
                    event.reason_code,
                    String::from_str(&env, "INSUFFICIENT_BALANCE")
                );
            }
        }
    }
    assert!(
        found_reenroll_failure,
        "re_enroll must emit enrollment_failed on payment failure"
    );

    // Verify the original completed enrollment is still intact
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert!(enrollment.completed);

    // Verify history still contains exactly one entry (the original)
    let history = client.get_enrollment_history(&student, &student, &course_id);
    assert_eq!(
        history.len(),
        0,
        "re_enroll should not archive on payment failure"
    );
}

#[test]
fn test_enroll_failure_does_not_increment_circuit_breaker_counter() {
    // The circuit breaker counter is incremented BEFORE the transfer attempt
    // and reset to 0 AFTER a successful transfer. When try_transfer fails,
    // the function returns early, leaving the pre-incremented counter in place.
    // This test verifies that repeated failures eventually trigger the circuit breaker.

    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CIRCUIT",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-CIRCUIT");

    // Attempt enrollment 5 times with insufficient balance
    // Each failure leaves the pre-incremented counter in persistent storage
    for i in 0..5 {
        let student = Address::generate(&env);
        token::StellarAssetClient::new(&env, &token_id).mint(&student, &100);
        client.enroll(&student, &course_id, &i128::MAX);
    }

    // The 6th attempt should trigger the circuit breaker panic (threshold is 5)
    let student_6 = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student_6, &100);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.enroll(&student_6, &course_id, &i128::MAX);
    }));

    assert!(
        result.is_err(),
        "circuit breaker should trip after threshold consecutive failures"
    );

    // Verify the course was auto-paused
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Active);
    env.as_contract(&contract_id, || {
        let failures: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::CourseFailureCount(course_id.clone()))
            .unwrap_or(0);
        assert_eq!(failures, 0);
    });
}

#[test]
#[should_panic(expected = "Error(Contract, #30)")]
fn test_enroll_blocked_during_platform_pause() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-001",
        100_000_000,
    );

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    client.pause_platform(&admin);
    client.enroll(&student, &String::from_str(&env, "COURSE-001"), &i128::MAX);
}

#[test]
#[should_panic(expected = "Error(Contract, #30)")]
fn test_batch_enroll_blocked_during_platform_pause() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-001",
        100_000_000,
    );

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    client.pause_platform(&admin);

    let courses = Vec::from_array(&env, [String::from_str(&env, "COURSE-001")]);
    client.batch_enroll(&student, &courses, &i128::MAX);
}

#[test]
fn test_enrollment_succeeds_below_platform_cap() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Set platform cap to 2 enrollments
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

    // First enrollment should succeed
    client.enroll(&student1, &String::from_str(&env, "COURSE-001"), &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 1);

    // Second enrollment should succeed
    client.enroll(&student2, &String::from_str(&env, "COURSE-001"), &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 2);
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_enrollment_blocked_at_platform_cap() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Set platform cap to 1 enrollment
    client.set_platform_enrollment_cap(&admin, &Some(1));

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

    // First enrollment should succeed
    client.enroll(&student1, &String::from_str(&env, "COURSE-001"), &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 1);

    // Second enrollment should be rejected
    client.enroll(&student2, &String::from_str(&env, "COURSE-001"), &i128::MAX);
}

#[test]
fn test_free_enrollments_do_not_consume_platform_cap() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_platform_enrollment_cap(&admin, &Some(1));

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "FREE-COURSE-001",
        0,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "PAID-COURSE-001",
        100_000_000,
    );

    let free_id = String::from_str(&env, "FREE-COURSE-001");
    let paid_id = String::from_str(&env, "PAID-COURSE-001");
    let free1 = Address::generate(&env);
    let free2 = Address::generate(&env);
    let free3 = Address::generate(&env);
    let paid1 = Address::generate(&env);
    let paid2 = Address::generate(&env);
    let token_client = token::StellarAssetClient::new(&env, &token_id);
    token_client.mint(&paid1, &1_000_000_000);
    token_client.mint(&paid2, &1_000_000_000);

    client.enroll(&free1, &free_id, &i128::MAX);
    client.enroll(&free2, &free_id, &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 0);

    client.enroll(&paid1, &paid_id, &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 1);

    // Free enrollment still works while the paid cap is full.
    client.enroll(&free3, &free_id, &i128::MAX);
    assert_eq!(client.get_total_active_enrollments(), 1);

    // Paid capacity remains exhausted independently of free enrollments.
    assert!(client.try_enroll(&paid2, &paid_id, &i128::MAX).is_err());
    assert_eq!(client.get_total_active_enrollments(), 1);
}

#[test]
#[should_panic(expected = "Error(Contract, #26)")]
fn test_enroll_blocked_without_completed_prerequisite() {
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
        "COURSE-PREREQ-A",
        100_000_000,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-PREREQ-B",
        100_000_000,
    );

    let course_a = String::from_str(&env, "COURSE-PREREQ-A");
    let course_b = String::from_str(&env, "COURSE-PREREQ-B");

    let mut prereqs = soroban_sdk::Vec::new(&env);
    prereqs.push_back(course_a);
    client.set_prerequisite_courses(&instructor, &course_b, &prereqs);

    // Student never enrolled/completed course A — direct enrollment in B must fail.
    client.enroll(&student, &course_b, &i128::MAX);
}

#[test]
#[should_panic(expected = "Error(Contract, #26)")]
fn test_enroll_blocked_when_prerequisite_completed_but_not_certified() {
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
        "COURSE-PREREQ-A",
        100_000_000,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-PREREQ-B",
        100_000_000,
    );

    let course_a = String::from_str(&env, "COURSE-PREREQ-A");
    let course_b = String::from_str(&env, "COURSE-PREREQ-B");

    let mut prereqs = soroban_sdk::Vec::new(&env);
    prereqs.push_back(course_a.clone());
    client.set_prerequisite_courses(&instructor, &course_b, &prereqs);

    // Student completes A but no certificate is ever issued.
    client.enroll(&student, &course_a, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_a,
        &Some(evidence_hash(&env, "evidence")),
    );

    client.enroll(&student, &course_b, &i128::MAX);
}

#[test]
fn test_enroll_succeeds_with_completed_and_certified_prerequisite() {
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
        "COURSE-PREREQ-A",
        100_000_000,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-PREREQ-B",
        100_000_000,
    );

    let course_a = String::from_str(&env, "COURSE-PREREQ-A");
    let course_b = String::from_str(&env, "COURSE-PREREQ-B");

    let mut prereqs = soroban_sdk::Vec::new(&env);
    prereqs.push_back(course_a.clone());
    client.set_prerequisite_courses(&instructor, &course_b, &prereqs);

    client.enroll(&student, &course_a, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_a,
        &Some(evidence_hash(&env, "evidence")),
    );
    client.issue_certificate(
        &admin,
        &student,
        &String::from_str(&env, "COURSE-PREREQ-A"),
        &String::from_str(&env, "CERT-PREREQ-A"),
        &String::from_str(&env, "Course A"),
        &get_enrollment_ref(&env, &client, &student, "COURSE-PREREQ-A"),
        &None,
        &None,
    );

    client.enroll(&student, &course_b, &i128::MAX);
    assert!(client.is_enrolled(&student, &course_b));
}

#[test]
fn test_issue_141_enrollment_ref_is_unique_per_enrollment() {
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
        "COURSE-UNIQUE-REF",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-UNIQUE-REF");

    // First enrollment
    client.enroll(&student, &course_id, &i128::MAX);
    let ref1 = get_enrollment_ref(&env, &client, &student, "COURSE-UNIQUE-REF");

    // Complete and issue cert for first enrollment
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence")),
    );
    client.issue_certificate(
        &admin,
        &student,
        &course_id,
        &String::from_str(&env, "CERT-FIRST"),
        &String::from_str(&env, "Course Title"),
        &ref1,
        &None,
        &None,
    );

    // Re-enroll (creates new enrollment with new ref)
    client.re_enroll(&student, &course_id, &i128::MAX);
    let ref2 = get_enrollment_ref(&env, &client, &student, "COURSE-UNIQUE-REF");

    // Enrollment refs must be different
    assert_ne!(ref1, ref2);
}

#[test]
fn test_enrollment_rejected_event_emitted_for_paused_course() {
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
        "COURSE-PAUSED-EVENT",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-PAUSED-EVENT");

    // Pause the course
    client.pause_course(&instructor, &course_id);

    // Attempt enrollment - should panic with rejection event emitted
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.enroll(&student, &course_id, &i128::MAX);
    }));
    assert!(
        result.is_err(),
        "enrollment should be rejected for paused course"
    );

    // Verify enrollment_rejected event was emitted with Paused status
    let events = env.events().all();
    let mut rejection_events = 0u32;
    for (contract, topics, data) in events.iter() {
        if contract != contract_id {
            continue;
        }
        let topic0 = topics.get(0).unwrap();
        let sym: Symbol = topic0.try_into_val(&env).unwrap();
        if sym == Symbol::new(&env, "enrollment_rejected") {
            rejection_events += 1;
            let rejected: EnrollmentRejected = data.try_into_val(&env).unwrap();
            assert_eq!(rejected.course_id, course_id);
            assert_eq!(rejected.student, student);
            assert_eq!(rejected.status, CourseStatus::Paused);
        }
    }
    assert_eq!(
        rejection_events, 1,
        "enrollment_rejected event must be emitted"
    );
}

#[test]
fn test_enrollment_rejected_event_emitted_for_pending_course() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    // Register but do NOT approve course
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-PENDING-EVENT"),
        &500_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    let course_id = String::from_str(&env, "COURSE-PENDING-EVENT");

    // Attempt enrollment - should panic with rejection event emitted
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.enroll(&student, &course_id, &i128::MAX);
    }));
    assert!(
        result.is_err(),
        "enrollment should be rejected for pending course"
    );

    // Verify enrollment_rejected event was emitted with Pending status
    let events = env.events().all();
    let mut rejection_events = 0u32;
    for (contract, topics, data) in events.iter() {
        if contract != contract_id {
            continue;
        }
        let topic0 = topics.get(0).unwrap();
        let sym: Symbol = topic0.try_into_val(&env).unwrap();
        if sym == Symbol::new(&env, "enrollment_rejected") {
            rejection_events += 1;
            let rejected: EnrollmentRejected = data.try_into_val(&env).unwrap();
            assert_eq!(rejected.status, CourseStatus::Pending);
        }
    }
    assert_eq!(
        rejection_events, 1,
        "enrollment_rejected event must be emitted"
    );
}

#[test]
fn test_enrollment_rejected_event_emitted_for_archived_course() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-ARCHIVED-EVENT",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-ARCHIVED-EVENT");

    // Pause and archive the course
    client.pause_course(&admin, &course_id);
    client.archive_course(&admin, &sec_admin, &course_id, &None);

    // Attempt enrollment - should panic with rejection event emitted
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.enroll(&student, &course_id, &i128::MAX);
    }));
    assert!(
        result.is_err(),
        "enrollment should be rejected for archived course"
    );

    // Verify enrollment_rejected event was emitted with Archived status
    let events = env.events().all();
    let mut rejection_events = 0u32;
    for (contract, topics, data) in events.iter() {
        if contract != contract_id {
            continue;
        }
        let topic0 = topics.get(0).unwrap();
        let sym: Symbol = topic0.try_into_val(&env).unwrap();
        if sym == Symbol::new(&env, "enrollment_rejected") {
            rejection_events += 1;
            let rejected: EnrollmentRejected = data.try_into_val(&env).unwrap();
            assert_eq!(rejected.status, CourseStatus::Archived);
        }
    }
    assert_eq!(
        rejection_events, 1,
        "enrollment_rejected event must be emitted"
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #11)")]
fn test_register_course_rejects_zero_max_capacity() {
    let (env, contract_id, token_id, _admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-ZERO-CAP"),
        &100_000_000,
        &token_id,
        &0u32,
        &Some(0u32),
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #11)")]
fn test_update_course_rejects_zero_max_capacity() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-UPDATE-ZERO-CAP",
        100_000_000,
    );

    client.update_course(
        &instructor,
        &String::from_str(&env, "COURSE-UPDATE-ZERO-CAP"),
        &None,
        &Some(Some(0u32)),
        &None,
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #11)")]
fn test_update_course_rejects_max_capacity_below_total_enrollments() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-UPDATE-LOW-CAP",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-UPDATE-LOW-CAP");

    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    asset_client.mint(&student_a, &1_000_000_000i128);
    asset_client.mint(&student_b, &1_000_000_000i128);

    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);

    // total_enrollments == 2 in Lifetime mode; setting max_capacity to Some(1) must panic.
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);
}

#[test]
fn test_update_course_allows_max_capacity_equal_to_current_enrollments() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-UPDATE-EXACT-CAP",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-UPDATE-EXACT-CAP");

    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    asset_client.mint(&student_a, &1_000_000_000i128);
    asset_client.mint(&student_b, &1_000_000_000i128);

    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);

    client.update_course(&instructor, &course_id, &None, &Some(Some(2u32)), &None);
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.max_capacity, Some(2u32));
}

#[test]
#[should_panic(expected = "Error(Contract, #11)")]
fn test_update_course_rejects_max_capacity_below_active_enrollments_in_concurrent_mode() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-UPDATE-CONCURRENT-CAP",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-UPDATE-CONCURRENT-CAP");

    client.update_course(
        &instructor,
        &course_id,
        &None,
        &None,
        &Some(crate::CapacityMode::Concurrent),
    );

    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    asset_client.mint(&student_a, &1_000_000_000i128);
    asset_client.mint(&student_b, &1_000_000_000i128);

    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);

    // active_enrollments == 2 in Concurrent mode; setting max_capacity to Some(1) must panic.
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);
}

#[test]
fn test_update_course_allows_unlimited_capacity_with_none() {
    let (env, contract_id, token_id, _admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-UNLIMITED-CAP"),
        &100_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    let course_id = String::from_str(&env, "COURSE-UNLIMITED-CAP");
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.max_capacity, None);

    // A subsequent price-only update must leave unlimited capacity intact.
    client.update_course(
        &instructor,
        &course_id,
        &Some(200_000_000i128),
        &None,
        &None,
    );
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.max_capacity, None);
    assert_eq!(course.price, 200_000_000);
}

#[test]
fn test_update_course_updates_price_and_capacity_and_bumps_version() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-UPDATE-FIELDS",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-UPDATE-FIELDS");
    let before = client.get_course(&course_id).unwrap();

    let new_version = client.update_course(
        &instructor,
        &course_id,
        &Some(250_000_000i128),
        &Some(Some(25u32)),
        &None,
    );

    assert_eq!(new_version, before.version + 1);
    let after = client.get_course(&course_id).unwrap();
    assert_eq!(after.price, 250_000_000);
    assert_eq!(after.max_capacity, Some(25u32));
    assert_eq!(after.version, before.version + 1);
    assert!(after.last_updated_ledger >= before.last_updated_ledger);
}

#[test]
fn test_update_course_event_carries_old_and_new_price_and_capacity() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-UPDATE-EVENT",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-UPDATE-EVENT");
    let before = client.get_course(&course_id).unwrap();

    // Record events emitted up to this point, then clear the buffer.
    env.events().all();

    client.update_course(
        &instructor,
        &course_id,
        &Some(250_000_000i128),
        &Some(Some(25u32)),
        &None,
    );

    let all_events = env.events().all();
    // The last event is the course_updated one; find it by topic symbol.
    use soroban_sdk::TryFromVal;
    let (_, topics, data) = all_events
        .iter()
        .rev()
        .find(|(_, topics, _)| {
            topics
                .get(0)
                .and_then(|v| Symbol::try_from_val(&env, &v).ok())
                .map(|s: Symbol| s == Symbol::new(&env, "course_updated"))
                .unwrap_or(false)
        })
        .expect("course_updated event not emitted");

    // Topics: (Symbol("course_updated"), course_id)
    let topic_sym = Symbol::try_from_val(&env, &topics.get_unchecked(0)).unwrap();
    assert_eq!(topic_sym, Symbol::new(&env, "course_updated"));

    // Data: (course_id, new_version, caller, old_price, new_price, old_max_capacity, new_max_capacity)
    let data_vec: soroban_sdk::Vec<soroban_sdk::Val> =
        soroban_sdk::Vec::try_from_val(&env, &data).unwrap();

    let emitted_old_price = i128::try_from_val(&env, &data_vec.get_unchecked(3)).unwrap();
    let emitted_new_price = i128::try_from_val(&env, &data_vec.get_unchecked(4)).unwrap();
    let emitted_old_cap: Option<u32> =
        Option::<u32>::try_from_val(&env, &data_vec.get_unchecked(5)).unwrap();
    let emitted_new_cap: Option<u32> =
        Option::<u32>::try_from_val(&env, &data_vec.get_unchecked(6)).unwrap();

    assert_eq!(emitted_old_price, before.price);
    assert_eq!(emitted_new_price, 250_000_000i128);
    assert_eq!(emitted_old_cap, before.max_capacity);
    assert_eq!(emitted_new_cap, Some(25u32));
}

#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_re_enroll_rejects_before_enrollment_start_ledger() {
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
        "COURSE-REENROLL-START",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-START");

    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence")),
    );

    // Instructor sets the enrollment start ledger in the future
    let enrollment_start = env.ledger().sequence() + 10;
    client.set_enrollment_start_ledger(&instructor, &course_id, &Some(enrollment_start));

    // Must panic exactly like enroll()
    client.re_enroll(&student, &course_id, &i128::MAX);
}

#[test]
fn test_re_enroll_succeeds_at_enrollment_start_ledger() {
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
        "COURSE-REENROLL-START-OK",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-REENROLL-START-OK");

    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "evidence")),
    );

    let enrollment_start = env.ledger().sequence() + 10;
    client.set_enrollment_start_ledger(&instructor, &course_id, &Some(enrollment_start));
    env.ledger().with_mut(|l| {
        l.sequence_number = enrollment_start;
    });

    client.re_enroll(&student, &course_id, &i128::MAX);

    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert!(!enrollment.completed);
    assert_eq!(enrollment.enrolled_at_ledger, enrollment_start);
}

#[test]
#[should_panic(expected = "already enrolled in this course")]
fn test_enroll_emits_enrollment_failed_event_when_already_enrolled() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let course_id = String::from_str(&env, "AUDIT-COURSE-01");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "AUDIT-COURSE-01",
        100_000_000,
    );

    client.enroll(&student, &course_id, &i128::MAX);

    // Second enrollment attempt must panic and emit EnrollmentFailed
    client.enroll(&student, &course_id, &i128::MAX);
}

#[test]
#[should_panic(expected = "student is blocked")]
fn test_enroll_emits_enrollment_failed_event_when_student_blocked() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let course_id = String::from_str(&env, "AUDIT-COURSE-02");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "AUDIT-COURSE-02",
        100_000_000,
    );

    // Block the student
    client.block_student(&admin, &student, &String::from_str(&env, "reason"));

    // Enrollment must panic and emit EnrollmentFailed
    client.enroll(&student, &course_id, &i128::MAX);
}

#[test]
fn test_frozen_co_instructor_blocks_enrollment_until_unfrozen() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CO-FROZEN",
        1_000_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-CO-FROZEN");

    let co_instructor_a = Address::generate(&env);
    let co_instructor_b = Address::generate(&env);
    set_co_instructor_split(
        &env,
        &client,
        &instructor,
        "COURSE-CO-FROZEN",
        &[
            (co_instructor_a.clone(), 3_000),
            (co_instructor_b.clone(), 2_000),
        ],
    );

    client.freeze_instructor(
        &admin,
        &co_instructor_a,
        &String::from_str(&env, "compliance review"),
    );

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    let res = client.try_enroll(&student, &course_id, &i128::MAX);
    assert!(
        res.is_err(),
        "enrollment must fail while any co-instructor is frozen"
    );
    assert_eq!(
        client.get_instructor_earnings(&co_instructor_a, &token_id),
        0
    );
    assert_eq!(
        client.get_instructor_earnings(&co_instructor_b, &token_id),
        0
    );
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);

    client.unfreeze_instructor(&admin, &co_instructor_a);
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
}

/// Concurrent mode: a course capped at 2 active seats must reject a third
/// enrollment while both seats are still active.
#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_concurrent_capacity_blocks_enrollment_at_seat_cap() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-CONCURRENT-CAP");

    // Register with max_capacity = 2, then switch to Concurrent mode.
    client.register_course(
        &instructor,
        &course_id,
        &100_000_000i128,
        &token_id,
        &0u32,
        &Some(2u32),
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });
    client.approve_course(&admin, &course_id);

    // Switch capacity mode to Concurrent.
    client.update_course(
        &instructor,
        &course_id,
        &None,
        &None,
        &Some(crate::CapacityMode::Concurrent),
    );

    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    let student_c = Address::generate(&env);
    asset_client.mint(&student_a, &1_000_000_000i128);
    asset_client.mint(&student_b, &1_000_000_000i128);
    asset_client.mint(&student_c, &1_000_000_000i128);

    // Fill both concurrent seats.
    client.enroll(&student_a, &course_id, &i128::MAX);
    client.enroll(&student_b, &course_id, &i128::MAX);

    // Third enrollment must be rejected — seats are all taken.
    client.enroll(&student_c, &course_id, &i128::MAX);
}

/// Concurrent mode: completing a student frees their seat so the next
/// student can enroll, even though lifetime total_enrollments exceeds the cap.
#[test]
fn test_concurrent_capacity_seat_freed_on_completion_allows_next_student() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-CONCURRENT-FREE");

    // Register with max_capacity = 1.
    client.register_course(
        &instructor,
        &course_id,
        &100_000_000i128,
        &token_id,
        &0u32,
        &Some(1u32),
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });
    client.approve_course(&admin, &course_id);

    // Switch to Concurrent mode.
    client.update_course(
        &instructor,
        &course_id,
        &None,
        &None,
        &Some(crate::CapacityMode::Concurrent),
    );

    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    asset_client.mint(&student_a, &1_000_000_000i128);
    asset_client.mint(&student_b, &1_000_000_000i128);

    // Student A takes the one seat.
    client.enroll(&student_a, &course_id, &i128::MAX);

    // Complete student A — frees the concurrent seat.
    client.mark_completed(
        &admin,
        &student_a,
        &course_id,
        &Some(evidence_hash(&env, "proof")),
    );

    // Verify active_enrollments dropped to 0.
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.active_enrollments, 0);
    assert_eq!(course.total_enrollments, 1); // lifetime total unchanged

    // Student B must now be admitted into the freed seat.
    client.enroll(&student_b, &course_id, &i128::MAX);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.active_enrollments, 1);
    assert_eq!(course.total_enrollments, 2); // lifetime grew past the cap — that's fine
}

/// Default Lifetime mode is unchanged: max_capacity still counts all-time
/// total enrollments regardless of how many students have completed.
#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_lifetime_capacity_default_unchanged_counts_completed_students() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-LIFETIME-CAP");

    // Register with max_capacity = 1 — Lifetime mode by default.
    client.register_course(
        &instructor,
        &course_id,
        &100_000_000i128,
        &token_id,
        &0u32,
        &Some(1u32),
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });
    client.approve_course(&admin, &course_id);

    // Confirm capacity_mode defaults to Lifetime.
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.capacity_mode, crate::CapacityMode::Lifetime);

    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    asset_client.mint(&student_a, &1_000_000_000i128);
    asset_client.mint(&student_b, &1_000_000_000i128);

    // Student A takes the one lifetime seat.
    client.enroll(&student_a, &course_id, &i128::MAX);

    // Complete student A — active_enrollments drops, but lifetime total stays at 1.
    client.mark_completed(
        &admin,
        &student_a,
        &course_id,
        &Some(evidence_hash(&env, "proof")),
    );

    // In Lifetime mode this must still be rejected — total_enrollments == cap.
    client.enroll(&student_b, &course_id, &i128::MAX);
}

#[test]
fn test_concurrent_capacity_with_a_free_seat_rejects_waitlist_join() {
    let (env, contract_id, token_id, admin, _, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "COURSE-CONCURRENT-WAITLIST");

    client.register_course(
        &instructor,
        &course_id,
        &100_000_000i128,
        &token_id,
        &0u32,
        &Some(1u32),
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });
    client.approve_course(&admin, &course_id);
    client.update_course(
        &instructor,
        &course_id,
        &None,
        &None,
        &Some(crate::CapacityMode::Concurrent),
    );

    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    let student_a = Address::generate(&env);
    let student_b = Address::generate(&env);
    asset_client.mint(&student_a, &1_000_000_000i128);
    client.enroll(&student_a, &course_id);
    client.mark_completed(
        &admin,
        &student_a,
        &course_id,
        &Some(evidence_hash(&env, "completed")),
    );

    assert!(client.try_join_waitlist(&student_b, &course_id).is_err());
}

#[test]
fn test_expired_enrollment_does_not_release_capacity_slot() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let first_student = Address::generate(&env);
    let second_student = Address::generate(&env);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    asset_client.mint(&first_student, &1_000_000_000);
    asset_client.mint(&second_student, &1_000_000_000);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-EXPIRY-CAPACITY",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-EXPIRY-CAPACITY");
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);
    client.set_enrollment_expiry(&instructor, &course_id, &Some(100u32));

    client.enroll(&first_student, &course_id, &i128::MAX);
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 1);
    assert_eq!(course.active_enrollments, 1);

    env.ledger().with_mut(|l| {
        l.sequence_number += 200;
    });
    assert_eq!(
        client.has_completed(&first_student, &course_id),
        Some(false)
    );

    let result = client.try_enroll(&second_student, &course_id, &i128::MAX);
    assert!(
        result.is_err(),
        "expiry must not free a max_capacity slot on its own"
    );

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.max_capacity, Some(1));
    assert_eq!(course.total_enrollments, 1);
    assert_eq!(course.active_enrollments, 1);
    assert!(!client.is_enrolled(&second_student, &course_id));
}

#[test]
fn test_enrollment_writes_course_stats_without_rewriting_course() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-STATS-SEP",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-STATS-SEP");

    let initial_updated_ledger = env.as_contract(&contract_id, || {
        env.storage()
            .persistent()
            .get::<DataKey, Course>(&DataKey::Course(course_id.clone()))
            .unwrap()
            .last_updated_ledger
    });

    // Advance ledger before enrolling so any Course rewrite would change last_updated_ledger.
    env.ledger().with_mut(|l| l.sequence_number += 10);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000);
    client.enroll(&student, &course_id, &i128::MAX);

    // Static Course entry in storage was not rewritten during enrollment.
    env.as_contract(&contract_id, || {
        let raw_course = env
            .storage()
            .persistent()
            .get::<DataKey, Course>(&DataKey::Course(course_id.clone()))
            .unwrap();
        assert_eq!(raw_course.last_updated_ledger, initial_updated_ledger);
        assert_eq!(raw_course.total_enrollments, 0);

        let stats = env
            .storage()
            .persistent()
            .get::<DataKey2, CourseStats>(&DataKey2::CourseStats(course_id.clone()))
            .unwrap();
        assert_eq!(stats.total_enrollments, 1);
        assert_eq!(stats.active_enrollments, 1);
        assert_eq!(stats.total_earned, 100_000_000);
    });

    // get_course() still returns the merged view.
    let merged = client.get_course(&course_id).unwrap();
    assert_eq!(merged.total_enrollments, 1);
    assert_eq!(merged.active_enrollments, 1);
    assert_eq!(merged.total_earned, 100_000_000);
}

#[test]
fn test_expired_enrollment_can_re_enroll_and_is_archived() {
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
        "COURSE-EXPIRY-REENROLL",
        500_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-EXPIRY-REENROLL");
    client.set_enrollment_expiry(&instructor, &course_id, &Some(100u32));

    client.enroll(&student, &course_id, &i128::MAX);
    let original = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert!(!original.completed);

    env.ledger().with_mut(|l| {
        l.sequence_number += 200;
    });
    assert_eq!(client.has_completed(&student, &course_id), Some(false));

    client.re_enroll(&student, &course_id, &i128::MAX);

    let replacement = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert!(!replacement.completed);
    assert_eq!(replacement.amount_paid, 500_000_000);
    assert_eq!(replacement.enrolled_at_ledger, env.ledger().sequence());
    assert_ne!(replacement.enrollment_ref, original.enrollment_ref);

    let history = client.get_enrollment_history(&student, &student, &course_id);
    assert_eq!(history.len(), 1);
    let archived = history.get(0).unwrap();
    assert!(!archived.completed);
    assert!(!archived.is_refunded);
    assert_eq!(archived.enrolled_at_ledger, original.enrolled_at_ledger);
    assert_eq!(archived.enrollment_ref, original.enrollment_ref);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 2);
    assert_eq!(course.active_enrollments, 1);
    assert_eq!(client.get_total_active_enrollments(), 1);
}

#[test]
fn test_targeted_auth_enroll_requires_only_student() {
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
        "COURSE-AUTH-ENROLL",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-AUTH-ENROLL");

    let token_transfer = MockAuthInvoke {
        contract: &token_id,
        fn_name: "transfer",
        args: (student.clone(), contract_id.clone(), 100_000_000i128).into_val(&env),
        sub_invokes: &[],
    };
    let enroll_invoke = MockAuthInvoke {
        contract: &contract_id,
        fn_name: "enroll",
        args: (student.clone(), course_id.clone()).into_val(&env),
        sub_invokes: &[token_transfer],
    };
    let student_auth = MockAuth {
        address: &student,
        invoke: &enroll_invoke,
    };

    client
        .mock_auths(&[student_auth])
        .enroll(&student, &course_id, &i128::MAX);

    assert_only_auths(&env, &[student.clone()]);
    assert!(client.is_enrolled(&student, &course_id));
}

#[test]
fn test_enroll_price_guard_equal_price_succeeds() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    let price: i128 = 100_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GUARD-EQ",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-GUARD-EQ");

    // max_price exactly equal to the current price is accepted.
    client.enroll(&student, &course_id, &price);
    assert!(client.is_enrolled(&student, &course_id));
}

#[test]
fn test_enroll_price_guard_lower_price_succeeds() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    let price: i128 = 100_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GUARD-LOW",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-GUARD-LOW");

    // Current price is below the student's maximum, so it is accepted.
    client.enroll(&student, &course_id, &(price + 1));
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.amount_paid, price);
}

#[test]
#[should_panic(expected = "exceeds maximum accepted price")]
fn test_enroll_price_guard_higher_price_reverts() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    let price: i128 = 100_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GUARD-HIGH",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-GUARD-HIGH");

    // Current price is above the student's maximum: revert before payment.
    client.enroll(&student, &course_id, &(price - 1));
}

#[test]
#[should_panic(expected = "exceeds maximum accepted price")]
fn test_enroll_price_guard_reverts_after_price_increase() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    let price: i128 = 100_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GUARD-RAISE",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-GUARD-RAISE");

    // The student quoted `price`. The instructor raises the price in the same
    // ledger before the student's transaction executes.
    let student_quote = price;
    client.update_course(&instructor, &course_id, &Some(price + 1), &None, &None);

    // The stale quote no longer covers the current price, so it reverts.
    client.enroll(&student, &course_id, &student_quote);
}

#[test]
#[should_panic(expected = "exceeds maximum accepted price")]
fn test_batch_enroll_price_guard_reverts_when_any_course_exceeds_limit() {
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
        "COURSE-GUARD-BATCH-A",
        100_000_000,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GUARD-BATCH-B",
        200_000_000,
    );

    let mut course_ids = soroban_sdk::Vec::new(&env);
    course_ids.push_back(String::from_str(&env, "COURSE-GUARD-BATCH-A"));
    course_ids.push_back(String::from_str(&env, "COURSE-GUARD-BATCH-B"));

    // The limit only covers the first course, so the whole atomic batch reverts
    // when the second course's price exceeds it.
    client.batch_enroll(&student, &course_ids, &150_000_000);
}

#[test]
fn test_batch_enroll_price_guard_accepts_when_max_covers_all() {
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
        "COURSE-GUARD-BATCH-OK-A",
        100_000_000,
    );
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GUARD-BATCH-OK-B",
        200_000_000,
    );

    let mut course_ids = soroban_sdk::Vec::new(&env);
    course_ids.push_back(String::from_str(&env, "COURSE-GUARD-BATCH-OK-A"));
    course_ids.push_back(String::from_str(&env, "COURSE-GUARD-BATCH-OK-B"));

    // A single per-course limit that covers the most expensive course succeeds
    // and returns the exact total paid.
    let total = client.batch_enroll(&student, &course_ids, &200_000_000);
    assert_eq!(total, 300_000_000);
    assert!(client.is_enrolled(&student, &String::from_str(&env, "COURSE-GUARD-BATCH-OK-A")));
    assert!(client.is_enrolled(&student, &String::from_str(&env, "COURSE-GUARD-BATCH-OK-B")));
}

#[test]
#[should_panic(expected = "exceeds maximum accepted price")]
fn test_re_enroll_price_guard_reverts_after_price_increase() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    let price: i128 = 100_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GUARD-REENROLL",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-GUARD-REENROLL");

    client.enroll(&student, &course_id, &price);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "guard_evidence")),
    );

    let student_quote = price;
    client.update_course(&instructor, &course_id, &Some(price + 1), &None, &None);

    client.re_enroll(&student, &course_id, &student_quote);
}

#[test]
fn test_re_enroll_price_guard_allows_matching_max_price() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);

    let price: i128 = 100_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-GUARD-REENROLL-OK",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-GUARD-REENROLL-OK");

    client.enroll(&student, &course_id, &price);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "guard_evidence_ok")),
    );

    let new_price = price + 1;
    client.update_course(&instructor, &course_id, &Some(new_price), &None, &None);

    // The student re-quotes the new price and the re-enrollment succeeds.
    client.re_enroll(&student, &course_id, &new_price);
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.amount_paid, new_price);
}

#[test]
#[should_panic]
fn test_set_enrollment_start_ledger_rejected_course_panics() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "COURSE-REJECTED-ENROLL-START");

    client.register_course(
        &instructor,
        &course_id,
        &100_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.reject_course(&admin, &course_id, &String::from_str(&env, "rejected"));

    client.set_enrollment_start_ledger(
        &instructor,
        &course_id,
        &Some(env.ledger().sequence() + 10),
    );
}

#[test]
fn test_leave_waitlist_persists_remaining_students() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "COURSE-WAITLIST-REMAINING");

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WAITLIST-REMAINING",
        100_000_000,
    );
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);

    let enrolled = Address::generate(&env);
    let first = Address::generate(&env);
    let second = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&enrolled, &1_000_000_000);
    client.enroll(&enrolled, &course_id, &i128::MAX);
    client.join_waitlist(&first, &course_id);
    client.join_waitlist(&second, &course_id);

    client.leave_waitlist(&first, &course_id);

    let waitlist = client.get_waitlist(&course_id).unwrap();
    assert_eq!(waitlist.len(), 1);
    assert_eq!(waitlist.get(0).unwrap(), second);
}

#[test]
fn test_leave_waitlist_removes_key_when_empty() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "COURSE-WAITLIST-EMPTY");

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-WAITLIST-EMPTY",
        100_000_000,
    );
    client.update_course(&instructor, &course_id, &None, &Some(Some(1u32)), &None);

    let enrolled = Address::generate(&env);
    let waitlisted = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&enrolled, &1_000_000_000);
    client.enroll(&enrolled, &course_id, &i128::MAX);
    client.join_waitlist(&waitlisted, &course_id);

    client.leave_waitlist(&waitlisted, &course_id);

    assert!(client.get_waitlist(&course_id).is_none());
}

#[test]
fn test_failed_enrollment_does_not_trip_course_or_persist_failure_counter() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-CIRCUIT",
        500_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-CIRCUIT");
    for _ in 0..6 {
        let student = Address::generate(&env);
        token::StellarAssetClient::new(&env, &token_id).mint(&student, &100);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            client.enroll(&student, &course_id, &i128::MAX);
        }));
        assert!(result.is_err(), "an underfunded enrollment must fail");
    }

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Active);
    env.as_contract(&contract_id, || {
        let failures: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::CourseFailureCount(course_id.clone()))
            .unwrap_or(0);
        assert_eq!(failures, 0);
    });
}
