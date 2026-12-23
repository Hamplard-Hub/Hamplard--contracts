use super::*;

fn seed_fees(
    env: &Env,
    contract: &Address,
    token_id: &Address,
    instructor: &Address,
    amount: i128,
    students: u32,
    completions: u32,
) {
    token::StellarAssetClient::new(env, token_id).mint(contract, &amount);
    env.as_contract(contract, || {
        let key = DataKey2::PlatformFeesAccumulated(token_id.clone());
        let old: i128 = env.storage().instance().get(&key).unwrap_or(0);
        env.storage().instance().set(&key, &(old + amount));
        env.storage().persistent().set(
            &DataKey2::InstructorFeeContributions(token_id.clone(), instructor.clone()),
            &amount,
        );
        let queue_key = DataKey2::InstructorFeeQueueBounds(token_id.clone());
        let (head, tail): (u64, u64) = env.storage().instance().get(&queue_key).unwrap_or((0, 0));
        env.storage().persistent().set(
            &DataKey2::InstructorFeeQueue(token_id.clone(), tail),
            instructor,
        );
        env.storage().instance().set(&queue_key, &(head, tail + 1));
        let attributed_key = DataKey2::AttributedPlatformFees(token_id.clone());
        let attributed: i128 = env.storage().instance().get(&attributed_key).unwrap_or(0);
        env.storage()
            .instance()
            .set(&attributed_key, &(attributed + amount));
        env.storage().persistent().set(
            &DataKey::InstructorStats(instructor.clone()),
            &InstructorStats {
                total_students: students,
                total_completions: completions,
                total_certificates: 0,
            },
        );
    });
}

