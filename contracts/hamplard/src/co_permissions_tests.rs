use super::*;

fn permission_fixture() -> (Env, Address, Address, Address, Address, Address, String) {
    let (env, contract, token_id, admin, _, _, lead) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    register_and_approve_course(&env, &client, &token_id, &admin, &lead, "PERMISSIONS", 100);
    let course = String::from_str(&env, "PERMISSIONS");
    let co = Address::generate(&env);
    set_co_instructor_split(&env, &client, &lead, "PERMISSIONS", &[(co.clone(), 1000)]);
    client.accept_co_instructor(&co, &course);
    (env, contract, token_id, admin, lead, co, course)
}

#[test]
fn co_permissions_content_grant_revoke_and_course_scope() {
    let (env, contract, token_id, admin, lead, co, course) = permission_fixture();
    let client = HamplardContractClient::new(&env, &contract);
    let hash = BytesN::from_array(&env, &[2; 32]);
    assert_eq!(client.get_co_permissions(&course, &co), 0);
    assert_eq!(
        client.try_update_content_hash(&co, &course, &hash),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::Unauthorized as u32
        )))
    );
    client.set_co_permissions(&lead, &course, &co, &CO_PERMISSION_CONTENT);
    client.update_content_hash(&co, &course, &hash);
    assert_eq!(client.get_course(&course).unwrap().content_hash, hash);
    register_and_approve_course(&env, &client, &token_id, &admin, &lead, "OTHER", 100);
    assert_eq!(
        client.try_update_content_hash(&co, &String::from_str(&env, "OTHER"), &hash),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::Unauthorized as u32
        )))
    );
    client.set_co_permissions(&lead, &course, &co, &0);
    assert_eq!(
        client.try_update_content_hash(&co, &course, &hash),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::Unauthorized as u32
        )))
    );
}

#[test]
fn co_permissions_completion_and_certificate_are_independent() {
    let (env, contract, token_id, _admin, lead, co, course) = permission_fixture();
    let client = HamplardContractClient::new(&env, &contract);
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1000);
    client.enroll(&student, &course, &i128::MAX);
    env.ledger().with_mut(|l| l.sequence_number += 1000);
    let evidence = Some(BytesN::from_array(&env, &[1; 32]));
    let cert = String::from_str(&env, "CERT-PERMISSIONS");
    let title = String::from_str(&env, "Permissions");
    let reference = get_enrollment_ref(&env, &client, &student, "PERMISSIONS");
    client.set_co_permissions(&lead, &course, &co, &CO_PERMISSION_CONTENT);
    assert_eq!(
        client.try_mark_completed(&co, &student, &course, &evidence),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::Unauthorized as u32
        )))
    );
    client.set_co_permissions(&lead, &course, &co, &CO_PERMISSION_COMPLETION);
    client.mark_completed(&co, &student, &course, &evidence);
    assert_eq!(
        client
            .try_issue_certificate(&co, &student, &course, &cert, &title, &reference, &None, &None),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::Unauthorized as u32
        )))
    );
    client.set_co_permissions(&lead, &course, &co, &CO_PERMISSION_CERTIFICATE);
    assert_eq!(
        client.try_mark_completed(&co, &student, &course, &evidence),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::Unauthorized as u32
        )))
    );
    assert_eq!(
        client.issue_certificate(&co, &student, &course, &cert, &title, &reference, &None, &None),
        cert
    );
}

#[test]
fn co_permissions_only_lead_can_manage_and_mask_is_validated() {
    let (env, contract, _token_id, admin, lead, co, course) = permission_fixture();
    let client = HamplardContractClient::new(&env, &contract);
    for caller in [co.clone(), admin, Address::generate(&env)] {
        assert_eq!(
            client.try_set_co_permissions(&caller, &course, &co, &CO_PERMISSION_ALL),
            Err(Ok(soroban_sdk::Error::from_contract_error(
                Error::Unauthorized as u32
            )))
        );
    }
    client.set_co_permissions(&lead, &course, &co, &CO_PERMISSION_ALL);
    assert_eq!(
        client.try_set_co_permissions(&lead, &course, &co, &8),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::InvalidCourseInput as u32
        )))
    );
    assert_eq!(client.get_co_permissions(&course, &co), CO_PERMISSION_ALL);
    assert_eq!(
        client.try_set_co_permissions(&lead, &course, &Address::generate(&env), &1),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::InvalidCoInstructorAddress as u32
        )))
    );
    env.mock_auths(&[]);
    assert!(client
        .try_set_co_permissions(&lead, &course, &co, &0)
        .is_err());
    assert!(client
        .try_update_content_hash(&co, &course, &BytesN::from_array(&env, &[3; 32]))
        .is_err());
}

#[test]
fn co_permissions_reinvitation_does_not_revive_grants() {
    let (env, contract, _token_id, _admin, lead, co, course) = permission_fixture();
    let client = HamplardContractClient::new(&env, &contract);
    client.set_co_permissions(&lead, &course, &co, &CO_PERMISSION_ALL);
    set_co_instructor_split(&env, &client, &lead, "PERMISSIONS", &[(co.clone(), 1000)]);
    assert_eq!(client.get_co_permissions(&course, &co), 0);
    assert_eq!(
        client.try_set_co_permissions(&lead, &course, &co, &1),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::InvalidCoInstructorAddress as u32
        )))
    );
    client.accept_co_instructor(&co, &course);
    assert_eq!(client.get_co_permissions(&course, &co), 0);
}

#[test]
fn co_permissions_frozen_delegate_cannot_use_grant() {
    let (env, contract, _token_id, admin, lead, co, course) = permission_fixture();
    let client = HamplardContractClient::new(&env, &contract);
    client.set_co_permissions(&lead, &course, &co, &CO_PERMISSION_ALL);
    client.freeze_instructor(&admin, &co, &String::from_str(&env, "Review"));
    assert_eq!(
        client.try_update_content_hash(&co, &course, &BytesN::from_array(&env, &[4; 32])),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::InstructorFrozen as u32
        )))
    );
}
