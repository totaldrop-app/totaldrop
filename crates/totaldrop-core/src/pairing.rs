// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! The mailbox phase of a code transfer (spec section 5): CPace, key
//! confirmation with the device certificates, and encrypted `HINTS`.

use std::time::{SystemTime, UNIX_EPOCH};

use totaldrop_crypto::channel::MailboxCipher;
use totaldrop_crypto::cpace::{Cpace, Role};
use totaldrop_crypto::identity::{verify_hybrid_signature, verify_signature};
use totaldrop_crypto::{Purpose, derive_key};
use totaldrop_proto::TransferCode;
use totaldrop_proto::wire::{CERT_VERSION_V0, CERT_VERSION_V1, Certificate, Hints, Mood};

use crate::error::{Error, Result};
use crate::rendezvous::Mailbox;

/// Protocol versions this implementation advertises on the wire.
///
/// Remains `[0]` until the full v1 wire suite ships: deployed v0 devices
/// exchange certificates in `"confirm"` before `"hints"` and reject any
/// certificate with `version != 0`. Version 1 hybrid certificates
/// (`Ed25519 + ML-DSA-65`, #42) are already decoded, verified, and protected
/// against downgrade by [`issue_certificate_for_version`],
/// [`verify_certificate_for_version`], and [`negotiate_version`].
pub const VERSIONS: [u64; 1] = [0];

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn issue_certificate_at(keys: &DeviceKeys, version: u64, created: u64) -> Result<Certificate> {
    match version {
        CERT_VERSION_V0 => {
            let mut cert = Certificate {
                version: CERT_VERSION_V0,
                signing_key: keys.signing_public(),
                static_key: keys.static_public(),
                kem_key: keys.kem_public(),
                created,
                signature: [0u8; 64],
                pq_signing_key: None,
                pq_signature: None,
            };
            cert.signature = keys.sign(&cert.signed_bytes());
            Ok(cert)
        }
        CERT_VERSION_V1 => {
            let mut cert = Certificate {
                version: CERT_VERSION_V1,
                signing_key: keys.signing_public(),
                static_key: keys.static_public(),
                kem_key: keys.kem_public(),
                created,
                signature: [0u8; 64],
                pq_signing_key: Some(keys.pq_signing_public()),
                pq_signature: None,
            };
            let (ed_sig, pq_sig) = keys.sign_hybrid(&cert.signed_bytes())?;
            cert.signature = ed_sig;
            cert.pq_signature = Some(pq_sig);
            Ok(cert)
        }
        _ => Err(Error::Protocol("unsupported certificate version")),
    }
}

/// Build and sign this device's v0 classical Ed25519 certificate (spec
/// section 4).
pub fn issue_certificate(keys: &DeviceKeys) -> Certificate {
    let created = now_unix_secs();
    let mut cert = Certificate {
        version: CERT_VERSION_V0,
        signing_key: keys.signing_public(),
        static_key: keys.static_public(),
        kem_key: keys.kem_public(),
        created,
        signature: [0u8; 64],
        pq_signing_key: None,
        pq_signature: None,
    };
    cert.signature = keys.sign(&cert.signed_bytes());
    cert
}

/// Build and sign this device's certificate for a specific protocol version:
/// `0` for classical Ed25519, `1` for post-quantum hybrid `Ed25519 + ML-DSA-65`
/// (#42).
pub fn issue_certificate_for_version(keys: &DeviceKeys, version: u64) -> Result<Certificate> {
    issue_certificate_at(keys, version, now_unix_secs())
}

/// Pick the highest protocol version supported by both `local` and `peer`.
pub fn negotiate_version(local: &[u64], peer: &[u64]) -> Option<u64> {
    local.iter().copied().filter(|v| peer.contains(v)).max()
}