#[test]
fn completion_rebate_config_requires_admin_and_valid_bps() {
    let (env, contract, _, admin, _, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    assert_eq!(client.get_completion_rebate(), (10_000, 0));
    assert!(client
        .try_set_completion_rebate(&instructor, &8000, &2000)
        .is_err());
    assert!(client
        .try_set_completion_rebate(&admin, &10_001, &2000)
        .is_err());
    assert!(client
        .try_set_completion_rebate(&admin, &8000, &10_001)
        .is_err());
    client.set_completion_rebate(&admin, &8000, &2000);
    assert_only_auths(&env, &[admin.clone()]);
    assert_eq!(client.get_completion_rebate(), (8000, 2000));
    env.mock_auths(&[]);
    assert!(client.try_set_completion_rebate(&admin, &8000, &0).is_err());
}

#[test]
fn completion_rebate_sweep_pays_only_eligible_attributed_fees_once() {
    let (env, contract, token_id, admin, _, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let other = Address::generate(&env);
    seed_fees(&env, &contract, &token_id, &instructor, 1000, 10, 9);
    seed_fees(&env, &contract, &token_id, &other, 3000, 10, 8);
    client.set_completion_rebate(&admin, &8000, &2000);
    let token = token::Client::new(&env, &token_id);
    client.sweep_platform_fees(&admin, &token_id);
    assert_eq!(token.balance(&instructor), 200);
    assert_eq!(token.balance(&other), 0);
    assert_eq!(token.balance(&treasury), 3800);
    assert_eq!(client.get_platform_fees_accumulated(&token_id), 0);
    assert!(client.try_sweep_platform_fees(&admin, &token_id).is_err());
    assert_eq!(token.balance(&instructor), 200);
    env.as_contract(&contract, || {
        assert!(!env
            .storage()
            .persistent()
            .has(&DataKey2::InstructorFeeContributions(
                token_id.clone(),
                instructor.clone()
            )))
    });
}

#[test]
fn completion_rebate_does_not_spend_refund_reserve_when_fees_are_missing() {
    let (env, contract, token_id, admin, _, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    seed_fees(&env, &contract, &token_id, &instructor, 1000, 10, 10);
    // Treat the entire balance as reserved, simulating unavailable fee funds.
    env.as_contract(&contract, || {
        env.storage()
            .persistent()
            .set(&DataKey2::RefundReserve(token_id.clone()), &1000i128)
    });
    client.set_completion_rebate(&admin, &8000, &10_000);
    assert!(client.try_sweep_platform_fees(&admin, &token_id).is_err());
    let token = token::Client::new(&env, &token_id);
    assert_eq!(token.balance(&instructor), 0);
    assert_eq!(token.balance(&treasury), 0);
    assert_eq!(client.get_platform_fees_accumulated(&token_id), 1000);
}

#[test]
fn completion_rebate_shared_payment_path_tracks_actual_platform_fee() {
    let (env, contract, token_id, admin, _, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "REBATE",
        1000,
    );
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1000);
    let id = String::from_str(&env, "REBATE");
    env.as_contract(&contract, || {
        let course = HamplardContract::get_course_internal(&env, &id).unwrap();
        assert_eq!(
            HamplardContract::collect_enrollment_payment(&env, &student, &id, &course),
            Some((1000, 200, 800))
        );
        let contribution: i128 = env
            .storage()
            .persistent()
            .get(&DataKey2::InstructorFeeContributions(
                token_id.clone(),
                instructor.clone(),
            ))
            .unwrap();
        assert_eq!(contribution, 200);
    });
    assert_eq!(client.get_platform_fees_accumulated(&token_id), 200);
    assert_eq!(token::Client::new(&env, &token_id).balance(&treasury), 0);
    // A second payment for the same instructor shares the existing queue slot.
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1000);
    env.as_contract(&contract, || {
        let course = HamplardContract::get_course_internal(&env, &id).unwrap();
        assert_eq!(
            HamplardContract::collect_enrollment_payment(&env, &student, &id, &course),
            Some((1000, 200, 800))
        );
        assert_eq!(
            env.storage()
                .instance()
                .get::<_, (u64, u64)>(&DataKey2::InstructorFeeQueueBounds(token_id.clone())),
            Some((0, 1))
        );
        assert_eq!(
            env.storage()
                .persistent()
                .get::<_, i128>(&DataKey2::InstructorFeeContributions(
                    token_id.clone(),
                    instructor.clone()
                )),
            Some(400)
        );
    });
    // Default policy is disabled: the entire fee goes to treasury.
    client.sweep_platform_fees(&admin, &token_id);
    assert_eq!(token::Client::new(&env, &token_id).balance(&treasury), 400);
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 1600);
}

#[test]
fn completion_rebate_sweep_batches_without_losing_or_repaying_fees() {
    let (env, contract, token_id, admin, _, treasury, _) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let mut instructors = std::vec::Vec::new();
    for _ in 0..33 {
        let instructor = Address::generate(&env);
        seed_fees(&env, &contract, &token_id, &instructor, 100, 10, 9);
        instructors.push(instructor);
    }
    client.set_completion_rebate(&admin, &8000, &2000);
    let token = token::Client::new(&env, &token_id);
    client.sweep_platform_fees(&admin, &token_id);
    assert_eq!(client.get_platform_fees_accumulated(&token_id), 100);
    assert_eq!(token.balance(&treasury), 32 * 80);
    for instructor in &instructors[..32] {
        assert_eq!(token.balance(instructor), 20);
    }
    assert_eq!(token.balance(&instructors[32]), 0);
    client.sweep_platform_fees(&admin, &token_id);
    assert_eq!(client.get_platform_fees_accumulated(&token_id), 0);
    assert_eq!(token.balance(&treasury), 33 * 80);
    for instructor in &instructors {
        assert_eq!(token.balance(instructor), 20);
    }
    assert_eq!(token.balance(&contract), 0);
    env.as_contract(&contract, || {
        assert!(!env
            .storage()
            .instance()
            .has(&DataKey2::InstructorFeeQueueBounds(token_id.clone())));
        assert_eq!(
            env.storage()
                .instance()
                .get::<_, i128>(&DataKey2::AttributedPlatformFees(token_id.clone())),
            Some(0)
        );
    });
}
