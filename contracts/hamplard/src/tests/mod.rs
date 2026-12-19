// Shared test helpers and setup functions

use soroban_sdk::{Address, Env, String};
use crate::HamplardContractClient;

pub fn setup() -> (Env, Address, Address, Address, Address, Address, Address) {
    // Re-export setup from parent test module
    crate::test::setup()
}
