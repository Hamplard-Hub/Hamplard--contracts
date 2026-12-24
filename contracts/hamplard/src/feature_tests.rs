use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events, IssuerFlags, Ledger},
    token, Address, Bytes, BytesN, Env, String, Symbol, TryIntoVal, Val,
};

struct FeatureEnv {
    env: Env,
    contract_id: Address,
    token_id: Address,
    admin: Address,
    sec_admin: Address,
    treasury: Address,
    instructor: Address,
}

fn setup() -> FeatureEnv {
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
    let token_sac = env.register_stellar_asset_contract_v2(token_admin);
    token_sac.issuer().set_flag(IssuerFlags::RevocableFlag);
    let token_id = token_sac.address();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.add_approved_token(&admin, &token_id);
    FeatureEnv {
        env,
        contract_id,
        token_id,
        admin,
        sec_admin,
        treasury,
        instructor,
    }
}

fn register_and_approve(
    t: &FeatureEnv,
    client: &HamplardContractClient,
    instructor: &Address,
    course_id: &str,
    price: i128,
) {
    client.register_course(
        instructor,
        &String::from_str(&t.env, course_id),
        &price,
        &t.token_id,
        &0u32,
        &None,
        &BytesN::from_array(&t.env, &[1u8; 32]),
        &Vec::new(&t.env),
    );
    t.env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });
    client.approve_course(&t.admin, &String::from_str(&t.env, course_id));
}

fn last_event_val(env: &Env, contract_id: &Address, name: &str) -> Val {
    let events = env.events().all();
    for (contract, topics, data) in events.iter().rev() {
        if contract != *contract_id {
            continue;
        }
        let sym: Symbol = topics.get(0).unwrap().try_into_val(env).unwrap();
        if sym == Symbol::new(env, name) {
            return data;
        }
    }
    panic!("event {} not found", name);
}

fn contract_error(code: u32) -> Result<soroban_sdk::Error, soroban_sdk::InvokeError> {
    Ok(soroban_sdk::Error::from_contract_error(code))
}

#[test]
fn payout_config_registration_update_validation_and_event() {
    let t = setup();
    let client = HamplardContractClient::new(&t.env, &t.contract_id);
    let instructor = t.instructor.clone();
    let token = t.token_id.clone();
    let payout1 = Address::generate(&t.env);
    let payout2 = Address::generate(&t.env);
    t.env.ledger().with_mut(|l| l.sequence_number = 100);

    client.set_payout_config(&instructor, &token, &payout1, &100);
    let data: (Address, Address, u32, Address, Address, i128) =
        last_event_val(&t.env, &t.contract_id, "payout_config_registered")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, instructor);
    assert_eq!(data.1, instructor);
    assert_eq!(data.2, 100);
    assert_eq!(data.3, token);
    assert_eq!(data.4, payout1);
    assert_eq!(data.5, 100);
    assert_eq!(client.get_payout_config_count(), 1);
    let config = client.get_payout_config(&instructor, &token).unwrap();
    assert_eq!(config.payout_address, payout1);
    assert_eq!(config.threshold, 100);

    client.set_payout_config(&instructor, &token, &payout1, &250);
    let data: (Address, Address, u32, Address, Address, i128) =
        last_event_val(&t.env, &t.contract_id, "payout_config_updated")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, instructor);
    assert_eq!(data.4, payout1);
    assert_eq!(data.5, 250);
    assert_eq!(client.get_payout_config_count(), 1);
    assert_eq!(
        client
            .get_payout_config(&instructor, &token)
            .unwrap()
            .threshold,
        250
    );
    assert!(client
        .get_pending_payout_address(&instructor, &token)
        .is_none());

    assert_eq!(
        client.try_set_payout_config(&instructor, &token, &payout2, &-1),
        Err(contract_error(Error::InvalidPayoutThreshold as u32))
    );
    assert_eq!(
        client.try_set_payout_config(&instructor, &token, &t.contract_id, &10),
        Err(contract_error(Error::InvalidPayoutAddress as u32))
    );
    let unapproved = Address::generate(&t.env);
    assert_eq!(
        client.try_set_payout_config(&instructor, &unapproved, &payout2, &10),
        Err(contract_error(Error::TokenNotApproved as u32))
    );
}

