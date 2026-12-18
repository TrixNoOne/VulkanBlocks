use std::fmt;

use crate::block::{BlockError, BlockHeader};
use crate::params::genesis_pow_limit;

pub const MAINNET_GENESIS_HASH: &str =
    "000002ecc8d47753862b07d4e0561014a1d2bce87f3efd318623d47f2ed2a16d\
     7057fc2136fde933ff20554fa3c30f9534e635b6851580da7168670f205b63bf";
const MAINNET_GENESIS_MERKLE_ROOT: &str =
    "49698e32e748b217b920532ed9fe73968a26511cd7b423dd9fbe0f46420c8a5f";
const MAINNET_GENESIS_TIMESTAMP: u64 = 1_793_318_400;
const MAINNET_GENESIS_NONCE: u64 = 4_551_610;

#[derive(Debug)]
pub enum GenesisError {
    InvalidConstant,
    InvalidHeader(BlockError),
    HashMismatch,
    InvalidProofOfWork,
}

impl fmt::Display for GenesisError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConstant => formatter.write_str("invalid embedded genesis constant"),
            Self::InvalidHeader(error) => write!(formatter, "invalid genesis header: {error}"),
            Self::HashMismatch => formatter.write_str("mainnet genesis hash mismatch"),
            Self::InvalidProofOfWork => formatter.write_str("mainnet genesis proof of work failed"),
        }
    }
}

impl std::error::Error for GenesisError {}

pub fn verified_mainnet_genesis_header() -> Result<BlockHeader, GenesisError> {
    let merkle = hex::decode(MAINNET_GENESIS_MERKLE_ROOT)
        .map_err(|_| GenesisError::InvalidConstant)?
        .try_into()
        .map_err(|_| GenesisError::InvalidConstant)?;
    let header = BlockHeader::new(
        1,
        0,
        [0; 64],
        merkle,
        MAINNET_GENESIS_TIMESTAMP,
        genesis_pow_limit(),
        MAINNET_GENESIS_NONCE,
    )
    .map_err(GenesisError::InvalidHeader)?;
    if hex::encode(header.hash()) != MAINNET_GENESIS_HASH {
        return Err(GenesisError::HashMismatch);
    }
    header
        .check_pow()
        .map_err(|_| GenesisError::InvalidProofOfWork)?;
    Ok(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_mainnet_genesis_header_matches_oracle() {
        let header = verified_mainnet_genesis_header().unwrap();
        assert_eq!(header.height(), 0);
        assert_eq!(header.timestamp(), MAINNET_GENESIS_TIMESTAMP);
        assert_eq!(hex::encode(header.hash()), MAINNET_GENESIS_HASH);
    }
}
