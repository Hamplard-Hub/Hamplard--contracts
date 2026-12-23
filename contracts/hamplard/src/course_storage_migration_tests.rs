use super::*;
use soroban_sdk::testutils::Address as _;

#[test]
fn legacy_course_record_is_migrated_with_defaults() {
    let env = Env::default();
    let contract_id = <soroban_sdk::Address as soroban_sdk::testutils::Address>::generate(&env);
    let course_id = String::from_str(&env, "LEGACY-COURSE");
    let instructor = <soroban_sdk::Address as soroban_sdk::testutils::Address>::generate(&env);
    let token = <soroban_sdk::Address as soroban_sdk::testutils::Address>::generate(&env);

    let course = Course {
        id: course_id.clone(),
        instructor,
        price: 1_000_000,
        platform_fee_percent: 10,
        token,
        total_enrollments: 2,
        active_enrollments: 1,
        total_earned: 2_000_000,
        total_refunded: 400_000,
        refund_count: 1,
        status: CourseStatus::Active,
        created_at_ledger: 1,
        max_capacity: Some(10),
        capacity_mode: CapacityMode::Concurrent,
        enrollment_start_ledger: None,
        enrollment_expiry_ledgers: None,
        min_completion_ledgers: 0,
        version: 1,
        last_updated_ledger: 1,
        expires_at_ledger: None,
        content_hash: BytesN::from_array(&env, &[0; 32]),
        max_certificates: None,
        certificates_issued: 0,
        certificates_revoked: 0,
        prerequisite_course_ids: Vec::new(&env),
        archived_at_ledger: None,
        categories: Vec::from_array(&env, [String::from_str(&env, "legacy-category")]),
        co_instructors: Vec::new(&env),
        paused_by: PausedBy::None,
        total_checkpoints: 0,
    };

    let value: Val = course.into_val(&env);
    let mut legacy_fields = Map::<Symbol, Val>::try_from_val(&env, &value).unwrap();
    for field in [
        "total_refunded",
        "refund_count",
        "capacity_mode",
        "categories",
        "co_instructors",
        "certificates_revoked",
        "paused_by",
        "total_checkpoints",
    ]
    .iter()
    {
        legacy_fields.remove(Symbol::new(&env, field));
    }

    let key = DataKey::Course(course_id.clone());
    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&key, &legacy_fields);
        HamplardContract::migrate_course_record(&env, &key);

        let migrated: Course = env.storage().persistent().get(&key).unwrap();
        assert_eq!(migrated.id, course_id);
        assert_eq!(migrated.capacity_mode, CapacityMode::Lifetime);
        assert_eq!(migrated.total_refunded, 0);
        assert_eq!(migrated.refund_count, 0);
        assert!(migrated.categories.is_empty());
        assert!(migrated.co_instructors.is_empty());
    });
}

#[test]
#[should_panic(expected = "Error(Contract, #50)")]
fn unsupported_non_map_course_storage_layout_returns_typed_error() {
    let env = Env::default();
    let contract_id = Address::generate(&env);
    let course_id = String::from_str(&env, "BAD-LAYOUT-SCALAR");
    let key = DataKey::Course(course_id);

    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&key, &12345u32);
        HamplardContract::migrate_course_record(&env, &key);
    });
}

#[test]
#[should_panic(expected = "Error(Contract, #50)")]
fn unsupported_corrupt_map_course_storage_layout_returns_typed_error() {
    let env = Env::default();
    let contract_id = Address::generate(&env);
    let course_id = String::from_str(&env, "BAD-LAYOUT-MAP");
    let key = DataKey::Course(course_id);
    let mut bad_fields = Map::<Symbol, Val>::new(&env);
    bad_fields.set(Symbol::new(&env, "unknown_field"), 1u32.into_val(&env));

    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&key, &bad_fields);
        HamplardContract::migrate_course_record(&env, &key);
    });
}

// ============================================================
// migrate_course_storage edge cases (#943)
// ============================================================

use soroban_sdk::testutils::{Address as _, Events as _};