#[test]
fn payout_address_change_is_delayed_permissionless_and_applied_lazily() {
    let t = setup();
    let client = HamplardContractClient::new(&t.env, &t.contract_id);
    let instructor = t.instructor.clone();
    let token = t.token_id.clone();
    let payout1 = Address::generate(&t.env);
    let payout2 = Address::generate(&t.env);
    let payout3 = Address::generate(&t.env);
    t.env.ledger().with_mut(|l| l.sequence_number = 100);

    client.set_payout_config(&instructor, &token, &payout1, &10);
    client.set_payout_config(&instructor, &token, &payout2, &10);

    let data: (Address, Address, u32, Address, Address, Address, u32) =
        last_event_val(&t.env, &t.contract_id, "payout_address_change_requested")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, instructor);
    assert_eq!(data.3, token);
    assert_eq!(data.4, payout1);
    assert_eq!(data.5, payout2);
    assert_eq!(
        data.6,
        100 + HamplardContract::PAYOUT_ADDRESS_CHANGE_DELAY_LEDGERS
    );

    assert_eq!(
        client
            .get_payout_config(&instructor, &token)
            .unwrap()
            .payout_address,
        payout1
    );
    let pending = client
        .get_pending_payout_address(&instructor, &token)
        .unwrap();
    assert_eq!(pending.new_address, payout2);
    assert_eq!(
        pending.effective_ledger,
        100 + HamplardContract::PAYOUT_ADDRESS_CHANGE_DELAY_LEDGERS
    );

    t.env.ledger().with_mut(|l| {
        l.sequence_number = pending.effective_ledger - 1;
    });
    assert_eq!(
        client.try_finalize_payout_address_change(&instructor, &token),
        Err(contract_error(Error::PayoutAddressChangeNotReady as u32))
    );
    assert!(client
        .get_pending_payout_address(&instructor, &token)
        .is_some());

    t.env.ledger().with_mut(|l| {
        l.sequence_number = pending.effective_ledger;
    });
    assert!(client
        .get_pending_payout_address(&instructor, &token)
        .is_none());
    let finalized = client.finalize_payout_address_change(&instructor, &token);
    let data: (Address, Address, u32, Address, Address, u32) =
        last_event_val(&t.env, &t.contract_id, "payout_address_updated")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, instructor);
    assert_eq!(data.1, t.contract_id);
    assert_eq!(data.3, token);
    assert_eq!(data.4, payout2);
    assert_eq!(data.5, pending.effective_ledger);
    assert_eq!(finalized.payout_address, payout2);
    assert_eq!(
        client.try_finalize_payout_address_change(&instructor, &token),
        Err(contract_error(Error::PayoutAddressChangeNotFound as u32))
    );

    // A matured change is also applied lazily by the next batch pass.
    client.set_payout_config(&instructor, &token, &payout3, &10);
    let pending = client
        .get_pending_payout_address(&instructor, &token)
        .unwrap();
    t.env.ledger().with_mut(|l| {
        l.sequence_number = pending.effective_ledger;
    });
    let result = client.process_payouts(&0, &1);
    assert_eq!(result.processed, 0);
    assert_eq!(result.failed, 0);
    assert_eq!(result.skipped, 1);
    let _: (Address, Address, u32, Address, Address, u32) =
        last_event_val(&t.env, &t.contract_id, "payout_address_updated")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(
        client
            .get_payout_config(&instructor, &token)
            .unwrap()
            .payout_address,
        payout3
    );
    assert!(client
        .get_pending_payout_address(&instructor, &token)
        .is_none());
}

