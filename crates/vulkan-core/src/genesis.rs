use std::fmt;

use crate::{
    block::{merkle_root, Block, BlockError, BlockHeader},
    encode_coinbase_height,
    params::{genesis_pow_limit, max_target},
    transaction_id, PyTx, PyTxIn, PyTxOut,
};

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

pub fn mainnet_genesis_block() -> Result<Block, GenesisError> {
    let header = verified_mainnet_genesis_header()?;
    let block = create_genesis_block(
        header,
        b"Vulcan mainnet genesis 2026-10-30: no premine, no admin.",
        b"vulcan-main",
    )?;
    block
        .validate_structure()
        .map_err(GenesisError::InvalidHeader)?;
    Ok(block)
}

pub fn regtest_genesis_block() -> Result<Block, GenesisError> {
    let header = BlockHeader::new(1, 0, [0; 64], [0; 32], 1_793_318_400, max_target(), 0)
        .map_err(GenesisError::InvalidHeader)?;
    let block = create_genesis_block(
        header,
        b"Vulcan testnet genesis 2026-10-30: no premine, no admin.",
        b"vulcan-test",
    )?;
    block
        .header
        .check_pow()
        .map_err(GenesisError::InvalidHeader)?;
    Ok(block)
}

fn create_genesis_block(
    header: BlockHeader,
    message: &[u8],
    network_tag: &[u8],
) -> Result<Block, GenesisError> {
    let mut script_sig = encode_coinbase_height(0);
    script_sig.extend_from_slice(message);
    let mut script_pubkey = vec![0x6a, network_tag.len() as u8];
    script_pubkey.extend_from_slice(network_tag);
    let coinbase = PyTx {
        version: 1,
        inputs: vec![PyTxIn {
            prev_txid: vec![0; 32],
            prev_index: u32::MAX,
            script_sig,
            sequence: u32::MAX,
        }],
        outputs: vec![PyTxOut {
            value: 0,
            script_pubkey,
        }],
        lock_time: 0,
    };
    let merkle = merkle_root(&[transaction_id(&coinbase)]);
    let header = BlockHeader::new(
        header.version(),
        header.height(),
        *header.prev_hash(),
        merkle,
        header.timestamp(),
        header.target().clone(),
        header.nonce(),
    )
    .map_err(GenesisError::InvalidHeader)?;
    Ok(Block {
        header,
        transactions: vec![coinbase],
    })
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

    #[test]
    fn reconstructed_mainnet_genesis_block_matches_oracle() {
        let block = mainnet_genesis_block().unwrap();
        assert_eq!(
            block.block_hash(),
            verified_mainnet_genesis_header().unwrap().hash()
        );
        assert_eq!(block.transactions.len(), 1);
        assert_eq!(block.compute_merkle_root(), *block.header.merkle_root());
    }

    #[test]
    fn regtest_genesis_matches_existing_scenario_parent() {
        let block = regtest_genesis_block().unwrap();
        assert_eq!(
            hex::encode(block.block_hash()),
            "5d79f5c524549b93bf86f7e22776fa523c2f0f8779f48019f8f0e17b581a0a4bbdfe68477e94742d23726fe46c1d1252dccd82e8f9228fbb9c5b28ffe5e10e1f"
        );
    }
}
