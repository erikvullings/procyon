//! Hashes a provider reports for a stored file without sending its bytes back (task 0495).
//!
//! S3 keeps an MD5 `ETag` for an object uploaded in one request, OneDrive a `quickXorHash`
//! (and often SHA-1 or SHA-256), Nextcloud an `OC-Checksum`. A verified transfer hashes the source
//! stream with the algorithms the destination can answer in, then compares against the answer
//! instead of reading the whole copy back.

/// A hash algorithm a provider can report for a stored file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HashAlgorithm {
    /// MD5, as the `ETag` of a single-request S3 upload.
    Md5,
    /// SHA-1, as OneDrive's `sha1Hash` and Nextcloud's `SHA1:` checksum.
    Sha1,
    /// SHA-256, as OneDrive's `sha256Hash` and S3's full-object checksum.
    Sha256,
    /// Microsoft's `quickXorHash`, the hash every OneDrive for Business file has.
    QuickXor,
}

/// A hash a provider reported for a stored file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeHash {
    /// How `value` was computed.
    pub algorithm: HashAlgorithm,
    /// The raw digest bytes.
    pub value: Vec<u8>,
}

/// The bytes a hexadecimal string spells (either case); `None` for an odd length or a character
/// that is not a hex digit.
#[must_use]
pub fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::decode_hex;

    #[test]
    fn hex_decodes_in_either_case_and_refuses_the_rest() {
        assert_eq!(decode_hex("00fF10"), Some(vec![0, 255, 16]));
        assert_eq!(decode_hex("abc"), None);
        assert_eq!(decode_hex("zz"), None);
        assert_eq!(decode_hex("é1"), None);
    }
}
