use k256::ecdsa::{signature::hazmat::PrehashVerifier, Signature, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::{
    address::hash160,
    double_sha256, encode_varint,
    params::{
        LOCKTIME_THRESHOLD, MAX_OPS_PER_SCRIPT, MAX_SCRIPT_ELEMENT_SIZE, MAX_SCRIPT_SIZE,
        MAX_STACK_ITEMS,
    },
    serialize_transaction, PyTx,
};

const SIGHASH_DOMAIN: &[u8] = b"VulcanSighash\x00";
const SIGHASH_ALL: u32 = 1;

const OP_0: u8 = 0x00;
const OP_PUSHDATA1: u8 = 0x4c;
const OP_PUSHDATA2: u8 = 0x4d;
const OP_PUSHDATA4: u8 = 0x4e;
const OP_1: u8 = 0x51;
const OP_16: u8 = 0x60;
const OP_IF: u8 = 0x63;
const OP_ELSE: u8 = 0x67;
const OP_ENDIF: u8 = 0x68;
const OP_DROP: u8 = 0x75;
const OP_DUP: u8 = 0x76;
const OP_EQUALVERIFY: u8 = 0x88;
const OP_SHA256: u8 = 0xa8;
const OP_HASH160: u8 = 0xa9;
const OP_CHECKSIG: u8 = 0xac;
const OP_CHECKLOCKTIMEVERIFY: u8 = 0xb1;

#[derive(Clone, Debug)]
struct Operation {
    opcode: u8,
    data: Option<Vec<u8>>,
}

#[derive(Clone, Copy)]
struct Context<'a> {
    transaction: &'a PyTx,
    input_index: usize,
    digest: [u8; 32],
    block_height: Option<u32>,
}

#[derive(Clone, Copy)]
struct Condition {
    parent_executing: bool,
    branch_condition: bool,
    else_seen: bool,
}

pub fn verify_input(
    transaction: &PyTx,
    input_index: usize,
    script_pubkey: &[u8],
    network_tag: &[u8],
    block_height: Option<u32>,
) -> Result<(), String> {
    let input = transaction
        .inputs
        .get(input_index)
        .ok_or_else(|| "input_index out of range".to_owned())?;
    verify_script(
        transaction,
        input_index,
        &input.script_sig,
        script_pubkey,
        network_tag,
        block_height,
    )
}

pub fn verify_script(
    transaction: &PyTx,
    input_index: usize,
    script_sig: &[u8],
    script_pubkey: &[u8],
    network_tag: &[u8],
    block_height: Option<u32>,
) -> Result<(), String> {
    if script_sig.len() > MAX_SCRIPT_SIZE || script_pubkey.len() > MAX_SCRIPT_SIZE {
        return Err("script too large".to_owned());
    }
    let signature_hash = signature_hash(transaction, input_index, script_pubkey, network_tag)?;
    let context = Context {
        transaction,
        input_index,
        digest: signature_hash,
        block_height,
    };
    let mut stack = Vec::new();
    run_script(&parse_script(script_sig)?, &mut stack, &context, true)?;
    run_script(&parse_script(script_pubkey)?, &mut stack, &context, false)?;
    if stack.len() != 1 {
        return Err("cleanstack: exactly one element required".to_owned());
    }
    if !cast_bool(&stack[0]) {
        return Err("script evaluated to false".to_owned());
    }
    Ok(())
}

pub fn signature_hash(
    transaction: &PyTx,
    input_index: usize,
    script_pubkey: &[u8],
    network_tag: &[u8],
) -> Result<[u8; 32], String> {
    if network_tag != b"vulcan-main" && network_tag != b"vulcan-test" {
        return Err("unknown network tag".to_owned());
    }
    if script_pubkey.len() > MAX_SCRIPT_SIZE {
        return Err("script_pubkey too large".to_owned());
    }
    let input_index_u32 =
        u32::try_from(input_index).map_err(|_| "input_index out of range".to_owned())?;
    let mut inputs = transaction.inputs.clone();
    let input = inputs
        .get_mut(input_index)
        .ok_or_else(|| "input_index out of range".to_owned())?;
    input.script_sig = script_pubkey.to_vec();
    let unsigned = PyTx {
        version: transaction.version,
        inputs,
        outputs: transaction.outputs.clone(),
        lock_time: transaction.lock_time,
    };
    let mut preimage = Vec::new();
    preimage.extend_from_slice(SIGHASH_DOMAIN);
    preimage.extend(encode_varint(network_tag.len() as u64));
    preimage.extend_from_slice(network_tag);
    preimage.extend_from_slice(&input_index_u32.to_le_bytes());
    preimage.extend_from_slice(&SIGHASH_ALL.to_le_bytes());
    preimage.extend(serialize_transaction(&unsigned));
    let digest = double_sha256(&preimage);
    let mut result = [0; 32];
    result.copy_from_slice(&digest);
    Ok(result)
}

