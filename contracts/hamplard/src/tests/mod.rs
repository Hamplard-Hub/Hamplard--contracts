// Shared test helpers and setup functions

use soroban_sdk::{Address, Env, String};
use crate::HamplardContractClient;

use super::*;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Events, Ledger as _, MockAuth, MockAuthInvoke},
    token, Address, BytesN, Env, IntoVal, String, Symbol, TryIntoVal, Val,
};
use std::format;

pub fn setup() -> (Env, Address, Address, Address, Address, Address, Address) {
    // Re-export setup from parent test module
    crate::test::setup()
}

mod fees;

#[test]
fn test_register_course_custom_fee() {
    let (env, contract_id, token_id, _admin, sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-MAKEUP-001"),
        &100_000_000,
        &token_id,
        &30u32, // custom 30% platform fee
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );

    let course = client
        .get_course(&String::from_str(&env, "COURSE-MAKEUP-001"))
        .unwrap();
    assert_eq!(course.platform_fee_percent, 30);
}

#[test]
fn test_enroll_uses_registered_course_fee_when_default_fee_changes() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let price: i128 = 1_000_000_000;

    // Register course with default fee (0 means use platform default)
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-FEE-UPDATE-001"),
        &price,
        &token_id,
        &0u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    assert_eq!(client.get_platform_fee(&admin), 20);

    // Update platform default fee - enrollments should now use the new fee
    client.update_default_fee(&admin, &35u32);
    assert_eq!(client.get_platform_fee(&admin), 35);

    client.approve_course(&admin, &String::from_str(&env, "COURSE-FEE-UPDATE-001"));
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });
    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-FEE-UPDATE-001"),
        &i128::MAX,
    );

    // Platform fee should now be 35% (new default), not 20%
    let platform_share = price * 35 / 100;
    let instructor_share = price - platform_share;

    assert_eq!(token_client.balance(&treasury), platform_share);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        instructor_share,
    );
}

#[test]
fn test_enroll_fee_honors_registered_override_as_floor() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let price: i128 = 1_000_000_000;

    // Register course with custom 40% fee
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-CUSTOM-FEE"),
        &price,
        &token_id,
        &40u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    assert_eq!(client.get_platform_fee(&admin), 20);

    // Lower the platform default fee to 10% — the course's explicit 40%
    // override remains the floor, so it is still what gets charged.
    client.update_default_fee(&admin, &10u32);
    assert_eq!(client.get_platform_fee(&admin), 10);

    client.approve_course(&admin, &String::from_str(&env, "COURSE-CUSTOM-FEE"));
    // Advance past the registration ledger so enroll()'s same-ledger guard
    // doesn't reject this enrollment.
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    let course_id = String::from_str(&env, "COURSE-CUSTOM-FEE");
    let quote = client.quote_enrollment(&course_id, &student);
    let platform_share = price * 40 / 100;
    let instructor_share = price - platform_share;
    assert_eq!(quote, (price, platform_share, instructor_share));

    client.enroll(&student, &course_id, &i128::MAX);

    // Platform fee should be 40% (registered override), not 10% (live
    // default): the rate validated at register_course() is the rate charged.
    assert_eq!(token_client.balance(&treasury), platform_share);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        instructor_share,
    );
    let enrollment = client
        .get_enrollment(&student, &student, &course_id)
        .unwrap();
    assert_eq!(enrollment.platform_amount, quote.1);
    assert_eq!(enrollment.instructor_amount, quote.2);
}

#[test]
fn test_batch_enroll_honors_registered_override_as_floor() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let price: i128 = 1_000_000_000;

    // Register course with custom 40% fee
    client.register_course(
        &instructor,
        &String::from_str(&env, "COURSE-BATCH-OVERRIDE"),
        &price,
        &token_id,
        &40u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.update_default_fee(&admin, &10u32);
    client.approve_course(&admin, &String::from_str(&env, "COURSE-BATCH-OVERRIDE"));

    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    let mut course_ids = soroban_sdk::Vec::new(&env);
    course_ids.push_back(String::from_str(&env, "COURSE-BATCH-OVERRIDE"));
    client.batch_enroll(&student, &course_ids, &i128::MAX);

    let platform_share = price * 40 / 100;
    let instructor_share = price - platform_share;
    assert_eq!(token_client.balance(&treasury), platform_share);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        instructor_share,
    );
}

