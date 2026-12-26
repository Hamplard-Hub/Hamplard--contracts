use super::*;

fn split(
    env: &Env,
    a: &Address,
    b: &Address,
    first: u32,
    second: u32,
) -> soroban_sdk::Vec<TreasuryShare> {
    soroban_sdk::vec![
        env,
        TreasuryShare {
            address: a.clone(),
            share_bps: first
        },
        TreasuryShare {
            address: b.clone(),
            share_bps: second
        }
    ]
}

fn seed_fees(env: &Env, contract: &Address, token_id: &Address, accrued: i128, funded: i128) {
    token::StellarAssetClient::new(env, token_id).mint(contract, &funded);
    env.as_contract(contract, || {
        env.storage().instance().set(
            &DataKey2::PlatformFeesAccumulated(token_id.clone()),
            &accrued,
        )
    });
}

#[test]
fn treasury_split_timelock_rounding_and_exact_total() {
    let (env, contract, token_id, admin, secondary, treasury, _) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let other = Address::generate(&env);
    let recipients = split(&env, &treasury, &other, 3333, 6667);
    client.update_treasury_split(&admin, &secondary, &recipients);
    let activation = client.get_pending_treasury().unwrap().effective_ledger;
    env.ledger()
        .with_mut(|l| l.sequence_number = activation - 1);
    assert_eq!(client.get_treasury_split().len(), 1);
    env.ledger().with_mut(|l| l.sequence_number = activation);
    assert_eq!(client.get_treasury_split(), recipients);
    seed_fees(&env, &contract, &token_id, 101, 101);
    client.sweep_platform_fees(&admin, &token_id);
    let token = token::Client::new(&env, &token_id);
    assert_eq!(token.balance(&treasury), 33);
    assert_eq!(token.balance(&other), 68);
    assert_eq!(token.balance(&contract), 0);
    assert_eq!(client.get_platform_fees_accumulated(&token_id), 0);
    assert!(client.get_pending_treasury().is_none());
    assert!(client.get_pending_treasury_split().is_none());
}

#[test]
fn treasury_split_failed_recipient_transfer_rolls_back_every_payment() {
    let (env, contract, token_id, admin, secondary, treasury, _) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let other = Address::generate(&env);
    client.update_treasury_split(
        &admin,
        &secondary,
        &split(&env, &treasury, &other, 5000, 5000),
    );
    let activation = client.get_pending_treasury().unwrap().effective_ledger;
    env.ledger().with_mut(|l| l.sequence_number = activation);
    // First 50-stroop transfer can succeed; second cannot. The whole invocation rolls back.
    seed_fees(&env, &contract, &token_id, 100, 50);
    assert!(client.try_sweep_platform_fees(&admin, &token_id).is_err());
    let token = token::Client::new(&env, &token_id);
    assert_eq!(token.balance(&treasury), 0);
    assert_eq!(token.balance(&other), 0);
    assert_eq!(token.balance(&contract), 50);
    assert_eq!(client.get_platform_fees_accumulated(&token_id), 100);
}

#[test]
fn treasury_split_invalid_lists_leave_no_pending_change() {
    let (env, contract, _, admin, secondary, treasury, _) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let other = Address::generate(&env);
    for recipients in [
        soroban_sdk::Vec::new(&env),
        split(&env, &treasury, &other, 4000, 5000),
        split(&env, &treasury, &other, 5001, 5000),
        split(&env, &treasury, &other, 0, 10000),
        split(&env, &treasury, &treasury, 5000, 5000),
        split(&env, &admin, &other, 5000, 5000),
        split(&env, &contract, &other, 5000, 5000),
    ] {
        assert_eq!(
            client.try_update_treasury_split(&admin, &secondary, &recipients),
            Err(Ok(soroban_sdk::Error::from_contract_error(
                Error::InvalidTreasury as u32
            )))
        );
        assert!(client.get_pending_treasury().is_none());
    }
    env.mock_auths(&[]);
    assert!(client
        .try_update_treasury_split(
            &admin,
            &secondary,
            &split(&env, &treasury, &other, 5000, 5000)
        )
        .is_err());
}

#[test]
fn treasury_split_cancel_and_legacy_update_share_pending_slot() {
    let (env, contract, _, admin, secondary, treasury, _) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    let other = Address::generate(&env);
    let recipients = split(&env, &treasury, &other, 5000, 5000);
    client.update_treasury_split(&admin, &secondary, &recipients);
    assert_eq!(
        client.try_update_treasury(&admin, &secondary, &other),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::TreasuryUpdatePending as u32
        )))
    );
    client.cancel_treasury_update(&admin, &secondary);
    assert!(client.get_pending_treasury_split().is_none());
    assert_eq!(client.get_treasury_split().len(), 1);
    client.update_treasury_split(&admin, &secondary, &recipients);
    let activation = client.get_pending_treasury().unwrap().effective_ledger;
    env.ledger().with_mut(|l| l.sequence_number = activation);
    client.update_treasury(&admin, &secondary, &other);
    let activation = client.get_pending_treasury().unwrap().effective_ledger;
    env.ledger().with_mut(|l| l.sequence_number = activation);
    assert_eq!(
        client.get_treasury_split(),
        soroban_sdk::vec![
            &env,
            TreasuryShare {
                address: other,
                share_bps: 10000
            }
        ]
    );
}

#[test]
fn treasury_split_large_balance_and_dust_math() {
    assert_eq!(HamplardContract::treasury_share_amount(1, 5000), 0);
    assert_eq!(
        HamplardContract::treasury_share_amount(i128::MAX, 10000),
        i128::MAX
    );
    assert_eq!(HamplardContract::treasury_share_amount(101, 3333), 33);
}
