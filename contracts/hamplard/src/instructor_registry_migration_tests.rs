use super::*;
use soroban_sdk::testutils::Address as _;

fn setup() -> (Env, Address, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let secondary_admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let contract_id = env.register(
        HamplardContract,
        (
            &admin,
            &secondary_admin,
            &treasury,
            &20u32,
            &50u32,
            &1_000u32,
            &17_280u32,
        ),
    );
    (env, contract_id, admin, treasury)
}

#[test]
fn legacy_registry_migrates_and_get_all_instructors_is_paginated() {
    let (env, contract_id, admin, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let instructors = [
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
    ];
    let legacy = Vec::from_array(&env, instructors.clone());
    env.as_contract(&contract_id, || {
        env.storage()
            .persistent()
            .set(&DataKey::InstructorRegistry, &legacy);
    });

    let page = client.get_all_instructors(&admin, &1, &2);
    assert_eq!(
        page,
        Vec::from_array(&env, [instructors[1].clone(), instructors[2].clone()]),
    );
    assert_eq!(client.get_all_instructors(&admin, &3, &10).len(), 0);
    assert_eq!(client.get_instructor_count(&admin), 3);

    let token_id = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    client.add_approved_token(&admin, &token_id);
    let new_instructor = Address::generate(&env);
    client.register_course(
        &new_instructor,
        &String::from_str(&env, "MIGRATED-APPEND"),
        &0i128,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1; 32]),
        &Vec::new(&env),
    );
    assert_eq!(client.get_instructor_count(&admin), 4);
    assert_eq!(
        client.get_all_instructors(&admin, &3, &10),
        Vec::from_array(&env, [new_instructor]),
    );

    env.as_contract(&contract_id, || {
        assert!(!env.storage().persistent().has(&DataKey::InstructorRegistry));
        assert_eq!(
            env.storage()
                .persistent()
                .get::<DataKey2, Address>(&DataKey2::InstructorRegistryIndex(0)),
            Some(instructors[0].clone()),
        );
        assert_eq!(
            env.storage().persistent().get::<DataKey2, bool>(
                &DataKey2::InstructorRegistryMembership(instructors[0].clone()),
            ),
            Some(true),
        );
    });
}

#[test]
fn registering_instructors_uses_indexed_entries_and_does_not_duplicate_members() {
    let (env, contract_id, admin, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_id = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    client.add_approved_token(&admin, &token_id);

    let instructors = [
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
    ];
    for (index, instructor) in instructors.iter().enumerate() {
        client.register_course(
            instructor,
            &String::from_str(&env, ["INDEX-0", "INDEX-1", "INDEX-2"][index]),
            &0i128,
            &token_id,
            &0u32,
            &None,
            &BytesN::from_array(&env, &[1; 32]),
            &Vec::new(&env),
        );
    }
    client.register_course(
        &instructors[0],
        &String::from_str(&env, "INDEX-3"),
        &0i128,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1; 32]),
        &Vec::new(&env),
    );

    assert_eq!(client.get_instructor_count(&admin), 3);
    assert_eq!(
        client.get_all_instructors(&admin, &0, &2),
        Vec::from_array(&env, [instructors[0].clone(), instructors[1].clone()]),
    );
    assert_eq!(
        client.get_all_instructors(&admin, &2, &50),
        Vec::from_array(&env, [instructors[2].clone()]),
    );
    env.as_contract(&contract_id, || {
        assert!(!env.storage().persistent().has(&DataKey::InstructorRegistry));
        assert_eq!(
            env.storage()
                .persistent()
                .get::<DataKey2, u32>(&DataKey2::InstructorRegistryCount),
            Some(3),
        );
    });
}