#[test]
fn test_re_enroll_honors_registered_override_as_floor() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &100_000_000_000);

    let price: i128 = 1_000_000_000;
    let course_id = String::from_str(&env, "COURSE-RE-OVERRIDE");

    // Register course with custom 40% fee
    client.register_course(
        &instructor,
        &course_id,
        &price,
        &token_id,
        &40u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.update_default_fee(&admin, &10u32);
    client.approve_course(&admin, &course_id);

    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "re-override")),
    );

    let treasury_before = token_client.balance(&treasury);
    client.re_enroll(&student, &course_id, &i128::MAX);

    let platform_share = price * 40 / 100;
    assert_eq!(
        token_client.balance(&treasury) - treasury_before,
        platform_share,
        "re-enrollment must honor registered fee override floor"
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #25)")]
fn test_enroll_fee_overflow() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Choose a price large enough that price * 100 would overflow i128.
    // register_course now enforces a sane price range, so we register with
    // a valid price and then patch storage directly to simulate a course
    // that somehow ended up with an out-of-range price, to exercise the
    // overflow guard inside enroll_internal itself.
    let overflow_price: i128 = i128::MAX / 100 + 1;
    let course_id = String::from_str(&env, "COURSE-OVERFLOW-001");

    // register with custom 100% platform fee to force multiplication by 100
    client.register_course(
        &instructor,
        &course_id,
        &100_000_000i128,
        &token_id,
        &100u32,
        &None,
        &BytesN::from_array(&env, &[1u8; 32]),
        &soroban_sdk::Vec::new(&env),
    );
    client.approve_course(&admin, &course_id);

    let course_key = DataKey::Course(course_id.clone());
    env.as_contract(&contract_id, || {
        let mut course: Course = env.storage().persistent().get(&course_key).unwrap();
        course.price = overflow_price;
        env.storage().persistent().set(&course_key, &course);
    });
    env.ledger().with_mut(|l| {
        l.sequence_number += 1;
    });

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &overflow_price);

    // Update default fee to 100% to ensure the fee calculation uses the higher value
    client.update_default_fee(&admin, &100u32);

    // This enroll should panic due to overflow in fee calculation
    client.enroll(&student, &course_id, &i128::MAX);
}

#[test]
fn test_update_platform_fee() {
    let (env, contract_id, _, admin, sec_admin, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    assert_eq!(client.get_platform_fee(&admin), 20);
    client.update_default_fee(&admin, &25u32);
    assert_eq!(client.get_platform_fee(&admin), 25);
}

#[test]
fn test_remove_approved_token_clears_fee_configs_and_reports_course_token() {
    let (env, contract_id, token_id, admin, _sec_admin, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let other_token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    client.add_approved_token(&admin, &other_token);

    client.set_fee_config(&admin, &token_id, &1_500u32);
    client.set_arbitration_fee_config(&admin, &token_id, &2_000_000i128);
    client.set_fee_config(&admin, &other_token, &2_500u32);
    client.set_arbitration_fee_config(&admin, &other_token, &3_000_000i128);

    let course_id = String::from_str(&env, "COURSE-REMOVED-TOKEN");
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-REMOVED-TOKEN",
        500_000_000,
    );

    client.remove_approved_token(&admin, &token_id);

    assert!(!client.is_token_approved(&token_id));
    assert_eq!(client.get_fee_config(&token_id).fee_bps, 2_000);
    assert_eq!(
        client.get_arbitration_fee_config(&token_id).fee_per_case,
        0
    );
    assert_eq!(client.get_fee_config(&other_token).fee_bps, 2_500);
    assert_eq!(
        client
            .get_arbitration_fee_config(&other_token)
            .fee_per_case,
        3_000_000
    );

    let course = client.get_course(&course_id).unwrap();
    assert_eq!(course.token, token_id);
    let (event_admin, event_token): (Address, Address) =
        last_event_val(&env, &contract_id, "token_removed_from_whitelist")
            .try_into_val(&env)
            .unwrap();
    assert_eq!(event_admin, admin);
    assert_eq!(event_token, token_id);
}

// ============================================================
// RISK PREVIEW, CERTIFICATE, EVIDENCE & READ AUTH TESTS (#225, #226, #227, #228)
// ============================================================

// ============================================================
// #498 — RISK-BASED FEE PRICING COVERAGE
// ============================================================

/// Risk pricing is off unless explicitly enabled: configured surcharges must
/// stay inert and the quote must fall back to the base per-token fee.
#[test]
fn test_risk_pricing_disabled_ignores_configured_surcharges() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);

    // Surcharges are configured, but pricing was never enabled.
    client.set_risk_fee_config(&admin, &500u32, &500_000_000i128, &700u32, &900u32);
    assert!(
        !client.is_risk_config_enabled(),
        "risk pricing must default to disabled"
    );

    // 100 USDC — well above the 50 USDC large-payment threshold.
    let payment: i128 = 1_000_000_000;

    let score = client.calculate_risk_score(&student, &token_id, &payment);
    assert_eq!(
        score.score, 0,
        "disabled pricing must not score the payment"
    );
    assert_eq!(
        score.surcharge_bps, 0,
        "disabled pricing must not add a surcharge"
    );

    let quote = client.get_effective_fee_for_payment(&student, &token_id, &payment);
    assert_eq!(quote.risk_surcharge_bps, 0);
    assert_eq!(
        quote.effective_fee_bps, quote.base_fee_bps,
        "effective fee must equal the base fee while pricing is disabled"
    );
    assert_eq!(
        quote.platform_fee,
        payment * quote.base_fee_bps as i128 / 10_000
    );
}

