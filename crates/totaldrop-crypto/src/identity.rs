// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Device keys (spec section 4), post-quantum hybrid device-certificate
//! signatures (Ed25519 + ML-DSA-65, #42), and the ML-KEM-768 half of the
//! hybrid handshake (spec section 6).

use curve25519_dalek::montgomery::MontgomeryPoint;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use ml_dsa::MlDsa65;
use ml_kem::kem::{Decapsulate, Encapsulate, KeyExport};
use ml_kem::{EncapsulationKey, MlKem768, Seed};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::Error;

/// Size of an ML-KEM-768 encapsulation key.
pub const KEM_PUBLIC_SIZE: usize = 1184;
/// Size of an ML-KEM-768 ciphertext.
pub const KEM_CIPHERTEXT_SIZE: usize = 1088;
/// Size of a FIPS 204 ML-DSA-65 verifying (public) key.
pub const PQ_SIGNING_PUBLIC_SIZE: usize = 1952;
/// Size of a FIPS 204 ML-DSA-65 signature.
pub const PQ_SIGNATURE_SIZE: usize = 3309;
/// FIPS 204 context string for hybrid (`Ed25519 + ML-DSA-65`) certificate
/// signatures.
pub const HYBRID_CERT_CONTEXT: &[u8] = b"totaldrop-cert-v1";
/// FIPS 204 context string for standalone ML-DSA-65 signatures, kept distinct
/// from [`HYBRID_CERT_CONTEXT`] so a standalone signature cannot serve as an
/// oracle for the PQ half of a hybrid certificate (#767).
pub const PQ_SIGNING_CONTEXT: &[u8] = b"totaldrop-pq-sig-v1";

const HYBRID_ED_DOMAIN: &[u8] = b"totaldrop-cert-v1\0ed25519\0";
const HYBRID_PQ_DOMAIN: &[u8] = b"ml-dsa-65\0";

fn hybrid_ed_message(ed_public: &[u8; 32], pq_public: &[u8], message: &[u8]) -> Vec<u8> {
    let cap = HYBRID_ED_DOMAIN
        .len()
        .saturating_add(ed_public.len())
        .saturating_add(pq_public.len())
        .saturating_add(message.len());
    let mut out = Vec::with_capacity(cap);
    out.extend_from_slice(HYBRID_ED_DOMAIN);
    out.extend_from_slice(ed_public);
    out.extend_from_slice(pq_public);
    out.extend_from_slice(message);
    out
}

fn hybrid_pq_message(ed_public: &[u8; 32], message: &[u8]) -> Vec<u8> {
    let cap = HYBRID_PQ_DOMAIN
        .len()
        .saturating_add(ed_public.len())
        .saturating_add(message.len());
    let mut out = Vec::with_capacity(cap);
    out.extend_from_slice(HYBRID_PQ_DOMAIN);
    out.extend_from_slice(ed_public);
    out.extend_from_slice(message);
    out
}

/// The four key pairs of one device: an Ed25519 signing key, an ML-DSA-65
/// post-quantum signing key, an X25519 static key for Noise, and an ML-KEM-768
/// key. Secret parts are wiped from memory on drop.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct DeviceKeys {
    signing_seed: [u8; 32],
    static_secret: [u8; 32],
    kem_seed: [u8; 64],
    pq_signing_seed: [u8; 32],
}

impl core::fmt::Debug for DeviceKeys {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DeviceKeys(..)")
    }
}

/// Serializable seeds of a [`DeviceKeys`] bundle for encrypted persistence
/// inside the local contact store. Wiped from memory on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct DeviceSeeds {
    /// 32-byte Ed25519 signing seed.
    pub signing_seed: [u8; 32],
    /// 32-byte X25519 static secret for Noise.
    pub static_secret: [u8; 32],
    /// 64-byte ML-KEM-768 decapsulation seed.
    pub kem_seed: [u8; 64],
    /// 32-byte FIPS 204 ML-DSA-65 signing seed.
    pub pq_signing_seed: [u8; 32],
}

