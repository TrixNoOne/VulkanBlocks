use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use k256::{
    ecdsa::{signature::hazmat::PrehashSigner, Signature, SigningKey},
    FieldBytes,
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};
use vulkan_core::{
    address::{hash160, p2pkh_script, pubkey_to_address, Network},
    script::{p2pkh_script_sig, signature_hash},
    serialize_transaction, PyTx,
};
use zeroize::Zeroizing;

const KEYSTORE_VERSION: u32 = 1;
const KDF_NAME: &str = "argon2id";
const KDF_MEMORY_KIB: u32 = 65_536;
const KDF_ITERATIONS: u32 = 3;
const KDF_LANES: u32 = 1;
const PASSWORD_MIN_BYTES: usize = 12;
const PASSWORD_MAX_BYTES: usize = 1_024;
const MAX_KEYSTORE_BYTES: u64 = 4_096;
const SALT_BYTES: usize = 16;
const NONCE_BYTES: usize = 24;
const SECRET_BYTES: usize = 32;
const AAD_PREFIX: &[u8] = b"VulkanWalletKeystore\x00";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct KeyStoreFile {
    version: u32,
    network: String,
    kdf: String,
    kdf_memory_kib: u32,
    kdf_iterations: u32,
    kdf_lanes: u32,
    salt: String,
    nonce: String,
    ciphertext: String,
}

pub struct Wallet {
    signing_key: SigningKey,
    network: Network,
}

impl Wallet {
    pub fn create(path: &Path, network: Network, password: &str) -> Result<String, String> {
        validate_password(password)?;
        let signing_key = SigningKey::random(&mut OsRng);
        let address = address_for_key(&signing_key, network)?;
        let secret = Zeroizing::new(<[u8; SECRET_BYTES]>::from(signing_key.to_bytes()));
        let keystore = encrypt_key(&secret, network, password)?;
        save_keystore(path, &keystore)?;
        Ok(address)
    }

    pub fn open(path: &Path, password: &str) -> Result<Self, String> {
        validate_password(password)?;
        let keystore = read_keystore(path)?;
        let network = parse_network(&keystore.network)?;
        validate_keystore(&keystore)?;
        let secret = decrypt_key(&keystore, network, password)?;
        let field_bytes = FieldBytes::from(*secret);
        let signing_key = SigningKey::from_bytes(&field_bytes)
            .map_err(|_| "keystore contains an invalid private key".to_owned())?;
        Ok(Self {
            signing_key,
            network,
        })
    }

    pub fn address(&self) -> Result<String, String> {
        address_for_key(&self.signing_key, self.network)
    }

    pub fn public_key(&self) -> Vec<u8> {
        self.signing_key
            .verifying_key()
            .to_encoded_point(true)
            .as_bytes()
            .to_vec()
    }

    pub fn sign_p2pkh_input(
        &self,
        transaction: &mut PyTx,
        input_index: usize,
        previous_script_pubkey: &[u8],
    ) -> Result<(), String> {
        let public_key = self.public_key();
        let expected_script = p2pkh_script(&hash160(&public_key));
        if previous_script_pubkey != expected_script {
            return Err("previous output is not controlled by this wallet".to_owned());
        }
        let digest = signature_hash(
            transaction,
            input_index,
            previous_script_pubkey,
            network_tag(self.network),
        )?;
        let signature: Signature = self
            .signing_key
            .sign_prehash(&digest)
            .map_err(|_| "could not sign transaction input".to_owned())?;
        let signature = signature.normalize_s().unwrap_or(signature);
        transaction
            .inputs
            .get_mut(input_index)
            .ok_or_else(|| "input_index out of range".to_owned())?
            .script_sig = p2pkh_script_sig(signature.to_der().as_bytes(), &public_key)?;
        Ok(())
    }

    pub fn signed_transaction_bytes(&self, transaction: &PyTx) -> Vec<u8> {
        serialize_transaction(transaction)
    }
}