/// Enabling pricing makes a payment above the configured threshold carry the
/// large-payment surcharge, and the preview must reflect it.
#[test]
fn test_risk_pricing_enabled_applies_large_payment_surcharge() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);

    client.set_risk_fee_config(&admin, &500u32, &500_000_000i128, &700u32, &900u32);
    client.set_risk_config_enabled(&admin, &true);
    assert!(client.is_risk_config_enabled());

    let payment: i128 = 1_000_000_000;
    let score = client.calculate_risk_score(&student, &token_id, &payment);
    assert_eq!(score.score, 30, "large payment contributes 30 to the score");
    assert_eq!(score.surcharge_bps, 500);

    let quote = client.get_effective_fee_for_payment(&student, &token_id, &payment);
    assert_eq!(quote.base_fee_bps, 2000, "platform default fee is 20%");
    assert_eq!(quote.risk_surcharge_bps, 500);
    assert_eq!(quote.effective_fee_bps, 2500);
    assert_eq!(quote.platform_fee, payment * 2500 / 10_000);
}

/// A payment at or below the threshold gets no surcharge even when pricing is
/// enabled — only the base fee applies.
#[test]
fn test_risk_pricing_below_threshold_charges_base_fee_only() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);

    client.set_risk_fee_config(&admin, &500u32, &500_000_000i128, &700u32, &900u32);
    client.set_risk_config_enabled(&admin, &true);

    // Exactly at the threshold is not "above" it.
    let at_threshold: i128 = 500_000_000;
    let score = client.calculate_risk_score(&student, &token_id, &at_threshold);
    assert_eq!(score.score, 0);
    assert_eq!(score.surcharge_bps, 0);

    let quote = client.get_effective_fee_for_payment(&student, &token_id, &at_threshold);
    assert_eq!(quote.risk_surcharge_bps, 0);
    assert_eq!(quote.effective_fee_bps, quote.base_fee_bps);
}

/// Base fee plus surcharge is clamped at 100%: the platform can never be
/// credited more than the payment, and the instructor share floors at zero.
#[test]
fn test_risk_pricing_effective_fee_capped_at_10000_bps() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    // 20% base + 90% surcharge = 11000 bps, which must clamp to 10000.
    client.set_risk_fee_config(&admin, &9000u32, &500_000_000i128, &0u32, &0u32);
    client.set_risk_config_enabled(&admin, &true);

    let student = Address::generate(&env);
    let price: i128 = 1_000_000_000;
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-RISK-CAP",
        price,
    );

    let quote = client.get_effective_fee_for_payment(&student, &token_id, &price);
    assert_eq!(quote.base_fee_bps, 2000);
    assert_eq!(quote.risk_surcharge_bps, 9000);
    assert_eq!(
        quote.effective_fee_bps, 10000,
        "effective fee must be capped at 100%"
    );
    assert_eq!(quote.platform_fee, price, "the whole payment is the fee");

    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-RISK-CAP"),
        &i128::MAX,
    );

    // The clamp holds end-to-end: treasury takes everything, instructor nothing.
    assert_eq!(token_client.balance(&treasury), price);
    assert_eq!(client.get_instructor_earnings(&instructor, &token_id), 0);
}

/// A surcharge actually charged at enrollment emits `risk_fee_applied` with the
/// same breakdown the quote returned.
#[test]
fn test_risk_fee_applied_event_emitted_on_enroll() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_risk_fee_config(&admin, &500u32, &500_000_000i128, &700u32, &900u32);
    client.set_risk_config_enabled(&admin, &true);

    let student = Address::generate(&env);
    let price: i128 = 1_000_000_000;
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-RISK-EVENT",
        price,
    );

    let quote = client.get_effective_fee_for_payment(&student, &token_id, &price);
    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-RISK-EVENT"),
        &i128::MAX,
    );

    let mut applied_events = 0u32;
    for (contract, topics, data) in env.events().all().iter() {
        if contract != contract_id {
            continue;
        }
        let sym: Symbol = topics.get(0).unwrap().try_into_val(&env).unwrap();
        if sym != Symbol::new(&env, "risk_fee_applied") {
            continue;
        }
        applied_events += 1;
        let applied: RiskFeeApplied = data.try_into_val(&env).unwrap();
        assert_eq!(applied, quote, "the event must carry the charged breakdown");
        assert_eq!(applied.risk_surcharge_bps, 500);
    }

    assert_eq!(
        applied_events, 1,
        "exactly one risk_fee_applied event per surcharged enrollment"
    );
}