impl core::fmt::Debug for DeviceSeeds {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DeviceSeeds(..)")
    }
}

impl DeviceKeys {
    /// Generate fresh keys from the operating system CSPRNG.
    pub fn generate() -> Result<Self, Error> {
        let mut keys = Self {
            signing_seed: [0u8; 32],
            static_secret: [0u8; 32],
            kem_seed: [0u8; 64],
            pq_signing_seed: [0u8; 32],
        };
        getrandom::fill(&mut keys.signing_seed).map_err(|_| Error::Random)?;
        getrandom::fill(&mut keys.static_secret).map_err(|_| Error::Random)?;
        getrandom::fill(&mut keys.kem_seed).map_err(|_| Error::Random)?;
        getrandom::fill(&mut keys.pq_signing_seed).map_err(|_| Error::Random)?;
        Ok(keys)
    }

    /// Reconstruct device keys deterministically from their raw seeds.
    ///
    /// Intended for restoring keys from a platform keystore and for
    /// deterministic known-answer tests.
    pub fn from_seeds(
        signing_seed: [u8; 32],
        static_secret: [u8; 32],
        kem_seed: [u8; 64],
        pq_signing_seed: [u8; 32],
    ) -> Self {
        Self {
            signing_seed,
            static_secret,
            kem_seed,
            pq_signing_seed,
        }
    }

    /// Reconstruct a [`DeviceKeys`] bundle from previously persisted seeds.
    #[must_use]
    pub fn from_device_seeds(seeds: &DeviceSeeds) -> Self {
        Self {
            signing_seed: seeds.signing_seed,
            static_secret: seeds.static_secret,
            kem_seed: seeds.kem_seed,
            pq_signing_seed: seeds.pq_signing_seed,
        }
    }

    /// Export the underlying seeds for encrypted local persistence.
    #[must_use]
    pub fn to_seeds(&self) -> DeviceSeeds {
        DeviceSeeds {
            signing_seed: self.signing_seed,
            static_secret: self.static_secret,
            kem_seed: self.kem_seed,
            pq_signing_seed: self.pq_signing_seed,
        }
    }

    fn signing_key(&self) -> SigningKey {
        SigningKey::from_bytes(&self.signing_seed)
    }

    fn pq_signing_key(&self) -> ml_dsa::SigningKey<MlDsa65> {
        let seed = Zeroizing::new(ml_dsa::Seed::from(self.pq_signing_seed));
        ml_dsa::SigningKey::<MlDsa65>::from_seed(&seed)
    }

    /// The Ed25519 public key; the device's identity.
    pub fn signing_public(&self) -> [u8; 32] {
        self.signing_key().verifying_key().to_bytes()
    }

    /// The 1952-byte FIPS 204 ML-DSA-65 verifying key.
    pub fn pq_signing_public(&self) -> Vec<u8> {
        let sk = self.pq_signing_key();
        let vk: &ml_dsa::VerifyingKey<MlDsa65> = sk.as_ref();
        vk.encode().to_vec()
    }

    /// The X25519 public key used as the Noise static key.
    pub fn static_public(&self) -> [u8; 32] {
        MontgomeryPoint::mul_base_clamped(self.static_secret).to_bytes()
    }

    /// The X25519 private key, only for handing to the Noise implementation.
    pub fn static_secret(&self) -> &[u8; 32] {
        &self.static_secret
    }

    fn kem_decapsulation_key(&self) -> ml_kem::DecapsulationKey<MlKem768> {
        ml_kem::DecapsulationKey::<MlKem768>::from_seed(Seed::from(self.kem_seed))
    }

    /// The 1184-byte ML-KEM-768 encapsulation key.
    pub fn kem_public(&self) -> Vec<u8> {
        self.kem_decapsulation_key()
            .encapsulation_key()
            .to_bytes()
            .to_vec()
    }

