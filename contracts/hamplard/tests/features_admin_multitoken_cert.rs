use hamplard::{AdminActionKind, HamplardContract, HamplardContractClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token, Address, BytesN, Env, String, Vec,
};

fn setup() -> (Env, Address, Address, Address, Address, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let secondary = Address::generate(&env);
    let treasury = Address::generate(&env);
    let id = env.register(
        HamplardContract,
        (
            &admin, &secondary, &treasury, &20u32, &50u32, &1_000u32, &17_280u32,
        ),
    );
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    let client = HamplardContractClient::new(&env, &id);
    client.add_approved_token(&admin, &token);
    let instructor = Address::generate(&env);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token).mint(&student, &1_000_000_000);
    (env, id, admin, secondary, instructor, student, token)
}

fn register_active_course(
    env: &Env,
    client: &HamplardContractClient,
    admin: &Address,
    instructor: &Address,
    token: &Address,
    id: &str,
    price: i128,
) -> String {
    let course = String::from_str(env, id);
    client.register_course(
        instructor,
        &course,
        &price,
        token,
        &0,
        &None,
        &BytesN::from_array(env, &[1; 32]),
        &Vec::new(env),
    );
    env.ledger().with_mut(|l| l.sequence_number += 1);
    client.approve_course(admin, &course);
    course
}

#[test]
fn multi_token_prices_enroll_and_refund_in_paid_token() {
    let (env, id, admin, _secondary, instructor, student, token) = setup();
    let client = HamplardContractClient::new(&env, &id);

    let token2 = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    client.add_approved_token(&admin, &token2);
    let asset2 = token::StellarAssetClient::new(&env, &token2);
    asset2.mint(&student, &1_000_000_000);
    asset2.mint(&admin, &40_000_000);

    let course = register_active_course(
        &env,
        &client,
        &admin,
        &instructor,
        &token,
        "MULTI-TOKEN",
        100_000_000,
    );

    assert!(client.set_course_token_price(&instructor, &course, &token2, &200_000_000));
    assert_eq!(
        client.get_course_token_price(&course, &token),
        Some(100_000_000)
    );
    assert_eq!(
        client.get_course_token_price(&course, &token2),
        Some(200_000_000)
    );
    assert_eq!(client.get_course_token_prices(&course).len(), 2);
    assert!(client
        .try_set_course_token_price(&instructor, &course, &token2, &1)
        .is_err());

    assert!(client.enroll_with_token(&student, &course, &token2, &i128::MAX, &None, &None));
    let enrollment = client.get_enrollment(&student, &student, &course).unwrap();
    assert_eq!(enrollment.payment_token, token2);
    assert_eq!(enrollment.amount_paid, 200_000_000);
    assert_eq!(
        client.get_course_earnings_by_token(&course, &token2),
        200_000_000
    );
    assert_eq!(client.get_course_earnings_by_token(&course, &token), 0);

    let token2_client = token::Client::new(&env, &token2);
    let balance_after_enroll = token2_client.balance(&student);
    assert_eq!(balance_after_enroll, 800_000_000);

    client.fund_refund_reserve(&admin, &token2, &40_000_000);
    client.request_refund(&student, &course);
    client.process_refund(&admin, &student, &course, &true, &None);
    assert_eq!(token2_client.balance(&student), 1_000_000_000);
    assert_eq!(client.get_course_earnings_by_token(&course, &token2), 0);
}

