use k256::ecdsa::{signature::hazmat::PrehashVerifier, Signature, VerifyingKey};

use crate::{address::hash160, double_sha256, encode_varint, serialize_transaction, PyTx, PyTxIn};

const SIGHASH_DOMAIN: &[u8] = b"VulcanSighash\x00";
const SIGHASH_ALL: u32 = 1;

pub fn verify_input(
    transaction: &PyTx,
    input_index: usize,
    script_pubkey: &[u8],
    network_tag: &[u8],
) -> Result<(), String> {
    let input = transaction
        .inputs
        .get(input_index)
        .ok_or_else(|| "input_index out of range".to_owned())?;

    if script_pubkey == [0x51] {
        return if input.script_sig.is_empty() {
            Ok(())
        } else {
            Err("OP_TRUE input script must be empty".to_owned())
        };
    }

    if script_pubkey.len() != 25
        || script_pubkey[0..3] != [0x76, 0xa9, 0x14]
        || script_pubkey[23..] != [0x88, 0xac]
    {
        return Err("unsupported scriptPubKey".to_owned());
    }

    let (signature_bytes, public_key_bytes) = parse_unlocking_script(&input.script_sig)?;
    if hash160(public_key_bytes).as_slice() != &script_pubkey[3..23] {
        return Err("P2PKH public key hash mismatch".to_owned());
    }
    if !(33..=65).contains(&public_key_bytes.len()) {
        return Err("invalid public key length".to_owned());
    }
    if !(8..=72).contains(&signature_bytes.len()) {
        return Err("bad DER signature length".to_owned());
    }

    let signature =
        Signature::from_der(signature_bytes).map_err(|_| "invalid DER signature".to_owned())?;
    if signature.normalize_s().is_some() {
        return Err("high-S signature".to_owned());
    }
    let public_key = VerifyingKey::from_sec1_bytes(public_key_bytes)
        .map_err(|_| "invalid public key".to_owned())?;
    let digest = signature_hash(transaction, input_index, script_pubkey, network_tag)?;
    public_key
        .verify_prehash(&digest, &signature)
        .map_err(|_| "signature verification failed".to_owned())
}

fn parse_unlocking_script(script: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let signature_len = *script.first().ok_or("missing signature push")? as usize;
    if !(1..=75).contains(&signature_len) {
        return Err("signature must use a direct data push".to_owned());
    }
    let signature_end = 1usize
        .checked_add(signature_len)
        .ok_or("signature push length overflow")?;
    let public_key_push = *script.get(signature_end).ok_or("missing public key push")? as usize;
    if !(1..=75).contains(&public_key_push) {
        return Err("public key must use a direct data push".to_owned());
    }
    let public_key_start = signature_end + 1;
    let public_key_end = public_key_start
        .checked_add(public_key_push)
        .ok_or("public key push length overflow")?;
    if public_key_end != script.len() {
        return Err("trailing or truncated unlocking script".to_owned());
    }
    Ok((
        &script[1..signature_end],
        &script[public_key_start..public_key_end],
    ))
}

fn signature_hash(
    transaction: &PyTx,
    input_index: usize,
    script_pubkey: &[u8],
    network_tag: &[u8],
) -> Result<[u8; 32], String> {
    if network_tag != b"vulcan-main" && network_tag != b"vulcan-test" {
        return Err("unknown network tag".to_owned());
    }
    let input_index_u32 =
        u32::try_from(input_index).map_err(|_| "input_index out of range".to_owned())?;
    let mut inputs = transaction.inputs.clone();
    inputs[input_index] = PyTxIn {
        script_sig: script_pubkey.to_vec(),
        ..inputs[input_index].clone()
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PyTxOut;

    #[test]
    fn p2pkh_signature_matches_python_oracle_vector() {
        let vector: serde_json::Value =
            serde_json::from_str(include_str!("../../../vectors/p2pkh.json")).unwrap();
        let signature = hex::decode(vector["script_sig"].as_str().unwrap()).unwrap();
        let script_pubkey = hex::decode(vector["script_pubkey"].as_str().unwrap()).unwrap();
        let mut transaction = crate::parse_transaction(
            &hex::decode(vector["tx_serialized"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        transaction.inputs[0].script_sig = signature;
        assert_eq!(
            hex::encode(signature_hash(&transaction, 0, &script_pubkey, b"vulcan-main").unwrap()),
            vector["sighash"].as_str().unwrap()
        );
        assert_eq!(
            verify_input(&transaction, 0, &script_pubkey, b"vulcan-main"),
            Ok(())
        );
    }

    #[test]
    fn op_true_accepts_only_an_empty_unlocking_script() {
        let transaction = PyTx {
            version: 1,
            inputs: vec![PyTxIn {
                prev_txid: vec![1; 32],
                prev_index: 0,
                script_sig: vec![],
                sequence: u32::MAX,
            }],
            outputs: vec![PyTxOut {
                value: 1,
                script_pubkey: vec![0x51],
            }],
            lock_time: 0,
        };
        assert_eq!(
            verify_input(&transaction, 0, &[0x51], b"vulcan-test"),
            Ok(())
        );
        let mut invalid = transaction;
        invalid.inputs[0].script_sig.push(0);
        assert!(verify_input(&invalid, 0, &[0x51], b"vulcan-test").is_err());
    }

    #[test]
    fn unsupported_scripts_fail_closed() {
        let transaction = PyTx {
            version: 1,
            inputs: vec![PyTxIn {
                prev_txid: vec![1; 32],
                prev_index: 0,
                script_sig: vec![],
                sequence: u32::MAX,
            }],
            outputs: vec![PyTxOut {
                value: 1,
                script_pubkey: vec![0x6a],
            }],
            lock_time: 0,
        };
        assert_eq!(
            verify_input(&transaction, 0, &[0x6a], b"vulcan-test"),
            Err("unsupported scriptPubKey".to_owned())
        );
    }
}
