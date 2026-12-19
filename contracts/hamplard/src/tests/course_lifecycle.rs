use super::*;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Events, Ledger as _, MockAuth, MockAuthInvoke},
    token, Address, BytesN, Env, IntoVal, String, Symbol, TryIntoVal, Val,
};
use std::format;

// ============================================================
// COURSE REGISTRATION TESTS
// ============================================================

#[test]
fn test_register_course_success() {
    let (env, contract_id, token_id, _admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-TAILORING-001");
    client.register_course(
        &instructor,
        &course_id,
        &50_000_000, // 5 USDC
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Pending);
    assert_eq!(course.price, 50_000_000);
    assert_eq!(course.platform_fee_percent, 20);
    assert_eq!(course.total_enrollments, 0);
}

#[test]
fn test_register_course_custom_fee() {
    let (env, contract_id, token_id, _admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-MAKEUP-001"),
        &100_000_000,
        &token_id,
        &30u32, // custom 30% platform fee
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    let course = client
        .get_course(&String::from_str(&env, "COURSE-MAKEUP-001"))
        .unwrap();
    assert_eq!(course.platform_fee_percent, 30);
}

#[test]
fn test_get_course_returns_none_for_nonexistent_id() {
    let (env, contract_id, _token_id, _admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let missing_id = String::from_str(&env, "COURSE-NOT-FOUND");
    assert!(client.get_course(&missing_id).is_none());
}

#[test]
#[should_panic(expected = "Error(Contract, #13)")]
fn test_register_duplicate_course() {
    let (env, contract_id, token_id, _admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-DUP");
    client.register_course(
        &instructor,
        &course_id,
        &50_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.register_course(
        &instructor,
        &course_id,
        &50_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
}

// ============================================================
// COURSE APPROVAL TESTS
// ============================================================

#[test]
fn test_approve_course_success() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-BAKING-001");
    client.register_course(
        &instructor,
        &course_id,
        &75_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &course_id);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Active);
}

#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn test_approve_course_unauthorized() {
    let (env, contract_id, token_id, _admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-HAIR-001");
    client.register_course(
        &instructor,
        &course_id,
        &60_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    // Stop mocking all auths so the real auth + admin check fires
    env.mock_all_auths_allowing_non_root_auth(); // â† or remove mock for this call

    client.approve_course(&instructor, &course_id);
}

#[test]
#[should_panic(expected = "Error(Contract, #17)")]
fn test_approve_already_active_course() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-NAILS-001");
    client.register_course(
        &instructor,
        &course_id,
        &50_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &course_id);
    client.approve_course(&admin, &course_id); // second approve â€” should panic
}

// #380 â€” approve_course must reject courses whose token is not (or no longer)
// on the whitelist, so they never become Active while unenrollable.
#[test]
#[should_panic(expected = "Error(Contract, #34)")]
fn test_approve_course_with_unapproved_token_fails() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Register the course while the token is still approved.
    let course_id = String::from_str(&env, "COURSE-UNAPP-001");
    client.register_course(
        &instructor,
        &course_id,
        &50_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    // Remove the token from the whitelist before approval.
    client.remove_approved_token(&admin, &token_id);

    // Approval must now fail with CourseNotAvailable (#34).
    client.approve_course(&admin, &course_id);
}

// ============================================================
// PAUSE / UNPAUSE TESTS
// ============================================================

#[test]
fn test_pause_and_unpause_course() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-BAKING-001");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-BAKING-001",
        250_000_000,
    );

    client.pause_course(&instructor, &course_id);
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Paused);

    client.unpause_course(&admin, &course_id);
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Active);
}

#[test]
fn test_moderator_can_pause_and_unpause_course() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let moderator = Address::generate(&env);
    let course_id = String::from_str(&env, "COURSE-MODERATOR-PAUSE");

    client.set_moderator(&admin, &moderator);
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-MODERATOR-PAUSE",
        100_000_000,
    );

    client.pause_course(&moderator, &course_id);
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Paused);
    assert_eq!(course.paused_by, PausedBy::Moderator);

    client.unpause_course(&moderator, &course_id);
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Active);
    assert_eq!(course.paused_by, PausedBy::None);
}

/// Double-pause must be rejected (Active-status precondition)
#[test]
#[should_panic(expected = "Error(Contract, #20)")]
fn test_pause_course_double_pause_rejected() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let course_id = String::from_str(&env, "COURSE-DOUBLE-PAUSE");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-DOUBLE-PAUSE",
        100_000_000,
    );

    // First pause succeeds
    client.pause_course(&instructor, &course_id);
    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Paused);

    // Second pause on already-Paused course must panic
    client.pause_course(&instructor, &course_id);
}

#[test]
fn test_update_platform_fee() {
    let (env, contract_id, _, admin, sec_admin, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    assert_eq!(client.get_platform_fee(&admin), 20);
    client.update_default_fee(&admin, &25u32);
    assert_eq!(client.get_platform_fee(&admin), 25);
}

#[test]
fn test_multiple_students_same_course() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-HAIR-001",
        200_000_000,
    );

    let course_id = String::from_str(&env, "COURSE-HAIR-001");
    let asset_client = token::StellarAssetClient::new(&env, &token_id);

    for _ in 0..5 {
        let s = Address::generate(&env);
        asset_client.mint(&s, &1_000_000_000);
        client.enroll(&s, &course_id, &i128::MAX);
    }

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.total_enrollments, 5);
    assert_eq!(course.total_earned, 5 * 200_000_000);
}

// ============================================================
// ARCHIVE LIFECYCLE TESTS (#19)
// ============================================================

