//! Pairing with a short code: SPAKE2 turns it into a strong key without ever sending it, and the
//! proofs bind that key to the certificates of the TLS connection, so a device in the middle,
//! which shows other certificates, cannot pass them on.

use std::time::{Duration, Instant};

use hmac::{Hmac, KeyInit as _, Mac as _};
use rand::RngExt as _;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};

use crate::error::LanError;
use crate::identity::Fingerprint;

const LIFETIME: Duration = Duration::from_secs(120);
const INITIATOR: &[u8] = b"procyon-lan initiator";
const RESPONDER: &[u8] = b"procyon-lan responder";

/// Six digits, good for one attempt during two minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode(String);

impl PairingCode {
    pub(crate) fn generate() -> Self {
        Self(format!("{:06}", rand::rng().random_range(0..1_000_000_u32)))
    }

    /// The digits, to show to the person.
    #[must_use]
    pub fn digits(&self) -> &str {
        &self.0
    }
}

/// The code this device is showing, if any.
#[derive(Debug, Default)]
pub(crate) struct Window(Option<(PairingCode, Instant)>);

impl Window {
    pub(crate) fn open(&mut self) -> PairingCode {
        let code = PairingCode::generate();
        self.0 = Some((code.clone(), Instant::now() + LIFETIME));
        code
    }

    pub(crate) fn close(&mut self) {
        self.0 = None;
    }

    /// Uses the code up: whoever asks gets one guess, so a million codes cannot be tried.
    pub(crate) fn take(&mut self) -> Option<PairingCode> {
        self.0
            .take()
            .filter(|(_, until)| *until > Instant::now())
            .map(|(code, _)| code)
    }
}

pub(crate) struct Exchange(Spake2<Ed25519Group>);

/// The two certificates of the connection, as each side sees them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Certificates {
    pub(crate) initiator: Fingerprint,
    pub(crate) responder: Fingerprint,
}

fn identities() -> (Identity, Identity) {
    (Identity::new(INITIATOR), Identity::new(RESPONDER))
}

impl Exchange {
    pub(crate) fn initiator(code: &str) -> (Self, Vec<u8>) {
        let (a, b) = identities();
        let (state, message) =
            Spake2::<Ed25519Group>::start_a(&Password::new(code.as_bytes()), &a, &b);
        (Self(state), message)
    }

    pub(crate) fn responder(code: &str) -> (Self, Vec<u8>) {
        let (a, b) = identities();
        let (state, message) =
            Spake2::<Ed25519Group>::start_b(&Password::new(code.as_bytes()), &a, &b);
        (Self(state), message)
    }

    pub(crate) fn finish(self, other: &[u8]) -> Result<Key, LanError> {
        self.0
            .finish(other)
            .map(Key)
            .map_err(|_| LanError::PairingRefused)
    }
}

pub(crate) struct Key(Vec<u8>);

impl Key {
    fn mac(&self, side: &[u8], certificates: Certificates) -> Result<Hmac<Sha256>, LanError> {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.0).map_err(|_| LanError::PairingRefused)?;
        mac.update(side);
        mac.update(&certificates.initiator.0);
        mac.update(&certificates.responder.0);
        Ok(mac)
    }

    pub(crate) fn initiator_proof(&self, certificates: Certificates) -> Result<Vec<u8>, LanError> {
        Ok(self
            .mac(INITIATOR, certificates)?
            .finalize()
            .into_bytes()
            .to_vec())
    }

    pub(crate) fn responder_proof(&self, certificates: Certificates) -> Result<Vec<u8>, LanError> {
        Ok(self
            .mac(RESPONDER, certificates)?
            .finalize()
            .into_bytes()
            .to_vec())
    }

    pub(crate) fn check_initiator(
        &self,
        certificates: Certificates,
        proof: &[u8],
    ) -> Result<(), LanError> {
        self.mac(INITIATOR, certificates)?
            .verify_slice(proof)
            .map_err(|_| LanError::PairingRefused)
    }

    pub(crate) fn check_responder(
        &self,
        certificates: Certificates,
        proof: &[u8],
    ) -> Result<(), LanError> {
        self.mac(RESPONDER, certificates)?
            .verify_slice(proof)
            .map_err(|_| LanError::PairingRefused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn certificates(initiator: u8, responder: u8) -> Certificates {
        Certificates {
            initiator: Fingerprint([initiator; 32]),
            responder: Fingerprint([responder; 32]),
        }
    }

    fn keys(shown: &str, typed: &str) -> (Key, Key) {
        let (initiator, to_responder) = Exchange::initiator(typed);
        let (responder, to_initiator) = Exchange::responder(shown);
        (
            initiator.finish(&to_initiator).expect("initiator"),
            responder.finish(&to_responder).expect("responder"),
        )
    }

    #[test]
    fn the_same_code_over_the_same_certificates_is_accepted() {
        let (initiator, responder) = keys("123456", "123456");
        let both = certificates(1, 2);

        let proof = initiator.initiator_proof(both).expect("proof");

        responder.check_initiator(both, &proof).expect("accepted");
    }

    #[test]
    fn a_wrong_code_or_another_certificate_is_refused() {
        let (initiator, responder) = keys("123456", "654321");
        let both = certificates(1, 2);
        let proof = initiator.initiator_proof(both).expect("proof");
        assert!(responder.check_initiator(both, &proof).is_err());

        let (initiator, responder) = keys("123456", "123456");
        let proof = initiator
            .initiator_proof(certificates(1, 3))
            .expect("proof");
        assert!(responder.check_initiator(both, &proof).is_err());
    }

    #[test]
    fn a_code_is_good_for_one_attempt() {
        let mut window = Window::default();
        let code = window.open();

        assert_eq!(window.take(), Some(code));
        assert_eq!(window.take(), None);
    }
}