pub fn verify_digest(public_key: &[u8], signature: &[u8], digest: &[u8]) -> Result<bool, String> {
    if digest.len() != 32 {
        return Err("digest must be 32 bytes".to_owned());
    }
    if !(33..=65).contains(&public_key.len()) {
        return Err("invalid public key length".to_owned());
    }
    if !(8..=72).contains(&signature.len()) {
        return Err("bad DER signature length".to_owned());
    }
    let parsed_signature =
        Signature::from_der(signature).map_err(|_| "invalid DER signature".to_owned())?;
    if parsed_signature.to_der().as_bytes() != signature {
        return Err("non-canonical DER signature".to_owned());
    }
    if parsed_signature.normalize_s().is_some() {
        return Err("high-S signature".to_owned());
    }
    let public_key =
        VerifyingKey::from_sec1_bytes(public_key).map_err(|_| "invalid public key".to_owned())?;
    let digest: &[u8; 32] = digest
        .try_into()
        .map_err(|_| "digest must be 32 bytes".to_owned())?;
    Ok(public_key.verify_prehash(digest, &parsed_signature).is_ok())
}

pub fn encode_script_num(value: u32) -> Vec<u8> {
    if value == 0 {
        return Vec::new();
    }
    let bytes = value.to_le_bytes();
    let mut size = bytes.len();
    while size > 1 && bytes[size - 1] == 0 {
        size -= 1;
    }
    let mut encoded = bytes[..size].to_vec();
    if encoded[size - 1] & 0x80 != 0 {
        encoded.push(0);
    }
    encoded
}

pub fn decode_script_num(data: &[u8]) -> Result<u64, String> {
    if data.len() > 5 {
        return Err("script number too large".to_owned());
    }
    if data.is_empty() {
        return Ok(0);
    }
    if data[data.len() - 1] & 0x80 != 0 {
        return Err("negative script number".to_owned());
    }
    if data == [0]
        || (data.len() > 1 && data[data.len() - 1] == 0 && data[data.len() - 2] & 0x80 == 0)
    {
        return Err("non-minimal script number".to_owned());
    }
    let mut value = [0; 8];
    value[..data.len()].copy_from_slice(data);
    Ok(u64::from_le_bytes(value))
}

pub fn push_data(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() > MAX_SCRIPT_ELEMENT_SIZE {
        return Err("script element too large".to_owned());
    }
    let mut encoded = Vec::new();
    match data.len() {
        size @ 0..=75 => encoded.push(size as u8),
        size @ 76..=255 => {
            encoded.extend_from_slice(&[OP_PUSHDATA1, size as u8]);
        }
        size @ 256..=65535 => {
            encoded.push(OP_PUSHDATA2);
            encoded.extend_from_slice(&(size as u16).to_le_bytes());
        }
        size => {
            encoded.push(OP_PUSHDATA4);
            encoded.extend_from_slice(&(size as u32).to_le_bytes());
        }
    }
    encoded.extend_from_slice(data);
    Ok(encoded)
}

pub fn p2pkh_script_sig(signature: &[u8], public_key: &[u8]) -> Result<Vec<u8>, String> {
    let mut script = push_data(signature)?;
    script.extend(push_data(public_key)?);
    Ok(script)
}

pub fn htlc_script(
    payment_hash: &[u8],
    receiver_public_key: &[u8],
    sender_public_key: &[u8],
    locktime_height: u32,
) -> Result<Vec<u8>, String> {
    if payment_hash.len() != 32 {
        return Err("payment hash must be 32 bytes (SHA-256)".to_owned());
    }
    validate_public_key(receiver_public_key)?;
    validate_public_key(sender_public_key)?;
    if locktime_height == 0 || locktime_height >= LOCKTIME_THRESHOLD {
        return Err("locktime must be a block height".to_owned());
    }
    let mut script = vec![OP_IF, OP_SHA256];
    script.extend(push_data(payment_hash)?);
    script.push(OP_EQUALVERIFY);
    script.extend(push_data(receiver_public_key)?);
    script.extend_from_slice(&[OP_CHECKSIG, OP_ELSE]);
    script.extend(push_data(&encode_script_num(locktime_height))?);
    script.extend_from_slice(&[OP_CHECKLOCKTIMEVERIFY, OP_DROP]);
    script.extend(push_data(sender_public_key)?);
    script.extend_from_slice(&[OP_CHECKSIG, OP_ENDIF]);
    if script.len() > MAX_SCRIPT_SIZE {
        return Err("script too large".to_owned());
    }
    Ok(script)
}

