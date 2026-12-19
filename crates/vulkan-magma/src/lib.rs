use k256::ecdsa::VerifyingKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vulkan_core::script::{htlc_script, verify_digest};

const STATE_DOMAIN: &[u8] = b"VulkanMagmaState\x00";
pub const PROTOCOL_VERSION: u16 = 1;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChannelState {
    pub revision: u64,
    pub balance_a: u64,
    pub balance_b: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MagmaMessage {
    Hello {
        protocol_version: u16,
        network: String,
    },
    StateUpdate {
        channel_id: String,
        state: ChannelState,
        signature_a: String,
        signature_b: String,
    },
    Close {
        channel_id: String,
        final_revision: u64,
    },
}

impl MagmaMessage {
    pub fn to_frame(&self) -> Result<Vec<u8>, String> {
        vulkan_p2p::encode_frame(self)
    }

    pub fn from_frame(frame: &[u8]) -> Result<Self, String> {
        vulkan_p2p::decode_frame(frame)
    }
}

pub struct Channel {
    id: [u8; 32],
    funding_outpoint: ([u8; 32], u32),
    participant_a: Vec<u8>,
    participant_b: Vec<u8>,
    capacity: u64,
    state: ChannelState,
}

impl Channel {
    pub fn new(
        network_tag: &[u8],
        funding_outpoint: ([u8; 32], u32),
        participant_a: Vec<u8>,
        participant_b: Vec<u8>,
        capacity: u64,
        initial_a: u64,
        initial_b: u64,
    ) -> Result<Self, String> {
        if network_tag != b"vulcan-main" && network_tag != b"vulcan-test" {
            return Err("unknown Magma network".to_owned());
        }
        validate_public_key(&participant_a)?;
        validate_public_key(&participant_b)?;
        if participant_a == participant_b {
            return Err("channel participants must be distinct".to_owned());
        }
        if u128::from(initial_a) + u128::from(initial_b) != u128::from(capacity) {
            return Err("initial channel balances must equal capacity".to_owned());
        }
        let id = channel_id(
            network_tag,
            funding_outpoint,
            &participant_a,
            &participant_b,
            capacity,
        );
        Ok(Self {
            id,
            funding_outpoint,
            participant_a,
            participant_b,
            capacity,
            state: ChannelState {
                revision: 0,
                balance_a: initial_a,
                balance_b: initial_b,
            },
        })
    }

    pub fn state(&self) -> &ChannelState {
        &self.state
    }

    pub fn id(&self) -> &[u8; 32] {
        &self.id
    }

    pub fn funding_outpoint(&self) -> ([u8; 32], u32) {
        self.funding_outpoint
    }

    pub fn apply_update(
        &mut self,
        next: ChannelState,
        signature_a: &[u8],
        signature_b: &[u8],
    ) -> Result<(), String> {
        let expected_revision = self
            .state
            .revision
            .checked_add(1)
            .ok_or_else(|| "channel revision overflow".to_owned())?;
        if next.revision != expected_revision {
            return Err("channel revision must advance by exactly one".to_owned());
        }
        if u128::from(next.balance_a) + u128::from(next.balance_b) != u128::from(self.capacity) {
            return Err("channel state does not conserve funded value".to_owned());
        }
        let digest = self.state_digest(&next);
        if !verify_digest(&self.participant_a, signature_a, &digest)? {
            return Err("invalid participant A channel signature".to_owned());
        }
        if !verify_digest(&self.participant_b, signature_b, &digest)? {
            return Err("invalid participant B channel signature".to_owned());
        }
        self.state = next;
        Ok(())
    }

    pub fn htlc_script(
        &self,
        payment_hash: &[u8],
        receiver_is_a: bool,
        locktime_height: u32,
    ) -> Result<Vec<u8>, String> {
        let (receiver, sender) = if receiver_is_a {
            (&self.participant_a, &self.participant_b)
        } else {
            (&self.participant_b, &self.participant_a)
        };
        htlc_script(payment_hash, receiver, sender, locktime_height)
    }

    pub fn state_digest(&self, state: &ChannelState) -> [u8; 32] {
        let mut digest = Sha256::new();
        digest.update(STATE_DOMAIN);
        digest.update(self.id);
        digest.update(self.capacity.to_le_bytes());
        digest.update(state.revision.to_le_bytes());
        digest.update(state.balance_a.to_le_bytes());
        digest.update(state.balance_b.to_le_bytes());
        digest.finalize().into()
    }
}

fn validate_public_key(public_key: &[u8]) -> Result<(), String> {
    VerifyingKey::from_sec1_bytes(public_key)
        .map(|_| ())
        .map_err(|_| "invalid channel participant public key".to_owned())
}

fn channel_id(
    network_tag: &[u8],
    funding_outpoint: ([u8; 32], u32),
    participant_a: &[u8],
    participant_b: &[u8],
    capacity: u64,
) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"VulkanMagmaChannel\x00");
    digest.update((network_tag.len() as u32).to_le_bytes());
    digest.update(network_tag);
    digest.update(funding_outpoint.0);
    digest.update(funding_outpoint.1.to_le_bytes());
    digest.update((participant_a.len() as u32).to_le_bytes());
    digest.update(participant_a);
    digest.update((participant_b.len() as u32).to_le_bytes());
    digest.update(participant_b);
    digest.update(capacity.to_le_bytes());
    digest.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use k256::{
        ecdsa::{signature::hazmat::PrehashSigner, Signature, SigningKey},
        FieldBytes,
    };

    fn signing_key(value: u8) -> SigningKey {
        let secret = FieldBytes::from([value; 32]);
        SigningKey::from_bytes(&secret).unwrap()
    }

    fn public_key(key: &SigningKey) -> Vec<u8> {
        key.verifying_key()
            .to_encoded_point(true)
            .as_bytes()
            .to_vec()
    }

    fn sign(key: &SigningKey, digest: &[u8; 32]) -> Vec<u8> {
        let signature: Signature = key.sign_prehash(digest).unwrap();
        signature.to_der().as_bytes().to_vec()
    }

    #[test]
    fn state_updates_require_both_signatures_and_conserve_capacity() {
        let key_a = signing_key(1);
        let key_b = signing_key(2);
        let mut channel = Channel::new(
            b"vulcan-test",
            ([7; 32], 0),
            public_key(&key_a),
            public_key(&key_b),
            1_000,
            600,
            400,
        )
        .unwrap();
        let next = ChannelState {
            revision: 1,
            balance_a: 550,
            balance_b: 450,
        };
        let digest = channel.state_digest(&next);
        channel
            .apply_update(next.clone(), &sign(&key_a, &digest), &sign(&key_b, &digest))
            .unwrap();
        assert_eq!(channel.state(), &next);
    }

    #[test]
    fn invalid_or_unbalanced_updates_do_not_change_channel_state() {
        let key_a = signing_key(1);
        let key_b = signing_key(2);
        let mut channel = Channel::new(
            b"vulcan-test",
            ([7; 32], 0),
            public_key(&key_a),
            public_key(&key_b),
            1_000,
            600,
            400,
        )
        .unwrap();
        let before = channel.state().clone();
        let next = ChannelState {
            revision: 1,
            balance_a: 600,
            balance_b: 500,
        };
        let digest = channel.state_digest(&next);
        assert!(channel
            .apply_update(next, &sign(&key_a, &digest), &sign(&key_b, &digest))
            .is_err());
        assert_eq!(channel.state(), &before);
    }

    #[test]
    fn magma_peer_messages_use_bounded_shared_frames() {
        let message = MagmaMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
            network: "regtest".to_owned(),
        };
        assert_eq!(
            MagmaMessage::from_frame(&message.to_frame().unwrap()).unwrap(),
            message
        );
    }
}