    /// Sign `message` with the device's Ed25519 key.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing_key().sign(message).to_bytes()
    }

    /// Sign `message` with the device's FIPS 204 ML-DSA-65 key (deterministic
    /// variant under [`PQ_SIGNING_CONTEXT`]).
    pub fn sign_pq(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        self.pq_signing_key()
            .expanded_key()
            .sign_deterministic(message, PQ_SIGNING_CONTEXT)
            .map(|sig| sig.encode().to_vec())
            .map_err(|_| Error::Malformed)
    }

    /// Sign `message` with both Ed25519 and ML-DSA-65 using domain-separated,
    /// cross-key-bound inputs matching [`verify_hybrid_signature`].
    pub fn sign_hybrid(&self, message: &[u8]) -> Result<([u8; 64], Vec<u8>), Error> {
        let ed_public = self.signing_public();
        let pq_sk = self.pq_signing_key();
        let pq_vk: &ml_dsa::VerifyingKey<MlDsa65> = pq_sk.as_ref();
        let pq_public = pq_vk.encode();
        let ed_msg = hybrid_ed_message(&ed_public, &pq_public, message);
        let pq_msg = hybrid_pq_message(&ed_public, message);
        let ed_sig = self.sign(&ed_msg);
        let pq_sig = pq_sk
            .expanded_key()
            .sign_deterministic(&pq_msg, HYBRID_CERT_CONTEXT)
            .map(|sig| sig.encode().to_vec())
            .map_err(|_| Error::Malformed)?;
        Ok((ed_sig, pq_sig))
    }

    /// Recover the ML-KEM shared secret from a ciphertext sent to this device.
    pub fn decapsulate(&self, ciphertext: &[u8]) -> Result<[u8; 32], Error> {
        if ciphertext.len() != KEM_CIPHERTEXT_SIZE {
            return Err(Error::Malformed);
        }
        let mut ss = self
            .kem_decapsulation_key()
            .decapsulate_slice(ciphertext)
            .map_err(|_| Error::Malformed)?;
        let mut out = [0u8; 32];
        out.copy_from_slice(&ss);
        ss.zeroize();
        Ok(out)
    }
}

/// Single-use ephemeral ML-KEM-768 keypair for post-quantum forward secrecy
/// in saved-contact handshakes. Its seed is wiped from memory on drop.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct EphemeralKemKey {
    seed: [u8; 64],
}

impl core::fmt::Debug for EphemeralKemKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("EphemeralKemKey(..)")
    }
}

impl EphemeralKemKey {
    /// Generate a fresh ephemeral ML-KEM-768 keypair from the OS CSPRNG.
    pub fn generate() -> Result<Self, Error> {
        let mut seed = [0u8; 64];
        getrandom::fill(&mut seed).map_err(|_| Error::Random)?;
        Ok(Self { seed })
    }

    fn decapsulation_key(&self) -> ml_kem::DecapsulationKey<MlKem768> {
        ml_kem::DecapsulationKey::<MlKem768>::from_seed(Seed::from(self.seed))
    }

    /// Return the 1184-byte ML-KEM-768 encapsulation key.
    pub fn public(&self) -> Vec<u8> {
        self.decapsulation_key()
            .encapsulation_key()
            .to_bytes()
            .to_vec()
    }

    /// Decapsulate an ML-KEM-768 ciphertext sent to this ephemeral key.
    pub fn decapsulate(&self, ciphertext: &[u8]) -> Result<[u8; 32], Error> {
        if ciphertext.len() != KEM_CIPHERTEXT_SIZE {
            return Err(Error::Malformed);
        }
        let mut ss = self
            .decapsulation_key()
            .decapsulate_slice(ciphertext)
            .map_err(|_| Error::Malformed)?;
        let mut out = [0u8; 32];
        out.copy_from_slice(&ss);
        ss.zeroize();
        Ok(out)
    }
}

/// Encapsulate a fresh shared secret to a peer's ML-KEM-768 key. Returns the
/// ciphertext to send and the shared secret.
pub fn kem_encapsulate(peer_kem_public: &[u8]) -> Result<(Vec<u8>, [u8; 32]), Error> {
    let key = ml_kem::kem::Key::<EncapsulationKey<MlKem768>>::try_from(peer_kem_public)
        .map_err(|_| Error::Malformed)?;
    let ek = EncapsulationKey::<MlKem768>::new(&key).map_err(|_| Error::Malformed)?;
    let (ct, mut ss) = ek.encapsulate();
    let mut out = [0u8; 32];
    out.copy_from_slice(&ss);
    ss.zeroize();
    Ok((ct.to_vec(), out))
}

