// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Ephemeral NIST FIPS 203 ML-KEM-768 and CNSA 2.0 ML-KEM-1024 key
//! encapsulation primitives.
//!
//! Used by TotalDrop's RFC 10024 post-quantum hybrid TLS 1.3 key exchange
//! (`X25519MLKEM768` and `SecP384r1MLKEM1024`) and future CNSA 2.0-aligned
//! protocol suites. Every encapsulation enforces the FIPS 203 section 7.2
//! encapsulation-key type and modulus checks before running `ML-KEM.Encaps`,
//! draws fresh randomness from the OS CSPRNG, and wipes all ephemeral secret
//! material on drop.

use ml_kem::kem::{Decapsulate, KeyExport};
use ml_kem::{B32, DecapsulationKey, EncapsulationKey, MlKem768, MlKem1024, Seed};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::Error;

/// Encapsulation (public) key length in bytes for FIPS 203 ML-KEM-768.
pub const MLKEM768_ENCAP_KEY_SIZE: usize = 1184;
/// Ciphertext length in bytes for FIPS 203 ML-KEM-768.
pub const MLKEM768_CIPHERTEXT_SIZE: usize = 1088;

/// Encapsulation (public) key length in bytes for FIPS 203 / CNSA 2.0 ML-KEM-1024.
pub const MLKEM1024_ENCAP_KEY_SIZE: usize = 1568;
/// Ciphertext length in bytes for FIPS 203 / CNSA 2.0 ML-KEM-1024.
pub const MLKEM1024_CIPHERTEXT_SIZE: usize = 1568;

/// Shared secret length in bytes for all FIPS 203 ML-KEM parameter sets.
pub const MLKEM_SHARED_SECRET_SIZE: usize = 32;

// Compile-time guarantee that upstream `DecapsulationKey` retains `ZeroizeOnDrop`
// (enabled via `ml-kem`'s `zeroize` feature, #678).
const _: fn() = || {
    fn assert_zeroize_on_drop<T: ZeroizeOnDrop>() {}
    assert_zeroize_on_drop::<DecapsulationKey<MlKem768>>();
    assert_zeroize_on_drop::<DecapsulationKey<MlKem1024>>();
};

macro_rules! define_mlkem {
    (
        $pair:ident,
        $encaps_fn:ident,
        $param:ty,
        $ek_size:expr,
        $ct_size:expr,
        $pair_doc:literal,
        $gen_doc:literal,
        $ek_doc:literal,
        $decaps_doc:literal,
        $encaps_doc:literal
    ) => {
        #[doc = $pair_doc]
        pub struct $pair {
            dk: Box<DecapsulationKey<$param>>,
            ek_bytes: Vec<u8>,
        }

        impl ZeroizeOnDrop for $pair {}

        impl core::fmt::Debug for $pair {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str(concat!(stringify!($pair), "(..)"))
            }
        }

        impl $pair {
            #[doc = $gen_doc]
            pub fn generate() -> Result<Self, Error> {
                let mut seed_bytes = [0u8; 64];
                getrandom::fill(&mut seed_bytes).map_err(|_| Error::Random)?;
                let mut seed = Seed::from(seed_bytes);
                seed_bytes.zeroize();
                let dk = Box::new(DecapsulationKey::<$param>::from_seed(seed));
                seed.zeroize();
                let ek_bytes = dk.encapsulation_key().to_bytes().to_vec();
                Ok(Self { dk, ek_bytes })
            }

            #[cfg(test)]
            fn from_seed_for_test(seed_bytes: [u8; 64]) -> Self {
                let mut seed = Seed::from(seed_bytes);
                let dk = Box::new(DecapsulationKey::<$param>::from_seed(seed));
                seed.zeroize();
                let ek_bytes = dk.encapsulation_key().to_bytes().to_vec();
                Self { dk, ek_bytes }
            }

            #[doc = $ek_doc]
            pub fn encapsulation_key(&self) -> &[u8] {
                &self.ek_bytes
            }

            #[doc = $decaps_doc]
            pub fn decapsulate(
                &self,
                ciphertext: &[u8],
            ) -> Result<Zeroizing<[u8; MLKEM_SHARED_SECRET_SIZE]>, Error> {
                if ciphertext.len() != $ct_size {
                    return Err(Error::Malformed);
                }
                let mut ss = self
                    .dk
                    .decapsulate_slice(ciphertext)
                    .map_err(|_| Error::Malformed)?;
                let mut out = Zeroizing::new([0u8; MLKEM_SHARED_SECRET_SIZE]);
                out.copy_from_slice(&ss);
                ss.zeroize();
                Ok(out)
            }
        }

        #[doc = $encaps_doc]
        pub fn $encaps_fn(
            peer_ek: &[u8],
        ) -> Result<(Vec<u8>, Zeroizing<[u8; MLKEM_SHARED_SECRET_SIZE]>), Error> {
            if peer_ek.len() != $ek_size {
                return Err(Error::Malformed);
            }
            let key = ml_kem::kem::Key::<EncapsulationKey<$param>>::try_from(peer_ek)
                .map_err(|_| Error::Malformed)?;
            // FIPS 203 section 7.2: performs type check + modulus check (< q = 3329).
            let ek = EncapsulationKey::<$param>::new(&key).map_err(|_| Error::Malformed)?;

            let mut m_bytes = [0u8; 32];
            getrandom::fill(&mut m_bytes).map_err(|_| Error::Random)?;
            let mut m = B32::from(m_bytes);
            m_bytes.zeroize();

            let (ct, mut ss) = ek.encapsulate_deterministic(&m);
            m.zeroize();

            let mut out = Zeroizing::new([0u8; MLKEM_SHARED_SECRET_SIZE]);
            out.copy_from_slice(&ss);
            ss.zeroize();
            Ok((ct.to_vec(), out))
        }
    };
}