fn address_for_key(signing_key: &SigningKey, network: Network) -> Result<String, String> {
    pubkey_to_address(
        signing_key
            .verifying_key()
            .to_encoded_point(true)
            .as_bytes(),
        network,
    )
    .map_err(|error| error.to_string())
}

fn network_name(network: Network) -> &'static str {
    match network {
        Network::Mainnet => "mainnet",
        Network::Testnet => "testnet",
    }
}

fn network_tag(network: Network) -> &'static [u8] {
    match network {
        Network::Mainnet => b"vulcan-main",
        Network::Testnet => b"vulcan-test",
    }
}

fn parse_network(name: &str) -> Result<Network, String> {
    match name {
        "mainnet" => Ok(Network::Mainnet),
        "testnet" => Ok(Network::Testnet),
        _ => Err("unknown wallet network".to_owned()),
    }
}

fn validate_password(password: &str) -> Result<(), String> {
    if password.len() < PASSWORD_MIN_BYTES {
        return Err(format!(
            "wallet password must be at least {PASSWORD_MIN_BYTES} bytes"
        ));
    }
    if password.len() > PASSWORD_MAX_BYTES {
        return Err(format!(
            "wallet password must not exceed {PASSWORD_MAX_BYTES} bytes"
        ));
    }
    Ok(())
}

fn encrypt_key(
    secret: &[u8; SECRET_BYTES],
    network: Network,
    password: &str,
) -> Result<KeyStoreFile, String> {
    let mut salt = [0; SALT_BYTES];
    let mut nonce = [0; NONCE_BYTES];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);
    let key = derive_encryption_key(password, &salt)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key[..])
        .map_err(|_| "invalid wallet encryption key".to_owned())?;
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: secret,
                aad: &associated_data(network),
            },
        )
        .map_err(|_| "could not encrypt wallet key".to_owned())?;
    Ok(KeyStoreFile {
        version: KEYSTORE_VERSION,
        network: network_name(network).to_owned(),
        kdf: KDF_NAME.to_owned(),
        kdf_memory_kib: KDF_MEMORY_KIB,
        kdf_iterations: KDF_ITERATIONS,
        kdf_lanes: KDF_LANES,
        salt: hex::encode(salt),
        nonce: hex::encode(nonce),
        ciphertext: hex::encode(ciphertext),
    })
}

fn decrypt_key(
    keystore: &KeyStoreFile,
    network: Network,
    password: &str,
) -> Result<Zeroizing<[u8; SECRET_BYTES]>, String> {
    let salt = decode_fixed::<SALT_BYTES>(&keystore.salt, "salt")?;
    let nonce = decode_fixed::<NONCE_BYTES>(&keystore.nonce, "nonce")?;
    let ciphertext = hex::decode(&keystore.ciphertext)
        .map_err(|_| "keystore ciphertext is not valid hexadecimal".to_owned())?;
    if ciphertext.len() != SECRET_BYTES + 16 {
        return Err("keystore ciphertext has an invalid length".to_owned());
    }
    let key = derive_encryption_key(password, &salt)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key[..])
        .map_err(|_| "invalid wallet encryption key".to_owned())?;
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &ciphertext,
                    aad: &associated_data(network),
                },
            )
            .map_err(|_| "wallet password is incorrect or keystore is corrupted".to_owned())?,
    );
    let secret = plaintext
        .as_slice()
        .try_into()
        .map_err(|_| "decrypted wallet key has an invalid length".to_owned())?;
    Ok(Zeroizing::new(secret))
}

fn derive_encryption_key(
    password: &str,
    salt: &[u8; SALT_BYTES],
) -> Result<Zeroizing<[u8; 32]>, String> {
    let params = Params::new(KDF_MEMORY_KIB, KDF_ITERATIONS, KDF_LANES, Some(32))
        .map_err(|error| format!("invalid wallet KDF parameters: {error}"))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0; 32]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|error| format!("could not derive wallet encryption key: {error}"))?;
    Ok(key)
}