#[test]
fn process_payouts_caps_page_size_and_paginates() {
    let t = setup();
    let client = HamplardContractClient::new(&t.env, &t.contract_id);
    let payout = Address::generate(&t.env);

    for _ in 0..51 {
        let instructor = Address::generate(&t.env);
        client.set_payout_config(&instructor, &t.token_id, &payout, &10);
    }
    assert_eq!(client.get_payout_config_count(), 51);

    let first = client.process_payouts(&0, &100);
    assert_eq!(first.processed, 0);
    assert_eq!(first.failed, 0);
    assert_eq!(first.skipped, 50);
    assert_eq!(first.total_paid, 0);

    let second = client.process_payouts(&50, &100);
    assert_eq!(second.processed, 0);
    assert_eq!(second.failed, 0);
    assert_eq!(second.skipped, 1);
    assert_eq!(second.total_paid, 0);

    let beyond = client.process_payouts(&100, &10);
    assert_eq!(beyond.skipped, 0);
}

#[test]
fn process_payouts_skips_below_threshold_handles_failures_and_retries() {
    let t = setup();
    let client = HamplardContractClient::new(&t.env, &t.contract_id);
    let instructor = t.instructor.clone();
    let token = t.token_id.clone();
    let price = 100_000_000i128;

    register_and_approve(&t, &client, &instructor, "PAYOUT-COURSE", price);
    let course_id = String::from_str(&t.env, "PAYOUT-COURSE");
    let student = Address::generate(&t.env);
    token::StellarAssetClient::new(&t.env, &token).mint(&student, &price);
    assert!(client.enroll(
        &student,
        &course_id,
        &i128::MAX,
        &None::<Bytes>,
        &None::<Address>
    ));

    let earned = client.get_instructor_earnings(&instructor, &token);
    assert!(earned > 0);
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(earned, enrollment.instructor_amount);

    let payout = Address::generate(&t.env);
    client.set_payout_config(&instructor, &token, &payout, &(earned + 1));
    let skipped = client.process_payouts(&0, &10);
    assert_eq!(skipped.processed, 0);
    assert_eq!(skipped.failed, 0);
    assert_eq!(skipped.skipped, 1);
    assert_eq!(skipped.total_paid, 0);
    assert_eq!(client.get_instructor_earnings(&instructor, &token), earned);

    client.set_payout_config(&instructor, &token, &payout, &1);
    let token_admin = token::StellarAssetClient::new(&t.env, &token);
    token_admin.set_authorized(&payout, &false);

    let failed = client.process_payouts(&0, &10);
    let data: (Address, Address, u32, Address, Address, i128) =
        last_event_val(&t.env, &t.contract_id, "payout_failed")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, instructor);
    assert_eq!(data.1, t.contract_id);
    assert_eq!(data.3, token);
    assert_eq!(data.4, payout);
    assert_eq!(data.5, earned);
    assert_eq!(failed.processed, 0);
    assert_eq!(failed.failed, 1);
    assert_eq!(failed.skipped, 0);
    assert_eq!(failed.total_paid, 0);
    assert_eq!(client.get_instructor_earnings(&instructor, &token), earned);
    assert!(client
        .get_instructor_earning_tokens(&instructor)
        .contains(&token));

    token_admin.set_authorized(&payout, &true);
    let retry = client.process_payouts(&0, &10);
    let data: (Address, Address, u32, Address, Address, i128) =
        last_event_val(&t.env, &t.contract_id, "payout_processed")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, instructor);
    assert_eq!(data.1, t.contract_id);
    assert_eq!(data.3, token);
    assert_eq!(data.4, payout);
    assert_eq!(data.5, earned);
    assert_eq!(retry.processed, 1);
    assert_eq!(retry.failed, 0);
    assert_eq!(retry.skipped, 0);
    assert_eq!(retry.total_paid, earned);
    assert_eq!(client.get_instructor_earnings(&instructor, &token), 0);
    assert!(!client
        .get_instructor_earning_tokens(&instructor)
        .contains(&token));
    assert_eq!(token::Client::new(&t.env, &token).balance(&payout), earned);
}