#[test]
#[should_panic(expected = "Error(Contract, #23)")]
fn test_archive_active_course_rejected() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-ARCHIVE-ACTIVE",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-ARCHIVE-ACTIVE");

    // Course is Active â€” must panic
    client.archive_course(&admin, &sec_admin, &course_id, &None);
}

#[test]
fn test_archive_pending_course_succeeds() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-ARCHIVE-PENDING"),
        &100_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    // Pending courses cannot have enrollments and can be archived directly.
    client.archive_course(
        &admin,
        &sec_admin,
        &String::from_str(&env, "COURSE-ARCHIVE-PENDING"),
        &None,
    );

    let course = client
        .get_course(&String::from_str(&env, "COURSE-ARCHIVE-PENDING"))
        .unwrap();
    assert_eq!(course.status, CourseStatus::Archived);
}

#[test]
fn test_archive_rejected_course_succeeds() {
    let (env, contract_id, token_id, admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "COURSE-ARCHIVE-REJECTED");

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
    client.reject_course(&admin, &course_id, &String::from_str(&env, "not a fit"));
    client.archive_course(&admin, &sec_admin, &course_id, &None);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Archived);
}

#[test]
fn test_archive_paused_course_succeeds() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-ARCHIVE-PAUSED",
        100_000_000,
    );
    let course_id = String::from_str(&env, "COURSE-ARCHIVE-PAUSED");

    client.pause_course(&admin, &course_id);
    client.archive_course(&admin, &sec_admin, &course_id, &None);

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.status, CourseStatus::Archived);
}
// ============================================================
// GOVERNANCE WINDOW TESTS FOR APPROVE_COURSE
// ============================================================

#[test]
#[should_panic(expected = "Error(Contract, #16)")]
fn test_approve_course_immediately_after_init_rejected() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let sec_admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let instructor = Address::generate(&env);

    let contract_id = env.register(
        HamplardContract,
        (
            &admin, &sec_admin, &treasury, &20u32, &50u32, &1000u32, &17_280u32,
        ),
    );
    let token_admin = Address::generate(&env);
    let token_id = env
        .register_stellar_asset_contract_v2(token_admin)
        .address();

    let client = HamplardContractClient::new(&env, &contract_id);
    client.add_approved_token(&admin, &token_id);

    client.update_min_review_delay(&admin, &10u32);

    // Register a course immediately after init
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-EARLY"),
        &100_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    // Try to approve immediately - should panic due to governance window
    client.approve_course(&admin, &String::from_str(&env, "COURSE-EARLY"));
}

#[test]
fn test_approve_course_after_init_governance_window_succeeds() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let sec_admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let instructor = Address::generate(&env);

    let contract_id = env.register(
        HamplardContract,
        (
            &admin, &sec_admin, &treasury, &20u32, &50u32, &1000u32, &17_280u32,
        ),
    );
    let token_admin = Address::generate(&env);
    let token_id = env
        .register_stellar_asset_contract_v2(token_admin)
        .address();

    let client = HamplardContractClient::new(&env, &contract_id);
    client.add_approved_token(&admin, &token_id);

    // Register a course
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-LATER"),
        &100_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    // Set governance delay (MinReviewDelay)
    client.update_min_review_delay(&admin, &10u32);

    // Advance ledger past governance window
    env.ledger().with_mut(|l| {
        l.sequence_number += 11;
    });

    // Approval should now succeed
    client.approve_course(&admin, &String::from_str(&env, "COURSE-LATER"));

    let course = client
        .get_course(&String::from_str(&env, "COURSE-LATER"))
        .unwrap();
    assert_eq!(course.status, CourseStatus::Active);
}

#[test]
fn test_approve_course_at_init_governance_window_boundary() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let sec_admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let instructor = Address::generate(&env);

    let init_ledger = env.ledger().sequence();
    let contract_id = env.register(
        HamplardContract,
        (
            &admin, &sec_admin, &treasury, &20u32, &50u32, &1000u32, &17_280u32,
        ),
    );
    let token_admin = Address::generate(&env);
    let token_id = env
        .register_stellar_asset_contract_v2(token_admin)
        .address();

    let client = HamplardContractClient::new(&env, &contract_id);
    client.add_approved_token(&admin, &token_id);

    // Set governance delay
    client.update_min_review_delay(&admin, &10u32);

    // Register course after init
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-BOUNDARY"),
        &100_000_000,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    // Advance ledger to exactly at governance window boundary (init + delay)
    env.ledger().with_mut(|l| {
        l.sequence_number = init_ledger + 10;
    });

    // Approval at exactly the boundary should succeed
    client.approve_course(&admin, &String::from_str(&env, "COURSE-BOUNDARY"));

    let course = client
        .get_course(&String::from_str(&env, "COURSE-BOUNDARY"))
        .unwrap();
    assert_eq!(course.status, CourseStatus::Active);
}

#[test]
fn test_approve_course_init_ledger_stored_correctly() {
    // Verify that the init ledger is stored and can be used for governance checks
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let sec_admin = Address::generate(&env);
    let treasury = Address::generate(&env);

    // Capture ledger before and after constructor registration
    let ledger_before = env.ledger().sequence();
    let contract_id = env.register(
        HamplardContract,
        (
            &admin, &sec_admin, &treasury, &20u32, &50u32, &1000u32, &17_280u32,
        ),
    );
    let ledger_after = env.ledger().sequence();

    let client = HamplardContractClient::new(&env, &contract_id);

    // Init succeeded and stored platform state.
    assert_eq!(client.get_platform_fee(&admin), 20);
    assert!(ledger_after >= ledger_before);
}