fn associated_data(network: Network) -> Vec<u8> {
    let tag = network_tag(network);
    let mut data = Vec::with_capacity(AAD_PREFIX.len() + 4 + tag.len());
    data.extend_from_slice(AAD_PREFIX);
    data.extend_from_slice(&KEYSTORE_VERSION.to_le_bytes());
    data.extend_from_slice(tag);
    data
}

fn validate_keystore(keystore: &KeyStoreFile) -> Result<(), String> {
    if keystore.version != KEYSTORE_VERSION {
        return Err("unsupported wallet file version".to_owned());
    }
    if keystore.kdf != KDF_NAME
        || keystore.kdf_memory_kib != KDF_MEMORY_KIB
        || keystore.kdf_iterations != KDF_ITERATIONS
        || keystore.kdf_lanes != KDF_LANES
    {
        return Err("unsupported wallet KDF parameters".to_owned());
    }
    Ok(())
}

fn decode_fixed<const N: usize>(value: &str, name: &str) -> Result<[u8; N], String> {
    let decoded = hex::decode(value).map_err(|_| format!("keystore {name} is not valid hex"))?;
    decoded
        .try_into()
        .map_err(|_| format!("keystore {name} has an invalid length"))
}

fn read_keystore(path: &Path) -> Result<KeyStoreFile, String> {
    let file = File::open(path).map_err(|error| format!("could not open wallet file: {error}"))?;
    let size = file
        .metadata()
        .map_err(|error| format!("could not inspect wallet file: {error}"))?
        .len();
    if size > MAX_KEYSTORE_BYTES {
        return Err("wallet file is larger than the supported limit".to_owned());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(MAX_KEYSTORE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("could not read wallet file: {error}"))?;
    if bytes.len() as u64 > MAX_KEYSTORE_BYTES {
        return Err("wallet file is larger than the supported limit".to_owned());
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("invalid wallet file: {error}"))
}

fn save_keystore(path: &Path, keystore: &KeyStoreFile) -> Result<(), String> {
    let bytes = serde_json::to_vec(keystore)
        .map_err(|error| format!("could not encode wallet file: {error}"))?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("could not create wallet file: {error}"))?;
    if let Err(error) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(format!("could not persist wallet file: {error}"));
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| format!("could not sync wallet directory: {error}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use vulkan_core::{
        address::{p2pkh_script, Network},
        script::verify_input,
        PyTxIn, PyTxOut,
    };

    static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(0);

    fn temp_wallet_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "vulkan-wallet-{}-{}.json",
            std::process::id(),
            NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn encrypted_keystore_roundtrips_and_rejects_wrong_password() {
        let path = temp_wallet_path();
        let address = Wallet::create(&path, Network::Testnet, "correct horse battery").unwrap();
        let wallet = Wallet::open(&path, "correct horse battery").unwrap();
        assert_eq!(wallet.address().unwrap(), address);
        assert!(Wallet::open(&path, "incorrect password").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn wallet_signs_only_its_p2pkh_inputs() {
        let path = temp_wallet_path();
        Wallet::create(&path, Network::Mainnet, "correct horse battery").unwrap();
        let wallet = Wallet::open(&path, "correct horse battery").unwrap();
        let public_key = wallet.public_key();
        let script_pubkey = p2pkh_script(&hash160(&public_key));
        let mut transaction = PyTx {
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
        wallet
            .sign_p2pkh_input(&mut transaction, 0, &script_pubkey)
            .unwrap();
        assert_eq!(
            verify_input(&transaction, 0, &script_pubkey, b"vulcan-main", Some(1)),
            Ok(())
        );
        assert!(wallet
            .sign_p2pkh_input(&mut transaction, 0, &[0x51])
            .is_err());
        fs::remove_file(path).unwrap();
    }
}
