use super::*;

fn reason_fixture() -> (Env, Address, Address, Address, String) {
    let (env, contract, token_id, admin, _, _, instructor) = setup();
    let client = HamplardContractClient::new(&env, &contract);
    register_and_approve_course(
        &env,
        &client,
        &token_id,
        &admin,
        &instructor,
        "REASONS",
        100,
    );
    let student = Address::generate(&env);
    token::StellarAssetClient::new(&env, &token_id).mint(&student, &1000);
    let course = String::from_str(&env, "REASONS");
    client.enroll(&student, &course, &i128::MAX);
    client.mark_completed(
        &admin,
        &student,
        &course,
        &Some(BytesN::from_array(&env, &[1; 32])),
    );
    let cert = String::from_str(&env, "CERT-REASONS");
    client.issue_certificate(
        &admin,
        &student,
        &course,
        &cert,
        &String::from_str(&env, "Reasons"),
        &get_enrollment_ref(&env, &client, &student, "REASONS"),
        &None,
        &None,
    );
    (env, contract, admin, student, cert)
}

#[test]
fn revocation_catalogue_variants_notes_and_events() {
    for reason in [
        RevocationReason::Plagiarism,
        RevocationReason::Error,
        RevocationReason::Fraud,
        RevocationReason::Other,
    ] {
        let (env, contract, admin, _, cert) = reason_fixture();
        let client = HamplardContractClient::new(&env, &contract);
        let note = Some(BytesN::from_array(&env, &[7; 32]));
        client.revoke_with_reason(&admin, &cert, &reason, &note);
        let details = RevocationDetails {
            reason: reason.clone(),
            note_hash: note.clone(),
        };
        assert_eq!(
            client.get_certificate_status(&cert).revocation,
            Some(details.clone())
        );
        env.as_contract(&contract, || {
            assert_eq!(
                env.storage().persistent().get::<_, RevocationDetails>(
                    &DataKey2::CertificateRevocationDetails(cert.clone())
                ),
                Some(details)
            );
        });
        let event = env
            .events()
            .all()
            .iter()
            .find(|(_, topics, _)| {
                topics.get(0) == Some(Symbol::new(&env, "revocation_reason").into_val(&env))
            })
            .unwrap();
        let payload: (RevocationReason, Option<BytesN<32>>) = event.2.try_into_val(&env).unwrap();
        assert_eq!(payload, (reason, note));
    }
}

#[test]
fn revocation_catalogue_legacy_fallback_and_unknown_status() {
    let (env, contract, admin, _, cert) = reason_fixture();
    let client = HamplardContractClient::new(&env, &contract);
    assert_eq!(client.get_certificate_status(&cert).revocation, None);
    assert_eq!(
        client.get_certificate_status(&String::from_str(&env, "MISSING")),
        CertificateStatusView {
            status: CertificateStatus::NotFound,
            revocation: None
        }
    );
    client.revoke_certificate(
        &admin,
        &cert,
        &String::from_str(&env, "historic custom reason"),
    );
    env.as_contract(&contract, || {
        env.storage()
            .persistent()
            .remove(&DataKey2::CertificateRevocationDetails(cert.clone()))
    });
    assert_eq!(
        client.get_certificate_status(&cert).revocation,
        Some(RevocationDetails {
            reason: RevocationReason::Other,
            note_hash: None
        })
    );
}

#[test]
fn revocation_catalogue_unauthorized_and_duplicate_preserve_metadata() {
    let (env, contract, admin, _, cert) = reason_fixture();
    let client = HamplardContractClient::new(&env, &contract);
    assert_eq!(
        client.try_revoke_with_reason(
            &Address::generate(&env),
            &cert,
            &RevocationReason::Fraud,
            &None
        ),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            Error::Unauthorized as u32
        )))
    );
    assert_eq!(client.get_certificate_status(&cert).revocation, None);
    client.revoke_with_reason(&admin, &cert, &RevocationReason::Error, &None);
    assert!(client
        .try_revoke_with_reason(&admin, &cert, &RevocationReason::Fraud, &None)
        .is_err());
    assert_eq!(
        client
            .get_certificate_status(&cert)
            .revocation
            .unwrap()
            .reason,
        RevocationReason::Error
    );
}

#[test]
fn revocation_catalogue_overturned_challenge_clears_metadata() {
    let (env, contract, admin, student, cert) = reason_fixture();
    let client = HamplardContractClient::new(&env, &contract);
    client.revoke_with_reason(&admin, &cert, &RevocationReason::Plagiarism, &None);
    client.challenge_revocation(&student, &cert);
    assert_eq!(
        client.get_certificate_status(&cert).status,
        CertificateStatus::Disputed
    );
    client.resolve_revocation_challenge(&admin, &cert, &false);
    assert_eq!(
        client.get_certificate_status(&cert),
        CertificateStatusView {
            status: CertificateStatus::Valid,
            revocation: None
        }
    );
    env.as_contract(&contract, || {
        assert!(!env
            .storage()
            .persistent()
            .has(&DataKey2::CertificateRevocationDetails(cert.clone())))
    });
}
