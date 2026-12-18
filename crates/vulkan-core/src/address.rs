use k256::elliptic_curve::sec1::ToEncodedPoint;
use k256::PublicKey;
use ripemd::Ripemd160;
use sha2::{Digest, Sha256};
use std::fmt;

const MAINNET_VERSION: u8 = 0x56;
const TESTNET_VERSION: u8 = 0x74;
const ADDRESS_RAW_SIZE: usize = 25;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Network {
    Mainnet,
    Testnet,
}

impl Network {
    fn version(self) -> u8 {
        match self {
            Self::Mainnet => MAINNET_VERSION,
            Self::Testnet => TESTNET_VERSION,
        }
    }

    fn from_version(version: u8) -> Result<Self, AddressError> {
        match version {
            MAINNET_VERSION => Ok(Self::Mainnet),
            TESTNET_VERSION => Ok(Self::Testnet),
            _ => Err(AddressError::UnknownVersion),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Address {
    pub network: Network,
    pub payload: [u8; 20],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AddressError {
    InvalidBase58,
    InvalidLength,
    UnknownVersion,
    ChecksumMismatch,
    NetworkMismatch,
    InvalidPublicKey,
}

impl fmt::Display for AddressError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidBase58 => "invalid base58 character",
            Self::InvalidLength => "address length mismatch",
            Self::UnknownVersion => "unknown address version",
            Self::ChecksumMismatch => "checksum mismatch",
            Self::NetworkMismatch => "address network mismatch",
            Self::InvalidPublicKey => "invalid public key",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for AddressError {}

impl Address {
    pub fn script_pubkey(&self) -> Vec<u8> {
        p2pkh_script(&self.payload)
    }
}

impl fmt::Display for Address {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&encode_address(self.network, &self.payload))
    }
}

pub fn hash160(data: &[u8]) -> [u8; 20] {
    let sha256 = Sha256::digest(data);
    Ripemd160::digest(sha256).into()
}

pub fn encode_address(network: Network, payload: &[u8; 20]) -> String {
    let mut body = [0u8; 21];
    body[0] = network.version();
    body[1..].copy_from_slice(payload);
    let checksum = double_sha256(&body);
    let mut raw = [0u8; ADDRESS_RAW_SIZE];
    raw[..body.len()].copy_from_slice(&body);
    raw[body.len()..].copy_from_slice(&checksum[..4]);
    bs58::encode(raw).into_string()
}

pub fn decode_address(
    text: &str,
    expected_network: Option<Network>,
) -> Result<Address, AddressError> {
    let raw = bs58::decode(text)
        .into_vec()
        .map_err(|_| AddressError::InvalidBase58)?;
    if raw.len() != ADDRESS_RAW_SIZE {
        return Err(AddressError::InvalidLength);
    }
    let network = Network::from_version(raw[0])?;
    let mut payload = [0u8; 20];
    payload.copy_from_slice(&raw[1..21]);
    let checksum = double_sha256(&raw[..21]);
    if raw[21..] != checksum[..4] {
        return Err(AddressError::ChecksumMismatch);
    }
    if expected_network.is_some_and(|expected| expected != network) {
        return Err(AddressError::NetworkMismatch);
    }
    Ok(Address { network, payload })
}

pub fn pubkey_to_address(pubkey: &[u8], network: Network) -> Result<String, AddressError> {
    let key = PublicKey::from_sec1_bytes(pubkey).map_err(|_| AddressError::InvalidPublicKey)?;
    let compressed = key.to_encoded_point(true);
    Ok(encode_address(network, &hash160(compressed.as_bytes())))
}

pub fn p2pkh_script(payload: &[u8; 20]) -> Vec<u8> {
    let mut script = Vec::with_capacity(25);
    script.extend_from_slice(&[0x76, 0xa9, 0x14]);
    script.extend_from_slice(payload);
    script.extend_from_slice(&[0x88, 0xac]);
    script
}

fn double_sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(Sha256::digest(data)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTOR_PUBKEY: &str =
        "02531fe6068134503d2723133227c867ac8fa6c83c537e9a44c3c5bdbdcb1fe337";
    const MAINNET_ADDRESS: &str = "bi39hZdoS41S9x15AFpXefwBuZcgLJYHez";
    const TESTNET_ADDRESS: &str = "onBFEpaSjTuigxBftqp6CS6nnhLyhKFeGh";

    fn decode_hex(text: &str) -> Vec<u8> {
        hex::decode(text).unwrap()
    }

    #[test]
    fn public_key_matches_mainnet_and_testnet_vectors() {
        let public_key = decode_hex(VECTOR_PUBKEY);
        assert_eq!(
            pubkey_to_address(&public_key, Network::Mainnet).unwrap(),
            MAINNET_ADDRESS
        );
        assert_eq!(
            pubkey_to_address(&public_key, Network::Testnet).unwrap(),
            TESTNET_ADDRESS
        );
    }

    #[test]
    fn decoding_checks_payload_checksum_and_network() {
        let address = decode_address(MAINNET_ADDRESS, Some(Network::Mainnet)).unwrap();
        assert_eq!(address.network, Network::Mainnet);
        assert_eq!(address.to_string(), MAINNET_ADDRESS);
        assert_eq!(address.script_pubkey().len(), 25);
        assert_eq!(&address.script_pubkey()[3..23], &address.payload);
        assert_eq!(
            decode_address(TESTNET_ADDRESS, Some(Network::Mainnet)),
            Err(AddressError::NetworkMismatch)
        );
    }

    #[test]
    fn malformed_addresses_are_rejected() {
        assert_eq!(
            decode_address("not an address!!!", None),
            Err(AddressError::InvalidBase58)
        );
        assert_eq!(decode_address("1", None), Err(AddressError::InvalidLength));
        let mut raw = bs58::decode(MAINNET_ADDRESS).into_vec().unwrap();
        raw[24] ^= 1;
        assert_eq!(
            decode_address(&bs58::encode(raw).into_string(), None),
            Err(AddressError::ChecksumMismatch)
        );
    }
}