#[test]
fn certificate_metadata_issuance_update_and_verification() {
    let (env, id, admin, _secondary, instructor, student, token) = setup();
    let client = HamplardContractClient::new(&env, &id);
    let course = register_active_course(
        &env,
        &client,
        &admin,
        &instructor,
        &token,
        "CERT-META",
        100_000_000,
    );
    client.enroll(&student, &course, &i128::MAX, &None, &None);
    client.mark_completed(
        &admin,
        &student,
        &course,
        &Some(BytesN::from_array(&env, &[2; 32])),
    );
    let enrollment = client.get_enrollment(&student, &student, &course).unwrap();

    let cert_id = String::from_str(&env, "CERT-1");
    let hash = Some(BytesN::from_array(&env, &[7; 32]));
    let uri = Some(String::from_str(&env, "https://example.com/cert/1"));
    let issued = client.issue_certificate_with_metadata(
        &admin,
        &student,
        &course,
        &cert_id,
        &String::from_str(&env, "Course Title"),
        &enrollment.enrollment_ref,
        &Some(env.ledger().sequence() + 100),
        &None,
        &hash,
        &uri,
    );
    assert_eq!(issued, cert_id);
    let cert = client.get_certificate(&student, &cert_id);
    assert_eq!(cert.metadata_hash, hash);
    assert_eq!(cert.metadata_uri, uri);
    let verification = client.verify_certificate_with_titles(&cert_id);
    assert!(verification.valid);
    assert_eq!(verification.metadata_hash, hash);
    assert_eq!(verification.metadata_uri, uri);

    let new_hash = Some(BytesN::from_array(&env, &[8; 32]));
    let new_uri = Some(String::from_str(&env, "https://example.com/cert/2"));
    client.update_certificate_metadata(&instructor, &cert_id, &new_hash, &new_uri);
    assert_eq!(
        client.get_certificate_metadata(&cert_id),
        (new_hash.clone(), new_uri.clone())
    );
    let verification = client.verify_certificate_with_metadata(&cert_id);
    assert_eq!(verification.metadata_hash, new_hash);
    assert_eq!(verification.metadata_uri, new_uri.clone());

    let too_long = Some(String::from_str(&env, &"a".repeat(257)));
    assert!(client
        .try_update_certificate_metadata(&instructor, &cert_id, &new_hash, &too_long)
        .is_err());
}

#[test]
fn expiring_certificates_are_paginated_and_filtered() {
    let (env, id, admin, _secondary, instructor, student, token) = setup();
    let client = HamplardContractClient::new(&env, &id);
    let course = register_active_course(
        &env,
        &client,
        &admin,
        &instructor,
        &token,
        "CERT-EXPIRE",
        100_000_000,
    );
    client.enroll(&student, &course, &i128::MAX, &None, &None);
    client.mark_completed(
        &admin,
        &student,
        &course,
        &Some(BytesN::from_array(&env, &[3; 32])),
    );
    let enrollment = client.get_enrollment(&student, &student, &course).unwrap();
    let cert_id = String::from_str(&env, "CERT-EXP");
    client.issue_certificate(
        &admin,
        &student,
        &course,
        &cert_id,
        &String::from_str(&env, "Expiring"),
        &enrollment.enrollment_ref,
        &Some(env.ledger().sequence() + 50),
        &None,
    );

    assert_eq!(client.emit_expiring_certificates(&course, &100, &0, &10), 1);
    assert_eq!(client.emit_expiring_certificates(&course, &20, &0, &10), 0);
    assert_eq!(client.emit_expiring_certificates(&course, &100, &1, &10), 0);

    client.revoke_certificate(&admin, &cert_id, &String::from_str(&env, "ISSUED_IN_ERROR"));
    assert_eq!(client.emit_expiring_certificates(&course, &100, &0, &10), 0);
}

#[test]
fn admin_action_queue_timelock_listing_execution_and_cancel() {
    let (env, id, admin, secondary, _instructor, _student, _token) = setup();
    let client = HamplardContractClient::new(&env, &id);
    client.set_admin_action_timelock(&admin, &5);

    let action = hamplard::AdminAction {
        kind: AdminActionKind::DefaultFee,
        value: 25,
        address: None,
    };
    let action_id = client.queue_admin_action(&admin, &action);
    assert_eq!(client.list_queued_admin_actions().len(), 1);
    assert_eq!(
        client.get_queued_admin_action(&action_id).unwrap().action,
        action
    );
    assert_eq!(client.get_platform_fee(&admin), 20);

    assert!(client.try_execute_admin_action(&admin, &action_id).is_err());
    env.ledger().with_mut(|l| l.sequence_number += 5);
    client.execute_admin_action(&admin, &action_id);
    assert_eq!(client.get_platform_fee(&admin), 25);
    assert_eq!(client.list_queued_admin_actions().len(), 0);

    let action2 = hamplard::AdminAction {
        kind: AdminActionKind::MaxCoursesLimit,
        value: 75,
        address: None,
    };
    let action2_id = client.queue_admin_action(&admin, &action2);
    client.cancel_admin_action(&secondary, &action2_id);
    assert_eq!(client.list_queued_admin_actions().len(), 0);
    assert!(client.get_admin_action(&action2_id).is_none());
    env.ledger().with_mut(|l| l.sequence_number += 5);
    assert!(client
        .try_execute_admin_action(&admin, &action2_id)
        .is_err());
}
