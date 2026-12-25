use crate::*;

#[contractimpl]
impl HamplardContract {
    /// Admin sets or updates the per-token fee configuration.
    /// `fee_bps` (0-10000): e.g. 2000 = 20%, 500 = 5%, 0 = free.
    pub fn set_fee_config(env: Env, admin: Address, token: Address, fee_bps: u32) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_fee_config");

        if fee_bps > 10000 {
            panic!("fee_bps cannot exceed 10000");
        }

        let config = FeeConfig { fee_bps };
        env.storage()
            .instance()
            .set(&DataKey::FeeConfig(token.clone()), &config);

        env.events().publish(
            (Symbol::new(&env, "fee_config_updated"), admin.clone()),
            (token, fee_bps),
        );
    }

    /// Get the per-token fee configuration. Returns the platform default
    /// (converted to bps) if no per-token override has been set.
    pub fn get_fee_config(env: Env, token: Address) -> FeeConfig {
        // Prefer a per-token override; fall back to the platform default
        // fee percentage (stored as `DefaultFee`) converted to basis points.
        if let Some(cfg) = env
            .storage()
            .instance()
            .get::<DataKey, FeeConfig>(&DataKey::FeeConfig(token))
        {
            cfg
        } else {
            let default_pct: u32 = env
                .storage()
                .instance()
                .get(&DataKey::DefaultFee)
                .unwrap_or(20u32);
            FeeConfig {
                fee_bps: default_pct
                    .checked_mul(100)
                    .expect("DefaultFee out of expected range [0, 100]: overflow would indicate validation bug"),
            }
        }
    }

    /// Admin sets the arbitration fee configuration — the minimum fee
    /// (in stroops) required to escalate a dispute to arbitration.
    pub fn set_arbitration_fee_config(env: Env, admin: Address, fee_per_case: i128) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_arbitration_fee_config");

        if fee_per_case < 0 {
            panic!("fee_per_case cannot be negative");
        }

        let config = ArbitrationFeeConfig { fee_per_case };
        env.storage()
            .instance()
            .set(&DataKey::ArbitrationFeeConfig, &config);

        env.events().publish(
            (
                Symbol::new(&env, "arbitration_fee_config_updated"),
                admin.clone(),
            ),
            fee_per_case,
        );
    }

    /// Get the current arbitration fee configuration.
    pub fn get_arbitration_fee_config(env: Env) -> ArbitrationFeeConfig {
        env.storage()
            .instance()
            .get(&DataKey::ArbitrationFeeConfig)
            .unwrap_or(ArbitrationFeeConfig { fee_per_case: 0 })
    }

    /// Admin enables or disables risk-based fee surcharge pricing.
    pub fn set_risk_config_enabled(env: Env, admin: Address, enabled: bool) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_risk_config_enabled");
        env.storage()
            .instance()
            .set(&DataKey::RiskConfigEnabled, &enabled);

        env.events().publish(
            (Symbol::new(&env, "risk_config_toggled"), admin.clone()),
            enabled,
        );
    }

    /// Check if risk-based fee pricing is enabled.
    pub fn is_risk_config_enabled(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::RiskConfigEnabled)
            .unwrap_or(false)
    }

    /// Admin sets the risk fee configuration — parameters that determine
    /// surcharges based on payment size, customer history, and currency.
    pub fn set_risk_fee_config(
        env: Env,
        admin: Address,
        large_payment_surcharge_bps: u32,
        large_payment_threshold: i128,
        new_customer_surcharge_bps: u32,
        btc_eth_surcharge_bps: u32,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin, "set_risk_fee_config");

        if large_payment_threshold < 0 {
            panic!("large_payment_threshold cannot be negative");
        }

        let config = RiskFeeConfig {
            large_payment_surcharge_bps,
            large_payment_threshold,
            new_customer_surcharge_bps,
            btc_eth_surcharge_bps,
        };
        env.storage()
            .instance()
            .set(&DataKey::RiskFeeConfig, &config);

        env.events().publish(
            (Symbol::new(&env, "risk_fee_config_updated"), admin.clone()),
            (
                large_payment_surcharge_bps,
                large_payment_threshold,
                new_customer_surcharge_bps,
                btc_eth_surcharge_bps,
            ),
        );
    }

    /// Get the current risk fee configuration.
    pub fn get_risk_fee_config(env: &Env) -> RiskFeeConfig {
        env.storage()
            .instance()
            .get(&DataKey::RiskFeeConfig)
            .unwrap_or(RiskFeeConfig {
                large_payment_surcharge_bps: 0,
                large_payment_threshold: 1_000_000_000_000, // $100k
                new_customer_surcharge_bps: 0,
                btc_eth_surcharge_bps: 0,
            })
    }

    /// Calculate a risk score and surcharge for a student's payment in `token`.
    ///
    /// The `is_new_customer` / `is_btc_eth` risk flags are derived from
    /// on-chain state via `resolve_risk_flags()` — the same helper that
    /// enroll()/re_enroll() use — rather than trusted from the caller, so
    /// the preview always matches what enrollment actually charges.
    ///
    /// # Arguments
    /// - `student` — the student who would make the payment
    /// - `token` — the payment token address
    /// - `payment_amount` — the payment amount in stroops
    ///
    /// Returns a `RiskScore` with score (0-100) and surcharge_bps to add.
    pub fn calculate_risk_score(
        env: Env,
        student: Address,
        token: Address,
        payment_amount: i128,
    ) -> RiskScore {
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(&env, &student, &token);
        Self::risk_score_internal(&env, payment_amount, is_new_customer, is_btc_eth)
    }

    /// Calculate the effective fee for a student's payment, applying
    /// risk-based surcharges exactly as `deduct_fee()` does at enrollment.
    ///
    /// # Arguments
    /// - `student` — the student who would make the payment
    /// - `token` — the token address (for per-token fee config)
    /// - `payment_amount` — the payment amount in stroops
    ///
    /// Returns a `RiskFeeApplied` struct with the full fee breakdown.
    pub fn get_effective_fee_for_payment(
        env: Env,
        student: Address,
        token: Address,
        payment_amount: i128,
    ) -> RiskFeeApplied {
        let (is_new_customer, is_btc_eth) = Self::resolve_risk_flags(&env, &student, &token);
        Self::compute_fee_breakdown(&env, &token, payment_amount, is_new_customer, is_btc_eth)
    }

    /// Complete a payment with a risk assessment.
    /// This is a helper that calculates the fee breakdown for a given
    /// payment and returns the `RiskFeeApplied` result.
    pub fn do_complete_payment(
        env: Env,
        student: Address,
        token: Address,
        payment_amount: i128,
    ) -> RiskFeeApplied {
        Self::get_effective_fee_for_payment(env, student, token, payment_amount)
    }
}

