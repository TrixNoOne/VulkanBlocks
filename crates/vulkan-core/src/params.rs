use num_bigint::BigUint;

pub const UNITS_PER_VULCAN: u64 = 100_000_000;
pub const BLOCK_SUBSIDY: u64 = 314_520_000;
pub const HALVING_INTERVAL: u32 = 1_051_200;
pub const COINBASE_MATURITY: u32 = 100;
pub const TARGET_SPACING: u32 = 120;
pub const HALF_LIFE: u32 = 43_200;
pub const MAX_BLOCK_SIZE: usize = 1_000_000;
pub const MAX_SCRIPT_SIZE: usize = 10_000;
pub const MAX_BLOCK_SCRIPT_OPS: usize = 10_000;
pub const MAX_FUTURE_DRIFT: u64 = 7_200;
pub const MTP_WINDOW: usize = 11;
pub const MIN_TARGET: u32 = 1;
pub const LOCKTIME_THRESHOLD: u32 = 500_000_000;
pub const MAX_MONEY: u64 = 32_000_000_000 * UNITS_PER_VULCAN;

pub fn max_target() -> BigUint {
    (BigUint::from(1u8) << 512usize) - BigUint::from(1u8)
}

pub fn genesis_pow_limit() -> BigUint {
    max_target() >> 22usize
}

pub fn block_subsidy(height: u32) -> u64 {
    let era = height / HALVING_INTERVAL;
    if era >= u64::BITS {
        0
    } else {
        BLOCK_SUBSIDY >> era
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsidy_matches_oracle_vectors() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/subsidy.json")).unwrap();
        for vector in vectors.as_array().unwrap() {
            let height = vector["height"].as_u64().unwrap() as u32;
            let expected = vector["subsidy"].as_u64().unwrap();
            assert_eq!(block_subsidy(height), expected, "height {height}");
        }
    }

    #[test]
    fn money_cap_fits_in_u64() {
        assert_eq!(MAX_MONEY, 3_200_000_000_000_000_000);
        assert!(MAX_MONEY < i64::MAX as u64);
    }
}
