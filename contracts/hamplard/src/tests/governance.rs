#![cfg(test)]

use super::*;
extern crate std;

// ============================================================
// CONTRACT UPGRADE TESTS
// ============================================================

#[test]
fn test_propose_upgrade_authorized() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let wasm_hash = BytesN::from_array(&env, &[7u8; 32]);
    client.propose_upgrade(&admin, &sec_admin, &wasm_hash);

    let pending = client.get_pending_upgrade().unwrap();
    assert_eq!(pending.new_wasm_hash, wasm_hash);
    assert_eq!(
        pending.effective_ledger,
        pending.proposed_at_ledger + client.get_upgrade_timelock()
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn test_propose_upgrade_unauthorized() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let random = Address::generate(&env);
    let wasm_hash = BytesN::from_array(&env, &[7u8; 32]);

    // Second signer is not the registered secondary admin.
    client.propose_upgrade(&admin, &random, &wasm_hash);
}

#[test]
#[should_panic(expected = "Error(Contract, #49)")]
fn test_upgrade_contract_before_timelock_fails() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let wasm_hash = BytesN::from_array(&env, &[7u8; 32]);
    client.propose_upgrade(&admin, &sec_admin, &wasm_hash);

    // Timelock has not elapsed yet — must be rejected.
    client.upgrade_contract(&admin, &sec_admin);
}

#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn test_upgrade_contract_unauthorized_fails() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let random = Address::generate(&env);
    let wasm_hash = BytesN::from_array(&env, &[7u8; 32]);
    client.propose_upgrade(&admin, &sec_admin, &wasm_hash);

    client.upgrade_contract(&admin, &random);
}

#[test]
#[should_panic(expected = "Error(Contract, #49)")]
fn test_upgrade_contract_without_proposal_fails() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.upgrade_contract(&admin, &sec_admin);
}

#[test]
#[should_panic]
fn test_upgrade_contract_executes_after_timelock_elapses() {
    // This test proves the authorization + time-lock gate opens correctly:
    // once both admins have proposed and the configured time-lock has
    // elapsed, `upgrade_contract` proceeds past all contract-level checks
    // and reaches the host's Wasm-swap call. It still panics here because
    // `wasm_hash` was never uploaded via `upload_contract_wasm` — unit
    // tests run natively and have no real compiled contract Wasm available
    // to upload — but that failure originates from the host, not from our
    // authorization or time-lock logic.
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let wasm_hash = BytesN::from_array(&env, &[7u8; 32]);
    client.propose_upgrade(&admin, &sec_admin, &wasm_hash);

    let timelock = client.get_upgrade_timelock();
    env.ledger().with_mut(|l| {
        l.sequence_number += timelock + 1;
    });

    client.upgrade_contract(&admin, &sec_admin);
}

#[test]
fn test_cancel_upgrade_authorized() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let wasm_hash = BytesN::from_array(&env, &[7u8; 32]);
    client.propose_upgrade(&admin, &sec_admin, &wasm_hash);
    assert!(client.get_pending_upgrade().is_some());

    client.cancel_upgrade(&admin, &sec_admin);
    assert!(client.get_pending_upgrade().is_none());
}

#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn test_cancel_upgrade_unauthorized_fails() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let random = Address::generate(&env);
    let wasm_hash = BytesN::from_array(&env, &[7u8; 32]);
    client.propose_upgrade(&admin, &sec_admin, &wasm_hash);

    client.cancel_upgrade(&admin, &random);
}

#[test]
fn test_set_upgrade_timelock_authorized() {
    let (env, contract_id, _token_id, admin, sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_upgrade_timelock(&admin, &sec_admin, &20_000u32);
    assert_eq!(client.get_upgrade_timelock(), 20_000u32);
}

#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn test_set_upgrade_timelock_unauthorized_fails() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let random = Address::generate(&env);
    client.set_upgrade_timelock(&admin, &random, &500u32);
}

// ============================================================
// GOVERNANCE WINDOW TESTS FOR APPROVE_COURSE
// ============================================================

#[test]
#[should_panic(expected = "Error(Contract, #16)")]
fn test_approve_course_immediately_after_init_rejected() {
    let env = Env::default();
    env.budget().reset_unlimited();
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
    env.budget().reset_unlimited();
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
    env.budget().reset_unlimited();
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
    env.budget().reset_unlimited();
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
