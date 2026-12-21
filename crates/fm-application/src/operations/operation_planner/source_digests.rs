//! The digests of the bytes a copy streamed from its source (tasks 0495).
//!
//! BLAKE3 is always computed, for reading the copy back. The algorithms the destination provider
//! can report natively are computed in the same pass, so a copy it holds a hash for is verified
//! by asking, without reading it back.

use fm_vfs::{HashAlgorithm, NativeHash};
use md5::Md5;
use quickxorhash::QuickXorHash;
use sha1::{Digest, Sha1};
use sha2::Sha256;

/// Running digests over the bytes that pass through a transfer.
pub(super) struct SourceDigests {
    blake3: blake3::Hasher,
    md5: Option<Md5>,
    sha1: Option<Sha1>,
    sha256: Option<Sha256>,
    quick_xor: Option<QuickXorHash>,
}

/// What [`SourceDigests`] came to once the stream ended.
pub(super) struct FinishedDigests {
    pub(super) blake3: blake3::Hash,
    /// One entry per algorithm that was asked for.
    pub(super) native: Vec<NativeHash>,
}

impl SourceDigests {
    /// BLAKE3 plus each of `algorithms`.
    pub(super) fn new(algorithms: &[HashAlgorithm]) -> Self {
        let wants = |algorithm| algorithms.contains(&algorithm);
        Self {
            blake3: blake3::Hasher::new(),
            md5: wants(HashAlgorithm::Md5).then(Md5::new),
            sha1: wants(HashAlgorithm::Sha1).then(Sha1::new),
            sha256: wants(HashAlgorithm::Sha256).then(Sha256::new),
            quick_xor: wants(HashAlgorithm::QuickXor).then(QuickXorHash::new),
        }
    }

    pub(super) fn update(&mut self, bytes: &[u8]) {
        self.blake3.update(bytes);
        if let Some(hasher) = &mut self.md5 {
            hasher.update(bytes);
        }
        if let Some(hasher) = &mut self.sha1 {
            hasher.update(bytes);
        }
        if let Some(hasher) = &mut self.sha256 {
            hasher.update(bytes);
        }
        if let Some(hasher) = &mut self.quick_xor {
            hasher.update(bytes);
        }
    }

    pub(super) fn finish(self) -> FinishedDigests {
        let mut native = Vec::new();
        if let Some(hasher) = self.md5 {
            native.push(NativeHash {
                algorithm: HashAlgorithm::Md5,
                value: hasher.finalize().to_vec(),
            });
        }
        if let Some(hasher) = self.sha1 {
            native.push(NativeHash {
                algorithm: HashAlgorithm::Sha1,
                value: hasher.finalize().to_vec(),
            });
        }
        if let Some(hasher) = self.sha256 {
            native.push(NativeHash {
                algorithm: HashAlgorithm::Sha256,
                value: hasher.finalize().to_vec(),
            });
        }
        if let Some(mut hasher) = self.quick_xor {
            native.push(NativeHash {
                algorithm: HashAlgorithm::QuickXor,
                value: hasher.finalize().to_vec(),
            });
        }
        FinishedDigests {
            blake3: self.blake3.finalize(),
            native,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_asked_algorithm_matches_its_known_digest_of_hello_world() {
        let mut digests = SourceDigests::new(&[
            HashAlgorithm::Md5,
            HashAlgorithm::Sha1,
            HashAlgorithm::Sha256,
            HashAlgorithm::QuickXor,
        ]);
        // Fed in two pieces: streaming must not change the result.
        digests.update(b"hello ");
        digests.update(b"world");
        let finished = digests.finish();
        assert_eq!(finished.blake3, blake3::hash(b"hello world"));
        let hex =
            |value: &[u8]| -> String { value.iter().map(|byte| format!("{byte:02x}")).collect() };
        let by = |algorithm| {
            finished
                .native
                .iter()
                .find(|hash| hash.algorithm == algorithm)
                .map(|hash| hash.value.clone())
                .expect("asked for")
        };
        assert_eq!(
            hex(&by(HashAlgorithm::Md5)),
            "5eb63bbbe01eeed093cb22bb8f5acdc3"
        );
        assert_eq!(
            hex(&by(HashAlgorithm::Sha1)),
            "2aae6c35c94fcfb415dbe95f408b9ce91ee846ed"
        );
        assert_eq!(
            hex(&by(HashAlgorithm::Sha256)),
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        // The vector published with the `quickxorhash` crate.
        assert_eq!(
            by(HashAlgorithm::QuickXor),
            [
                104, 40, 3, 27, 216, 240, 6, 16, 220, 225, 13, 114, 107, 3, 25, 0, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn only_blake3_is_computed_when_nothing_native_is_asked() {
        let mut digests = SourceDigests::new(&[]);
        digests.update(b"x");
        assert!(digests.finish().native.is_empty());
    }
}