#[test]
fn organization_share_cap_validation_and_event() {
    let t = setup();
    let client = HamplardContractClient::new(&t.env, &t.contract_id);
    let instructor = t.instructor.clone();
    register_and_approve(&t, &client, &instructor, "ORG-CAP", 100_000_000);
    let course_id = String::from_str(&t.env, "ORG-CAP");
    let org = Address::generate(&t.env);
    let co = Address::generate(&t.env);

    client.set_course_organization(&instructor, &course_id, &org, &4_000);
    let data: (String, Address, u32, Address, u32) =
        last_event_val(&t.env, &t.contract_id, "organization_share_updated")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, course_id);
    assert_eq!(data.1, instructor);
    assert_eq!(data.3, org);
    assert_eq!(data.4, 4_000);
    assert_eq!(
        client.get_course_organization(&course_id).unwrap(),
        OrganizationShare {
            address: org.clone(),
            share_bps: 4_000,
        }
    );

    let mut addresses = Vec::new(&t.env);
    addresses.push_back(co.clone());
    let mut shares = Vec::new(&t.env);
    shares.push_back(7_000u32);
    assert_eq!(
        client.try_set_co_instructors(&instructor, &course_id, &addresses, &shares),
        Err(contract_error(Error::CoInstructorSharesExceedTotal as u32))
    );

    shares = Vec::new(&t.env);
    shares.push_back(6_000u32);
    client.set_co_instructors(&instructor, &course_id, &addresses, &shares);
    assert_eq!(
        client.try_set_course_organization(&instructor, &course_id, &org, &5_000),
        Err(contract_error(Error::CoInstructorSharesExceedTotal as u32))
    );
    assert_eq!(
        client.try_set_course_organization(&instructor, &course_id, &co, &1_000),
        Err(contract_error(Error::DuplicateCoInstructor as u32))
    );
    assert_eq!(
        client.try_set_course_organization(&instructor, &course_id, &instructor, &1_000),
        Err(contract_error(Error::InvalidCoInstructorAddress as u32))
    );
    assert_eq!(
        client.try_set_course_organization(&instructor, &course_id, &org, &10_001),
        Err(contract_error(Error::CoInstructorShareTooLarge as u32))
    );

    client.set_course_organization(&instructor, &course_id, &org, &0);
    let data: (String, Address, u32, Address, u32) =
        last_event_val(&t.env, &t.contract_id, "organization_share_updated")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.4, 0);
    assert!(client.get_course_organization(&course_id).is_none());
}

#[test]
fn organization_share_credits_withdraws_and_grants_no_course_permissions() {
    let t = setup();
    let client = HamplardContractClient::new(&t.env, &t.contract_id);
    let instructor = t.instructor.clone();
    let token = t.token_id.clone();
    let price = 100_000_000i128;
    register_and_approve(&t, &client, &instructor, "ORG-SPLIT", price);
    let course_id = String::from_str(&t.env, "ORG-SPLIT");
    let org = Address::generate(&t.env);
    let co = Address::generate(&t.env);

    client.set_course_organization(&instructor, &course_id, &org, &3_000);
    let mut addresses = Vec::new(&t.env);
    addresses.push_back(co.clone());
    let mut shares = Vec::new(&t.env);
    shares.push_back(2_000u32);
    client.set_co_instructors(&instructor, &course_id, &addresses, &shares);
    client.accept_co_instructor(&co, &course_id);

    let student = Address::generate(&t.env);
    token::StellarAssetClient::new(&t.env, &token).mint(&student, &price);
    assert!(client.enroll(
        &student,
        &course_id,
        &i128::MAX,
        &None::<Bytes>,
        &None::<Address>
    ));

    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    let total = enrollment.instructor_amount;
    let co_expected = total * 2_000 / 10_000;
    let org_expected = total * 3_000 / 10_000;
    assert_eq!(client.get_instructor_earnings(&co, &token), co_expected);
    assert_eq!(client.get_instructor_earnings(&org, &token), org_expected);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token),
        total - co_expected - org_expected
    );

    let token_client = token::Client::new(&t.env, &token);
    let org_balance_before = token_client.balance(&org);
    client.withdraw_earnings(&org, &token, &org_expected, &None::<Address>);
    assert_eq!(
        token_client.balance(&org),
        org_balance_before + org_expected
    );
    assert_eq!(client.get_instructor_earnings(&org, &token), 0);
    assert!(!client.get_instructor_earning_tokens(&org).contains(&token));

    assert_eq!(client.get_co_permissions(&course_id, &org), 0);
    let course = client.get_course(&course_id).unwrap();
    assert!(!course
        .co_instructors
        .iter()
        .any(|entry| entry.address == org));
    assert_eq!(
        client.try_clear_course_max_capacity(&org, &course_id),
        Err(contract_error(Error::Unauthorized as u32))
    );
    assert_eq!(
        client.try_set_course_organization(&instructor, &course_id, &org, &4_000),
        Err(contract_error(Error::InstructorState as u32))
    );
}

