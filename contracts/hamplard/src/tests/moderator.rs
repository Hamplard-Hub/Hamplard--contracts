#![cfg(test)]

use super::*;
extern crate std;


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
// PLATFORM PAUSE LIFECYCLE TESTS (#127)
// ============================================================

#[test]
fn test_platform_pause_lifecycle_end_to_end() {
    let (env, contract_id, token_id, admin, sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Register and approve a course
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-PAUSE-TEST",
        100_000_000,
    );

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1_000_000_000);

    // Enrollment should succeed when platform is active
    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-PAUSE-TEST"),
        &i128::MAX,
    );
    assert!(client.is_enrolled(&student, &String::from_str(&env, "COURSE-PAUSE-TEST")));

    // Complete and prepare for re-enrollment test
    client.mark_completed(
        &admin,
        &student,
        &String::from_str(&env, "COURSE-PAUSE-TEST"),
        &Some(evidence_hash(&env, "evidence")),
    );

    // Pause the platform
    client.pause_platform(&admin);

    let student2 = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student2, &1_000_000_000);

    // New enrollment should be rejected during pause
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.enroll(
            &student2,
            &String::from_str(&env, "COURSE-PAUSE-TEST"),
            &i128::MAX,
        );
    }));
    assert!(result.is_err());

    // Re-enrollment should also be rejected during pause
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.re_enroll(
            &student,
            &String::from_str(&env, "COURSE-PAUSE-TEST"),
            &i128::MAX,
        );
    }));
    assert!(result.is_err());

    // Batch enrollment should be rejected during pause
    let courses = Vec::from_array(&env, [String::from_str(&env, "COURSE-PAUSE-TEST")]);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.batch_enroll(&student2, &courses, &i128::MAX);
    }));
    assert!(result.is_err());

    // Unpause the platform
    client.unpause_platform(&admin);

    // Enrollment should succeed after unpause
    client.enroll(
        &student2,
        &String::from_str(&env, "COURSE-PAUSE-TEST"),
        &i128::MAX,
    );
    assert!(client.is_enrolled(&student2, &String::from_str(&env, "COURSE-PAUSE-TEST")));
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
