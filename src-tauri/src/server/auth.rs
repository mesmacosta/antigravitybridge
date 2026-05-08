use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::{Signature, signature::Verifier};

/// Verifies an ECDSA P-256 signature against the stored public key.
///
/// The client signs the raw bytes `payload || timestamp` using Web Crypto ECDSA
/// with hash: SHA-256 (the hashing is done internally by both sides).
/// The signature is in IEEE P1363 format (r || s, 64 bytes for P-256).
pub fn verify_device_signature(
    verifying_key: &p256::ecdsa::VerifyingKey,
    payload: &[u8],
    timestamp: &str,
    signature_b64: &str,
) -> bool {

    // Reconstruct the signed message: raw payload || timestamp
    // Both Web Crypto and p256's Verifier trait handle SHA-256 hashing internally.
    let mut message = Vec::with_capacity(payload.len() + timestamp.len());
    message.extend_from_slice(payload);
    message.extend_from_slice(timestamp.as_bytes());

    // Decode the signature
    let sig_bytes = match URL_SAFE_NO_PAD.decode(signature_b64) {
        Ok(b) => b,
        Err(_) => return false,
    };

    // Web Crypto ECDSA produces IEEE P1363 format (r || s), not DER.
    // Try P1363 first, then fall back to DER for compatibility.
    let signature = if let Ok(s) = Signature::from_slice(&sig_bytes) {
        s
    } else if let Ok(s) = Signature::from_der(&sig_bytes) {
        s
    } else {
        return false;
    };

    // ── Replay attack protection ──
    // Reject timestamps older than 30 seconds
    if let Ok(ts_millis) = timestamp.parse::<u64>() {
        let now_millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        if now_millis > ts_millis && (now_millis - ts_millis) > 30_000 {
            tracing::warn!(
                "Rejecting stale command (timestamp {}ms old)",
                now_millis - ts_millis
            );
            return false;
        }
        // Also reject timestamps from the future (clock skew > 5s)
        if ts_millis > now_millis && (ts_millis - now_millis) > 5_000 {
            tracing::warn!("Rejecting command with future timestamp");
            return false;
        }
    }

    verifying_key.verify(&message, &signature).is_ok()
}

/// Validates the one-time pairing token during initial device registration.
/// Uses the `subtle` crate for true constant-time comparison with no length oracle.
pub fn validate_pairing_token(stored_secret: &str, provided_token: &str) -> bool {
    use subtle::ConstantTimeEq;

    let a = stored_secret.as_bytes();
    let b = provided_token.as_bytes();

    // Pad both to the same length to avoid leaking length information.
    // Use the max length so neither side reveals its actual length via timing.
    let max_len = a.len().max(b.len());
    let mut padded_a = vec![0u8; max_len];
    let mut padded_b = vec![0u8; max_len];
    padded_a[..a.len()].copy_from_slice(a);
    padded_b[..b.len()].copy_from_slice(b);

    // Lengths must also match — fold length equality into the result
    let lengths_equal = a.len() == b.len();
    let content_equal = padded_a.ct_eq(&padded_b).into();

    lengths_equal && content_equal
}
