/// Rebate a fraction of actual fees only when the exact completion ratio is
/// strictly above the configured threshold. Quotient/remainder arithmetic
/// avoids overflowing i128 even for its maximum positive fee amount.
pub(crate) fn rebate_amount(
    fees: i128,
    students: u32,
    completions: u32,
    threshold_bps: u32,
    rebate_bps: u32,
) -> i128 {
    if fees <= 0 || students == 0 || threshold_bps > 10_000 || rebate_bps > 10_000 {
        return 0;
    }
    let completed = completions.min(students) as u64;
    if completed * 10_000 <= students as u64 * threshold_bps as u64 {
        return 0;
    }
    (fees / 10_000) * rebate_bps as i128 + ((fees % 10_000) * rebate_bps as i128) / 10_000
}

#[cfg(test)]
mod tests {
    use super::rebate_amount;

    #[test]
    fn threshold_is_strict_and_uses_exact_ratio() {
        assert_eq!(rebate_amount(10_000, 10, 8, 8000, 2000), 0);
        assert_eq!(rebate_amount(10_000, 10, 9, 8000, 2000), 2000);
        assert_eq!(rebate_amount(10_000, 3, 2, 6666, 2000), 2000);
        assert_eq!(rebate_amount(10_000, 3, 2, 6667, 2000), 0);
    }

    #[test]
    fn no_students_no_fees_or_disabled_rebate_pay_nothing() {
        for (fees, students, completed, bps) in [
            (100, 0, 0, 5000),
            (0, 2, 2, 5000),
            (-1, 2, 2, 5000),
            (100, 2, 2, 0),
        ] {
            assert_eq!(rebate_amount(fees, students, completed, 0, bps), 0);
        }
    }

    #[test]
    fn rounds_down_and_never_exceeds_fees() {
        assert_eq!(rebate_amount(7, 1, 1, 0, 5000), 3);
        assert_eq!(rebate_amount(i128::MAX, 1, 1, 0, 10_000), i128::MAX);
        assert_eq!(rebate_amount(i128::MAX, 1, 1, 0, 5000), i128::MAX / 2);
    }

    #[test]
    fn large_counters_and_invalid_configuration_are_safe() {
        assert_eq!(rebate_amount(100, u32::MAX, u32::MAX, 9999, 1000), 10);
        assert_eq!(rebate_amount(100, 1, u32::MAX, 10_000, 1000), 0);
        assert_eq!(rebate_amount(100, 1, 1, 0, 10_001), 0);
        assert_eq!(rebate_amount(100, 1, 1, 10_001, 1000), 0);
    }
}
