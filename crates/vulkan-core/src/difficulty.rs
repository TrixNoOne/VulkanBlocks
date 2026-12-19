use num_bigint::BigUint;
use num_traits::{One, Zero};
use std::fmt;

use crate::params::{HALF_LIFE, MIN_TARGET, TARGET_SPACING};

const FIXED_POINT: i128 = 1 << 16;
const POLY_C1: u128 = 195_766_423_245_049;
const POLY_C2: u128 = 971_821_376;
const POLY_C3: u128 = 5_127;
const POLY_ROUND: u128 = 1 << 47;
const POLY_SHIFT: usize = 48;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DifficultyError {
    InvalidAnchor,
    HeightBelowAnchor,
    InvalidParameters,
    InvalidPowLimit,
}

impl fmt::Display for DifficultyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidAnchor => "invalid ASERT anchor",
            Self::HeightBelowAnchor => "height below anchor height",
            Self::InvalidParameters => "target spacing and half-life must be positive",
            Self::InvalidPowLimit => "invalid proof-of-work limit",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for DifficultyError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AsertAnchor {
    pub height: u32,
    pub timestamp: u64,
    pub target: BigUint,
}

impl AsertAnchor {
    pub fn new(height: u32, timestamp: u64, target: BigUint) -> Result<Self, DifficultyError> {
        if target < BigUint::from(MIN_TARGET) || target.bits() > 512 {
            return Err(DifficultyError::InvalidAnchor);
        }
        Ok(Self {
            height,
            timestamp,
            target,
        })
    }
}

pub fn asert_target(
    height: u32,
    parent_timestamp: u64,
    anchor: &AsertAnchor,
    pow_limit: &BigUint,
) -> Result<BigUint, DifficultyError> {
    asert_target_with_params_rounding(
        height,
        parent_timestamp,
        anchor,
        pow_limit,
        TARGET_SPACING,
        HALF_LIFE,
        false,
    )
}

pub fn asert_target_v5(
    height: u32,
    parent_timestamp: u64,
    anchor: &AsertAnchor,
    pow_limit: &BigUint,
) -> Result<BigUint, DifficultyError> {
    asert_target_with_params_rounding(
        height,
        parent_timestamp,
        anchor,
        pow_limit,
        TARGET_SPACING,
        HALF_LIFE,
        true,
    )
}

pub fn asert_target_with_params(
    height: u32,
    parent_timestamp: u64,
    anchor: &AsertAnchor,
    pow_limit: &BigUint,
    target_spacing: u32,
    half_life: u32,
) -> Result<BigUint, DifficultyError> {
    asert_target_with_params_rounding(
        height,
        parent_timestamp,
        anchor,
        pow_limit,
        target_spacing,
        half_life,
        false,
    )
}