/// Check a peer's certificate signature(s) over its own fields.
///
/// For v0 certificates, verifies the Ed25519 signature and rejects any
/// unexpected PQ fields. For v1 certificates, requires and verifies BOTH the
/// Ed25519 and ML-DSA-65 signatures (AND-combiner).
pub fn verify_certificate(cert: &Certificate) -> Result<()> {
    match cert.version {
        CERT_VERSION_V0 => {
            if cert.pq_signing_key.is_some() || cert.pq_signature.is_some() {
                return Err(Error::WrongCode);
            }
            verify_signature(&cert.signing_key, &cert.signed_bytes(), &cert.signature)
                .map_err(|_| Error::WrongCode)
        }
        CERT_VERSION_V1 => {
            let (Some(pq_key), Some(pq_sig)) = (&cert.pq_signing_key, &cert.pq_signature) else {
                return Err(Error::WrongCode);
            };
            verify_hybrid_signature(
                &cert.signing_key,
                pq_key,
                &cert.signed_bytes(),
                &cert.signature,
                pq_sig,
            )
            .map_err(|_| Error::WrongCode)
        }
        _ => Err(Error::WrongCode),
    }
}

/// Verify a peer's certificate under the compatibility and anti-downgrade
/// rules for `negotiated_version` (#42):
///
/// - When `negotiated_version == 0`: accepts classical v0 certificates and
///   hybrid v1 certificates (never skipping ML-DSA-65 verification when a v1
///   certificate is presented).
/// - When `negotiated_version >= 1`: requires a hybrid v1 certificate
///   (`Ed25519 + ML-DSA-65`) and rejects any classical v0 certificate so a
///   v1 session cannot silently downgrade to classical-only authentication.
pub fn verify_certificate_for_version(cert: &Certificate, negotiated_version: u64) -> Result<()> {
    if negotiated_version >= CERT_VERSION_V1 && cert.version != CERT_VERSION_V1 {
        return Err(Error::WrongCode);
    }
    verify_certificate(cert)
}

/// What the mailbox phase produces.
pub struct Paired {
    /// The verified certificate of the other device.
    pub peer: Certificate,
    /// The other device's connection hints.
    pub hints: Hints,
    /// The Noise PSK.
    pub psk: [u8; 32],
    /// The mailbox ID (CPace session ID, Noise prologue).
    pub mailbox_id: [u8; 16],
    /// The highest protocol version negotiated between both sides.
    pub version: u64,
}

impl core::fmt::Debug for Paired {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Paired(..)")
    }
}

impl Drop for Paired {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.psk);
    }
}

/// Run CPace, key confirmation and the hints exchange in a claimed mailbox.
/// On a failed confirmation the mailbox is closed `scary` and
/// [`Error::WrongCode`] returned. The mailbox is always closed on return.
pub async fn exchange(
    mut mailbox: Mailbox,
    role: Role,
    code: &TransferCode,
    mailbox_id: [u8; 16],
    keys: &DeviceKeys,
    own_hints: &Hints,
) -> Result<Paired> {
    match run(&mut mailbox, role, code, mailbox_id, keys, own_hints).await {
        Ok(paired) => {
            mailbox.close(Mood::Happy).await;
            Ok(paired)
        }
        Err(Error::WrongCode) => {
            mailbox.close(Mood::Scary).await;
            Err(Error::WrongCode)
        }
        Err(e) => {
            mailbox.close(Mood::Lonely).await;
            Err(e)
        }
    }
}