impl HamplardContract {
    /// Single source of truth for the `(is_new_customer, is_btc_eth)` risk
    /// flags applied to a student's payment in `token`. Used by both the fee
    /// previews and enroll()/re_enroll(), so a quote can never diverge from
    /// the actual charge.
    ///
    /// The contract does not yet persist per-student enrollment history or a
    /// BTC/ETH classification for tokens, so enrollment has always charged
    /// both flags as `false`. When that state is added, it must be read here
    /// so previews and enrollment pick it up together.
    pub(crate) fn resolve_risk_flags(
        _env: &Env,
        _student: &Address,
        _token: &Address,
    ) -> (bool, bool) {
        (false, false)
    }

    /// Computes the risk score and total surcharge (bps) for a payment.
    /// Surcharges only apply when risk pricing is enabled and a
    /// `RiskFeeConfig` has been stored.
    pub(crate) fn risk_score_internal(
        env: &Env,
        payment_amount: i128,
        is_new_customer: bool,
        is_btc_eth: bool,
    ) -> RiskScore {
        let enabled: bool = env
            .storage()
            .instance()
            .get(&DataKey::RiskConfigEnabled)
            .unwrap_or(false);
        let config: Option<RiskFeeConfig> = env.storage().instance().get(&DataKey::RiskFeeConfig);

        let config = match config {
            Some(config) if enabled => config,
            _ => {
                return RiskScore {
                    score: 0,
                    surcharge_bps: 0,
                }
            }
        };

        let mut score: u32 = 0;
        let mut surcharge_bps: u32 = 0;

        // Large payment surcharge
        if payment_amount > config.large_payment_threshold {
            score = score.saturating_add(30);
            surcharge_bps = surcharge_bps.saturating_add(config.large_payment_surcharge_bps);
        }

        // New customer surcharge
        if is_new_customer {
            score = score.saturating_add(40);
            surcharge_bps = surcharge_bps.saturating_add(config.new_customer_surcharge_bps);
        }

        // BTC/ETH surcharge
        if is_btc_eth {
            score = score.saturating_add(30);
            surcharge_bps = surcharge_bps.saturating_add(config.btc_eth_surcharge_bps);
        }

        RiskScore {
            score,
            surcharge_bps,
        }
    }

    /// Computes the full fee breakdown for a payment: per-token base fee
    /// (falling back to `DefaultFee`) plus any risk surcharge, capped at
    /// 100%. Shared by `deduct_fee()` and `get_effective_fee_for_payment()`.
    pub(crate) fn compute_fee_breakdown(
        env: &Env,
        token: &Address,
        payment_amount: i128,
        is_new_customer: bool,
        is_btc_eth: bool,
    ) -> RiskFeeApplied {
        let configured_fee_bps = Self::get_fee_config(env.clone(), token.clone()).fee_bps;
        let base_fee_bps = configured_fee_bps;

        if payment_amount <= 0 {
            return RiskFeeApplied {
                payment_amount,
                base_fee_bps,
                risk_surcharge_bps: 0,
                effective_fee_bps: base_fee_bps,
                platform_fee: 0,
                course_id: String::from_str(env, ""),
                student: env.current_contract_address(),
            };
        }

        let risk_surcharge_bps =
            Self::risk_score_internal(env, payment_amount, is_new_customer, is_btc_eth)
                .surcharge_bps;

        let effective_fee_bps = base_fee_bps.saturating_add(risk_surcharge_bps).min(10000);
        let platform_fee = Self::compute_fee_amount(env, payment_amount, effective_fee_bps);

        RiskFeeApplied {
            payment_amount,
            base_fee_bps,
            risk_surcharge_bps,
            effective_fee_bps,
            platform_fee,
            course_id: String::from_str(env, ""),
            student: env.current_contract_address(),
        }
    }
}
