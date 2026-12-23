use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events, Ledger},
    IntoVal, TryFromVal,
};

fn setup() -> (Env, Address, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let contract = env.register(
        HamplardContract,
        (
            &admin,
            &Address::generate(&env),
            &Address::generate(&env),
            &20u32,
            &50u32,
            &1000u32,
            &17_280u32,
        ),
    );
    let instructor = Address::generate(&env);
    (env, contract, admin, instructor)
}

#[test]
fn instructor_verification_grant_update_revoke_and_event() {
    let (env, contract, admin, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    assert_eq!(
        client.get_instructor_stats(&instructor).verification_level,
        0
    );
    client.verify_instructor(&instructor, &1);
    assert_eq!(env.auths()[0].0, admin);
    assert_eq!(
        client.get_instructor_stats(&instructor).verification_level,
        1
    );
    client.verify_instructor(&instructor, &3);
    assert_eq!(
        client.get_instructor_stats(&instructor).verification_level,
        3
    );
    let event = env.events().all().last().unwrap();
    assert_eq!(event.0, contract);
    assert_eq!(
        event.1,
        (Symbol::new(&env, "instructor_verified"), instructor.clone()).into_val(&env)
    );
    assert_eq!(<(u32, u32)>::try_from_val(&env, &event.2).unwrap(), (1, 3));
    client.verify_instructor(&instructor, &0);
    assert_eq!(
        client.get_instructor_stats(&instructor).verification_level,
        0
    );
    assert_eq!(
        <(u32, u32)>::try_from_val(&env, &env.events().all().last().unwrap().2).unwrap(),
        (3, 0)
    );
    env.as_contract(&contract, || {
        assert!(!env.storage().persistent().has(
            &InstructorVerificationKey::InstructorVerificationLevel(instructor.clone())
        ))
    });
}

#[test]
fn instructor_verification_requires_admin_signature() {
    let (env, contract, _admin, instructor) = setup();
    env.mock_auths(&[]);
    let client = HamplardContractClient::new(&env, &contract);
    assert!(client.try_verify_instructor(&instructor, &2).is_err());
    assert_eq!(
        client.get_instructor_stats(&instructor).verification_level,
        0
    );
}

#[test]
fn instructor_verification_rejects_expired_admin_without_mutation() {
    let (env, contract, _admin, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    client.verify_instructor(&instructor, &2);
    env.as_contract(&contract, || {
        env.storage()
            .instance()
            .set(&DataKey::AdminExpiresAt, &env.ledger().sequence())
    });
    assert_eq!(
        client.try_verify_instructor(&instructor, &0),
        Err(Ok(Error::AdminExpired))
    );
    assert_eq!(
        client.get_instructor_stats(&instructor).verification_level,
        2
    );
}

#[test]
fn instructor_verification_preserves_legacy_stats_and_counter_updates() {
    let (env, contract, _admin, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let legacy = InstructorStats {
        total_students: 9,
        total_completions: 4,
        total_certificates: 3,
    };
    env.as_contract(&contract, || {
        env.storage()
            .persistent()
            .set(&DataKey::InstructorStats(instructor.clone()), &legacy)
    });
    let initial = client.get_instructor_stats(&instructor);
    assert_eq!((initial.total_students, initial.verification_level), (9, 0));
    client.verify_instructor(&instructor, &5);
    env.as_contract(&contract, || {
        HamplardContract::update_instructor_stats(&env, &instructor, |stats| {
            stats.total_students += 1
        })
    });
    let updated = client.get_instructor_stats(&instructor);
    assert_eq!(
        (
            updated.total_students,
            updated.total_completions,
            updated.total_certificates,
            updated.verification_level
        ),
        (10, 4, 3, 5)
    );
    client.verify_instructor(&instructor, &0);
    assert_eq!(client.get_instructor_stats(&instructor).total_students, 10);
}

#[test]
fn instructor_verification_course_event_snapshots_current_level() {
    let (env, contract, admin, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let token = env
        .register_stellar_asset_contract_v2(admin.clone())
        .address();
    client.add_approved_token(&admin, &token);
    client.verify_instructor(&instructor, &2);
    for (id, expected) in [("verified-course", 2u32), ("revoked-course", 0u32)] {
        if expected == 0 {
            client.verify_instructor(&instructor, &0);
        }
        let course_id = String::from_str(&env, id);
        client.register_course(
            &instructor,
            &course_id,
            &0,
            &token,
            &20,
            &None,
            &BytesN::from_array(&env, &[1; 32]),
            &Vec::new(&env),
        );
        let event = env.events().all().last().unwrap();
        assert_eq!(
            event.1,
            (Symbol::new(&env, "course_registered"), course_id.clone()).into_val(&env)
        );
        let data = <(String, Address, i128, Address, u32, u32, u32)>::try_from_val(&env, &event.2)
            .unwrap();
        assert_eq!(
            (data.0, data.1, data.6),
            (course_id, instructor.clone(), expected)
        );
    }
}