define_mlkem!(
    MlKem768KeyPair,
    mlkem768_encapsulate,
    MlKem768,
    MLKEM768_ENCAP_KEY_SIZE,
    MLKEM768_CIPHERTEXT_SIZE,
    "An ephemeral FIPS 203 ML-KEM-768 key pair. The decapsulation key is wiped from memory when dropped.",
    "Generate a fresh ephemeral ML-KEM-768 key pair from OS randomness.",
    "The serialized 1184-byte ML-KEM-768 encapsulation key.",
    "Decapsulate a 1088-byte ML-KEM-768 ciphertext into a zeroizing 32-byte shared secret.",
    "Encapsulate a fresh zeroizing 32-byte shared secret to a peer's 1184-byte ML-KEM-768 encapsulation key, validating it per FIPS 203 section 7.2."
);

define_mlkem!(
    MlKem1024KeyPair,
    mlkem1024_encapsulate,
    MlKem1024,
    MLKEM1024_ENCAP_KEY_SIZE,
    MLKEM1024_CIPHERTEXT_SIZE,
    "An ephemeral FIPS 203 / CNSA 2.0 ML-KEM-1024 key pair. The decapsulation key is wiped from memory when dropped.",
    "Generate a fresh ephemeral ML-KEM-1024 key pair from OS randomness.",
    "The serialized 1568-byte ML-KEM-1024 encapsulation key.",
    "Decapsulate a 1568-byte ML-KEM-1024 ciphertext into a zeroizing 32-byte shared secret.",
    "Encapsulate a fresh zeroizing 32-byte shared secret to a peer's 1568-byte ML-KEM-1024 encapsulation key, validating it per FIPS 203 section 7.2."
);

