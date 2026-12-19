use num_bigint::BigUint;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

use crate::{
    block::{median_time_past, validate_timestamp, Block, BlockError},
    difficulty::{asert_target, asert_target_v5, AsertAnchor},
    genesis::{mainnet_genesis_block, regtest_genesis_block},
    params::{
        genesis_pow_limit, max_target, v5_block_subsidy, BLOCK_SUBSIDY, COINBASE_MATURITY,
        LOCKTIME_THRESHOLD, MAX_BLOCK_SCRIPT_OPS, MAX_BLOCK_SIZE, MAX_MONEY, MTP_WINDOW,
        V5_EMISSION_ERA_BLOCKS, V5_INITIAL_SUBSIDY,
    },
    script::{script_op_count, verify_input},
    transaction_id, transaction_is_coinbase, validate_transaction, PyTx,
};

type Outpoint = ([u8; 32], u32);

#[derive(Clone, Debug)]
pub struct ChainConfig {
    pub genesis: Block,
    pub pow_limit: BigUint,
    pub anchor: AsertAnchor,
    pub initial_subsidy: u64,
    pub halving_interval: u32,
    pub coinbase_maturity: u32,
    pub network_tag: Vec<u8>,
    pub consensus: ConsensusProfile,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsensusProfile {
    Oracle,
    V5,
}

impl ChainConfig {
    pub fn mainnet() -> Result<Self, String> {
        let genesis = mainnet_genesis_block().map_err(|error| error.to_string())?;
        Ok(Self {
            anchor: AsertAnchor::new(
                genesis.height(),
                genesis.header.timestamp(),
                genesis.header.target().clone(),
            )
            .map_err(|error| error.to_string())?,
            pow_limit: genesis_pow_limit(),
            genesis,
            initial_subsidy: V5_INITIAL_SUBSIDY,
            halving_interval: V5_EMISSION_ERA_BLOCKS,
            coinbase_maturity: COINBASE_MATURITY,
            network_tag: b"vulcan-main".to_vec(),
            consensus: ConsensusProfile::V5,
        })
    }

