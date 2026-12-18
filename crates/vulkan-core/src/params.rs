use num_bigint::BigUint;

pub const UNITS_PER_VULCAN: u64 = 100_000_000;
pub const BLOCK_SUBSIDY: u64 = 314_520_000;
pub const HALVING_INTERVAL: u32 = 1_051_200;
pub const V5_INITIAL_SUBSIDY: u64 = 1_268_000_000;
pub const V5_EMISSION_ERA_BLOCKS: u32 = 788_400;
pub const V5_SUBSIDY_RETENTION_NUMERATOR: u64 = 31;
pub const V5_SUBSIDY_RETENTION_DENOMINATOR: u64 = 32;
pub const COINBASE_MATURITY: u32 = 100;
pub const TARGET_SPACING: u32 = 120;
pub const HALF_LIFE: u32 = 43_200;
pub const MAX_BLOCK_SIZE: usize = 1_000_000;
pub const MAX_SCRIPT_SIZE: usize = 10_000;
pub const MAX_SCRIPT_ELEMENT_SIZE: usize = 520;
pub const MAX_OPS_PER_SCRIPT: usize = 201;
pub const MAX_STACK_ITEMS: usize = 1_000;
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

pub fn v5_block_subsidy(height: u32) -> u64 {
    if height == 0 {
        return 0;
    }
    let era = (height - 1) / V5_EMISSION_ERA_BLOCKS;
    let mut subsidy = V5_INITIAL_SUBSIDY;
    for _ in 0..era {
        subsidy = subsidy * V5_SUBSIDY_RETENTION_NUMERATOR / V5_SUBSIDY_RETENTION_DENOMINATOR;
        if subsidy == 0 {
            break;
        }
    }
    subsidy
}

pub fn v5_issued_through_height(height: u32) -> u64 {
    let complete_eras = height / V5_EMISSION_ERA_BLOCKS;
    let partial_era_blocks = height % V5_EMISSION_ERA_BLOCKS;
    let mut subsidy = V5_INITIAL_SUBSIDY;
    let mut issued = 0u128;
    for _ in 0..complete_eras {
        issued += u128::from(subsidy) * u128::from(V5_EMISSION_ERA_BLOCKS);
        subsidy = subsidy * V5_SUBSIDY_RETENTION_NUMERATOR / V5_SUBSIDY_RETENTION_DENOMINATOR;
        if subsidy == 0 {
            break;
        }
    }
    issued += u128::from(subsidy) * u128::from(partial_era_blocks);
    u64::try_from(issued).expect("v5 issuance is bounded by the fixed subsidy schedule")
}

pub fn v5_total_supply_units() -> u64 {
    let mut subsidy = V5_INITIAL_SUBSIDY;
    let mut issued = 0u128;
    while subsidy != 0 {
        issued += u128::from(subsidy) * u128::from(V5_EMISSION_ERA_BLOCKS);
        subsidy = subsidy * V5_SUBSIDY_RETENTION_NUMERATOR / V5_SUBSIDY_RETENTION_DENOMINATOR;
    }
    u64::try_from(issued).expect("v5 issuance is bounded by the fixed subsidy schedule")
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

    #[test]
    fn v5_emission_formula_matches_target_supply() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/v5_emission.json")).unwrap();
        assert_eq!(
            vectors["initial_subsidy_units"].as_u64().unwrap(),
            V5_INITIAL_SUBSIDY
        );
        assert_eq!(
            vectors["emission_era_blocks"].as_u64().unwrap(),
            u64::from(V5_EMISSION_ERA_BLOCKS)
        );
        assert_eq!(
            vectors["retention_numerator"].as_u64().unwrap(),
            V5_SUBSIDY_RETENTION_NUMERATOR
        );
        assert_eq!(
            vectors["retention_denominator"].as_u64().unwrap(),
            V5_SUBSIDY_RETENTION_DENOMINATOR
        );
        for vector in vectors["subsidy_by_height"].as_array().unwrap() {
            let height = vector["height"].as_u64().unwrap() as u32;
            assert_eq!(
                v5_block_subsidy(height),
                vector["subsidy_units"].as_u64().unwrap(),
                "height {height}"
            );
        }
        for vector in vectors["issued_by_height"].as_array().unwrap() {
            let height = vector["height"].as_u64().unwrap() as u32;
            assert_eq!(
                v5_issued_through_height(height),
                vector["units"].as_u64().unwrap(),
                "height {height}"
            );
        }
        let total = vectors["total_supply_units"].as_u64().unwrap();
        assert_eq!(v5_total_supply_units(), total);
        assert_eq!(v5_issued_through_height(u32::MAX), total);
    }
}