/// Verify an Ed25519 signature strictly (RFC 8032 with the stricter checks
/// that reject malleable and small-order encodings).
pub fn verify_signature(public: &[u8; 32], message: &[u8], signature: &[u8]) -> Result<(), Error> {
    let key = VerifyingKey::from_bytes(public).map_err(|_| Error::Inauthentic)?;
    let sig = Signature::from_slice(signature).map_err(|_| Error::Inauthentic)?;
    key.verify_strict(message, &sig)
        .map_err(|_| Error::Inauthentic)
}

fn verify_pq_with_context(
    public: &[u8],
    message: &[u8],
    signature: &[u8],
    context: &[u8],
) -> Result<(), Error> {
    if public.len() != PQ_SIGNING_PUBLIC_SIZE || signature.len() != PQ_SIGNATURE_SIZE {
        return Err(Error::Inauthentic);
    }
    let pk_bytes =
        ml_dsa::EncodedVerifyingKey::<MlDsa65>::try_from(public).map_err(|_| Error::Inauthentic)?;
    let sig_bytes =
        ml_dsa::EncodedSignature::<MlDsa65>::try_from(signature).map_err(|_| Error::Inauthentic)?;
    let vk = ml_dsa::VerifyingKey::<MlDsa65>::decode(&pk_bytes);
    let sig = ml_dsa::Signature::<MlDsa65>::decode(&sig_bytes).ok_or(Error::Inauthentic)?;
    if vk.verify_with_context(message, context, &sig) {
        Ok(())
    } else {
        Err(Error::Inauthentic)
    }
}

/// Verify a standalone FIPS 204 ML-DSA-65 signature under [`PQ_SIGNING_CONTEXT`].
///
/// Validates exact key ([`PQ_SIGNING_PUBLIC_SIZE`]) and signature
/// ([`PQ_SIGNATURE_SIZE`]) lengths before decoding and returns
/// [`Error::Inauthentic`] on any malformed encoding or verification failure.
pub fn verify_pq_signature(public: &[u8], message: &[u8], signature: &[u8]) -> Result<(), Error> {
    verify_pq_with_context(public, message, signature, PQ_SIGNING_CONTEXT)
}

/// Verify a hybrid `Ed25519 + ML-DSA-65` signature (AND-combiner).
///
/// Both algorithms must verify over domain-separated, cross-key-bound inputs
/// produced by [`DeviceKeys::sign_hybrid`]. Evaluates both halves whenever
/// input lengths match, never falls back to a single algorithm, and returns
/// [`Error::Inauthentic`] if either half fails.
pub fn verify_hybrid_signature(
    ed_public: &[u8; 32],
    pq_public: &[u8],
    message: &[u8],
    ed_sig: &[u8],
    pq_sig: &[u8],
) -> Result<(), Error> {
    if pq_public.len() != PQ_SIGNING_PUBLIC_SIZE
        || ed_sig.len() != 64
        || pq_sig.len() != PQ_SIGNATURE_SIZE
    {
        return Err(Error::Inauthentic);
    }
    let ed_msg = hybrid_ed_message(ed_public, pq_public, message);
    let pq_msg = hybrid_pq_message(ed_public, message);
    let ed_ok = verify_signature(ed_public, &ed_msg, ed_sig);
    let pq_ok = verify_pq_with_context(pq_public, &pq_msg, pq_sig, HYBRID_CERT_CONTEXT);
    match (ed_ok, pq_ok) {
        (Ok(()), Ok(())) => Ok(()),
        _ => Err(Error::Inauthentic),
    }
}