/// No surcharge means no `risk_fee_applied` event — the signal stays meaningful.
#[test]
fn test_risk_fee_applied_event_absent_without_surcharge() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    let price: i128 = 1_000_000_000;
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-RISK-QUIET",
        price,
    );

    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-RISK-QUIET"),
        &i128::MAX,
    );

    for (contract, topics, _data) in env.events().all().iter() {
        if contract != contract_id {
            continue;
        }
        let sym: Symbol = topics.get(0).unwrap().try_into_val(&env).unwrap();
        assert_ne!(
            sym,
            Symbol::new(&env, "risk_fee_applied"),
            "no surcharge was applied, so no risk_fee_applied event is allowed"
        );
    }
}

#[test]
fn test_resolve_risk_flags_reads_enrollment_and_token_state() {
    let (env, contract_id, token_id, admin, _, _, _) = setup();
    let student = Address::generate(&env);

    assert_eq!(
        env.as_contract(&contract_id, || {
            HamplardContract::resolve_risk_flags(&env, &student, &token_id)
        }),
        (true, false),
    );

    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_token_btc_eth(&admin, &token_id, &true);
    assert_eq!(
        env.as_contract(&contract_id, || {
            HamplardContract::resolve_risk_flags(&env, &student, &token_id)
        }),
        (true, true),
    );

    env.as_contract(&contract_id, || {
        env.storage()
            .persistent()
            .set(&DataKey::StudentEnrollmentCount(student.clone()), &1u32);
    });
    assert_eq!(
        env.as_contract(&contract_id, || {
            HamplardContract::resolve_risk_flags(&env, &student, &token_id)
        }),
        (false, true),
    );
}

#[test]
#[should_panic(expected = "large_payment_threshold cannot be negative")]
fn test_set_risk_fee_config_rejects_negative_threshold() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_risk_fee_config(&admin, &500u32, &-1i128, &0u32, &0u32);
}

#[test]
#[should_panic(expected = "unauthorized: set_risk_config_enabled - caller is not admin")]
fn test_set_risk_config_enabled_requires_admin() {
    let (env, contract_id, token_id, _admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_risk_config_enabled(&instructor, &true);
}

#[test]
#[should_panic(expected = "unauthorized: set_risk_fee_config - caller is not admin")]
fn test_set_risk_fee_config_requires_admin() {
    let (env, contract_id, token_id, _admin, _sec_admin, _treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_risk_fee_config(&instructor, &500u32, &500_000_000i128, &0u32, &0u32);
}

#[test]
fn test_fee_preview_matches_actual_enroll_deduction() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    // Large-payment surcharge of 5% applies to payments above 50 USDC.
    client.set_risk_config_enabled(&admin, &true);
    client.set_risk_fee_config(&admin, &500u32, &500_000_000i128, &700u32, &900u32);

    let student = Address::generate(&env);
    let price: i128 = 1_000_000_000;
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-FEE-PREVIEW",
        price,
    );

    // Quotes are derived from on-chain state for this student and token —
    // callers can no longer pass their own risk flags.
    let risk = client.calculate_risk_score(&student, &token_id, &price);
    let preview = client.get_effective_fee_for_payment(&student, &token_id, &price);
    assert_eq!(preview.risk_surcharge_bps, risk.surcharge_bps);
    assert_eq!(
        client.do_complete_payment(&student, &token_id, &price),
        preview
    );

    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-FEE-PREVIEW"),
        &i128::MAX,
    );

    // The preview must equal what enroll() actually deducted.
    assert_eq!(token_client.balance(&treasury), preview.platform_fee);
    assert_eq!(
        client.get_instructor_earnings(&instructor, &token_id),
        price - preview.platform_fee,
        "instructor balance should reflect price minus preview fee"
    );
}

#[test]
#[should_panic(expected = "payment_amount cannot be negative")]
fn test_get_effective_fee_for_payment_rejects_negative_amount() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);

    client.get_effective_fee_for_payment(&student, &token_id, &-1_000_000_000i128);
}

fn panic_payload_text(payload: &(dyn std::any::Any + Send)) -> std::string::String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        return std::string::String::from(*message);
    }
    if let Some(message) = payload.downcast_ref::<std::string::String>() {
        return message.clone();
    }
    std::string::String::new()
}

