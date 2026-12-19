use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use vulkan_core::{
    chain::Chain, params::MAX_BLOCK_SIZE, serialize_transaction, transaction_id, PyTx,
};

pub const PROTOCOL_VERSION: u16 = 1;
const MAX_PENDING_TRANSACTIONS: usize = 50_000;
const MAX_POOL_BYTES: usize = 64 * 1024 * 1024;

pub type Outpoint = ([u8; 32], u32);

#[derive(Clone, Debug, Default)]
pub struct EarthPool {
    transactions: BTreeMap<[u8; 32], PyTx>,
    spent_outpoints: HashMap<Outpoint, [u8; 32]>,
    serialized_bytes: usize,
}

impl EarthPool {
    pub fn admit(&mut self, chain: &Chain, transaction: PyTx) -> Result<[u8; 32], String> {
        let txid = transaction_id(&transaction);
        if self.transactions.contains_key(&txid) {
            return Ok(txid);
        }
        if self.transactions.len() >= MAX_PENDING_TRANSACTIONS {
            return Err("Earth transaction pool is full".to_owned());
        }

        let serialized = serialize_transaction(&transaction);
        if serialized.len() > MAX_BLOCK_SIZE {
            return Err("Earth transaction exceeds MAX_BLOCK_SIZE".to_owned());
        }
        let pool_bytes = self
            .serialized_bytes
            .checked_add(serialized.len())
            .ok_or_else(|| "Earth transaction pool size overflow".to_owned())?;
        if pool_bytes > MAX_POOL_BYTES {
            return Err("Earth transaction pool byte limit reached".to_owned());
        }
        let validation = chain.validate_mempool_transaction(&transaction)?;
        if validation
            .spent_outpoints
            .iter()
            .any(|outpoint| self.spent_outpoints.contains_key(outpoint))
        {
            return Err("transaction conflicts with a pending Earth transaction".to_owned());
        }
        for outpoint in validation.spent_outpoints {
            self.spent_outpoints.insert(outpoint, txid);
        }
        self.transactions.insert(txid, transaction);
        self.serialized_bytes = pool_bytes;
        Ok(txid)
    }

    pub fn remove_confirmed(&mut self, txid: &[u8; 32]) -> Option<PyTx> {
        let transaction = self.transactions.remove(txid)?;
        self.serialized_bytes = self
            .serialized_bytes
            .saturating_sub(serialize_transaction(&transaction).len());
        for input in &transaction.inputs {
            if input.prev_txid.len() == 32 {
                let mut prev_txid = [0; 32];
                prev_txid.copy_from_slice(&input.prev_txid);
                self.spent_outpoints.remove(&(prev_txid, input.prev_index));
            }
        }
        Some(transaction)
    }

    pub fn get(&self, txid: &[u8; 32]) -> Option<&PyTx> {
        self.transactions.get(txid)
    }

    pub fn len(&self) -> usize {
        self.transactions.len()
    }

    pub fn serialized_bytes(&self) -> usize {
        self.serialized_bytes
    }

    pub fn is_empty(&self) -> bool {
        self.transactions.is_empty()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum EarthMessage {
    Hello {
        protocol_version: u16,
        network: String,
    },
    Transaction {
        transaction_hex: String,
    },
    Reject {
        reason: String,
    },
}

impl EarthMessage {
    pub fn to_frame(&self) -> Result<Vec<u8>, String> {
        vulkan_p2p::encode_frame(self)
    }

    pub fn from_frame(frame: &[u8]) -> Result<Self, String> {
        vulkan_p2p::decode_frame(frame)
    }

    pub fn decode_transaction(&self) -> Result<Option<PyTx>, String> {
        match self {
            Self::Transaction { transaction_hex } => {
                if transaction_hex.len() > MAX_BLOCK_SIZE.saturating_mul(2) {
                    return Err("Earth transaction exceeds MAX_BLOCK_SIZE".to_owned());
                }
                let raw = hex::decode(transaction_hex)
                    .map_err(|error| format!("invalid Earth transaction hex: {error}"))?;
                vulkan_core::parse_transaction(&raw)
                    .map(Some)
                    .map_err(|error| format!("invalid Earth transaction: {error}"))
            }
            Self::Hello { .. } | Self::Reject { .. } => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vulkan_core::{chain::ChainConfig, PyTxIn, PyTxOut};

    #[test]
    fn relay_rejects_invalid_transactions_before_pooling() {
        let chain = Chain::new(ChainConfig::regtest().unwrap()).unwrap();
        let mut pool = EarthPool::default();
        let invalid = PyTx {
            version: 1,
            inputs: vec![PyTxIn {
                prev_txid: vec![1; 32],
                prev_index: 0,
                script_sig: Vec::new(),
                sequence: u32::MAX,
            }],
            outputs: vec![PyTxOut {
                value: 1,
                script_pubkey: vec![0x51],
            }],
            lock_time: 0,
        };
        assert!(pool.admit(&chain, invalid).is_err());
        assert!(pool.is_empty());
    }

    #[test]
    fn transaction_message_decoding_is_explicit() {
        let hello = EarthMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
            network: "regtest".to_owned(),
        };
        assert_eq!(hello.decode_transaction().unwrap(), None);
        assert_eq!(
            EarthMessage::from_frame(&hello.to_frame().unwrap()).unwrap(),
            hello
        );
        let malformed = EarthMessage::Transaction {
            transaction_hex: "not-hex".to_owned(),
        };
        assert!(malformed.decode_transaction().is_err());
    }
}
