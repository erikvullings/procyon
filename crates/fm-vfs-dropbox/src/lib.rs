//! Dropbox provider groundwork (task 0509).
//!
//! The provider itself (API v2 listing, upload sessions, copy/move, long-poll watching) is not
//! written yet. What exists is [`ContentHasher`]: Dropbox's `content_hash`, the checksum it
//! reports for every file, so a finished upload or download can be verified without a second
//! read of the data.

use sha2::{Digest, Sha256};

/// Dropbox hashes a file in blocks of 4 MiB.
pub const BLOCK_SIZE: usize = 4 * 1024 * 1024;

/// Computes Dropbox's `content_hash` incrementally: the SHA-256 of the concatenated SHA-256
/// digests of every 4 MiB block, as lower-case hex. Feed it the file in any chunking.
#[derive(Clone, Default)]
pub struct ContentHasher {
    /// Digests of the finished blocks, concatenated.
    block_digests: Vec<u8>,
    /// The block being filled.
    block: Sha256,
    /// Bytes in the block being filled.
    filled: usize,
}

impl ContentHasher {
    /// Starts an empty hash.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the next bytes of the file.
    pub fn update(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let room = BLOCK_SIZE - self.filled;
            let take = room.min(bytes.len());
            self.block.update(&bytes[..take]);
            self.filled += take;
            bytes = &bytes[take..];
            if self.filled == BLOCK_SIZE {
                self.finish_block();
            }
        }
    }

    fn finish_block(&mut self) {
        let finished = std::mem::take(&mut self.block).finalize();
        self.block_digests.extend_from_slice(&finished);
        self.filled = 0;
    }

    /// The hash of everything fed so far, as Dropbox reports it.
    #[must_use]
    pub fn finalize(mut self) -> String {
        if self.filled > 0 {
            self.finish_block();
        }
        let digest = Sha256::digest(&self.block_digests);
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// The `content_hash` of a byte slice.
#[must_use]
pub fn content_hash(bytes: &[u8]) -> String {
    let mut hasher = ContentHasher::new();
    hasher.update(bytes);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha256_hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    #[test]
    fn an_empty_file_hashes_the_empty_digest_list() {
        assert_eq!(
            content_hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn a_file_inside_one_block_is_the_hash_of_its_hash() {
        let data = b"hello dropbox";
        let inner = Sha256::digest(data);
        assert_eq!(content_hash(data), sha256_hex(&inner));
    }

    #[test]
    fn blocks_are_hashed_separately_and_chunking_does_not_matter() {
        // Two full blocks and a short tail.
        let data: Vec<u8> = (0..(2 * BLOCK_SIZE + 123))
            .map(|index| (index % 251) as u8)
            .collect();
        let mut digests = Vec::new();
        for block in data.chunks(BLOCK_SIZE) {
            digests.extend_from_slice(&Sha256::digest(block));
        }
        let expected = sha256_hex(&digests);

        assert_eq!(content_hash(&data), expected);
        let mut odd_chunks = ContentHasher::new();
        for chunk in data.chunks(1_000_003) {
            odd_chunks.update(chunk);
        }
        assert_eq!(odd_chunks.finalize(), expected);
    }

    #[test]
    fn a_file_of_exactly_one_block_has_no_empty_trailing_block() {
        let data = vec![7_u8; BLOCK_SIZE];
        let expected = sha256_hex(&Sha256::digest(&data));
        assert_eq!(content_hash(&data), expected);
    }
}