#[test]
fn test_issue456_quote_and_deduction_panic_identically_on_overflow() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);

    client.set_fee_config(&admin, &token_id, &10000u32);
    let overflow_amount = i128::MAX / 10000 + 1;

    let quote_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.get_effective_fee_for_payment(&student, &token_id, &overflow_amount)
    }));
    let deduction_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        env.as_contract(&contract_id, || {
            HamplardContract::deduct_fee(&env, &token_id, overflow_amount, None, false, false)
        })
    }));

    let quote_panic = quote_result.expect_err("quote must fail on fee overflow");
    let deduction_panic = deduction_result.expect_err("deduction must fail on fee overflow");
    let quote_text = panic_payload_text(quote_panic.as_ref());
    let deduction_text = panic_payload_text(deduction_panic.as_ref());
    let shared_panic = "overflow computing platform fee";

    // Public contract calls wrap the contract panic in a HostError envelope,
    // while a direct internal call surfaces the panic payload itself. Both
    // must still carry the exact same contract-level panic message.
    assert!(
        quote_text.contains(shared_panic),
        "unexpected quote panic: {quote_text}"
    );
    assert!(
        deduction_text.contains(shared_panic),
        "unexpected deduction panic: {deduction_text}"
    );
}

#[test]
fn test_set_fee_config_accepts_an_approved_token() {
    let (env, contract_id, token_id, admin, _, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_fee_config(&admin, &token_id, &750u32);

    assert_eq!(client.get_fee_config(&token_id).fee_bps, 750);
}

#[test]
fn test_set_fee_config_rejects_an_unapproved_token() {
    let (env, contract_id, _, admin, _, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let unapproved_token = Address::generate(&env);

    assert!(client
        .try_set_fee_config(&admin, &unapproved_token, &750u32)
        .is_err());
}

#[test]
fn test_issue456_course_override_overflow_uses_shared_guard() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // The live token fee is low enough that the base fee multiplication is
    // safe, but a 100% course override is not. The override must go through
    // the same overflow guard rather than a separate fee calculation.
    client.set_fee_config(&admin, &token_id, &100u32);
    let overflow_amount = i128::MAX / 10000 + 1;

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        env.as_contract(&contract_id, || {
            HamplardContract::deduct_fee(
                &env,
                &token_id,
                overflow_amount,
                Some(10000u32),
                false,
                false,
            )
        })
    }));

    let panic = result.expect_err("override fee overflow must panic");
    let panic_text = panic_payload_text(panic.as_ref());
    assert!(
        panic_text.contains("overflow computing platform fee"),
        "unexpected override panic: {panic_text}"
    );
}

// ============================================================
// ISSUE #175 — update_default_fee must reject same-value updates
// ============================================================

#[test]
#[should_panic(expected = "Error(Contract, #5)")]
fn test_update_default_fee_rejects_same_value() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    // Platform was initialised with 20% — calling with 20 again must panic.
    client.update_default_fee(&admin, &20u32);
}

#[test]
fn test_update_default_fee_accepts_different_value() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.update_default_fee(&admin, &15u32);
    client.update_default_fee(&admin, &25u32);
}

// ============================================================
// #499 — ARBITRATION FEE CONFIG COVERAGE
// ============================================================

/// The fee config reads as zero before an admin ever sets it, so callers can
/// rely on `get_arbitration_fee_config()` without an unwrap.
// ============================================================
// #368 — PLATFORM FEE ACCUMULATION AND SWEEP
// ============================================================

/// Enrollment accumulates the platform fee in-contract instead of
/// transferring it to the treasury immediately (one transfer, not two).
#[test]
fn test_enrollment_accumulates_platform_fee_instead_of_transferring() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    let price: i128 = 1_000_000_000;
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &price);

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-FEE-ACCUM-368",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-FEE-ACCUM-368");

    let treasury_before = token::Client::new(&env, &token_id).balance(&treasury);

    // Enroll: full price leaves student, platform fee stays in contract.
    client.enroll(&student, &course_id, &i128::MAX);

    // Treasury must NOT have received anything yet.
    let treasury_after = token::Client::new(&env, &token_id).balance(&treasury);
    assert_eq!(
        treasury_after, treasury_before,
        "treasury should not receive fees until sweep"
    );

    // The accumulated fee must equal 20 % of the price (setup uses 20 % fee).
    let expected_fee = price * 20 / 100;
    assert_eq!(
        client.get_platform_fees_accumulated(&token_id),
        expected_fee,
        "accumulated fee mismatch"
    );
}

