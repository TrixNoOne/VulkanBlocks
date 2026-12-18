use num_bigint::BigUint;
use num_traits::One;
use sha2::{Digest, Sha256, Sha512};
use std::fmt;

use crate::params::{MAX_FUTURE_DRIFT, MIN_TARGET, MTP_WINDOW};

pub const HEADER_SIZE: usize = 184;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BlockError {
    HeaderLength,
    TargetOutOfRange,
    ProofOfWork,
    EmptyTimestampHistory,
    InvalidMedianWindow,
    TimestampNotAboveMedian,
    TimestampTooFarInFuture,
}

impl fmt::Display for BlockError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::HeaderLength => "header must be 184 bytes",
            Self::TargetOutOfRange => "target out of range",
            Self::ProofOfWork => "block hash is above target",
            Self::EmptyTimestampHistory => "timestamp history is empty",
            Self::InvalidMedianWindow => "median window must be positive",
            Self::TimestampNotAboveMedian => "timestamp is not above median time past",
            Self::TimestampTooFarInFuture => "timestamp is too far in the future",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for BlockError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockHeader {
    version: u32,
    height: u32,
    prev_hash: [u8; 64],
    merkle_root: [u8; 32],
    timestamp: u64,
    target: BigUint,
    nonce: u64,
}

impl BlockHeader {
    pub fn new(
        version: u32,
        height: u32,
        prev_hash: [u8; 64],
        merkle_root: [u8; 32],
        timestamp: u64,
        target: BigUint,
        nonce: u64,
    ) -> Result<Self, BlockError> {
        if target < BigUint::from(MIN_TARGET) || target > max_target() {
            return Err(BlockError::TargetOutOfRange);
        }
        Ok(Self {
            version,
            height,
            prev_hash,
            merkle_root,
            timestamp,
            target,
            nonce,
        })
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self, BlockError> {
        if raw.len() != HEADER_SIZE {
            return Err(BlockError::HeaderLength);
        }
        let version = u32::from_le_bytes(raw[0..4].try_into().unwrap());
        let height = u32::from_le_bytes(raw[4..8].try_into().unwrap());
        let prev_hash = raw[8..72].try_into().unwrap();
        let merkle_root = raw[72..104].try_into().unwrap();
        let timestamp = u64::from_le_bytes(raw[104..112].try_into().unwrap());
        let target = BigUint::from_bytes_be(&raw[112..176]);
        let nonce = u64::from_le_bytes(raw[176..184].try_into().unwrap());
        Self::new(
            version,
            height,
            prev_hash,
            merkle_root,
            timestamp,
            target,
            nonce,
        )
    }

    pub fn serialize(&self) -> [u8; HEADER_SIZE] {
        let mut raw = [0u8; HEADER_SIZE];
        raw[0..4].copy_from_slice(&self.version.to_le_bytes());
        raw[4..8].copy_from_slice(&self.height.to_le_bytes());
        raw[8..72].copy_from_slice(&self.prev_hash);
        raw[72..104].copy_from_slice(&self.merkle_root);
        raw[104..112].copy_from_slice(&self.timestamp.to_le_bytes());
        let target_bytes = self.target.to_bytes_be();
        raw[176 - target_bytes.len()..176].copy_from_slice(&target_bytes);
        raw[176..184].copy_from_slice(&self.nonce.to_le_bytes());
        raw
    }

    pub fn hash(&self) -> [u8; 64] {
        let first = Sha512::digest(self.serialize());
        Sha512::digest(first).into()
    }

    pub fn pow_value(&self) -> BigUint {
        BigUint::from_bytes_be(&self.hash())
    }

    pub fn meets_target(&self) -> bool {
        self.pow_value() <= self.target
    }

    pub fn check_pow(&self) -> Result<(), BlockError> {
        if self.meets_target() {
            Ok(())
        } else {
            Err(BlockError::ProofOfWork)
        }
    }

    pub fn work(&self) -> BigUint {
        (BigUint::one() << 512usize) / (&self.target + BigUint::one())
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn prev_hash(&self) -> &[u8; 64] {
        &self.prev_hash
    }

    pub fn merkle_root(&self) -> &[u8; 32] {
        &self.merkle_root
    }

    pub fn timestamp(&self) -> u64 {
        self.timestamp
    }

    pub fn target(&self) -> &BigUint {
        &self.target
    }

    pub fn target_bytes(&self) -> [u8; 64] {
        let target = self.target.to_bytes_be();
        let mut bytes = [0u8; 64];
        bytes[64 - target.len()..].copy_from_slice(&target);
        bytes
    }

    pub fn nonce(&self) -> u64 {
        self.nonce
    }
}

pub fn merkle_root(txids: &[[u8; 32]]) -> [u8; 32] {
    if txids.is_empty() {
        return [0; 32];
    }
    let mut level = txids.to_vec();
    while level.len() > 1 {
        if level.len() % 2 == 1 {
            level.push(*level.last().unwrap());
        }
        level = level
            .chunks_exact(2)
            .map(|pair| double_sha256(&[pair[0].as_slice(), pair[1].as_slice()].concat()))
            .collect();
    }
    level[0]
}

pub fn median_time_past(timestamps: &[u64], window: usize) -> Result<u64, BlockError> {
    if window == 0 {
        return Err(BlockError::InvalidMedianWindow);
    }
    if timestamps.is_empty() {
        return Err(BlockError::EmptyTimestampHistory);
    }
    let start = timestamps.len().saturating_sub(window);
    let mut recent = timestamps[start..].to_vec();
    recent.sort_unstable();
    Ok(recent[recent.len() / 2])
}

pub fn validate_timestamp(
    timestamp: u64,
    past_timestamps: &[u64],
    now: u64,
) -> Result<(), BlockError> {
    if timestamp <= median_time_past(past_timestamps, MTP_WINDOW)? {
        return Err(BlockError::TimestampNotAboveMedian);
    }
    if u128::from(timestamp) > u128::from(now) + u128::from(MAX_FUTURE_DRIFT) {
        return Err(BlockError::TimestampTooFarInFuture);
    }
    Ok(())
}

fn double_sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(Sha256::digest(data)).into()
}

fn max_target() -> BigUint {
    (BigUint::one() << 512usize) - BigUint::one()
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_traits::Zero;

    #[test]
    fn block_headers_match_shared_vectors() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/block_headers.json")).unwrap();
        for vector in vectors.as_array().unwrap() {
            let bytes = hex::decode(vector["header_hex"].as_str().unwrap()).unwrap();
            let header = BlockHeader::from_bytes(&bytes).unwrap();
            assert_eq!(header.serialize().as_slice(), bytes);
            assert_eq!(hex::encode(header.hash()), vector["hash"].as_str().unwrap());
            assert_eq!(
                hex::encode(header.target_bytes()),
                vector["target_hex"].as_str().unwrap()
            );
            assert_eq!(
                header.work().to_string(),
                vector["work"].as_u64().unwrap().to_string()
            );
        }
    }