fn asert_target_with_params_rounding(
    height: u32,
    parent_timestamp: u64,
    anchor: &AsertAnchor,
    pow_limit: &BigUint,
    target_spacing: u32,
    half_life: u32,
    euclidean_division: bool,
) -> Result<BigUint, DifficultyError> {
    let min_target = BigUint::from(MIN_TARGET);
    let max_target = (BigUint::one() << 512usize) - BigUint::one();
    if target_spacing == 0 || half_life == 0 {
        return Err(DifficultyError::InvalidParameters);
    }
    if pow_limit < &min_target || pow_limit > &max_target || anchor.target > *pow_limit {
        return Err(DifficultyError::InvalidPowLimit);
    }
    if height < anchor.height {
        return Err(DifficultyError::HeightBelowAnchor);
    }
    if height == anchor.height {
        return Ok(anchor.target.clone());
    }

    let height_delta = i128::from(height - anchor.height);
    let numerator = i128::from(parent_timestamp)
        - i128::from(anchor.timestamp)
        - i128::from(target_spacing) * (height_delta - 1);
    let scaled_numerator = numerator * FIXED_POINT;
    let divisor = i128::from(half_life);
    let exponent = if euclidean_division {
        scaled_numerator.div_euclid(divisor)
    } else {
        scaled_numerator / divisor
    };
    let shifts = exponent >> 16;
    let fractional = (exponent - shifts * FIXED_POINT) as u128;

    if shifts > (pow_limit.bits() as i128 + 1) {
        return Ok(pow_limit.clone());
    }
    if shifts < -(anchor.target.bits() as i128 + 2) {
        return Ok(min_target);
    }

    let factor = (POLY_C1 * fractional
        + POLY_C2 * fractional * fractional
        + POLY_C3 * fractional * fractional * fractional
        + POLY_ROUND)
        >> POLY_SHIFT;
    let factor = BigUint::from(factor + FIXED_POINT as u128);
    let mut target = &anchor.target * factor;
    if shifts >= 0 {
        target <<= shifts as usize;
    } else {
        target >>= (-shifts) as usize;
    }
    target >>= 16usize;

    if target.is_zero() {
        Ok(min_target)
    } else if target > *pow_limit {
        Ok(pow_limit.clone())
    } else {
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asert_targets_match_shared_vectors() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/asert.json")).unwrap();
        let pow_limit = (BigUint::one() << 512usize) - BigUint::one();
        for vector in vectors.as_array().unwrap() {
            let anchor = AsertAnchor::new(
                vector["anchor_height"].as_u64().unwrap() as u32,
                vector["anchor_timestamp"].as_u64().unwrap(),
                BigUint::parse_bytes(vector["anchor_target"].as_str().unwrap().as_bytes(), 10)
                    .unwrap(),
            )
            .unwrap();
            let actual = asert_target(
                vector["height"].as_u64().unwrap() as u32,
                vector["parent_timestamp"].as_u64().unwrap(),
                &anchor,
                &pow_limit,
            )
            .unwrap();
            assert_eq!(
                actual.to_string(),
                vector["target"].as_str().unwrap(),
                "height {}",
                vector["height"]
            );
            assert_eq!(
                hex::encode({
                    let bytes = actual.to_bytes_be();
                    let mut fixed = vec![0; 64 - bytes.len()];
                    fixed.extend(bytes);
                    fixed
                }),
                vector["target_hex"].as_str().unwrap()
            );
        }
    }

    #[test]
    fn exact_half_life_doubles_or_halves_the_target() {
        let anchor = AsertAnchor::new(0, 100_000, BigUint::from(1u32) << 200usize).unwrap();
        let pow_limit = (BigUint::one() << 512usize) - BigUint::one();
        let doubled = asert_target(1, 100_000 + HALF_LIFE as u64, &anchor, &pow_limit).unwrap();
        let halved = asert_target(1, 100_000 - HALF_LIFE as u64, &anchor, &pow_limit).unwrap();
        assert_eq!(doubled, &anchor.target << 1usize);
        assert_eq!(halved, &anchor.target >> 1usize);
    }

    #[test]
    fn v5_asert_uses_euclidean_division_for_negative_time_error() {
        let anchor = AsertAnchor::new(0, 100_000, BigUint::from(1u32) << 200usize).unwrap();
        let pow_limit = (BigUint::one() << 512usize) - BigUint::one();
        let oracle = asert_target(1, 99_999, &anchor, &pow_limit).unwrap();
        let v5 = asert_target_v5(1, 99_999, &anchor, &pow_limit).unwrap();
        assert_ne!(v5, oracle);
    }

    #[test]
    fn extreme_timestamps_clamp_without_unbounded_shifts() {
        let anchor = AsertAnchor::new(0, 10_000, BigUint::from(1u32) << 200usize).unwrap();
        let limit = (BigUint::one() << 512usize) - BigUint::one();
        assert_eq!(asert_target(100, u64::MAX, &anchor, &limit).unwrap(), limit);
        assert_eq!(
            asert_target(100_000, 0, &anchor, &limit).unwrap(),
            BigUint::one()
        );
    }
}