const NEW_FIELDS: [&str; 7] = [
    "total_refunded",
    "refund_count",
    "capacity_mode",
    "categories",
    "co_instructors",
    "certificates_revoked",
    "paused_by",
];

fn setup_migration_env() -> (Env, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let contract_id = env.register(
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
    (env, contract_id, admin)
}

/// A course whose newer fields all hold non-default values, so a migration
/// that wrongly resets them is detectable.
fn non_default_course(env: &Env, course_id: &String) -> Course {
    Course {
        id: course_id.clone(),
        instructor: Address::generate(env),
        price: 1_000_000,
        platform_fee_percent: 10,
        token: Address::generate(env),
        total_enrollments: 2,
        active_enrollments: 1,
        total_earned: 2_000_000,
        total_refunded: 400_000,
        refund_count: 1,
        status: CourseStatus::Active,
        created_at_ledger: 1,
        max_capacity: Some(10),
        capacity_mode: CapacityMode::Concurrent,
        enrollment_start_ledger: None,
        enrollment_expiry_ledgers: None,
        min_completion_ledgers: 0,
        version: 1,
        last_updated_ledger: 1,
        expires_at_ledger: None,
        content_hash: BytesN::from_array(env, &[0; 32]),
        max_certificates: None,
        certificates_issued: 3,
        certificates_revoked: 1,
        prerequisite_course_ids: Vec::new(env),
        archived_at_ledger: None,
        categories: Vec::from_array(env, [String::from_str(env, "legacy-category")]),
        co_instructors: Vec::new(env),
        paused_by: PausedBy::Admin,
    }
}

/// Serialise `course` to its stored map form and drop the listed fields.
fn course_fields_without(env: &Env, course: Course, removed: &[&str]) -> Map<Symbol, Val> {
    let value: Val = course.into_val(env);
    let mut fields = Map::<Symbol, Val>::try_from_val(env, &value).unwrap();
    for field in removed.iter() {
        fields.remove(Symbol::new(env, field));
    }
    fields
}

fn read_course(env: &Env, contract_id: &Address, key: &DataKey) -> Course {
    env.as_contract(contract_id, || {
        env.storage().persistent().get(key).unwrap()
    })
}

fn contract_event_count(env: &Env, contract_id: &Address) -> u32 {
    env.events()
        .all()
        .iter()
        .filter(|(contract, _, _)| contract == contract_id)
        .count() as u32
}

fn inconsistent_state() -> soroban_sdk::Error {
    soroban_sdk::Error::from_contract_error(Error::InconsistentState as u32)
}

#[test]
fn migrate_course_storage_upgrades_legacy_layout_with_defaults() {
    let (env, contract_id, admin) = setup_migration_env();
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "LEGACY-LAYOUT");
    let key = DataKey::Course(course_id.clone());
    let original = non_default_course(&env, &course_id);
    let legacy = course_fields_without(&env, original.clone(), &NEW_FIELDS);
    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&key, &legacy);
    });

    assert_eq!(client.try_migrate_course_storage(&admin, &course_id), Ok(Ok(())));

    let migrated = read_course(&env, &contract_id, &key);
    // Every missing field takes its default.
    assert_eq!(migrated.total_refunded, 0);
    assert_eq!(migrated.refund_count, 0);
    assert_eq!(migrated.capacity_mode, CapacityMode::Lifetime);
    assert!(migrated.categories.is_empty());
    assert!(migrated.co_instructors.is_empty());
    assert_eq!(migrated.certificates_revoked, 0);
    assert_eq!(migrated.paused_by, PausedBy::None);
    // Fields that were already present are untouched.
    assert_eq!(migrated.id, course_id);
    assert_eq!(migrated.instructor, original.instructor);
    assert_eq!(migrated.price, original.price);
    assert_eq!(migrated.total_enrollments, original.total_enrollments);
    assert_eq!(migrated.certificates_issued, original.certificates_issued);
    assert_eq!(contract_event_count(&env, &contract_id), 0);
}

