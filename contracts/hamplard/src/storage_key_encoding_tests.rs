extern crate std;

use super::{DataKey, DataKey2};
use soroban_sdk::{Bytes, Env, String};

#[test]
fn storage_key_xdr_encoding_is_stable() {
    let env = Env::default();
    let keys = [
        (
            "DataKey::Course",
            env.to_xdr(&DataKey::Course(String::from_str(&env, "course-1"))),
            "0000001000000001000000020000000f00000006436f7572736500000000000e00000008636f757273652d31",
        ),
        (
            "DataKey::Admin",
            env.to_xdr(&DataKey::Admin),
            "0000001000000001000000010000000f0000000541646d696e000000",
        ),
        (
            "DataKey::CourseFailureCount",
            env.to_xdr(&DataKey::CourseFailureCount(String::from_str(
                &env,
                "failure-1",
            ))),
            "0000001000000001000000020000000f00000012436f757273654661696c757265436f756e7400000000000e000000096661696c7572652d31000000",
        ),
        (
            "DataKey2::MaxPendingCoursesPerInstructor",
            env.to_xdr(&DataKey2::MaxPendingCoursesPerInstructor),
            "0000001000000001000000010000000f0000001e4d617850656e64696e67436f7572736573506572496e7374727563746f720000",
        ),
        (
            "DataKey2::CourseTerms",
            env.to_xdr(&DataKey2::CourseTerms(
                String::from_str(&env, "course-1"),
                7,
            )),
            "0000001000000001000000030000000f0000000b436f757273655465726d73000000000e00000008636f757273652d310000000300000007",
        ),
        (
            "DataKey2::CourseCount",
            env.to_xdr(&DataKey2::CourseCount),
            "0000001000000001000000010000000f0000000b436f75727365436f756e7400",
        ),
    ];

    for (name, actual, expected_hex) in keys {
        assert_eq!(
            actual,
            Bytes::from_slice(&env, &decode_hex(expected_hex)),
            "{name} XDR changed"
        );
    }
}

fn decode_hex(hex: &str) -> std::vec::Vec<u8> {
    hex.as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()
        })
        .collect()
}
