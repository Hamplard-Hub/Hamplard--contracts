//! Indexed content commitments and per-attempt version receipts.
use crate::{Error, HamplardContract};
use soroban_sdk::{contracttype, BytesN, Env, String, Vec};

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct ContentRevision {
    pub version: u32,
    pub content_hash: BytesN<32>,
    /// Ledger when this commitment was recorded (not an inferred legacy date).
    pub recorded_at_ledger: u32,
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct EnrollmentContentVersions {
    /// None for an enrollment created before version receipts were introduced.
    pub enrolled_version: Option<u32>,
    pub completed_version: Option<u32>,
}

// Separate keys preserve the serialized Course/Enrollment layouts and the
// existing key enums. Enrollment references identify individual attempts.
#[contracttype]
#[derive(Clone)]
pub(crate) enum HistoryKey {
    ContentHistoryCount(String),
    ContentHistoryEntry(String, u32),
    EnrollmentContentVersions(String),
}

pub(crate) fn count(env: &Env, course_id: &String) -> u32 {
    let key = HistoryKey::ContentHistoryCount(course_id.clone());
    HamplardContract::extend_persistent_ttl_if_exists(env, &key);
    env.storage().persistent().get(&key).unwrap_or(0)
}

pub(crate) fn append(env: &Env, course_id: &String, hash: &BytesN<32>) -> u32 {
    let version = count(env, course_id)
        .checked_add(1)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(env, Error::ArithmeticOverflow));
    let entry = ContentRevision {
        version,
        content_hash: hash.clone(),
        recorded_at_ledger: env.ledger().sequence(),
    };
    HamplardContract::persist(
        env,
        &HistoryKey::ContentHistoryEntry(course_id.clone(), version),
        &entry,
    );
    HamplardContract::persist(
        env,
        &HistoryKey::ContentHistoryCount(course_id.clone()),
        &version,
    );
    version
}

/// Lazily capture a legacy course's current commitment before replacing it.
/// Earlier versions cannot be reconstructed and are never fabricated.
pub(crate) fn ensure_current(env: &Env, course_id: &String, hash: &BytesN<32>) -> u32 {
    let current = count(env, course_id);
    if current == 0 {
        append(env, course_id, hash)
    } else {
        current
    }
}

pub(crate) fn page(env: &Env, course_id: &String, offset: u32, limit: u32) -> Vec<ContentRevision> {
    let mut result = Vec::new(env);
    let total = count(env, course_id);
    let end = offset.saturating_add(limit.min(50)).min(total);
    if offset >= end {
        return result;
    }
    for version in (offset + 1)..=end {
        let key = HistoryKey::ContentHistoryEntry(course_id.clone(), version);
        HamplardContract::extend_persistent_ttl_if_exists(env, &key);
        if let Some(entry) = env.storage().persistent().get(&key) {
            result.push_back(entry);
        }
    }
    result
}

pub(crate) fn enrollment(env: &Env, reference: &String) -> Option<EnrollmentContentVersions> {
    let key = HistoryKey::EnrollmentContentVersions(reference.clone());
    HamplardContract::extend_persistent_ttl_if_exists(env, &key);
    env.storage().persistent().get(&key)
}

pub(crate) fn record_enrollment(env: &Env, reference: &String, version: u32) {
    HamplardContract::persist(
        env,
        &HistoryKey::EnrollmentContentVersions(reference.clone()),
        &EnrollmentContentVersions {
            enrolled_version: Some(version),
            completed_version: None,
        },
    );
}

pub(crate) fn record_completion(env: &Env, reference: &String, version: u32) {
    let mut receipt = enrollment(env, reference).unwrap_or(EnrollmentContentVersions {
        enrolled_version: None,
        completed_version: None,
    });
    receipt.completed_version = Some(version);
    HamplardContract::persist(
        env,
        &HistoryKey::EnrollmentContentVersions(reference.clone()),
        &receipt,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{contract, contractimpl, testutils::Ledger};

    #[contract]
    struct HistoryStorage;
    #[contractimpl]
    impl HistoryStorage {
        pub fn ping(_env: Env) {}
    }

    #[test]
    fn history_keeps_commitments_and_observation_ledgers() {
        let env = Env::default();
        let contract = env.register(HistoryStorage, ());
        env.as_contract(&contract, || {
            let id = String::from_str(&env, "course");
            let first = BytesN::from_array(&env, &[1; 32]);
            let second = BytesN::from_array(&env, &[2; 32]);
            env.ledger().with_mut(|l| l.sequence_number = 10);
            assert_eq!(ensure_current(&env, &id, &first), 1);
            env.ledger().with_mut(|l| l.sequence_number = 20);
            assert_eq!(ensure_current(&env, &id, &first), 1);
            assert_eq!(append(&env, &id, &second), 2);
            let history = page(&env, &id, 0, 50);
            assert_eq!(history.len(), 2);
            assert_eq!(
                history.get(0).unwrap(),
                ContentRevision {
                    version: 1,
                    content_hash: first,
                    recorded_at_ledger: 10,
                }
            );
            assert_eq!(
                history.get(1).unwrap(),
                ContentRevision {
                    version: 2,
                    content_hash: second,
                    recorded_at_ledger: 20,
                }
            );
            assert_eq!(count(&env, &String::from_str(&env, "other")), 0);
        });
    }

    #[test]
    fn history_pages_are_bounded_and_offsets_do_not_overflow() {
        let env = Env::default();
        env.cost_estimate().budget().reset_unlimited();
        let contract = env.register(HistoryStorage, ());
        env.as_contract(&contract, || {
            let id = String::from_str(&env, "course");
            let hash = BytesN::from_array(&env, &[1; 32]);
            for _ in 0..52 {
                append(&env, &id, &hash);
            }
            assert_eq!(page(&env, &id, 0, u32::MAX).len(), 50);
            let tail = page(&env, &id, 50, 50);
            assert_eq!(tail.len(), 2);
            assert_eq!(tail.get(0).unwrap().version, 51);
            assert!(page(&env, &id, 0, 0).is_empty());
            assert!(page(&env, &id, 52, 1).is_empty());
            assert!(page(&env, &id, u32::MAX, u32::MAX).is_empty());
        });
    }

    #[test]
    fn enrollment_and_completion_versions_are_per_attempt() {
        let env = Env::default();
        let contract = env.register(HistoryStorage, ());
        env.as_contract(&contract, || {
            let first = String::from_str(&env, "attempt-1");
            let second = String::from_str(&env, "attempt-2");
            record_enrollment(&env, &first, 1);
            record_completion(&env, &first, 3);
            record_enrollment(&env, &second, 4);
            assert_eq!(
                enrollment(&env, &first),
                Some(EnrollmentContentVersions {
                    enrolled_version: Some(1),
                    completed_version: Some(3),
                })
            );
            assert_eq!(
                enrollment(&env, &second),
                Some(EnrollmentContentVersions {
                    enrolled_version: Some(4),
                    completed_version: None,
                })
            );
            let legacy = String::from_str(&env, "legacy");
            assert_eq!(enrollment(&env, &legacy), None);
            record_completion(&env, &legacy, 5);
            assert_eq!(
                enrollment(&env, &legacy),
                Some(EnrollmentContentVersions {
                    enrolled_version: None,
                    completed_version: Some(5),
                })
            );
        });
    }
}