#[test]
fn migrate_course_storage_is_noop_for_already_migrated_course() {
    let (env, contract_id, admin) = setup_migration_env();
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "ALREADY-MIGRATED");
    let key = DataKey::Course(course_id.clone());
    let original = non_default_course(&env, &course_id);
    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&key, &original);
    });

    // Repeating the call is safe and keeps the non-default values.
    for _ in 0..2 {
        assert_eq!(client.try_migrate_course_storage(&admin, &course_id), Ok(Ok(())));

        let after = read_course(&env, &contract_id, &key);
        assert_eq!(after.total_refunded, original.total_refunded);
        assert_eq!(after.refund_count, original.refund_count);
        assert_eq!(after.capacity_mode, CapacityMode::Concurrent);
        assert_eq!(after.categories, original.categories);
        assert_eq!(after.certificates_revoked, original.certificates_revoked);
        assert_eq!(after.paused_by, PausedBy::Admin);
        assert_eq!(contract_event_count(&env, &contract_id), 0);
    }
}

#[test]
fn migrate_course_storage_rejects_unknown_layout_with_inconsistent_state() {
    let (env, contract_id, admin) = setup_migration_env();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Stored value is not a course map at all.
    let not_a_map_id = String::from_str(&env, "UNKNOWN-NOT-A-MAP");
    let not_a_map_key = DataKey::Course(not_a_map_id.clone());
    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&not_a_map_key, &7u32);
    });
    assert_eq!(
        client.try_migrate_course_storage(&admin, &not_a_map_id),
        Err(Ok(inconsistent_state()))
    );
    let still_raw: u32 = env.as_contract(&contract_id, || {
        env.storage().persistent().get(&not_a_map_key).unwrap()
    });
    assert_eq!(still_raw, 7);

    // A map that lacks a field no migration default can supply.
    let no_id = String::from_str(&env, "UNKNOWN-NO-ID");
    let no_id_key = DataKey::Course(no_id.clone());
    let bad_fields = course_fields_without(
        &env,
        non_default_course(&env, &no_id),
        &["id", "total_refunded", "capacity_mode"],
    );
    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&no_id_key, &bad_fields);
    });
    assert_eq!(
        client.try_migrate_course_storage(&admin, &no_id),
        Err(Ok(inconsistent_state()))
    );
    let still_map: Map<Symbol, Val> = env.as_contract(&contract_id, || {
        env.storage().persistent().get(&no_id_key).unwrap()
    });
    assert!(!still_map.contains_key(Symbol::new(&env, "total_refunded")));
    assert_eq!(contract_event_count(&env, &contract_id), 0);
}

#[test]
fn migrate_course_storage_completes_partially_migrated_record() {
    let (env, contract_id, admin) = setup_migration_env();
    let client = HamplardContractClient::new(&env, &contract_id);
    let course_id = String::from_str(&env, "PARTIAL-MIGRATION");
    let key = DataKey::Course(course_id.clone());
    let original = non_default_course(&env, &course_id);
    // Some newer fields were already written; the rest are still missing.
    let partial = course_fields_without(
        &env,
        original.clone(),
        &["total_refunded", "refund_count", "paused_by", "co_instructors"],
    );
    env.as_contract(&contract_id, || {
        env.storage().persistent().set(&key, &partial);
    });

    assert_eq!(client.try_migrate_course_storage(&admin, &course_id), Ok(Ok(())));

    let migrated = read_course(&env, &contract_id, &key);
    // Missing fields are defaulted.
    assert_eq!(migrated.total_refunded, 0);
    assert_eq!(migrated.refund_count, 0);
    assert_eq!(migrated.paused_by, PausedBy::None);
    assert!(migrated.co_instructors.is_empty());
    // Already-present fields keep their non-default values.
    assert_eq!(migrated.capacity_mode, CapacityMode::Concurrent);
    assert_eq!(migrated.categories, original.categories);
    assert_eq!(migrated.certificates_revoked, original.certificates_revoked);
    assert_eq!(contract_event_count(&env, &contract_id), 0);
}