async fn run(
    mailbox: &mut Mailbox,
    role: Role,
    code: &TransferCode,
    mailbox_id: [u8; 16],
    keys: &DeviceKeys,
    own_hints: &Hints,
) -> Result<Paired> {
    // CPace receives the canonical code, never the words.
    let prs = zeroize::Zeroizing::new(code.canonical());
    let (cpace, own_msg) = Cpace::start(role, prs.as_bytes(), &mailbox_id)?;
    mailbox.add("pake", own_msg.to_vec()).await?;
    let peer_msg = mailbox.expect("pake").await?;
    let isk = cpace.finish(&peer_msg).map_err(|_| Error::WrongCode)?;

    let mut cipher = MailboxCipher::new(&isk, role);
    let psk = zeroize::Zeroizing::new(derive_key(Purpose::NoisePsk, isk.as_bytes()));
    drop(isk);

    // Key confirmation: the first encrypted message carries the certificate.
    let own_cert = issue_certificate(keys);
    mailbox
        .add("confirm", cipher.seal("confirm", &own_cert.encode())?)
        .await?;
    // A peer that leaves after seeing our confirmation may have taken its
    // one guess offline; count it as a failed confirmation, so the
    // nameplate is retired and the attempt is visible.
    let sealed = match mailbox.expect("confirm").await {
        Err(Error::PeerLeft) => return Err(Error::WrongCode),
        other => other?,
    };
    let plain = cipher
        .open("confirm", &sealed)
        .map_err(|_| Error::WrongCode)?;
    let peer = Certificate::decode(&plain).map_err(|_| Error::WrongCode)?;
    verify_certificate(&peer)?;

    mailbox
        .add("hints", cipher.seal("hints", &own_hints.encode())?)
        .await?;
    let sealed = mailbox.expect("hints").await?;
    let plain = cipher
        .open("hints", &sealed)
        .map_err(|_| Error::WrongCode)?;
    let hints = Hints::decode(&plain)?;
    let version = negotiate_version(&VERSIONS, &hints.versions)
        .ok_or(Error::Protocol("no common protocol version"))?;
    verify_certificate_for_version(&peer, version)?;

    Ok(Paired {
        peer,
        hints,
        psk: *psk,
        mailbox_id,
        version,
    })
}