pub fn htlc_claim_script_sig(signature: &[u8], preimage: &[u8]) -> Result<Vec<u8>, String> {
    let mut script = push_data(signature)?;
    script.extend(push_data(preimage)?);
    script.push(OP_1);
    Ok(script)
}

pub fn htlc_refund_script_sig(signature: &[u8]) -> Result<Vec<u8>, String> {
    let mut script = push_data(signature)?;
    script.push(OP_0);
    Ok(script)
}

pub fn script_op_count(script: &[u8]) -> Result<usize, String> {
    Ok(parse_script(script)?
        .iter()
        .filter(|operation| !is_push_opcode(operation.opcode))
        .count())
}

fn validate_public_key(public_key: &[u8]) -> Result<(), String> {
    if !(33..=65).contains(&public_key.len()) {
        return Err("invalid public key length".to_owned());
    }
    VerifyingKey::from_sec1_bytes(public_key).map_err(|_| "invalid public key".to_owned())?;
    Ok(())
}

fn parse_script(script: &[u8]) -> Result<Vec<Operation>, String> {
    let mut operations = Vec::new();
    let mut position = 0usize;
    while position < script.len() {
        let opcode = script[position];
        position += 1;
        if opcode == OP_0 {
            operations.push(Operation {
                opcode,
                data: Some(Vec::new()),
            });
        } else if (1..=75).contains(&opcode) {
            let end = position
                .checked_add(opcode as usize)
                .ok_or_else(|| "truncated push".to_owned())?;
            let data = script
                .get(position..end)
                .ok_or_else(|| "truncated push".to_owned())?;
            operations.push(Operation {
                opcode,
                data: Some(data.to_vec()),
            });
            position = end;
        } else if matches!(opcode, OP_PUSHDATA1 | OP_PUSHDATA2 | OP_PUSHDATA4) {
            let width = match opcode {
                OP_PUSHDATA1 => 1,
                OP_PUSHDATA2 => 2,
                _ => 4,
            };
            let length_end = position
                .checked_add(width)
                .ok_or_else(|| "truncated PUSHDATA length".to_owned())?;
            let length_bytes = script
                .get(position..length_end)
                .ok_or_else(|| "truncated PUSHDATA length".to_owned())?;
            let mut decoded_length = [0; 4];
            decoded_length[..width].copy_from_slice(length_bytes);
            let length = u32::from_le_bytes(decoded_length) as usize;
            position = length_end;
            let end = position
                .checked_add(length)
                .ok_or_else(|| "truncated PUSHDATA payload".to_owned())?;
            let data = script
                .get(position..end)
                .ok_or_else(|| "truncated PUSHDATA payload".to_owned())?;
            operations.push(Operation {
                opcode,
                data: Some(data.to_vec()),
            });
            position = end;
        } else if (OP_1..=OP_16).contains(&opcode) {
            operations.push(Operation {
                opcode,
                data: Some(vec![opcode - OP_1 + 1]),
            });
        } else if is_supported_opcode(opcode) {
            operations.push(Operation { opcode, data: None });
        } else {
            return Err(format!("undefined opcode 0x{opcode:02x}"));
        }
    }
    Ok(operations)
}

fn is_supported_opcode(opcode: u8) -> bool {
    matches!(
        opcode,
        OP_IF
            | OP_ELSE
            | OP_ENDIF
            | OP_DROP
            | OP_DUP
            | OP_EQUALVERIFY
            | OP_SHA256
            | OP_HASH160
            | OP_CHECKSIG
            | OP_CHECKLOCKTIMEVERIFY
    )
}

fn is_push_opcode(opcode: u8) -> bool {
    opcode == OP_0 || (1..=OP_PUSHDATA4).contains(&opcode) || (OP_1..=OP_16).contains(&opcode)
}