#[cfg(test)]
// Unit tests unwrap test fixtures and index fixed-size KEM/handshake test vectors.
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    fn hex_digest(bytes: &[u8]) -> String {
        let digest = Sha256::digest(bytes);
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn mlkem768_round_trip_and_implicit_rejection() {
        let kp = MlKem768KeyPair::generate().unwrap();
        assert_eq!(kp.encapsulation_key().len(), MLKEM768_ENCAP_KEY_SIZE);
        assert_eq!(format!("{kp:?}"), "MlKem768KeyPair(..)");

        let (mut ct, ss_enc) = mlkem768_encapsulate(kp.encapsulation_key()).unwrap();
        assert_eq!(ct.len(), MLKEM768_CIPHERTEXT_SIZE);
        let ss_dec = kp.decapsulate(&ct).unwrap();
        assert_eq!(*ss_enc, *ss_dec);

        // FIPS 203 section 7.3: tampering a ciphertext yields a pseudorandom
        // implicit-rejection secret that differs from the honest secret.
        ct[0] ^= 0x01;
        let ss_tampered = kp.decapsulate(&ct).unwrap();
        assert_ne!(*ss_tampered, *ss_enc);
    }

    #[test]
    fn mlkem1024_round_trip_and_implicit_rejection() {
        let kp = MlKem1024KeyPair::generate().unwrap();
        assert_eq!(kp.encapsulation_key().len(), MLKEM1024_ENCAP_KEY_SIZE);
        assert_eq!(format!("{kp:?}"), "MlKem1024KeyPair(..)");

        let (mut ct, ss_enc) = mlkem1024_encapsulate(kp.encapsulation_key()).unwrap();
        assert_eq!(ct.len(), MLKEM1024_CIPHERTEXT_SIZE);
        let ss_dec = kp.decapsulate(&ct).unwrap();
        assert_eq!(*ss_enc, *ss_dec);

        ct[0] ^= 0x80;
        let ss_tampered = kp.decapsulate(&ct).unwrap();
        assert_ne!(*ss_tampered, *ss_enc);
    }

    #[test]
    fn fips203_kat_mlkem768_matches_published_ietf_and_go_vectors() {
        // Independent FIPS 203 vector: d = 00..1f, z = 20..3f, m = 40..5f
        // Verified against IETF draft-liu-sshm-kem-userauth-00 Appendix A
        // and Go 1.24 crypto/mlkem (LAMPS kyber-certificates).
        let seed: [u8; 64] = core::array::from_fn(|i| u8::try_from(i).unwrap());
        let m_bytes: [u8; 32] = core::array::from_fn(|i| u8::try_from(0x40 + i).unwrap());

        let kp = MlKem768KeyPair::from_seed_for_test(seed);
        assert_eq!(
            hex_digest(kp.encapsulation_key()),
            "0b7934c83125c788995e2ba6bd761e33046b3e40571be53e023309a29f398cc9"
        );

        let key = ml_kem::kem::Key::<EncapsulationKey<MlKem768>>::try_from(kp.encapsulation_key())
            .unwrap();
        let ek = EncapsulationKey::<MlKem768>::new(&key).unwrap();
        let (ct, ss) = ek.encapsulate_deterministic(&B32::from(m_bytes));
        assert_eq!(
            hex_digest(ct.as_slice()),
            "dbf4e9aa48b078ad46ec1c9c47bda8c2d2fec9d0e7a21bd48d2238a2abedb856"
        );
        let expected_ss: [u8; 32] = [
            0x9c, 0xdd, 0xd0, 0x89, 0xff, 0xe7, 0x0e, 0x39, 0x96, 0xe7, 0x6f, 0x7c, 0x8d, 0x06,
            0x74, 0x6d, 0xf3, 0x4d, 0x07, 0xe8, 0x65, 0x7b, 0xc0, 0xfc, 0xf2, 0xbb, 0x0e, 0x1c,
            0x30, 0x84, 0xae, 0xa1,
        ];
        assert_eq!(ss.as_slice(), &expected_ss);
        assert_eq!(*kp.decapsulate(ct.as_slice()).unwrap(), expected_ss);
    }

    #[test]
    fn fips203_kat_mlkem1024_matches_lamps_and_go_vectors() {
        // Independent FIPS 203 ML-KEM-1024 vector: d = 00..1f, z = 20..3f, m = 40..5f.
        // Encapsulation key digest verified against LAMPS kyber-certificates and
        // Go 1.24 crypto/mlkem; ciphertext and shared secret cross-verified with
        // Go 1.24 crypto/mlkem DecapsulationKey1024::Decapsulate.
        let seed: [u8; 64] = core::array::from_fn(|i| u8::try_from(i).unwrap());
        let m_bytes: [u8; 32] = core::array::from_fn(|i| u8::try_from(0x40 + i).unwrap());

        let kp = MlKem1024KeyPair::from_seed_for_test(seed);
        assert_eq!(
            hex_digest(kp.encapsulation_key()),
            "c7b8fa0aa471d5ae18922d6ccad5b31e1d84f92ae723abfd13747018740a8530"
        );

        let key = ml_kem::kem::Key::<EncapsulationKey<MlKem1024>>::try_from(kp.encapsulation_key())
            .unwrap();
        let ek = EncapsulationKey::<MlKem1024>::new(&key).unwrap();
        let (ct, ss) = ek.encapsulate_deterministic(&B32::from(m_bytes));
        assert_eq!(ct.len(), MLKEM1024_CIPHERTEXT_SIZE);
        assert_eq!(
            hex_digest(ct.as_slice()),
            "7c89743960f7c3d17bb69572e49de14fe0990c9113a0706963a8f4c7b39afcdf"
        );
        let expected_ss: [u8; 32] = [
            0x0a, 0xd8, 0xd1, 0xea, 0x1b, 0x8d, 0xd7, 0x88, 0x97, 0x9b, 0x43, 0x79, 0x58, 0x12,
            0x18, 0xdf, 0x93, 0x21, 0xbd, 0xce, 0x55, 0x67, 0xec, 0xa4, 0x2a, 0xe6, 0xbe, 0x7d,
            0x39, 0x5f, 0x1a, 0x54,
        ];
        assert_eq!(ss.as_slice(), &expected_ss);
        assert_eq!(*kp.decapsulate(ct.as_slice()).unwrap(), expected_ss);

        // Also exercise public mlkem1024_encapsulate against the reference ek.
        let (rand_ct, rand_ss) = mlkem1024_encapsulate(kp.encapsulation_key()).unwrap();
        assert_eq!(*kp.decapsulate(&rand_ct).unwrap(), *rand_ss);
    }

    #[test]
    fn fips203_section_7_2_rejects_unreduced_modulus_coefficients() {
        // An encapsulation key whose first 12-bit coefficient is 0xFFF (4095 >= q = 3329)
        // MUST fail the FIPS 203 section 7.2 modulus check.
        let kp768 = MlKem768KeyPair::generate().unwrap();
        let mut bad768 = kp768.encapsulation_key().to_vec();
        bad768[0] = 0xff;
        bad768[1] |= 0x0f;
        assert_eq!(mlkem768_encapsulate(&bad768), Err(Error::Malformed));

        let kp1024 = MlKem1024KeyPair::generate().unwrap();
        let mut bad1024 = kp1024.encapsulation_key().to_vec();
        bad1024[0] = 0xff;
        bad1024[1] |= 0x0f;
        assert_eq!(mlkem1024_encapsulate(&bad1024), Err(Error::Malformed));
    }

    #[test]
    fn rejects_invalid_key_and_ciphertext_lengths() {
        let kp768 = MlKem768KeyPair::generate().unwrap();
        let kp1024 = MlKem1024KeyPair::generate().unwrap();

        for bad_len in [0, 1, 32, 1087, 1089, 1183, 1185, 1567, 1569] {
            let buf = vec![0u8; bad_len];
            if bad_len != MLKEM768_ENCAP_KEY_SIZE {
                assert_eq!(mlkem768_encapsulate(&buf), Err(Error::Malformed));
            }
            if bad_len != MLKEM768_CIPHERTEXT_SIZE {
                assert_eq!(kp768.decapsulate(&buf), Err(Error::Malformed));
            }
            if bad_len != MLKEM1024_ENCAP_KEY_SIZE {
                assert_eq!(mlkem1024_encapsulate(&buf), Err(Error::Malformed));
            }
            if bad_len != MLKEM1024_CIPHERTEXT_SIZE {
                assert_eq!(kp1024.decapsulate(&buf), Err(Error::Malformed));
            }
        }
    }

    #[test]
    fn ephemeral_keypairs_implement_zeroize_on_drop() {
        fn assert_zeroize_on_drop<T: ZeroizeOnDrop>() {}
        assert_zeroize_on_drop::<MlKem768KeyPair>();
        assert_zeroize_on_drop::<MlKem1024KeyPair>();
    }
}
