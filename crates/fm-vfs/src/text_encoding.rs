//! Which text encoding a file is in (task 0503).
//!
//! Order: a byte order mark, UTF-16 without one (by the zero-byte pattern), valid UTF-8, and
//! otherwise `chardetng`'s statistical guess over the sample. UTF-32 is not handled here:
//! `encoding_rs` cannot decode it, so such files stay with the binary sniffer.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

use crate::content::bomless_utf16;

/// The encoding of a text sample and the length of its byte order mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectedEncoding {
    /// How to decode the file.
    pub encoding: &'static Encoding,
    /// Bytes of byte order mark at the start of the file; 0 without one.
    pub bom_len: usize,
}

/// Detects the encoding of `sample`, the start of a file. `truncated` says the sample ends
/// mid-file, so a character cut at its end is not mistaken for invalid UTF-8.
#[must_use]
pub fn detect_text_encoding(sample: &[u8], truncated: bool) -> DetectedEncoding {
    if let Some((encoding, bom_len)) = Encoding::for_bom(sample) {
        return DetectedEncoding { encoding, bom_len };
    }
    if let Some(encoding) = bomless_utf16(sample) {
        return DetectedEncoding {
            encoding,
            bom_len: 0,
        };
    }
    let valid_utf8 = match std::str::from_utf8(sample) {
        Ok(_) => true,
        // An incomplete character at the very end of a truncated sample is not an error.
        Err(error) => truncated && error.error_len().is_none(),
    };
    if valid_utf8 {
        return DetectedEncoding {
            encoding: UTF_8,
            bom_len: 0,
        };
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
    detector.feed(sample, !truncated);
    DetectedEncoding {
        encoding: detector.guess(None, Utf8Detection::Deny),
        bom_len: 0,
    }
}

/// Which UTF-16 byte order `encoding` is, if it is UTF-16.
#[must_use]
pub fn is_utf16(encoding: &'static Encoding) -> bool {
    encoding == UTF_16LE || encoding == UTF_16BE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str, big_endian: bool) -> Vec<u8> {
        text.encode_utf16()
            .flat_map(|unit| {
                if big_endian {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                }
            })
            .collect()
    }

    #[test]
    fn a_byte_order_mark_wins() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("héllo".as_bytes());
        let found = detect_text_encoding(&bytes, false);
        assert_eq!((found.encoding, found.bom_len), (UTF_8, 3));
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(utf16("log line", false));
        let found = detect_text_encoding(&bytes, false);
        assert_eq!((found.encoding, found.bom_len), (UTF_16LE, 2));
    }

    #[test]
    fn utf16_without_a_byte_order_mark_is_found_by_its_zero_bytes() {
        let found = detect_text_encoding(&utf16("a longer line of text\n", true), false);
        assert_eq!(found.encoding, UTF_16BE);
        let found = detect_text_encoding(&utf16("a longer line of text\n", false), false);
        assert_eq!(found.encoding, UTF_16LE);
    }

    #[test]
    fn utf8_with_a_cut_character_is_utf8_only_when_truncated() {
        let bytes = "日本語".as_bytes();
        let cut = &bytes[..bytes.len() - 1];
        assert_eq!(detect_text_encoding(cut, true).encoding, UTF_8);
        assert_ne!(detect_text_encoding(cut, false).encoding, UTF_8);
    }

    #[test]
    fn legacy_text_is_guessed_from_its_bytes() {
        let (sjis, _, _) = encoding_rs::SHIFT_JIS
            .encode("これは日本語のテキストファイルです。文字コードを判定します。");
        assert_eq!(
            detect_text_encoding(&sjis, false).encoding,
            encoding_rs::SHIFT_JIS
        );
        let (cyrillic, _, _) = encoding_rs::WINDOWS_1251
            .encode("Это текст на русском языке, он записан в кодировке КОИ-8.");
        assert_eq!(
            detect_text_encoding(&cyrillic, false).encoding,
            encoding_rs::WINDOWS_1251
        );
    }
}