    #[test]
    fn invalid_headers_and_proof_of_work_are_rejected() {
        assert_eq!(
            BlockHeader::from_bytes(&[0; HEADER_SIZE - 1]),
            Err(BlockError::HeaderLength)
        );
        assert_eq!(
            BlockHeader::new(1, 0, [0; 64], [0; 32], 0, BigUint::zero(), 0),
            Err(BlockError::TargetOutOfRange)
        );
        let header = BlockHeader::new(1, 1, [0; 64], [0; 32], 0, BigUint::one(), 0).unwrap();
        assert_eq!(header.check_pow(), Err(BlockError::ProofOfWork));
    }

    #[test]
    fn merkle_and_timestamp_rules_match_oracle_shape() {
        assert_eq!(merkle_root(&[]), [0; 32]);
        let txid = [0x33; 32];
        assert_eq!(merkle_root(&[txid]), txid);
        assert_eq!(median_time_past(&[9, 1, 4], 11).unwrap(), 4);
        assert_eq!(
            validate_timestamp(4, &[9, 1, 4], 20),
            Err(BlockError::TimestampNotAboveMedian)
        );
        assert_eq!(
            validate_timestamp(8_000, &[9, 1, 4], 0),
            Err(BlockError::TimestampTooFarInFuture)
        );
    }
}