#[test]
fn third_party_verifiers_manage_completion_and_respect_bounds() {
    let t = setup();
    let client = HamplardContractClient::new(&t.env, &t.contract_id);
    let instructor = t.instructor.clone();
    let admin = t.admin.clone();
    register_and_approve(&t, &client, &instructor, "VERIFIER-COURSE", 0);
    let course_id = String::from_str(&t.env, "VERIFIER-COURSE");
    let student = Address::generate(&t.env);
    assert!(client.enroll(
        &student,
        &course_id,
        &i128::MAX,
        &None::<Bytes>,
        &None::<Address>
    ));

    let outsider = Address::generate(&t.env);
    let verifier = Address::generate(&t.env);
    assert_eq!(
        client.try_add_course_verifier(&outsider, &course_id, &verifier),
        Err(contract_error(Error::Unauthorized as u32))
    );
    client.add_course_verifier(&instructor, &course_id, &verifier);
    let data: (String, Address, u32, Address) =
        last_event_val(&t.env, &t.contract_id, "verifier_added")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, course_id);
    assert_eq!(data.1, instructor);
    assert_eq!(data.3, verifier);
    assert!(client.is_course_verifier(&course_id, &verifier));
    assert_eq!(client.get_course_verifiers(&course_id).len(), 1);
    assert_eq!(
        client.try_add_course_verifier(&instructor, &course_id, &verifier),
        Err(contract_error(Error::DuplicateVerifier as u32))
    );
    assert_eq!(
        client.try_add_course_verifier(&instructor, &course_id, &instructor),
        Err(contract_error(Error::InvalidVerifierAddress as u32))
    );

    let evidence = BytesN::from_array(&t.env, &[7u8; 32]);
    client.mark_completed(&verifier, &student, &course_id, &Some(evidence.clone()));
    let data: (String, Address, Address, Option<BytesN<32>>, u32) =
        last_event_val(&t.env, &t.contract_id, "course_completed")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, course_id);
    assert_eq!(data.1, student);
    assert_eq!(data.2, verifier);
    assert_eq!(data.3, Some(evidence.clone()));
    assert!(data.4 > 0);
    assert!(
        client
            .get_enrollment(&student, &student, &course_id)
            .unwrap()
            .completed
    );

    client.remove_course_verifier(&instructor, &course_id, &verifier);
    let data: (String, Address, u32, Address) =
        last_event_val(&t.env, &t.contract_id, "verifier_removed")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, course_id);
    assert_eq!(data.1, instructor);
    assert_eq!(data.3, verifier);
    assert!(!client.is_course_verifier(&course_id, &verifier));
    assert_eq!(client.get_course_verifiers(&course_id).len(), 0);
    assert_eq!(
        client.try_remove_course_verifier(&instructor, &course_id, &verifier),
        Err(contract_error(Error::VerifierNotFound as u32))
    );

    let second_student = Address::generate(&t.env);
    assert!(client.enroll(
        &second_student,
        &course_id,
        &i128::MAX,
        &None::<Bytes>,
        &None::<Address>
    ));
    assert_eq!(
        client.try_mark_completed(
            &verifier,
            &second_student,
            &course_id,
            &Some(evidence.clone())
        ),
        Err(contract_error(Error::Unauthorized as u32))
    );
    assert_eq!(
        client.try_mark_completed(&outsider, &second_student, &course_id, &Some(evidence)),
        Err(contract_error(Error::Unauthorized as u32))
    );

    for _ in 0..HamplardContract::MAX_COURSE_VERIFIERS {
        client.add_course_verifier(&instructor, &course_id, &Address::generate(&t.env));
    }
    assert_eq!(
        client.get_course_verifiers(&course_id).len(),
        HamplardContract::MAX_COURSE_VERIFIERS
    );
    assert_eq!(
        client.try_add_course_verifier(&instructor, &course_id, &Address::generate(&t.env)),
        Err(contract_error(Error::VerifierLimitExceeded as u32))
    );

    // Admins can also manage the verifier list.
    let admin_managed = Address::generate(&t.env);
    client.remove_course_verifier(
        &admin,
        &course_id,
        &client.get_course_verifiers(&course_id).get(0).unwrap(),
    );
    client.add_course_verifier(&admin, &course_id, &admin_managed);
    assert!(client.is_course_verifier(&course_id, &admin_managed));
}

