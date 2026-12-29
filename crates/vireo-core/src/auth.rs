//! Ed25519 signaling signatures and zero-knowledge channel-bound PIN proofs.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hmac::{Hmac, Mac};
use iroh::SecretKey;
use mirage_proto::DeviceCode;
use rand::Rng;
use sha2::Sha256;

use crate::CoreError;

type HmacSha256 = Hmac<Sha256>;

/// Generates a random 9-digit pairing code in `100_000_000..=999_999_999`.
pub fn generate_device_code() -> DeviceCode {
    let mut rng = rand::thread_rng();
    let num: u32 = rng.gen_range(100_000_000..=999_999_999);
    DeviceCode::from_u32(num)
}

/// Generates a 32-byte random hex-encoded nonce.
pub fn generate_nonce_hex() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill(&mut bytes);
    hex::encode(bytes)
}

/// Signs a UTF-8 message using the standard Ed25519 seed from an `iroh::SecretKey`.
/// Compatible with `ed25519-dalek` in `mirage-coord` and WebCrypto `Ed25519` in CF Workers.
pub fn sign_message(secret_key: &SecretKey, message: &str) -> String {
    let signing_key = SigningKey::from_bytes(&secret_key.to_bytes());
    let sig: Signature = signing_key.sign(message.as_bytes());
    hex::encode(sig.to_bytes())
}

/// Verifies a hex-encoded Ed25519 signature against a hex-encoded 32-byte public key.
pub fn verify_signature(
    endpoint_id_hex: &str,
    message: &str,
    signature_hex: &str,
) -> Result<(), CoreError> {
    let pub_bytes: [u8; 32] = hex::decode(endpoint_id_hex)
        .map_err(|e| CoreError::Auth(format!("invalid endpoint_id hex: {e}")))?
        .try_into()
        .map_err(|_| CoreError::Auth("endpoint_id must be 32 bytes".to_string()))?;
    let sig_bytes: [u8; 64] = hex::decode(signature_hex)
        .map_err(|e| CoreError::Auth(format!("invalid signature hex: {e}")))?
        .try_into()
        .map_err(|_| CoreError::Auth("signature must be 64 bytes".to_string()))?;

    let verifying_key = VerifyingKey::from_bytes(&pub_bytes)
        .map_err(|e| CoreError::Auth(format!("invalid Ed25519 public key: {e}")))?;
    let sig = Signature::from_bytes(&sig_bytes);
    verifying_key
        .verify(message.as_bytes(), &sig)
        .map_err(|_| CoreError::Auth("Ed25519 signature verification failed".to_string()))
}

/// Computes a channel-bound HMAC-SHA256 proof of knowledge of `pin`.
/// Because both peers' Ed25519 EndpointIds and fresh nonces are bound into the transcript,
/// the plaintext PIN never crosses the wire and proofs cannot be replayed across sessions.
pub fn compute_pin_proof(
    pin: &str,
    host_endpoint_id: &str,
    client_endpoint_id: &str,
    host_nonce_hex: &str,
    client_nonce_hex: &str,
) -> String {
    let mut mac = HmacSha256::new_from_slice(pin.as_bytes()).expect("HMAC accepts any key size");
    let transcript = format!(
        "mirage-auth-v1:{host_endpoint_id}:{client_endpoint_id}:{host_nonce_hex}:{client_nonce_hex}"
    );
    mac.update(transcript.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Constant-time verification of a channel-bound PIN proof.
pub fn verify_pin_proof(
    pin: &str,
    host_endpoint_id: &str,
    client_endpoint_id: &str,
    host_nonce_hex: &str,
    client_nonce_hex: &str,
    proof_hex: &str,
) -> bool {
    let Ok(provided) = hex::decode(proof_hex) else {
        return false;
    };
    let mut mac = HmacSha256::new_from_slice(pin.as_bytes()).expect("HMAC accepts any key size");
    let transcript = format!(
        "mirage-auth-v1:{host_endpoint_id}:{client_endpoint_id}:{host_nonce_hex}:{client_nonce_hex}"
    );
    mac.update(transcript.as_bytes());
    mac.verify_slice(&provided).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ed25519_sign_and_verify_roundtrip() {
        let sk = SecretKey::generate(&mut rand::thread_rng());
        let pk_hex = hex::encode(sk.public().as_bytes());
        let msg = "register:482910374:deadbeef:1700000000000:120";
        let sig = sign_message(&sk, msg);
        verify_signature(&pk_hex, msg, &sig).unwrap();
        assert!(verify_signature(&pk_hex, "tampered", &sig).is_err());
    }

    #[test]
    fn pin_proof_verify() {
        let proof = compute_pin_proof("8421", "host1", "client1", "aa", "bb");
        assert!(verify_pin_proof("8421", "host1", "client1", "aa", "bb", &proof));
        assert!(!verify_pin_proof("0000", "host1", "client1", "aa", "bb", &proof));
        assert!(!verify_pin_proof("8421", "host2", "client1", "aa", "bb", &proof));
    }
}