/// Device ID: the first 32 bytes of BLAKE3(signing key) (spec section 4).
pub fn device_id(signing_public: &[u8; 32]) -> [u8; 32] {
    *blake3::hash(signing_public).as_bytes()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn kat_keys() -> DeviceKeys {
        let signing_seed: [u8; 32] = core::array::from_fn(|i| 0x10u8.wrapping_add(i as u8));
        let static_secret: [u8; 32] = core::array::from_fn(|i| 0x70u8.wrapping_add(i as u8));
        let kem_seed: [u8; 64] = core::array::from_fn(|i| 0xa0u8.wrapping_add(i as u8));
        let pq_signing_seed: [u8; 32] = core::array::from_fn(|i| 0x40u8.wrapping_add(i as u8));
        DeviceKeys::from_seeds(signing_seed, static_secret, kem_seed, pq_signing_seed)
    }

    #[test]
    fn kem_round_trip() {
        let keys = DeviceKeys::generate().unwrap();
        let public = keys.kem_public();
        assert_eq!(public.len(), KEM_PUBLIC_SIZE);
        let (ct, ss) = kem_encapsulate(&public).unwrap();
        assert_eq!(ct.len(), KEM_CIPHERTEXT_SIZE);
        assert_eq!(keys.decapsulate(&ct).unwrap(), ss);
    }

    #[test]
    fn kem_rejects_bad_sizes() {
        let keys = DeviceKeys::generate().unwrap();
        assert_eq!(kem_encapsulate(&[0u8; 10]), Err(Error::Malformed));
        assert_eq!(keys.decapsulate(&[0u8; 10]), Err(Error::Malformed));
    }

    #[test]
    fn signatures() {
        let keys = DeviceKeys::generate().unwrap();
        let sig = keys.sign(b"manifest");
        verify_signature(&keys.signing_public(), b"manifest", &sig).unwrap();
        assert_eq!(
            verify_signature(&keys.signing_public(), b"other", &sig),
            Err(Error::Inauthentic)
        );
        let other = DeviceKeys::generate().unwrap();
        assert_eq!(
            verify_signature(&other.signing_public(), b"manifest", &sig),
            Err(Error::Inauthentic)
        );
    }

    #[test]
    fn pq_size_constants_match_fips_204() {
        assert_eq!(
            PQ_SIGNING_PUBLIC_SIZE,
            ml_dsa::EncodedVerifyingKey::<MlDsa65>::default().len()
        );
        assert_eq!(
            PQ_SIGNATURE_SIZE,
            ml_dsa::EncodedSignature::<MlDsa65>::default().len()
        );
    }

    #[test]
    fn pq_signatures_round_trip_and_reject_invalid() {
        let keys = kat_keys();
        let pk = keys.pq_signing_public();
        assert_eq!(pk.len(), PQ_SIGNING_PUBLIC_SIZE);
        assert_eq!(format!("{keys:?}"), "DeviceKeys(..)");

        let msg = b"totaldrop pq signature test";
        let sig = keys.sign_pq(msg).unwrap();
        assert_eq!(sig.len(), PQ_SIGNATURE_SIZE);
        verify_pq_signature(&pk, msg, &sig).unwrap();

        // Tampered message fails.
        assert_eq!(
            verify_pq_signature(&pk, b"totaldrop pq signature tesT", &sig),
            Err(Error::Inauthentic)
        );
        // Tampered signature bytes fail across challenge, z, and hint sections.
        for offset in [0usize, 48, 1500, PQ_SIGNATURE_SIZE - 1] {
            let mut tampered = sig.clone();
            tampered[offset] ^= 0x01;
            assert_eq!(
                verify_pq_signature(&pk, msg, &tampered),
                Err(Error::Inauthentic)
            );
        }
        // Undecodable signature (invalid hint packing) fails cleanly.
        assert_eq!(
            verify_pq_signature(&pk, msg, &vec![0xffu8; PQ_SIGNATURE_SIZE]),
            Err(Error::Inauthentic)
        );
        // Wrong keypair fails.
        let other = DeviceKeys::generate().unwrap();
        assert_eq!(
            verify_pq_signature(&other.pq_signing_public(), msg, &sig),
            Err(Error::Inauthentic)
        );
        // Wrong key or signature lengths fail before decoding.
        assert_eq!(
            verify_pq_signature(&pk[..PQ_SIGNING_PUBLIC_SIZE - 1], msg, &sig),
            Err(Error::Inauthentic)
        );
        let mut long_pk = pk.clone();
        long_pk.push(0);
        assert_eq!(
            verify_pq_signature(&long_pk, msg, &sig),
            Err(Error::Inauthentic)
        );
        assert_eq!(
            verify_pq_signature(&pk, msg, &sig[..PQ_SIGNATURE_SIZE - 1]),
            Err(Error::Inauthentic)
        );
        let mut long_sig = sig.clone();
        long_sig.push(0);
        assert_eq!(
            verify_pq_signature(&pk, msg, &long_sig),
            Err(Error::Inauthentic)
        );
    }

    #[test]
    fn hybrid_signature_negative_vectors() {
        let keys = kat_keys();
        let other = DeviceKeys::generate().unwrap();
        let ed_pk = keys.signing_public();
        let pq_pk = keys.pq_signing_public();
        let msg = b"totaldrop hybrid certificate kat v1";
        let (ed_sig, pq_sig) = keys.sign_hybrid(msg).unwrap();

        verify_hybrid_signature(&ed_pk, &pq_pk, msg, &ed_sig, &pq_sig).unwrap();

        // Tampered message fails.
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk, b"wrong message", &ed_sig, &pq_sig),
            Err(Error::Inauthentic)
        );

        // Tampered Ed25519 signature ONLY (valid ML-DSA-65 half) must fail.
        let mut bad_ed = ed_sig;
        bad_ed[0] ^= 0x01;
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk, msg, &bad_ed, &pq_sig),
            Err(Error::Inauthentic)
        );

        // Tampered ML-DSA-65 signature ONLY (valid Ed25519 half) must fail.
        let mut bad_pq = pq_sig.clone();
        bad_pq[0] ^= 0x01;
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk, msg, &ed_sig, &bad_pq),
            Err(Error::Inauthentic)
        );

        // Undecodable ML-DSA-65 signature with valid Ed25519 half must fail.
        assert_eq!(
            verify_hybrid_signature(
                &ed_pk,
                &pq_pk,
                msg,
                &ed_sig,
                &vec![0xffu8; PQ_SIGNATURE_SIZE]
            ),
            Err(Error::Inauthentic)
        );

        // Swapping either public key to another keypair must fail (cross-key binding).
        assert_eq!(
            verify_hybrid_signature(&other.signing_public(), &pq_pk, msg, &ed_sig, &pq_sig),
            Err(Error::Inauthentic)
        );
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &other.pq_signing_public(), msg, &ed_sig, &pq_sig),
            Err(Error::Inauthentic)
        );

        // Cross-domain substitution: raw Ed25519 or standalone PQ signature must fail.
        let raw_ed = keys.sign(msg);
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk, msg, &raw_ed, &pq_sig),
            Err(Error::Inauthentic)
        );
        let standalone_pq = keys.sign_pq(msg).unwrap();
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk, msg, &ed_sig, &standalone_pq),
            Err(Error::Inauthentic)
        );

        // Wrong lengths fail cleanly.
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk[..10], msg, &ed_sig, &pq_sig),
            Err(Error::Inauthentic)
        );
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk, msg, &ed_sig[..63], &pq_sig),
            Err(Error::Inauthentic)
        );
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk, msg, &ed_sig, &pq_sig[..100]),
            Err(Error::Inauthentic)
        );
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Deterministic Known-Answer Tests (KATs) for FIPS 204 ML-DSA-65 and the
    /// domain-separated `Ed25519 + ML-DSA-65` hybrid scheme (#42).
    #[test]
    fn hybrid_signature_known_answer_vectors() {
        // Vector 1: structured non-zero seeds, non-empty message.
        let keys_1 = kat_keys();
        let msg_1 = b"totaldrop hybrid certificate kat v1";
        let ed_pk_1 = keys_1.signing_public();
        let pq_pk_1 = keys_1.pq_signing_public();
        let pq_st_1 = keys_1.sign_pq(msg_1).unwrap();
        let (ed_sig_1, pq_sig_1) = keys_1.sign_hybrid(msg_1).unwrap();

        assert_eq!(
            hex(&ed_pk_1),
            "7776e870b93354f2a0b24c23f2a36cc4e80e223218c1b97926fdd018396a2b9b"
        );
        assert_eq!(pq_pk_1.len(), PQ_SIGNING_PUBLIC_SIZE);
        assert_eq!(
            blake3::hash(&pq_pk_1).to_hex().as_str(),
            "4df9435f27329811dc7d806be06e534460cdf677182e9ee813f100d5672d46c6"
        );
        assert_eq!(hex(&pq_pk_1[..16]), "c0f4848649b3b8e661deb1d0f53ac876");
        assert_eq!(
            hex(&pq_pk_1[PQ_SIGNING_PUBLIC_SIZE - 16..]),
            "512e7da4327cce92d99e13dbcd80f32c"
        );
        assert_eq!(pq_st_1.len(), PQ_SIGNATURE_SIZE);
        assert_eq!(
            blake3::hash(&pq_st_1).to_hex().as_str(),
            "89655f67cfec5bc09b4d4f2582e2cd52e24cd907ea263b2c2681cec4fd28e685"
        );
        assert_eq!(
            hex(&ed_sig_1),
            "58630772b92b7e9fa78596765e558a4e398910014b7352625754f171b135fe70\
             436597d76d6a103f8ba1ddb5b33a1c2bc1ddf657d30d1eca1ae7a58759817d03"
        );
        assert_eq!(pq_sig_1.len(), PQ_SIGNATURE_SIZE);
        assert_eq!(
            blake3::hash(&pq_sig_1).to_hex().as_str(),
            "766c41ea03c61e858ba994413db5ee652a8016e6817b1d3b47aca88d4d0fcf47"
        );
        assert_eq!(hex(&pq_sig_1[..16]), "9e4eaa4ae869b513904b2e18c67f79fc");
        assert_eq!(
            hex(&pq_sig_1[PQ_SIGNATURE_SIZE - 16..]),
            "000000000000000000000c131a1e262c"
        );
        verify_pq_signature(&pq_pk_1, msg_1, &pq_st_1).unwrap();
        verify_hybrid_signature(&ed_pk_1, &pq_pk_1, msg_1, &ed_sig_1, &pq_sig_1).unwrap();

        // Vector 2: all-zero seeds (RFC 8032 zero-seed Ed25519 public key)
        // and empty message.
        let keys_2 = DeviceKeys::from_seeds([0u8; 32], [0u8; 32], [0u8; 64], [0u8; 32]);
        let msg_2 = b"";
        let ed_pk_2 = keys_2.signing_public();
        let pq_pk_2 = keys_2.pq_signing_public();
        let pq_st_2 = keys_2.sign_pq(msg_2).unwrap();
        let (ed_sig_2, pq_sig_2) = keys_2.sign_hybrid(msg_2).unwrap();

        assert_eq!(
            hex(&ed_pk_2),
            "3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29"
        );
        assert_eq!(
            blake3::hash(&pq_pk_2).to_hex().as_str(),
            "578afd7e6e199ea6f7541b953c29c94250fed8340ce751694fcd4a011ecc859c"
        );
        assert_eq!(hex(&pq_pk_2[..16]), "424b2f267e58d5b3b44d71acfc6a656b");
        assert_eq!(
            hex(&pq_pk_2[PQ_SIGNING_PUBLIC_SIZE - 16..]),
            "4cac596b52189f66a7106fb325b526ea"
        );
        assert_eq!(
            blake3::hash(&pq_st_2).to_hex().as_str(),
            "bbcb34fa1dac41aef81ea28f655489bcff7a656c5e54902d67b3419ecc03bb26"
        );
        assert_eq!(
            hex(&ed_sig_2),
            "ecb0352e64f044d7275c634cfcec9bb7b9fae33670d868ffbdca44af1a1923fe\
             84d6a9c2d367547f75b16339d4338a48e5fcf5d7b5332502e0bd53c8b4ad9c05"
        );
        assert_eq!(
            blake3::hash(&pq_sig_2).to_hex().as_str(),
            "c928fd3e8767c0974e1be3cdfa53ba2bfa15daa504a3b8169e20fe27efdb1cad"
        );
        assert_eq!(hex(&pq_sig_2[..16]), "221b408201c09f6319c45a51322e285f");
        assert_eq!(
            hex(&pq_sig_2[PQ_SIGNATURE_SIZE - 16..]),
            "00000000000000000000090d151e2329"
        );
        verify_pq_signature(&pq_pk_2, msg_2, &pq_st_2).unwrap();
        verify_hybrid_signature(&ed_pk_2, &pq_pk_2, msg_2, &ed_sig_2, &pq_sig_2).unwrap();
    }

    #[test]
    fn static_key_matches_x25519() {
        let keys = DeviceKeys::generate().unwrap();
        // X25519(sk, 9) via the Montgomery ladder must match mul_base_clamped.
        let base = MontgomeryPoint(curve25519_dalek::constants::X25519_BASEPOINT.to_bytes());
        assert_eq!(
            base.mul_clamped(*keys.static_secret()).to_bytes(),
            keys.static_public()
        );
    }

    #[test]
    fn seeds_round_trip_preserves_all_keys() {
        let keys = DeviceKeys::generate().unwrap();
        let seeds = keys.to_seeds();
        assert_eq!(format!("{seeds:?}"), "DeviceSeeds(..)");
        let restored = DeviceKeys::from_device_seeds(&seeds);
        assert_eq!(restored.pq_signing_public(), keys.pq_signing_public());
        assert_eq!(keys.signing_public(), restored.signing_public());
        assert_eq!(keys.static_public(), restored.static_public());
        assert_eq!(keys.kem_public(), restored.kem_public());
        let (ct, ss) = kem_encapsulate(&keys.kem_public()).unwrap();
        assert_eq!(restored.decapsulate(&ct).unwrap(), ss);
    }

    #[test]
    fn crypto_library_secrets_zeroize_on_drop() {
        // Fails to compile if the `zeroize` feature is dropped from
        // `chacha20poly1305`, `ml-kem`, or `ml-dsa` (#678, #42).
        fn assert_zeroize_on_drop<T: ZeroizeOnDrop>() {}
        assert_zeroize_on_drop::<chacha20poly1305::ChaCha20Poly1305>();
        assert_zeroize_on_drop::<ed25519_dalek::SigningKey>();
        assert_zeroize_on_drop::<ml_kem::DecapsulationKey<MlKem768>>();
        assert_zeroize_on_drop::<ml_dsa::SigningKey<MlDsa65>>();
        assert_zeroize_on_drop::<ml_dsa::ExpandedSigningKey<MlDsa65>>();
        assert_zeroize_on_drop::<DeviceKeys>();
        assert_zeroize_on_drop::<DeviceSeeds>();
    }

    #[test]
    fn standalone_pq_signature_cannot_forge_hybrid_half() {
        let keys = kat_keys();
        let ed_pk = keys.signing_public();
        let pq_pk = keys.pq_signing_public();
        let msg = b"forged certificate payload";
        let (ed_sig, _real_pq_sig) = keys.sign_hybrid(msg).unwrap();

        // Even if an attacker obtains a standalone PQ signature over the exact
        // hybrid PQ preimage (`b"ml-dsa-65\0" || ed_pk || msg`), distinct FIPS
        // 204 contexts prevent it from verifying as the hybrid certificate half (#767).
        let hybrid_preimage = hybrid_pq_message(&ed_pk, msg);
        let oracle_sig = keys.sign_pq(&hybrid_preimage).unwrap();
        verify_pq_signature(&pq_pk, &hybrid_preimage, &oracle_sig).unwrap();
        assert_eq!(
            verify_hybrid_signature(&ed_pk, &pq_pk, msg, &ed_sig, &oracle_sig),
            Err(Error::Inauthentic)
        );
    }
}
