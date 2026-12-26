use super::*;

#[test]
fn fee_holiday_admin_can_set_replace_cancel_and_emits_event() {
    let (env, contract, _, admin, _, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    env.ledger().with_mut(|ledger| ledger.sequence_number = 10);
    assert_eq!(client.get_instructor_fee_holiday(&instructor), None);

    client.set_instructor_fee_holiday(&admin, &instructor, &Some(20));
    assert_only_auths(&env, &[admin.clone()]);
    assert_eq!(
        env.events().all().last().unwrap(),
        (
            contract.clone(),
            (Symbol::new(&env, "fee_holiday_set"), instructor.clone()).into_val(&env),
            (admin.clone(), Some(20u32)).into_val(&env),
        )
    );
    assert_eq!(client.get_instructor_fee_holiday(&instructor), Some(20));
    client.set_instructor_fee_holiday(&admin, &instructor, &Some(30));
    assert_eq!(client.get_instructor_fee_holiday(&instructor), Some(30));
    client.set_instructor_fee_holiday(&admin, &instructor, &None);
    assert_eq!(client.get_instructor_fee_holiday(&instructor), None);
}

#[test]
fn fee_holiday_rejects_non_admin_missing_signature_and_expired_deadlines() {
    let (env, contract, _, admin, _, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    env.ledger().with_mut(|ledger| ledger.sequence_number = 10);
    assert!(client
        .try_set_instructor_fee_holiday(&instructor, &instructor, &Some(20))
        .is_err());
    for deadline in [0, 9, 10] {
        assert!(client
            .try_set_instructor_fee_holiday(&admin, &instructor, &Some(deadline))
            .is_err());
    }
    env.mock_auths(&[]);
    assert!(client
        .try_set_instructor_fee_holiday(&admin, &instructor, &Some(20))
        .is_err());
    assert_eq!(client.get_instructor_fee_holiday(&instructor), None);
}

#[test]
fn fee_holiday_waives_all_fees_only_for_promoted_instructor_before_deadline() {
    let (env, contract, token, admin, _, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let other = Address::generate(&env);
    env.ledger().with_mut(|ledger| ledger.sequence_number = 10);
    client.set_instructor_fee_holiday(&admin, &instructor, &Some(20));
    client.set_risk_config_enabled(&admin, &true);

    env.as_contract(&contract, || {
        let events_before = env.events().all().len();
        assert_eq!(
            HamplardContract::deduct_fee(
                &env,
                &token,
                10_000,
                Some(9000),
                true,
                true,
                Some(&instructor)
            ),
            (10_000, 0)
        );
        assert_eq!(env.events().all().len(), events_before);
        assert_eq!(
            HamplardContract::deduct_fee(&env, &token, 10_000, None, false, false, Some(&other)),
            (8_000, 2_000)
        );
    });

    env.ledger().with_mut(|ledger| ledger.sequence_number = 20);
    assert_eq!(client.get_instructor_fee_holiday(&instructor), None);
    env.as_contract(&contract, || {
        assert_eq!(
            HamplardContract::deduct_fee(
                &env,
                &token,
                10_000,
                None,
                false,
                false,
                Some(&instructor)
            ),
            (8_000, 2_000)
        );
    });
}

#[test]
fn fee_holiday_quote_and_enrollment_match_and_resume_normal_fees() {
    let (env, contract, token_id, admin, _, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let token = token::Client::new(&env, &token_id);
    let token_admin = token::StellarAssetClient::new(&env, &token_id);
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "PROMO",
        10_000,
    );
    let course = String::from_str(&env, "PROMO");
    env.ledger().with_mut(|ledger| ledger.sequence_number = 10);
    client.set_instructor_fee_holiday(&admin, &instructor, &Some(20));

    for (ledger, expected_fee) in [(19, 0), (20, 2_000)] {
        env.ledger()
            .with_mut(|value| value.sequence_number = ledger);
        let student = Address::generate(&env);
        token_admin.mint(&student, &10_000);
        let treasury_before = token.balance(&treasury);
        let earnings_before = client.get_instructor_earnings(&instructor, &token_id);
        assert_eq!(
            client.quote_enrollment(&course, &student),
            (10_000, expected_fee, 10_000 - expected_fee)
        );
        client.enroll(&student, &course, &10_000);
        assert_eq!(token.balance(&student), 0);
        assert_eq!(token.balance(&treasury) - treasury_before, expected_fee);
        assert_eq!(
            client.get_instructor_earnings(&instructor, &token_id) - earnings_before,
            10_000 - expected_fee
        );
    }
}
