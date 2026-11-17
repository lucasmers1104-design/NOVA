//! Sealed boxes for remote control through the relay; the same construction as
//! `packages/companion-protocol/src/remote.ts`, both checked against `fixtures/crypto.json`.
//!
//! SECURITY: the keys come from the pairing's static X25519 keys (no new secret travels).
//! `up` seals phone → PC, `down` PC → phone, `token` is what the phone shows the relay,
//! which stores only its SHA-256. Each box: a random 12-byte nonce, AES-256-GCM, and the
//! device and direction in the AAD, so a box can't be turned around or given to another
//! phone. Replays are refused in mod.rs (message id + timestamp).

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::Aes256Gcm;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::companion::crypto::{b64, random, unb64, KeyPair};

/// Largest box the relay carries (base64url characters), as in remote.ts.
pub const MAX_BOX_CHARS: usize = 8192;

pub struct RemoteKeys {
    pub up: [u8; 32],
    pub down: [u8; 32],
    pub token: String,
}

/// The PC's side: dh(pc, device) is the same secret as the phone's dh(device, pc).
pub fn remote_keys(pc: &KeyPair, device_pub: &[u8; 32], device_id: &str) -> Option<RemoteKeys> {
    let shared = pc.dh(device_pub)?;
    let mut okm = [0u8; 96];
    Hkdf::<Sha256>::new(Some(b"nova-companion v1 remote"), &shared).expand(format!("nova-companion v1 remote {device_id}").as_bytes(), &mut okm).ok()?;
    Some(RemoteKeys { up: okm[..32].try_into().ok()?, down: okm[32..64].try_into().ok()?, token: b64(&okm[64..]) })
}

/// What the relay stores instead of a token: SHA-256 of its text, hex.
pub fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

fn aad(device_id: &str, direction: Direction) -> Vec<u8> {
    format!("nova-remote v1|{device_id}|{}", if direction == Direction::Up { "up" } else { "down" }).into_bytes()
}

pub fn seal_box_with(key: &[u8; 32], device_id: &str, direction: Direction, plaintext: &[u8], nonce: [u8; 12]) -> String {
    let cipher = Aes256Gcm::new(key.into());
    let sealed = cipher.encrypt(&nonce.into(), Payload { msg: plaintext, aad: &aad(device_id, direction) }).expect("AES-GCM encryption can't fail for these sizes");
    b64(&[nonce.as_slice(), &sealed].concat())
}

pub fn seal_box(key: &[u8; 32], device_id: &str, direction: Direction, plaintext: &[u8]) -> String {
    seal_box_with(key, device_id, direction, plaintext, random())
}

/// SECURITY: `None` for anything that wasn't sealed with this key, for this device and direction.
pub fn open_box(key: &[u8; 32], device_id: &str, direction: Direction, sealed: &str) -> Option<Vec<u8>> {
    if sealed.len() > MAX_BOX_CHARS {
        return None;
    }
    let bytes = unb64(sealed)?;
    if bytes.len() < 12 + 16 {
        return None;
    }
    let nonce: [u8; 12] = bytes[..12].try_into().ok()?;
    Aes256Gcm::new(key.into()).decrypt(&nonce.into(), Payload { msg: &bytes[12..], aad: &aad(device_id, direction) }).ok()
}

/// SECURITY: the phone's fingerprint-bound approval key confirmed exactly this command.
pub fn verify_power_proof(approval_key: &[u8; 32], id: &str, action: &str, ts: u64, proof: &str) -> bool {
    let Some(proof) = unb64(proof) else { return false };
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(approval_key).expect("HMAC takes any key length");
    mac.update(format!("{id}|power|{action}|{ts}").as_bytes());
    mac.verify_slice(&proof).is_ok()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::companion::crypto::unb64_32;

    fn fixture() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../packages/companion-protocol/fixtures/crypto.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn input(f: &Value, name: &str) -> [u8; 32] {
        unb64_32(f["inputs"][name].as_str().unwrap()).unwrap()
    }

    fn expected<'a>(f: &'a Value, name: &str) -> &'a str {
        f["expected"][name].as_str().unwrap()
    }

    fn keys(f: &Value) -> RemoteKeys {
        let pc = KeyPair::from_secret(input(f, "pcStatic"));
        let device = KeyPair::from_secret(input(f, "deviceStatic"));
        remote_keys(&pc, &device.public, f["deviceId"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn derives_the_same_keys_as_the_phone() {
        let f = fixture();
        let keys = keys(&f);
        assert_eq!(b64(&keys.up), expected(&f, "remoteUp"));
        assert_eq!(b64(&keys.down), expected(&f, "remoteDown"));
        assert_eq!(keys.token, expected(&f, "remoteToken"));
        assert_eq!(token_hash(&keys.token), expected(&f, "remoteTokenSha256"));
    }

    #[test]
    fn opens_the_phones_boxes_and_seals_like_it() {
        let f = fixture();
        let keys = keys(&f);
        let device = f["deviceId"].as_str().unwrap();
        let plaintext = f["plaintext"].as_str().unwrap().as_bytes();
        assert_eq!(open_box(&keys.up, device, Direction::Up, expected(&f, "remoteBoxUp")).unwrap(), plaintext);
        let nonce: [u8; 12] = unb64(f["remoteNonce"].as_str().unwrap()).unwrap().try_into().unwrap();
        assert_eq!(seal_box_with(&keys.down, device, Direction::Down, plaintext, nonce), expected(&f, "remoteBoxDown"));
    }

    #[test]
    fn refuses_turned_around_foreign_and_forged_boxes() {
        let f = fixture();
        let keys = keys(&f);
        let up = expected(&f, "remoteBoxUp");
        assert!(open_box(&keys.up, "dev-1", Direction::Down, up).is_none());
        assert!(open_box(&keys.up, "dev-2", Direction::Up, up).is_none());
        assert!(open_box(&keys.down, "dev-1", Direction::Up, up).is_none());
        let mut bytes = unb64(up).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert!(open_box(&keys.up, "dev-1", Direction::Up, &b64(&bytes)).is_none());
        assert!(open_box(&keys.up, "dev-1", Direction::Up, "AAAA").is_none());
        assert!(open_box(&keys.up, "dev-1", Direction::Up, &"A".repeat(MAX_BOX_CHARS + 1)).is_none());
        // Every box has its own nonce.
        assert_ne!(seal_box(&keys.down, "dev-1", Direction::Down, b"x"), seal_box(&keys.down, "dev-1", Direction::Down, b"x"));
    }

    #[test]
    fn checks_the_power_proof() {
        let f = fixture();
        let approval = input(&f, "approvalKey");
        let command = &f["command"];
        let (id, ts) = (command["id"].as_str().unwrap(), command["ts"].as_u64().unwrap());
        let proof = expected(&f, "powerProof");
        assert!(verify_power_proof(&approval, id, "shutdown", ts, proof));
        assert!(!verify_power_proof(&approval, id, "restart", ts, proof));
        assert!(!verify_power_proof(&approval, id, "shutdown", ts + 1, proof));
        assert!(!verify_power_proof(&approval, "c-2", "shutdown", ts, proof));
        assert!(!verify_power_proof(&[0u8; 32], id, "shutdown", ts, proof));
        assert!(!verify_power_proof(&approval, id, "shutdown", ts, "not base64!"));
    }
}
