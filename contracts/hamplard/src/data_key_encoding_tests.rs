use soroban_sdk::{xdr::ToXdr, Address, Bytes, Env, String};

use crate::{DataKey, DataKey2};

fn bytes_to_hex(bytes: &Bytes) -> std::string::String {
    let mut out = std::string::String::with_capacity(bytes.len() as usize * 2);
    for b in bytes.iter() {
        out.push_str(&std::format!("{:02x}", b));
    }
    out
}

/// Regression test locking the on-chain XDR encoding of a fixed list of
/// `DataKey` and `DataKey2` variants.
///
/// If this test fails, a storage key variant was renamed, moved, or had its
/// payload types altered, which would silently orphan deployed on-chain data.
#[test]
fn test_data_key_xdr_encoding_regression() {
    let env = Env::default();
    let addr = Address::from_str(
        &env,
        "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4",
    );
    let course_id = String::from_str(&env, "course-1");
    let cert_id = String::from_str(&env, "cert-1");

    let cases: [(&str, Bytes, &str); 12] = [
        (
            "DataKey::Admin",
            DataKey::Admin.to_xdr(&env),
            "0000001000000001000000010000000f0000000541646d696e000000",
        ),
        (
            "DataKey::Treasury",
            DataKey::Treasury.to_xdr(&env),
            "0000001000000001000000010000000f000000085472656173757279",
        ),
        (
            "DataKey::Course",
            DataKey::Course(course_id.clone()).to_xdr(&env),
            "0000001000000001000000020000000f00000006436f7572736500000000000e00000008636f757273652d31",
        ),
        (
            "DataKey::Enrollment",
            DataKey::Enrollment(addr.clone(), course_id.clone()).to_xdr(&env),
            "0000001000000001000000030000000f0000000a456e726f6c6c6d656e740000000000120000000100000000000000000000000000000000000000000000000000000000000000000000000e00000008636f757273652d31",
        ),
        (
            "DataKey::Certificate",
            DataKey::Certificate(cert_id).to_xdr(&env),
            "0000001000000001000000020000000f0000000b4365727469666963617465000000000e00000006636572742d310000",
        ),
        (
            "DataKey::CourseFailureCount",
            DataKey::CourseFailureCount(course_id.clone()).to_xdr(&env),
            "0000001000000001000000020000000f00000012436f757273654661696c757265436f756e7400000000000e00000008636f757273652d31",
        ),
        (
            "DataKey2::MaxPendingCoursesPerInstructor",
            DataKey2::MaxPendingCoursesPerInstructor.to_xdr(&env),
            "0000001000000001000000010000000f0000001e4d617850656e64696e67436f7572736573506572496e7374727563746f720000",
        ),
        (
            "DataKey2::ApprovedTokenList",
            DataKey2::ApprovedTokenList.to_xdr(&env),
            "0000001000000001000000010000000f00000011417070726f766564546f6b656e4c697374000000",
        ),
        (
            "DataKey2::CourseTerms",
            DataKey2::CourseTerms(course_id, 1).to_xdr(&env),
            "0000001000000001000000030000000f0000000b436f757273655465726d73000000000e00000008636f757273652d310000000300000001",
        ),
        (
            "DataKey2::CourseIndex",
            DataKey2::CourseIndex(0).to_xdr(&env),
            "0000001000000001000000020000000f0000000b436f75727365496e646578000000000300000000",
        ),
        (
            "DataKey2::CourseCount",
            DataKey2::CourseCount.to_xdr(&env),
            "0000001000000001000000010000000f0000000b436f75727365436f756e7400",
        ),
        (
            "DataKey2::InstructorCourseIndex",
            DataKey2::InstructorCourseIndex(addr, 0).to_xdr(&env),
            "0000001000000001000000030000000f00000015496e7374727563746f72436f75727365496e646578000000000000120000000100000000000000000000000000000000000000000000000000000000000000000000000300000000",
        ),
    ];

    for (name, actual_bytes, expected_hex) in cases {
        let actual_hex = bytes_to_hex(&actual_bytes);
        assert_eq!(
            actual_hex, expected_hex,
            "XDR encoding changed for {name}; never move, rename, or alter existing DataKey/DataKey2 variants"
        );
    }
}