    pub fn regtest() -> Result<Self, String> {
        let genesis = regtest_genesis_block().map_err(|error| error.to_string())?;
        Ok(Self {
            anchor: AsertAnchor::new(
                genesis.height(),
                genesis.header.timestamp(),
                genesis.header.target().clone(),
            )
            .map_err(|error| error.to_string())?,
            pow_limit: max_target(),
            genesis,
            initial_subsidy: BLOCK_SUBSIDY,
            halving_interval: 10,
            coinbase_maturity: 2,
            network_tag: b"vulcan-test".to_vec(),
            consensus: ConsensusProfile::Oracle,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcceptStatus {
    Accepted,
    Orphan,
    Duplicate,
    Invalid,
    StorageError,
}

impl AcceptStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "ACCEPTED",
            Self::Orphan => "ORPHAN",
            Self::Duplicate => "DUPLICATE",
            Self::Invalid => "INVALID",
            Self::StorageError => "STORAGE_ERROR",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AcceptResult {
    pub status: AcceptStatus,
    pub reason: String,
    pub block_hash: Option<[u8; 64]>,
    pub tip_hash: [u8; 64],
    pub tip_height: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Utxo {
    pub txid: [u8; 32],
    pub vout: u32,
    pub value: u64,
    pub script: Vec<u8>,
    pub height: u32,
    pub is_coinbase: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MempoolValidation {
    pub fee: u64,
    pub spent_outpoints: Vec<([u8; 32], u32)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChainSnapshot {
    pub height: u32,
    pub known_blocks: u64,
    pub tip_hash: [u8; 64],
    pub timestamp: u64,
    pub target: BigUint,
    pub next_target: Option<BigUint>,
    pub proof_of_work: BigUint,
    pub cumulative_work: BigUint,
    pub emitted: u64,
    pub utxo_count: usize,
    pub utxo_set_hash: [u8; 32],
}

#[derive(Clone)]
struct ChainState {
    utxos: BTreeMap<Outpoint, Utxo>,
    emitted: u64,
}

struct BlockNode {
    block: Block,
    cumulative_work: BigUint,
    state: ChainState,
}

pub struct Chain {
    config: ChainConfig,
    blocks: HashMap<[u8; 64], BlockNode>,
    genesis_hash: [u8; 64],
    active_tip: [u8; 64],
}

impl Chain {
    pub fn new(config: ChainConfig) -> Result<Self, String> {
        if config.halving_interval == 0 {
            return Err("halving_interval must be positive".to_owned());
        }
        if config.coinbase_maturity == 0 {
            return Err("coinbase_maturity must be positive".to_owned());
        }
        if config.initial_subsidy > MAX_MONEY {
            return Err("initial_subsidy out of range".to_owned());
        }
        if config.genesis.height() != 0
            || config.genesis.header.prev_hash() != &[0; 64]
            || config.genesis.header.target() > &config.pow_limit
            || config.anchor.height != 0
            || config.anchor.timestamp != config.genesis.header.timestamp()
            || config.anchor.target != *config.genesis.header.target()
        {
            return Err("invalid chain genesis or difficulty anchor".to_owned());
        }
        config
            .genesis
            .validate_structure()
            .map_err(|error| format!("invalid genesis: {error}"))?;
        config
            .genesis
            .header
            .check_pow()
            .map_err(|error| format!("invalid genesis: {error}"))?;

        let genesis = config.genesis.clone();
        let mut utxos = BTreeMap::new();
        for (vout, output) in genesis.transactions[0].outputs.iter().enumerate() {
            let vout = u32::try_from(vout).map_err(|_| "genesis output index out of range")?;
            let utxo = Utxo {
                txid: transaction_id(&genesis.transactions[0]),
                vout,
                value: output.value,
                script: output.script_pubkey.clone(),
                height: 0,
                is_coinbase: true,
            };
            utxos.insert((utxo.txid, utxo.vout), utxo);
        }
        let genesis_hash = genesis.block_hash();
        let mut blocks = HashMap::new();
        blocks.insert(
            genesis_hash,
            BlockNode {
                cumulative_work: genesis.header.work(),
                block: genesis,
                state: ChainState { utxos, emitted: 0 },
            },
        );
        Ok(Self {
            config,
            blocks,
            genesis_hash,
            active_tip: genesis_hash,
        })
    }

    pub fn accept_block(&mut self, block: Block, now: u64) -> AcceptResult {
        self.accept_block_with_persistence(block, now, |_| Ok(()))
    }

    pub fn accept_block_with_persistence<F>(
        &mut self,
        block: Block,
        now: u64,
        persist: F,
    ) -> AcceptResult
    where
        F: FnOnce(&Block) -> Result<(), String>,
    {
        let hash = block.block_hash();
        if block.serialize().len() > MAX_BLOCK_SIZE {
            return self.result(
                AcceptStatus::Invalid,
                "block exceeds MAX_BLOCK_SIZE",
                Some(hash),
            );
        }
        if let Err(error) = block.validate_structure() {
            return self.result(AcceptStatus::Invalid, &error.to_string(), Some(hash));
        }
        if let Err(error) = block.header.check_pow() {
            return self.result(AcceptStatus::Invalid, &error.to_string(), Some(hash));
        }
        if self.blocks.contains_key(&hash) {
            return self.result(AcceptStatus::Duplicate, "block already known", Some(hash));
        }
        if block.height() == 0 {
            return self.result(AcceptStatus::Invalid, "genesis already exists", Some(hash));
        }

        let parent_hash = *block.header.prev_hash();
        let Some(parent) = self.blocks.get(&parent_hash) else {
            return self.result(AcceptStatus::Orphan, "unknown parent", Some(hash));
        };
        let parent_height = parent.block.height();
        let Some(expected_height) = parent_height.checked_add(1) else {
            return self.result(AcceptStatus::Invalid, "block height overflow", Some(hash));
        };
        if block.height() != expected_height {
            return self.result(
                AcceptStatus::Invalid,
                "height does not follow parent",
                Some(hash),
            );
        }

        let expected_target =
            match self.expected_target(block.height(), parent.block.header.timestamp()) {
                Ok(target) => target,
                Err(error) => {
                    return self.result(AcceptStatus::Invalid, &error.to_string(), Some(hash))
                }
            };
        if block.header.target() != &expected_target {
            return self.result(
                AcceptStatus::Invalid,
                "target does not match ASERT",
                Some(hash),
            );
        }
        if block.header.target() > &self.config.pow_limit {
            return self.result(AcceptStatus::Invalid, "target above pow_limit", Some(hash));
        }

        let mut timestamps = Vec::with_capacity(MTP_WINDOW);
        let mut ancestor_hash = Some(parent_hash);
        while timestamps.len() < MTP_WINDOW {
            let Some(current_hash) = ancestor_hash else {
                break;
            };
            let ancestor = &self.blocks[&current_hash].block;
            timestamps.push(ancestor.header.timestamp());
            ancestor_hash = if ancestor.height() == 0 {
                None
            } else {
                Some(*ancestor.header.prev_hash())
            };
        }
        let median = match median_time_past(&timestamps, MTP_WINDOW) {
            Ok(median) => median,
            Err(error) => {
                return self.result(AcceptStatus::Invalid, &error.to_string(), Some(hash))
            }
        };
        if block.header.timestamp() <= median {
            return self.result(
                AcceptStatus::Invalid,
                &format!(
                    "timestamp {} not above MTP {median}",
                    block.header.timestamp()
                ),
                Some(hash),
            );
        }
        if let Err(error) = validate_timestamp(block.header.timestamp(), &timestamps, now) {
            if matches!(error, BlockError::TimestampTooFarInFuture) {
                return self.result(
                    AcceptStatus::Invalid,
                    "timestamp too far in the future",
                    Some(hash),
                );
            }
        }

        let mut next_utxos = parent.state.utxos.clone();
        let coinbase = &block.transactions[0];
        let coinbase_value = match total_output_value(coinbase) {
            Ok(value) => value,
            Err(reason) => return self.result(AcceptStatus::Invalid, &reason, Some(hash)),
        };
        for (vout, output) in coinbase.outputs.iter().enumerate() {
            let vout = match u32::try_from(vout) {
                Ok(vout) => vout,
                Err(_) => {
                    return self.result(
                        AcceptStatus::Invalid,
                        "output index out of range",
                        Some(hash),
                    )
                }
            };
            let utxo = Utxo {
                txid: transaction_id(coinbase),
                vout,
                value: output.value,
                script: output.script_pubkey.clone(),
                height: block.height(),
                is_coinbase: true,
            };
            next_utxos.insert((utxo.txid, utxo.vout), utxo);
        }

        let mut fees = 0u64;
        let mut script_ops = 0usize;
        for transaction in block.transactions.iter().skip(1) {
            if let Err(reason) = validate_transaction_inputs(
                transaction,
                block.height(),
                &self.config,
                &next_utxos,
                &mut script_ops,
            ) {
                return self.result(AcceptStatus::Invalid, &reason, Some(hash));
            }
            let total_in =
                match transaction_input_value(transaction, &parent.state.utxos, &next_utxos) {
                    Ok(value) => value,
                    Err(reason) => return self.result(AcceptStatus::Invalid, &reason, Some(hash)),
                };
            let total_out = match total_output_value(transaction) {
                Ok(value) => value,
                Err(reason) => return self.result(AcceptStatus::Invalid, &reason, Some(hash)),
            };
            let fee = total_in - total_out;
            fees = match fees.checked_add(fee) {
                Some(fees) => fees,
                None => {
                    return self.result(AcceptStatus::Invalid, "fee total overflow", Some(hash))
                }
            };
            let txid = transaction_id(transaction);
            for input in &transaction.inputs {
                let outpoint = (array32(&input.prev_txid), input.prev_index);
                next_utxos.remove(&outpoint);
            }
            for (vout, output) in transaction.outputs.iter().enumerate() {
                let vout = match u32::try_from(vout) {
                    Ok(vout) => vout,
                    Err(_) => {
                        return self.result(
                            AcceptStatus::Invalid,
                            "output index out of range",
                            Some(hash),
                        )
                    }
                };
                let utxo = Utxo {
                    txid,
                    vout,
                    value: output.value,
                    script: output.script_pubkey.clone(),
                    height: block.height(),
                    is_coinbase: false,
                };
                next_utxos.insert((txid, vout), utxo);
            }
        }

        let subsidy = self.subsidy(block.height());
        let Some(max_coinbase_value) = subsidy.checked_add(fees) else {
            return self.result(AcceptStatus::Invalid, "coinbase value overflow", Some(hash));
        };
        if coinbase_value > max_coinbase_value {
            return self.result(
                AcceptStatus::Invalid,
                "coinbase exceeds subsidy + fees",
                Some(hash),
            );
        }
        let emitted = match parent.state.emitted.checked_add(subsidy) {
            Some(emitted) if emitted <= MAX_MONEY => emitted,
            _ => {
                return self.result(
                    AcceptStatus::Invalid,
                    "cumulative emission exceeds MAX_MONEY",
                    Some(hash),
                )
            }
        };

        if let Err(error) = persist(&block) {
            return self.result(
                AcceptStatus::StorageError,
                &format!("block persistence failed: {error}"),
                Some(hash),
            );
        }

        let cumulative_work = &parent.cumulative_work + block.header.work();
        self.blocks.insert(
            hash,
            BlockNode {
                block,
                cumulative_work: cumulative_work.clone(),
                state: ChainState {
                    utxos: next_utxos,
                    emitted,
                },
            },
        );
        if cumulative_work > self.blocks[&self.active_tip].cumulative_work {
            self.active_tip = hash;
        }
        self.result(AcceptStatus::Accepted, "", Some(hash))
    }

    pub fn tip(&self) -> &Block {
        &self.blocks[&self.active_tip].block
    }

    pub fn genesis(&self) -> &Block {
        &self.blocks[&self.genesis_hash].block
    }

    pub fn consensus_profile(&self) -> ConsensusProfile {
        self.config.consensus
    }

    pub fn validate_mempool_transaction(
        &self,
        transaction: &PyTx,
    ) -> Result<MempoolValidation, String> {
        let height = self
            .tip()
            .height()
            .checked_add(1)
            .ok_or_else(|| "block height overflow".to_owned())?;
        let utxos = &self.blocks[&self.active_tip].state.utxos;
        let mut script_ops = 0;
        validate_transaction_inputs(transaction, height, &self.config, utxos, &mut script_ops)?;
        let input_value = transaction_input_value(transaction, utxos, utxos)?;
        let output_value = total_output_value(transaction)?;
        let fee = input_value
            .checked_sub(output_value)
            .ok_or_else(|| "inputs below outputs".to_owned())?;
        let spent_outpoints = transaction
            .inputs
            .iter()
            .map(|input| (array32(&input.prev_txid), input.prev_index))
            .collect();
        Ok(MempoolValidation {
            fee,
            spent_outpoints,
        })
    }

    pub fn snapshot(&self) -> Result<ChainSnapshot, String> {
        let tip = self.tip();
        let tip_node = &self.blocks[&self.active_tip];
        let next_target = match tip.height().checked_add(1) {
            Some(height) => Some(
                self.expected_target(height, tip.header.timestamp())
                    .map_err(|error| error.to_string())?,
            ),
            None => None,
        };
        Ok(ChainSnapshot {
            height: tip.height(),
            known_blocks: self.blocks.len() as u64,
            tip_hash: tip.block_hash(),
            timestamp: tip.header.timestamp(),
            target: tip.header.target().clone(),
            next_target,
            proof_of_work: tip.header.pow_value(),
            cumulative_work: tip_node.cumulative_work.clone(),
            emitted: tip_node.state.emitted,
            utxo_count: tip_node.state.utxos.len(),
            utxo_set_hash: self.utxo_set_hash(),
        })
    }

    pub fn utxo_set_hash(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(b"VulcanUTXO\x00");
        for utxo in self.blocks[&self.active_tip].state.utxos.values() {
            digest.update(utxo.txid);
            digest.update(utxo.vout.to_le_bytes());
            digest.update(utxo.value.to_le_bytes());
            digest.update(crate::encode_varint(utxo.script.len() as u64));
            digest.update(&utxo.script);
            digest.update(utxo.height.to_le_bytes());
            digest.update([u8::from(utxo.is_coinbase)]);
        }
        digest.update((self.blocks[&self.active_tip].state.utxos.len() as u64).to_le_bytes());
        digest.finalize().into()
    }

    pub fn balance_of(&self, script: &[u8]) -> u64 {
        self.blocks[&self.active_tip]
            .state
            .utxos
            .values()
            .filter(|utxo| utxo.script == script)
            .map(|utxo| utxo.value)
            .sum()
    }

    fn result(
        &self,
        status: AcceptStatus,
        reason: &str,
        block_hash: Option<[u8; 64]>,
    ) -> AcceptResult {
        let tip = self.tip();
        AcceptResult {
            status,
            reason: reason.to_owned(),
            block_hash,
            tip_hash: tip.block_hash(),
            tip_height: tip.height(),
        }
    }

    fn subsidy(&self, height: u32) -> u64 {
        if self.config.consensus == ConsensusProfile::V5 {
            return v5_block_subsidy(height);
        }
        let era = height / self.config.halving_interval;
        if era >= u64::BITS {
            0
        } else {
            self.config.initial_subsidy >> era
        }
    }

    fn expected_target(
        &self,
        height: u32,
        parent_timestamp: u64,
    ) -> Result<BigUint, crate::difficulty::DifficultyError> {
        let calculate = match self.config.consensus {
            ConsensusProfile::Oracle => asert_target,
            ConsensusProfile::V5 => asert_target_v5,
        };
        calculate(
            height,
            parent_timestamp,
            &self.config.anchor,
            &self.config.pow_limit,
        )
    }
}

fn validate_transaction_inputs(
    transaction: &PyTx,
    height: u32,
    config: &ChainConfig,
    utxos: &BTreeMap<Outpoint, Utxo>,
    script_ops: &mut usize,
) -> Result<(), String> {
    validate_transaction(transaction)?;
    if transaction_is_coinbase(transaction) {
        return Err("coinbase input is not spendable".to_owned());
    }
    if transaction.lock_time >= LOCKTIME_THRESHOLD {
        return Err("lock_time is not a block height".to_owned());
    }
    if transaction.lock_time > height {
        return Err("lock_time in the future".to_owned());
    }
    if transaction.lock_time != 0
        && transaction
            .inputs
            .iter()
            .all(|input| input.sequence == u32::MAX)
    {
        return Err("non-final transaction".to_owned());
    }

    let mut total_in = 0u64;
    for (input_index, input) in transaction.inputs.iter().enumerate() {
        let outpoint = (array32(&input.prev_txid), input.prev_index);
        let utxo = utxos
            .get(&outpoint)
            .ok_or_else(|| format!("missing utxo {}:{}", hex::encode(outpoint.0), outpoint.1))?;
        if utxo.value > MAX_MONEY {
            return Err("utxo value out of range".to_owned());
        }
        if utxo.is_coinbase && height.saturating_sub(utxo.height) < config.coinbase_maturity {
            return Err(format!(
                "immature coinbase {}:{}",
                hex::encode(utxo.txid),
                utxo.vout
            ));
        }
        verify_input(
            transaction,
            input_index,
            &utxo.script,
            &config.network_tag,
            Some(height),
        )
        .map_err(|error| format!("script failed: {error}"))?;
        let input_ops = script_op_count(&input.script_sig)?;
        let output_ops = script_op_count(&utxo.script)?;
        *script_ops = script_ops
            .checked_add(input_ops)
            .and_then(|count| count.checked_add(output_ops))
            .ok_or_else(|| "block script ops limit exceeded".to_owned())?;
        if *script_ops > MAX_BLOCK_SCRIPT_OPS {
            return Err("block script ops limit exceeded".to_owned());
        }
        total_in = total_in
            .checked_add(utxo.value)
            .ok_or_else(|| "input value out of range".to_owned())?;
    }
    let total_out = total_output_value(transaction)?;
    if total_in < total_out {
        return Err("inputs below outputs".to_owned());
    }
    Ok(())
}

fn transaction_input_value(
    transaction: &PyTx,
    original: &BTreeMap<Outpoint, Utxo>,
    current: &BTreeMap<Outpoint, Utxo>,
) -> Result<u64, String> {
    let mut total = 0u64;
    for input in &transaction.inputs {
        let outpoint = (array32(&input.prev_txid), input.prev_index);
        let utxo = original
            .get(&outpoint)
            .or_else(|| current.get(&outpoint))
            .ok_or_else(|| "missing utxo".to_owned())?;
        total = total
            .checked_add(utxo.value)
            .ok_or_else(|| "input value out of range".to_owned())?;
    }
    Ok(total)
}

fn total_output_value(transaction: &PyTx) -> Result<u64, String> {
    transaction.outputs.iter().try_fold(0u64, |total, output| {
        total
            .checked_add(output.value)
            .filter(|value| *value <= MAX_MONEY)
            .ok_or_else(|| "outputs exceed MAX_MONEY".to_owned())
    })
}

fn array32(bytes: &[u8]) -> [u8; 32] {
    let mut value = [0; 32];
    if bytes.len() == value.len() {
        value.copy_from_slice(bytes);
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::BlockHeader;

    fn new_regtest_chain() -> Chain {
        Chain::new(ChainConfig::regtest().unwrap()).unwrap()
    }

    fn block_with_parent(block: &Block, parent_hash: [u8; 64], timestamp: u64) -> Block {
        Block {
            header: BlockHeader::new(
                block.header.version(),
                block.height(),
                parent_hash,
                *block.header.merkle_root(),
                timestamp,
                block.header.target().clone(),
                block.header.nonce(),
            )
            .unwrap(),
            transactions: block.transactions.clone(),
        }
    }

    fn accept_scenario(name: &str) -> (Chain, serde_json::Value) {
        let fixture: serde_json::Value = serde_json::from_str(match name {
            "bad_target" => include_str!("../../../vectors/scenarios/bad_target.json"),
            "bad_timestamp" => include_str!("../../../vectors/scenarios/bad_timestamp.json"),
            "coinbase_over_subsidy" => {
                include_str!("../../../vectors/scenarios/coinbase_over_subsidy.json")
            }
            _ => unreachable!(),
        })
        .unwrap();
        let chain = new_regtest_chain();
        let step = fixture["steps"][0].clone();
        let block =
            Block::from_bytes(&hex::decode(step["block_hex"].as_str().unwrap()).unwrap()).unwrap();
        let now = block.header.timestamp();
        (chain, serde_json::json!({"step": step, "now": now}))
    }

    #[test]
    fn linear_chain_scenario_matches_oracle_block_for_block() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/scenarios/linear_chain.json"))
                .unwrap();
        let mut chain = new_regtest_chain();
        for step in fixture["steps"].as_array().unwrap() {
            let block =
                Block::from_bytes(&hex::decode(step["block_hex"].as_str().unwrap()).unwrap())
                    .unwrap();
            let result = chain.accept_block(block, 1_793_320_000);
            assert_eq!(result.status.as_str(), step["status"].as_str().unwrap());
            assert_eq!(
                hex::encode(result.tip_hash),
                step["tip_hash"].as_str().unwrap()
            );
            assert_eq!(
                result.tip_height,
                step["tip_height"].as_u64().unwrap() as u32
            );
        }
        assert_eq!(chain.snapshot().unwrap().height, 5);
    }

    #[test]
    fn regtest_block_matches_oracle_utxo_hash_and_work() {
        let vector: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/regtest_block.json")).unwrap();
        let mut chain = new_regtest_chain();
        let block = Block::from_bytes(&hex::decode(vector["block_hex"].as_str().unwrap()).unwrap())
            .unwrap();
        let result = chain.accept_block(block, 1_793_318_520);
        assert_eq!(result.status, AcceptStatus::Accepted);
        assert_eq!(
            hex::encode(result.tip_hash),
            vector["tip"].as_str().unwrap()
        );
        assert_eq!(
            hex::encode(chain.utxo_set_hash()),
            vector["utxo_set_hash"].as_str().unwrap()
        );
        assert_eq!(chain.snapshot().unwrap().cumulative_work.to_string(), "2");
    }

    #[test]
    fn invalid_scenarios_match_oracle_and_do_not_change_state() {
        for name in ["bad_target", "bad_timestamp", "coinbase_over_subsidy"] {
            let (mut chain, input) = accept_scenario(name);
            let step = &input["step"];
            let block =
                Block::from_bytes(&hex::decode(step["block_hex"].as_str().unwrap()).unwrap())
                    .unwrap();
            let before = chain.snapshot().unwrap();
            let result = chain.accept_block(block, input["now"].as_u64().unwrap());
            assert_eq!(
                result.status.as_str(),
                step["status"].as_str().unwrap(),
                "{name}"
            );
            assert_eq!(result.reason, step["reason"].as_str().unwrap(), "{name}");
            assert_eq!(chain.snapshot().unwrap(), before, "{name}");
        }
    }

    #[test]
    fn persistence_failure_does_not_commit_the_block() {
        let mut chain = new_regtest_chain();
        let vector: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/regtest_block.json")).unwrap();
        let block = Block::from_bytes(&hex::decode(vector["block_hex"].as_str().unwrap()).unwrap())
            .unwrap();
        let before = chain.snapshot().unwrap();

        let result = chain
            .accept_block_with_persistence(block, 1_793_318_520, |_| Err("disk full".to_owned()));

        assert_eq!(result.status, AcceptStatus::StorageError);
        assert_eq!(result.reason, "block persistence failed: disk full");
        assert_eq!(chain.snapshot().unwrap(), before);
    }

    #[test]
    fn duplicate_and_orphan_blocks_are_classified() {
        let mut chain = new_regtest_chain();
        let genesis = chain.tip().clone();
        let duplicate = chain.accept_block(genesis.clone(), genesis.header.timestamp());
        assert_eq!(duplicate.status, AcceptStatus::Duplicate);

        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/scenarios/linear_chain.json"))
                .unwrap();
        let first = &fixture["steps"][0];
        let block =
            Block::from_bytes(&hex::decode(first["block_hex"].as_str().unwrap()).unwrap()).unwrap();
        let orphan = Block {
            header: crate::block::BlockHeader::new(
                1,
                1,
                [0x44; 64],
                *block.header.merkle_root(),
                1_793_318_520,
                max_target(),
                0,
            )
            .unwrap(),
            transactions: block.transactions,
        };
        let result = chain.accept_block(orphan, 1_793_318_520);
        assert_eq!(result.status, AcceptStatus::Orphan);
    }

    #[test]
    fn higher_cumulative_work_side_branch_becomes_active() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/scenarios/linear_chain.json"))
                .unwrap();
        let first = Block::from_bytes(
            &hex::decode(fixture["steps"][0]["block_hex"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        let second = Block::from_bytes(
            &hex::decode(fixture["steps"][1]["block_hex"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        let mut chain = new_regtest_chain();

        assert_eq!(
            chain.accept_block(first.clone(), 1_793_320_000).status,
            AcceptStatus::Accepted
        );
        let original_tip = chain.tip().block_hash();
        let side_first = block_with_parent(
            &first,
            *first.header.prev_hash(),
            first.header.timestamp() + 1,
        );
        assert_eq!(
            chain.accept_block(side_first.clone(), 1_793_320_000).status,
            AcceptStatus::Accepted
        );
        assert_eq!(chain.tip().block_hash(), original_tip);
        assert_eq!(chain.snapshot().unwrap().known_blocks, 3);

        let side_second =
            block_with_parent(&second, side_first.block_hash(), second.header.timestamp());
        let result = chain.accept_block(side_second.clone(), 1_793_320_000);
        assert_eq!(result.status, AcceptStatus::Accepted);
        assert_eq!(result.tip_hash, side_second.block_hash());
        assert_eq!(result.tip_height, 2);
        assert_eq!(chain.snapshot().unwrap().known_blocks, 4);
        assert_eq!(
            chain.snapshot().unwrap().cumulative_work,
            BigUint::from(3u8)
        );
    }

    #[test]
    fn subsidy_rounding_matches_oracle_at_era_boundaries() {
        let chain = new_regtest_chain();
        assert_eq!(chain.subsidy(9), BLOCK_SUBSIDY);
        assert_eq!(chain.subsidy(10), BLOCK_SUBSIDY / 2);
        assert_eq!(chain.subsidy(640), 0);
    }

    #[test]
    fn mainnet_activates_v5_bedrock_emission_rules() {
        let chain = Chain::new(ChainConfig::mainnet().unwrap()).unwrap();
        assert_eq!(chain.consensus_profile(), ConsensusProfile::V5);
        assert_eq!(chain.subsidy(0), 0);
        assert_eq!(chain.subsidy(1), V5_INITIAL_SUBSIDY);
        assert_eq!(chain.subsidy(V5_EMISSION_ERA_BLOCKS), V5_INITIAL_SUBSIDY);
        assert_eq!(
            chain.subsidy(V5_EMISSION_ERA_BLOCKS + 1),
            V5_INITIAL_SUBSIDY * 31 / 32
        );
    }
}