/// sweep_platform_fees sends exactly the accrued amount to the treasury.
#[test]
fn test_sweep_platform_fees_sends_accrued_amount_to_treasury() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    let price: i128 = 1_000_000_000;
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &(price * 3));

    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-FEE-SWEEP-368",
        price,
    );
    let course_id = String::from_str(&env, "COURSE-FEE-SWEEP-368");

    // Two enrollments accumulate fees.
    client.enroll(&student, &course_id, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course_id,
        &Some(evidence_hash(&env, "s368")),
    );
    client.re_enroll(&student, &course_id, &i128::MAX);

    let expected_fee = price * 20 / 100 * 2; // two enrollments at 20 %
    assert_eq!(
        client.get_platform_fees_accumulated(&token_id),
        expected_fee
    );

    let treasury_before = token::Client::new(&env, &token_id).balance(&treasury);

    // Any caller (here admin) can sweep.
    client.sweep_platform_fees(&admin, &token_id);

    let treasury_after = token::Client::new(&env, &token_id).balance(&treasury);
    assert_eq!(
        treasury_after - treasury_before,
        expected_fee,
        "sweep amount mismatch"
    );

    // Accumulator resets to zero after sweep.
    assert_eq!(client.get_platform_fees_accumulated(&token_id), 0);
}
#[test]
fn test_risk_rules_all_combinations_and_threshold_boundary() {
    let config = RiskFeeConfig {
        large_payment_threshold: 100,
        large_payment_surcharge_bps: 11,
        new_customer_surcharge_bps: 23,
        btc_eth_surcharge_bps: 47,
    };
    // Explicit expected values keep the test independent of the rule implementation.
    let cases = [
        (100, false, false, (0, 0)),
        (101, false, false, (30, 11)),
        (100, true, false, (40, 23)),
        (100, false, true, (30, 47)),
        (101, true, false, (70, 34)),
        (101, false, true, (60, 58)),
        (100, true, true, (70, 70)),
        (101, true, true, (100, 81)),
        (i128::MIN, false, false, (0, 0)),
        (i128::MAX, true, true, (100, 81)),
    ];
    for (amount, new_customer, btc_eth, expected) in cases {
        assert_eq!(
            risk_surcharge(true, Some(&config), amount, new_customer, btc_eth),
            expected
        );
    }
}

#[test]
fn test_risk_rules_config_gating_and_saturating_surcharges() {
    let config = RiskFeeConfig {
        large_payment_threshold: 0,
        large_payment_surcharge_bps: u32::MAX,
        new_customer_surcharge_bps: 1,
        btc_eth_surcharge_bps: u32::MAX,
    };
    assert_eq!(risk_surcharge(true, None, i128::MAX, true, true), (0, 0));
    assert_eq!(risk_surcharge(false, None, i128::MAX, true, true), (0, 0));
    assert_eq!(
        risk_surcharge(false, Some(&config), i128::MAX, true, true),
        (0, 0)
    );
    assert_eq!(
        risk_surcharge(true, Some(&config), 1, true, true),
        (100, u32::MAX)
    );
}

#[test]
fn test_risk_defaults_and_overflow_match_fee_deduction() {
    let (env, contract_id, token_id, admin, _, _, _) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let student = Address::generate(&env);
    let amount = 1_000_000_000_001i128;

    // Enabling risk without storing a config must not activate the getter's defaults.
    client.set_risk_config_enabled(&admin, &true);
    let missing = client.calculate_risk_score(&student, &token_id, &amount);
    assert_eq!((missing.score, missing.surcharge_bps), (0, 0));
    let default_quote = client.get_effective_fee_for_payment(&student, &token_id, &amount);
    assert_eq!(default_quote.risk_surcharge_bps, 0);
    assert_eq!(
        env.as_contract(&contract_id, || {
            HamplardContract::deduct_fee(&env, &token_id, amount, None, false, false)
        }),
        (
            amount - default_quote.platform_fee,
            default_quote.platform_fee
        )
    );

    client.set_risk_fee_config(&admin, &u32::MAX, &0, &1, &u32::MAX);
    let risk = client.calculate_risk_score(&student, &token_id, &amount);
    assert_eq!((risk.score, risk.surcharge_bps), (30, u32::MAX));
    let quote = client.get_effective_fee_for_payment(&student, &token_id, &amount);
    assert_eq!(quote.risk_surcharge_bps, u32::MAX);
    assert_eq!(quote.effective_fee_bps, 10_000);
    assert_eq!(quote.platform_fee, amount);
    assert_eq!(
        env.as_contract(&contract_id, || {
            HamplardContract::deduct_fee(&env, &token_id, amount, None, false, false)
        }),
        (0, amount)
    );

    client.set_risk_config_enabled(&admin, &false);
    assert_eq!(
        client.calculate_risk_score(&student, &token_id, &amount),
        missing
    );
    assert_eq!(
        client.get_effective_fee_for_payment(&student, &token_id, &amount),
        default_quote
    );
}

// ============================================================
// ISSUE #303 — update_default_fee Soroban event auditability
// ============================================================