fn run_script(
    operations: &[Operation],
    stack: &mut Vec<Vec<u8>>,
    context: &Context<'_>,
    push_only: bool,
) -> Result<(), String> {
    let mut executing = true;
    let mut conditions = Vec::<Condition>::new();
    let mut operation_count = 0usize;

    for operation in operations {
        let opcode = operation.opcode;
        if !is_push_opcode(opcode) {
            operation_count += 1;
            if operation_count > MAX_OPS_PER_SCRIPT {
                return Err("too many operations".to_owned());
            }
        }

        if matches!(opcode, OP_IF | OP_ELSE | OP_ENDIF) {
            match opcode {
                OP_IF if executing => {
                    let value = stack.pop().ok_or_else(|| "IF on empty stack".to_owned())?;
                    let condition = cast_bool(&value);
                    conditions.push(Condition {
                        parent_executing: true,
                        branch_condition: condition,
                        else_seen: false,
                    });
                    executing = condition;
                }
                OP_IF => {
                    conditions.push(Condition {
                        parent_executing: false,
                        branch_condition: false,
                        else_seen: false,
                    });
                    executing = false;
                }
                OP_ELSE => {
                    let condition = conditions
                        .last_mut()
                        .ok_or_else(|| "ELSE without IF".to_owned())?;
                    if condition.else_seen {
                        return Err("duplicate ELSE".to_owned());
                    }
                    condition.else_seen = true;
                    executing = condition.parent_executing && !condition.branch_condition;
                }
                OP_ENDIF => {
                    let condition = conditions
                        .pop()
                        .ok_or_else(|| "ENDIF without IF".to_owned())?;
                    executing = condition.parent_executing;
                }
                _ => unreachable!(),
            }
            continue;
        }

        if !executing {
            continue;
        }
        if push_only && !is_push_opcode(opcode) {
            return Err("scriptSig may only push data".to_owned());
        }
        if is_push_opcode(opcode) {
            push_stack(stack, operation.data.as_deref().unwrap_or_default())?;
            continue;
        }

        match opcode {
            OP_DUP => {
                let value = stack
                    .last()
                    .ok_or_else(|| "DUP on empty stack".to_owned())?
                    .clone();
                push_stack(stack, &value)?;
            }
            OP_DROP => {
                stack
                    .pop()
                    .ok_or_else(|| "DROP on empty stack".to_owned())?;
            }
            OP_SHA256 => {
                let value = stack
                    .pop()
                    .ok_or_else(|| "SHA256 on empty stack".to_owned())?;
                push_stack(stack, &Sha256::digest(value))?;
            }
            OP_HASH160 => {
                let value = stack
                    .pop()
                    .ok_or_else(|| "HASH160 on empty stack".to_owned())?;
                push_stack(stack, &hash160(&value))?;
            }
            OP_EQUALVERIFY => {
                if stack.len() < 2 {
                    return Err("EQUALVERIFY needs two elements".to_owned());
                }
                let right = stack.pop().expect("stack length checked");
                let left = stack.pop().expect("stack length checked");
                if left != right {
                    return Err("EQUALVERIFY failed".to_owned());
                }
            }
            OP_CHECKSIG => {
                if stack.len() < 2 {
                    return Err("CHECKSIG needs two elements".to_owned());
                }
                let public_key = stack.pop().expect("stack length checked");
                let signature = stack.pop().expect("stack length checked");
                let valid = verify_digest(&public_key, &signature, &context.digest)?;
                push_stack(stack, if valid { &[1] } else { &[] })?;
            }
            OP_CHECKLOCKTIMEVERIFY => check_locktime(stack, context)?,
            _ => return Err(format!("unsupported opcode 0x{opcode:02x}")),
        }
    }
    if !conditions.is_empty() {
        return Err("unbalanced IF/ENDIF".to_owned());
    }
    Ok(())
}

fn check_locktime(stack: &[Vec<u8>], context: &Context<'_>) -> Result<(), String> {
    let encoded = stack
        .last()
        .ok_or_else(|| "CHECKLOCKTIMEVERIFY on empty stack".to_owned())?;
    let locktime = decode_script_num(encoded)?;
    if locktime >= LOCKTIME_THRESHOLD as u64 {
        return Err("locktime is not a block height".to_owned());
    }
    let input = &context.transaction.inputs[context.input_index];
    if input.sequence == u32::MAX {
        return Err("CHECKLOCKTIMEVERIFY with final sequence".to_owned());
    }
    if context.transaction.lock_time < locktime as u32 {
        return Err("transaction lock_time below CLTV".to_owned());
    }
    if context.transaction.lock_time >= LOCKTIME_THRESHOLD {
        return Err("transaction lock_time is not a block height".to_owned());
    }
    let block_height = context
        .block_height
        .ok_or_else(|| "block height required for CHECKLOCKTIMEVERIFY".to_owned())?;
    if block_height < context.transaction.lock_time {
        return Err("block height below transaction lock_time".to_owned());
    }
    Ok(())
}