#[test]
fn announcements_are_bounded_filtered_validated_and_evented() {
    let t = setup();
    let client = HamplardContractClient::new(&t.env, &t.contract_id);
    let admin = t.admin.clone();
    let outsider = Address::generate(&t.env);
    t.env.ledger().with_mut(|l| l.sequence_number = 100);

    let zero = BytesN::from_array(&t.env, &[0u8; 32]);
    assert_eq!(
        client.try_post_announcement(&admin, &zero, &1, &200),
        Err(contract_error(Error::InvalidAnnouncement as u32))
    );
    let mut first_hash = [0u8; 32];
    first_hash[0] = 1;
    let first = BytesN::from_array(&t.env, &first_hash);
    assert_eq!(
        client.try_post_announcement(&outsider, &first, &1, &200),
        Err(contract_error(Error::Unauthorized as u32))
    );
    assert_eq!(
        client.try_post_announcement(&admin, &first, &1, &100),
        Err(contract_error(Error::InvalidAnnouncement as u32))
    );

    let mut hashes = Vec::new(&t.env);
    for i in 1..=6u8 {
        let mut bytes = [0u8; 32];
        bytes[0] = i;
        let hash = BytesN::from_array(&t.env, &bytes);
        client.post_announcement(&admin, &hash, &(i as u32), &(100 + i as u32 * 10));
        hashes.push_back(hash);
    }
    let data: (BytesN<32>, Address, u32, u32, u32) =
        last_event_val(&t.env, &t.contract_id, "announcement_posted")
            .try_into_val(&t.env)
            .unwrap();
    assert_eq!(data.0, hashes.get(5).unwrap());
    assert_eq!(data.1, admin);
    assert_eq!(data.2, 100);
    assert_eq!(data.3, 6);
    assert_eq!(data.4, 160);

    let all = client.get_announcements();
    assert_eq!(all.len(), HamplardContract::MAX_ANNOUNCEMENTS);
    assert_eq!(all.get(0).unwrap().hash, hashes.get(1).unwrap());
    assert_eq!(all.get(4).unwrap().hash, hashes.get(5).unwrap());
    assert_eq!(all.get(0).unwrap().severity, 2);
    assert_eq!(all.get(0).unwrap().expires_at_ledger, 120);
    assert_eq!(all.get(0).unwrap().posted_at_ledger, 100);

    let latest = client.get_latest_announcements(&2);
    assert_eq!(latest.len(), 2);
    assert_eq!(latest.get(0).unwrap().hash, hashes.get(5).unwrap());
    assert_eq!(latest.get(1).unwrap().hash, hashes.get(4).unwrap());

    let found = client.get_announcement(&hashes.get(3).unwrap()).unwrap();
    assert_eq!(found.severity, 4);
    assert!(client.get_announcement(&hashes.get(0).unwrap()).is_none());

    t.env.ledger().with_mut(|l| l.sequence_number = 135);
    let active = client.get_active_announcements();
    assert_eq!(active.len(), 3);
    assert_eq!(active.get(0).unwrap().hash, hashes.get(3).unwrap());
    assert_eq!(active.get(2).unwrap().hash, hashes.get(5).unwrap());
}