#[test]
fn test_update_default_fee_emits_event_with_old_and_new_fee_and_ledger() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    // Initial platform fee is 20%
    assert_eq!(client.get_platform_fee(&admin), 20u32);

    let ledger_before = env.ledger().sequence();
    client.update_default_fee(&admin, &35u32);

    assert!(has_event(&env, &contract_id, "default_fee_updated"));
    let (old_fee, new_fee, event_admin, event_ledger): (u32, u32, Address, u32) =
        last_event_val(&env, &contract_id, "default_fee_updated")
            .try_into_val(&env)
            .unwrap();

    assert_eq!(old_fee, 20u32);
    assert_eq!(new_fee, 35u32);
    assert_eq!(event_admin, admin);
    assert_eq!(event_ledger, ledger_before);
    assert_eq!(client.get_platform_fee(&admin), 35u32);

    // Subsequent fee change from 35% to 10%
    let ledger_second = env.ledger().sequence();
    client.update_default_fee(&admin, &10u32);

    let (old_fee2, new_fee2, event_admin2, event_ledger2): (u32, u32, Address, u32) =
        last_event_val(&env, &contract_id, "default_fee_updated")
            .try_into_val(&env)
            .unwrap();

    assert_eq!(old_fee2, 35u32);
    assert_eq!(new_fee2, 10u32);
    assert_eq!(event_admin2, admin);
    assert_eq!(event_ledger2, ledger_second);
    assert_eq!(client.get_platform_fee(&admin), 10u32);
}

// ============================================================
// ISSUES #258, #302, #304, #305 — Auditable Events & Fee Preview Tests
// ============================================================

#[test]
fn test_do_complete_payment_and_preview_payment_fee_are_read_only() {
    let (env, contract_id, token_id, _admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let student = Address::generate(&env);
    let initial_balance = 1_000_000_000i128;
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &initial_balance);

    // Call preview_payment_fee
    let preview = client.preview_payment_fee(&student, &token_id, &500_000_000i128);
    assert_eq!(preview.payment_amount, 500_000_000i128);

    // Call do_complete_payment
    let preview2 = client.do_complete_payment(&student, &token_id, &500_000_000i128);
    assert_eq!(preview2.payment_amount, 500_000_000i128);

    // Verify student token balance remains unchanged
    let balance = token::Client::new(&env, &token_id).balance(&student);
    assert_eq!(balance, initial_balance);
}

#[test]
fn test_update_default_fee_emits_fee_updated_event() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    let ledger_before = env.ledger().sequence();
    client.update_default_fee(&admin, &15u32);

    let events = env.events().all();
    let mut found_fee_updated = false;

    for (contract, topics, data) in events.iter() {
        if contract != contract_id {
            continue;
        }
        let topic0 = topics.get(0).unwrap();
        let sym: Symbol = topic0.try_into_val(&env).unwrap();

        if sym == Symbol::new(&env, "FeeUpdated") {
            found_fee_updated = true;
            // Payload: (old_fee, new_fee, admin, ledger)
            let (old_fee, new_fee, event_admin, event_ledger): (u32, u32, Address, u32) =
                data.try_into_val(&env).unwrap();
            assert_eq!(old_fee, 20u32);
            assert_eq!(new_fee, 15u32);
            assert_eq!(event_admin, admin);
            assert_eq!(event_ledger, ledger_before);
        }
    }

    assert!(
        found_fee_updated,
        "FeeUpdated event must be emitted by update_default_fee"
    );
}



// RISK FEE CONFIG BOUNDS (#455)

#[test]
fn test_set_risk_fee_config_accepts_valid_and_boundary_values() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_risk_fee_config(&admin, &500u32, &500_000_000i128, &700u32, &900u32);

    // Default fee is 20% (2000 bps): 2000 + 8000 == 10000 is the exact limit.
    client.set_risk_fee_config(&admin, &8000u32, &0i128, &0u32, &0u32);
    client.set_risk_fee_config(&admin, &3000u32, &0i128, &2000u32, &3000u32);
}

#[test]
#[should_panic(expected = "large_payment_surcharge_bps cannot exceed 10000")]
fn test_set_risk_fee_config_rejects_large_payment_surcharge_above_max() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_risk_fee_config(&admin, &10_001u32, &0i128, &0u32, &0u32);
}

#[test]
#[should_panic(expected = "new_customer_surcharge_bps cannot exceed 10000")]
fn test_set_risk_fee_config_rejects_new_customer_surcharge_above_max() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_risk_fee_config(&admin, &0u32, &0i128, &10_001u32, &0u32);
}

#[test]
#[should_panic(expected = "btc_eth_surcharge_bps cannot exceed 10000")]
fn test_set_risk_fee_config_rejects_btc_eth_surcharge_above_max() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_risk_fee_config(&admin, &0u32, &0i128, &0u32, &10_001u32);
}

#[test]
#[should_panic(expected = "fee plus risk surcharges cannot exceed 10000 bps")]
fn test_set_risk_fee_config_rejects_combined_total_above_max() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    // 2000 (default fee) + 8001 = 10001 bps.
    client.set_risk_fee_config(&admin, &4000u32, &0i128, &2000u32, &2001u32);
}

#[test]
fn test_update_default_fee_rechecks_risk_surcharge_limit() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_risk_fee_config(&admin, &8000u32, &0i128, &0u32, &0u32);

    assert!(client.try_update_default_fee(&admin, &21u32).is_err());
    assert_eq!(client.get_platform_fee(&admin), 20);
}