fn push_stack(stack: &mut Vec<Vec<u8>>, data: &[u8]) -> Result<(), String> {
    if data.len() > MAX_SCRIPT_ELEMENT_SIZE {
        return Err("stack element too large".to_owned());
    }
    stack.push(data.to_vec());
    if stack.len() > MAX_STACK_ITEMS {
        return Err("stack too large".to_owned());
    }
    Ok(())
}

fn cast_bool(data: &[u8]) -> bool {
    if data.is_empty() {
        return false;
    }
    if data[data.len() - 1] == 0x80 {
        return data[..data.len() - 1].iter().any(|byte| *byte != 0);
    }
    data.iter().any(|byte| *byte != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_transaction, PyTxIn};

    fn htlc_vector() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../vectors/htlc.json")).unwrap()
    }

    #[test]
    fn p2pkh_signature_matches_python_oracle_vector() {
        let vector: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/p2pkh.json")).unwrap();
        let mut transaction =
            parse_transaction(&hex::decode(vector["tx_serialized"].as_str().unwrap()).unwrap())
                .unwrap();
        transaction.inputs[0].script_sig =
            hex::decode(vector["script_sig"].as_str().unwrap()).unwrap();
        let script_pubkey = hex::decode(vector["script_pubkey"].as_str().unwrap()).unwrap();
        assert_eq!(
            hex::encode(signature_hash(&transaction, 0, &script_pubkey, b"vulcan-main").unwrap()),
            vector["sighash"].as_str().unwrap()
        );
        assert_eq!(
            verify_input(&transaction, 0, &script_pubkey, b"vulcan-main", Some(1)),
            Ok(())
        );
    }

    #[test]
    fn htlc_builder_and_claim_refund_scripts_match_oracle_vectors() {
        let vector = htlc_vector();
        let payment_hash = hex::decode(vector["payment_hash"].as_str().unwrap()).unwrap();
        let receiver = hex::decode(vector["receiver_pubkey"].as_str().unwrap()).unwrap();
        let sender = hex::decode(vector["sender_pubkey"].as_str().unwrap()).unwrap();
        let script = htlc_script(&payment_hash, &receiver, &sender, 500).unwrap();
        assert_eq!(hex::encode(&script), vector["script"].as_str().unwrap());

        for (transaction_name, script_sig_name, height) in [
            ("claim_tx_serialized", "claim_script_sig", 501),
            ("refund_tx_serialized", "refund_script_sig", 501),
        ] {
            let mut transaction = parse_transaction(
                &hex::decode(vector[transaction_name].as_str().unwrap()).unwrap(),
            )
            .unwrap();
            transaction.inputs[0].script_sig =
                hex::decode(vector[script_sig_name].as_str().unwrap()).unwrap();
            verify_input(&transaction, 0, &script, b"vulcan-main", Some(height)).unwrap();
        }
    }

    #[test]
    fn htlc_refund_requires_cltv_height_and_nonfinal_sequence() {
        let vector = htlc_vector();
        let script = hex::decode(vector["script"].as_str().unwrap()).unwrap();
        let mut transaction = parse_transaction(
            &hex::decode(vector["refund_tx_serialized"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        transaction.inputs[0].script_sig =
            hex::decode(vector["refund_script_sig"].as_str().unwrap()).unwrap();
        assert_eq!(
            verify_input(&transaction, 0, &script, b"vulcan-main", Some(499)),
            Err("block height below transaction lock_time".to_owned())
        );
        transaction.inputs[0].sequence = u32::MAX;
        assert_eq!(
            verify_input(&transaction, 0, &script, b"vulcan-main", Some(501)),
            Err("CHECKLOCKTIMEVERIFY with final sequence".to_owned())
        );
    }

    #[test]
    fn op_true_and_script_limits_are_enforced() {
        let transaction = PyTx {
            version: 1,
            inputs: vec![PyTxIn {
                prev_txid: vec![1; 32],
                prev_index: 0,
                script_sig: vec![],
                sequence: u32::MAX,
            }],
            outputs: vec![],
            lock_time: 0,
        };
        assert_eq!(
            verify_input(&transaction, 0, &[OP_1], b"vulcan-test", None),
            Ok(())
        );
        assert_eq!(
            verify_input(&transaction, 0, &[OP_0, OP_0], b"vulcan-test", None),
            Err("cleanstack: exactly one element required".to_owned())
        );
        let too_many_ops = vec![OP_DUP; MAX_OPS_PER_SCRIPT + 1];
        assert_eq!(
            script_op_count(&too_many_ops).unwrap(),
            MAX_OPS_PER_SCRIPT + 1
        );
        assert!(verify_script(&transaction, 0, &[], &too_many_ops, b"vulcan-test", None).is_err());
    }
}
