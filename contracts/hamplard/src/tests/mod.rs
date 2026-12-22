#![cfg(test)]

// Re-export everything from the parent crate so sub-modules can reach all
// contract types, constants, and the generated client with a single
// `use super::*;`.
pub use super::*;
extern crate std;

pub use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Events, Ledger as _, MockAuth, MockAuthInvoke},
    token, Address, BytesN, Env, IntoVal, String, Symbol, TryIntoVal, Val, Vec,
};
pub use std::format;

// ============================================================
// SHARED TEST HELPERS
// ============================================================

#[contract]
pub struct NonReceivableInstructorContract;

#[contractimpl]
impl NonReceivableInstructorContract {
    pub fn ping(_env: Env) {}
}

pub fn setup() -> (Env, Address, Address, Address, Address, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    // Heavy suites (50-course batch enrollments, catalog pagination sweeps)
    // exceed the default test budget; tests assert behavior, not metering.
    env.budget().reset_unlimited();

    let admin = Address::generate(&env);
    let sec_admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let instructor = Address::generate(&env);
    let student = Address::generate(&env);

    // Deploy and atomically initialize contract via __constructor
    let contract_id = env.register(
        HamplardContract,
        (
            &admin, &sec_admin, &treasury, &20u32, &50u32, &1000u32, &17_280u32,
        ), // 20% fee, 50 courses max, 1000-ledger refund window, 17280-ledger revocation challenge period
    );

    // Deploy mock USDC token
    let token_admin = Address::generate(&env);
    let token_id = env
        .register_stellar_asset_contract_v2(token_admin.clone())
        .address();
    let token_client = token::StellarAssetClient::new(&env, &token_id);

    // Fund student with 10,000 USDC (100_000_000_000 stroops)
    token_client.mint(&student, &100_000_000_000);

    let client = HamplardContractClient::new(&env, &contract_id);
    client.add_approved_token(&admin, &token_id);

    (
        env,
        contract_id,
        token_id,
        admin,
        sec_admin,
        treasury,
        instructor,
    )
}

#[track_caller]
pub fn assert_only_auths(env: &Env, expected: &[Address]) {
    let auths = env.auths();
    assert_eq!(
        auths.len(),
        expected.len(),
        "unexpected auth count: expected {} signer(s), got {}",
        expected.len(),
        auths.len()
    );
    for expected_address in expected {
        assert!(
            auths.iter().any(|(address, _)| address == expected_address),
            "missing expected auth for {:?}",
            expected_address
        );
    }
}



pub fn register_and_approve_course(
    env: &Env,
    client: &HamplardContractClient,
    token_id: &Address,
    admin: &Address,
    instructor: &Address,
    course_id: &str,
    price: i128,
) {
    client.register_course(
        instructor,
        &String::from_str(env, course_id),
        &price,
        token_id,
        &0u32, // use platform default fee
        &None,
        &BytesN::from_array(env, &[1u8; 32]),
        &soroban_sdk::Vec::new(env),
    );
    // Advance past the registration ledger so enroll()'s same-ledger guard
    // doesn't reject enrollments that happen right after this helper returns.
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });
    client.approve_course(admin, &String::from_str(env, course_id));
}

/// Fund the refund reserve for `token_id` from a fresh funder, as the treasury
/// would in production. Refunds draw the platform-fee share from this reserve.
pub fn fund_refund_reserve_for_test(
    env: &Env,
    client: &HamplardContractClient,
    token_id: &Address,
    amount: i128,
) {
    let funder = Address::generate(env);
    token::StellarAssetClient::new(env, token_id).mint(&funder, &amount);
    client.fund_refund_reserve(&funder, token_id, &amount);
}

/// Get the enrollment reference for a student/course pair.
/// The enrollment reference is generated on-chain during enrollment
/// and is used by issue_certificate to look up the enrollment.
pub fn evidence_hash(env: &Env, value: &str) -> BytesN<32> {
    let mut bytes = [0u8; 32];
    let input = value.as_bytes();
    for (idx, b) in input.iter().enumerate() {
        if idx < 32 {
            bytes[idx] = *b;
        }
    }
    BytesN::from_array(env, &bytes)
}

pub fn get_enrollment_ref(
    env: &Env,
    client: &HamplardContractClient,
    student: &Address,
    course_id: &str,
) -> String {
    let enrollment = client
        .get_enrollment(student, student, &String::from_str(env, course_id))
        .unwrap();
    enrollment.enrollment_ref
}

pub fn next_solvency_random(seed: &mut u64) -> u64 {
    *seed = (*seed)
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1);
    *seed
}

pub fn assert_token_solvency(
    env: &Env,
    client: &HamplardContractClient,
    contract_id: &Address,
    token_id: &Address,
    instructors: &[Address],
    students: &[Address],
    course_ids: &[String],
    operation: &str,
) {
    let mut liabilities = 0i128;
    for instructor in instructors {
        liabilities = liabilities
            .checked_add(client.get_instructor_earnings(instructor, token_id))
            .expect("instructor liability sum overflow");
    }

    for student in students {
        for course_id in course_ids {
            if let Some(case) = client.get_arbitration_case(student, course_id) {
                if case.status == DisputeStatus::Open {
                    assert_eq!(case.token, *token_id);
                    liabilities = liabilities
                        .checked_add(case.fee_paid)
                        .expect("arbitration liability sum overflow");
                }
            }
        }
    }

    let contract_balance = token::Client::new(env, token_id).balance(contract_id);
    assert!(
        contract_balance >= liabilities,
        "token insolvency after {operation}: contract balance {contract_balance}, liabilities {liabilities}"
    );
}

/// Returns true if an event with the given topic-0 symbol was emitted
/// by `contract_id`.
pub fn has_event(env: &Env, contract_id: &Address, name: &str) -> bool {
    env.events().all().iter().any(|(contract, topics, _)| {
        if contract != *contract_id {
            return false;
        }
        let sym: Symbol = topics.get(0).unwrap().try_into_val(env).unwrap();
        sym == Symbol::new(env, name)
    })
}

/// Returns the data payload of the most recent event named `name` emitted
/// by `contract_id`, as a raw `Val` for the caller to decode via
/// `.try_into_val(&env)`. Panics if no such event was found.
pub fn last_event_val(env: &Env, contract_id: &Address, name: &str) -> Val {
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

macro_rules! invoke_with_auth {
    ($env:expr, $client:expr, $contract:expr, $signer:expr, $fn_name:literal, $args:expr, $method:ident($($arg:expr),* $(,)?)) => {{
        let args = ($args).into_val($env);
        let invoke = MockAuthInvoke {
            contract: $contract,
            fn_name: $fn_name,
            args,
            sub_invokes: &[],
        };
        let auth = MockAuth {
            address: $signer,
            invoke: &invoke,
        };
        $client.mock_auths(&[auth]).$method($($arg),*);
    }};
}

macro_rules! invoke_with_auths {
    ($env:expr, $client:expr, $contract:expr, $signers:expr, $fn_name:literal, $args:expr, $method:ident($($arg:expr),* $(,)?)) => {{
        let args = ($args).into_val($env);
        let invoke = MockAuthInvoke {
            contract: $contract,
            fn_name: $fn_name,
            args,
            sub_invokes: &[],
        };
        let auths: std::vec::Vec<MockAuth> = $signers
            .iter()
            .map(|address| MockAuth {
                address: *address,
                invoke: &invoke,
            })
            .collect();
        $client.mock_auths(&auths).$method($($arg),*);
    }};
}

pub(crate) use invoke_with_auth;
pub(crate) use invoke_with_auths;

pub mod admin;
pub mod moderator;
pub mod governance;