#[test]
fn test_set_fee_config_rechecks_risk_surcharge_limit() {
    let (env, contract_id, token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    client.set_risk_fee_config(&admin, &6000u32, &0i128, &1000u32, &1000u32);
    client.set_fee_config(&admin, &token_id, &2000u32);

    assert!(client
        .try_set_fee_config(&admin, &token_id, &2001u32)
        .is_err());
    assert_eq!(client.get_fee_config(&token_id).fee_bps, 2000);
}

#[test]
fn test_set_risk_fee_config_rejected_values_leave_config_unchanged() {
    let (env, contract_id, _token_id, admin, _sec_admin, _treasury, _instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);

    client.set_risk_fee_config(&admin, &500u32, &500_000_000i128, &700u32, &900u32);
    assert!(client
        .try_set_risk_fee_config(&admin, &10_001u32, &0i128, &0u32, &0u32)
        .is_err());
    assert!(client
        .try_set_risk_fee_config(&admin, &4000u32, &0i128, &2000u32, &2001u32)
        .is_err());

    env.as_contract(&contract_id, || {
        let cfg = HamplardContract::get_risk_fee_config(env.clone());
        assert_eq!(cfg.large_payment_surcharge_bps, 500);
        assert_eq!(cfg.new_customer_surcharge_bps, 700);
        assert_eq!(cfg.btc_eth_surcharge_bps, 900);
    });
}

/// After a treasury update matures, enrollments route fees to the new treasury
/// even when finalize_treasury_update() was never explicitly called — the lazy
/// promotion inside read_treasury() handles it transparently.
#[test]
fn test_enroll_routes_fee_to_new_treasury_after_effective_ledger() {
    let (env, contract_id, token_id, admin, sec_admin, old_treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);

    let price: i128 = 1_000_000_000;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "COURSE-TREASURY-LAZY",
        price,
    );

    let new_treasury = Address::generate(&env);
    client.update_treasury(&admin, &sec_admin, &new_treasury);

    // Advance past the effective_ledger
    env.ledger().with_mut(|l| {
        l.sequence_number += 100;
    });

    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &10_000_000_000);
    client.enroll(
        &student,
        &String::from_str(&env, "COURSE-TREASURY-LAZY"),
        &i128::MAX,
    );

    let platform_fee = price * 20 / 100;
    assert_eq!(
        token_client.balance(&old_treasury),
        0,
        "old treasury must receive nothing"
    );
    assert_eq!(
        token_client.balance(&new_treasury),
        platform_fee,
        "new treasury must receive the fee"
    );

    // The lazy promotion inside enroll() must also have emitted treasury_activated
    let activated = env.events().all().iter().any(|(contract, topics, _)| {
        if contract != contract_id {
            return false;
        }
        let sym: Symbol = topics.get(0).unwrap().try_into_val(&env).unwrap();
        sym == Symbol::new(&env, "treasury_activated")
    });
    assert!(
        activated,
        "treasury_activated must be emitted by the lazy promotion path"
    );
}

#[test]
fn test_platform_fees_collected_tracks_enrollments_and_refunds() {
    let (env, contract_id, token_id, admin, _sec_admin, treasury, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract_id);
    let token_admin_client = token::StellarAssetClient::new(&env, &token_id);

    assert_eq!(client.get_platform_fees_collected(&token_id), 0);

    let course_id = String::from_str(&env, "FEE-TRACK-1");
    let price = 100_000_000i128;
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "FEE-TRACK-1",
        price,
    );

    let student1 = Address::generate(&env);
    let student2 = Address::generate(&env);
    token_admin_client.mint(&student1, &price);
    token_admin_client.mint(&student2, &price);

    client.enroll(&student1, &course_id, &i128::MAX);
    let fee_one = client.get_platform_fees_collected(&token_id);
    assert!(fee_one > 0);

    client.enroll(&student2, &course_id, &i128::MAX);
    assert_eq!(client.get_platform_fees_collected(&token_id), fee_one * 2);

    // Fund refund reserve and process a full refund for student1
    token_admin_client.mint(&treasury, &fee_one);
    client.fund_refund_reserve(&treasury, &token_id, &fee_one);
    client.request_refund(&student1, &course_id);
    client.process_refund(&admin, &student1, &course_id, &true, &None);

    assert_eq!(client.get_platform_fees_collected(&token_id), fee_one);
}

mod refunds;
mod course_lifecycle;

mod enrollment;#![cfg(test)]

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
extern crate std;

// ============================================================
// TEST HELPERS
// ============================================================

#[contract]
struct NonReceivableInstructorContract;

#[contractimpl]
impl NonReceivableInstructorContract {
    pub fn ping(_env: Env) {}
}