pub use totaldrop_crypto::identity::DeviceKeys;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use totaldrop_crypto::identity::{
        KEM_PUBLIC_SIZE, PQ_SIGNATURE_SIZE as CRYPTO_PQ_SIG_SIZE, PQ_SIGNING_PUBLIC_SIZE,
    };
    use totaldrop_proto::wire::{
        KEM_KEY_SIZE, MAX_MAILBOX_BODY, PQ_SIGNATURE_SIZE as WIRE_PQ_SIG_SIZE, PQ_SIGNING_KEY_SIZE,
    };

    fn kat_keys() -> DeviceKeys {
        let signing_seed: [u8; 32] = core::array::from_fn(|i| 0x10u8.wrapping_add(i as u8));
        let static_secret: [u8; 32] = core::array::from_fn(|i| 0x70u8.wrapping_add(i as u8));
        let kem_seed: [u8; 64] = core::array::from_fn(|i| 0xa0u8.wrapping_add(i as u8));
        let pq_signing_seed: [u8; 32] = core::array::from_fn(|i| 0x40u8.wrapping_add(i as u8));
        DeviceKeys::from_seeds(signing_seed, static_secret, kem_seed, pq_signing_seed)
    }

    #[test]
    fn proto_and_crypto_size_constants_agree() {
        assert_eq!(KEM_KEY_SIZE, KEM_PUBLIC_SIZE);
        assert_eq!(PQ_SIGNING_KEY_SIZE, PQ_SIGNING_PUBLIC_SIZE);
        assert_eq!(WIRE_PQ_SIG_SIZE, CRYPTO_PQ_SIG_SIZE);
    }

    #[test]
    fn version_negotiation_picks_highest_common() {
        assert_eq!(negotiate_version(&[0], &[0]), Some(0));
        assert_eq!(negotiate_version(&[1, 0], &[1, 0]), Some(1));
        assert_eq!(negotiate_version(&[0, 1], &[1, 0]), Some(1));
        // Older v0 device compatibility: v1-capable peer negotiates v0.
        assert_eq!(negotiate_version(&[1, 0], &[0]), Some(0));
        assert_eq!(negotiate_version(&[0], &[1, 0]), Some(0));
        // Disjoint version sets fail negotiation.
        assert_eq!(negotiate_version(&[1], &[0]), None);
        assert_eq!(negotiate_version(&[], &[0]), None);
    }

    #[test]
    fn v0_and_v1_certificate_round_trip_and_compatibility() {
        let keys = DeviceKeys::generate().unwrap();

        // v0 <-> v0
        let v0 = issue_certificate(&keys);
        assert_eq!(v0.version, CERT_VERSION_V0);
        assert!(v0.pq_signing_key.is_none());
        assert!(v0.pq_signature.is_none());
        let v0_wire = Certificate::decode(&v0.encode()).unwrap();
        assert_eq!(v0_wire, v0);
        verify_certificate(&v0_wire).unwrap();
        verify_certificate_for_version(&v0_wire, CERT_VERSION_V0).unwrap();

        let v0_explicit = issue_certificate_for_version(&keys, CERT_VERSION_V0).unwrap();
        assert_eq!(v0_explicit.version, CERT_VERSION_V0);
        verify_certificate_for_version(&v0_explicit, CERT_VERSION_V0).unwrap();

        // v1 <-> v1
        let v1 = issue_certificate_for_version(&keys, CERT_VERSION_V1).unwrap();
        assert_eq!(v1.version, CERT_VERSION_V1);
        assert_eq!(
            v1.pq_signing_key.as_ref().map(Vec::len),
            Some(PQ_SIGNING_KEY_SIZE)
        );
        assert_eq!(
            v1.pq_signature.as_ref().map(Vec::len),
            Some(WIRE_PQ_SIG_SIZE)
        );
        let encoded = v1.encode();
        assert!(encoded.len() + 16 <= MAX_MAILBOX_BODY);
        let v1_wire = Certificate::decode(&encoded).unwrap();
        assert_eq!(v1_wire, v1);
        verify_certificate(&v1_wire).unwrap();
        verify_certificate_for_version(&v1_wire, CERT_VERSION_V1).unwrap();

        // v1 certificate presented during a v0-negotiated session is still
        // verified with BOTH Ed25519 and ML-DSA-65.
        verify_certificate_for_version(&v1_wire, CERT_VERSION_V0).unwrap();

        // Unsupported version fails cleanly.
        assert!(matches!(
            issue_certificate_for_version(&keys, 2),
            Err(Error::Protocol("unsupported certificate version"))
        ));
    }

    #[test]
    fn v1_negotiation_rejects_downgraded_v0_certificate() {
        let keys = DeviceKeys::generate().unwrap();
        let v0 = issue_certificate(&keys);
        // Valid on v0...
        verify_certificate_for_version(&v0, CERT_VERSION_V0).unwrap();
        // ...but MUST be rejected when v1 was negotiated (anti-downgrade).
        assert!(matches!(
            verify_certificate_for_version(&v0, CERT_VERSION_V1),
            Err(Error::WrongCode)
        ));
    }

    #[test]
    fn v1_rejects_tampered_ed25519_or_mldsa_half_and_malformed_certs() {
        let keys = kat_keys();
        let v1 = issue_certificate_at(&keys, CERT_VERSION_V1, 1_800_000_000).unwrap();
        verify_certificate_for_version(&v1, CERT_VERSION_V1).unwrap();

        // Tampered Ed25519 half ONLY (valid ML-DSA-65 half) must fail under
        // both v1 and v0 negotiated versions.
        let mut bad_ed = v1.clone();
        bad_ed.signature[0] ^= 0x01;
        assert!(matches!(
            verify_certificate_for_version(&bad_ed, CERT_VERSION_V1),
            Err(Error::WrongCode)
        ));
        assert!(matches!(
            verify_certificate_for_version(&bad_ed, CERT_VERSION_V0),
            Err(Error::WrongCode)
        ));

        // Tampered ML-DSA-65 half ONLY (valid Ed25519 half) must fail under
        // both v1 and v0 negotiated versions.
        let mut bad_pq = v1.clone();
        bad_pq.pq_signature.as_mut().unwrap()[0] ^= 0x01;
        assert!(matches!(
            verify_certificate_for_version(&bad_pq, CERT_VERSION_V1),
            Err(Error::WrongCode)
        ));
        assert!(matches!(
            verify_certificate_for_version(&bad_pq, CERT_VERSION_V0),
            Err(Error::WrongCode)
        ));

        // Tampered body field (created / kem_key / pq_signing_key) must fail.
        let mut bad_created = v1.clone();
        bad_created.created += 1;
        assert!(matches!(
            verify_certificate(&bad_created),
            Err(Error::WrongCode)
        ));

        let mut bad_kem = v1.clone();
        bad_kem.kem_key[0] ^= 0x80;
        assert!(matches!(
            verify_certificate(&bad_kem),
            Err(Error::WrongCode)
        ));

        let mut bad_pq_key = v1.clone();
        bad_pq_key.pq_signing_key.as_mut().unwrap()[0] ^= 0x01;
        assert!(matches!(
            verify_certificate(&bad_pq_key),
            Err(Error::WrongCode)
        ));

        // Defense-in-depth against malformed in-memory certificates.
        let mut v1_no_pq_key = v1.clone();
        v1_no_pq_key.pq_signing_key = None;
        assert!(matches!(
            verify_certificate(&v1_no_pq_key),
            Err(Error::WrongCode)
        ));

        let mut v1_no_pq_sig = v1.clone();
        v1_no_pq_sig.pq_signature = None;
        assert!(matches!(
            verify_certificate(&v1_no_pq_sig),
            Err(Error::WrongCode)
        ));

        let mut v0_with_pq = issue_certificate(&keys);
        v0_with_pq.pq_signing_key = Some(keys.pq_signing_public());
        assert!(matches!(
            verify_certificate(&v0_with_pq),
            Err(Error::WrongCode)
        ));

        let mut unknown_ver = v1;
        unknown_ver.version = 2;
        assert!(matches!(
            verify_certificate(&unknown_ver),
            Err(Error::WrongCode)
        ));
    }

    #[test]
    fn deterministic_v1_certificate_kat() {
        let keys = kat_keys();
        let a = issue_certificate_at(&keys, CERT_VERSION_V1, 1_800_000_000).unwrap();
        let b = issue_certificate_at(&keys, CERT_VERSION_V1, 1_800_000_000).unwrap();
        assert_eq!(a, b);
        let enc = a.encode();
        let signed = a.signed_bytes();
        assert_eq!(signed.len(), 3223);
        assert_eq!(
            blake3::hash(&signed).to_hex().as_str(),
            "a65ab1ca51ff52f7fcc9a6e2293d138073a1666700581e67038efd2eb33150f6"
        );
        assert_eq!(enc.len(), 6603);
        assert_eq!(
            blake3::hash(&enc).to_hex().as_str(),
            "2c68021f1fa0cb41a6a273f5cc9c26ec71c610f9e959fc08767373e5a99ebe8f"
        );
        let ed_hex: String = a.signature.iter().map(|x| format!("{x:02x}")).collect();
        assert_eq!(
            ed_hex,
            "7a8697a219387b2a7a10a8e7e09232fe3e6cad2f887df88606eff973a18a12f2\
             82fb8b783c8ea8196f3fe59848fc7126c5c25db471949cab9525d5d4b1b30304"
        );
        assert_eq!(
            blake3::hash(a.pq_signature.as_ref().unwrap())
                .to_hex()
                .as_str(),
            "bd9f45669eb3879053aceafc7a0eb32ac377995c655867f047aa6e6648aa6288"
        );
        let decoded = Certificate::decode(&enc).unwrap();
        assert_eq!(decoded, a);
        verify_certificate_for_version(&decoded, CERT_VERSION_V1).unwrap();
    }
}
