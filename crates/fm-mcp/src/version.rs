//! Choosing the protocol version of a connection (task 0470).

use crate::SUPPORTED_VERSIONS;
use crate::error::McpError;

/// The supported version the server answered with, or the refusal naming both sides.
///
/// # Errors
///
/// [`McpError::Version`] when `answered` is not one of [`SUPPORTED_VERSIONS`].
pub fn negotiate(answered: &str) -> Result<&'static str, McpError> {
    SUPPORTED_VERSIONS
        .iter()
        .copied()
        .find(|version| *version == answered)
        .ok_or_else(|| McpError::Version(answered.to_owned(), SUPPORTED_VERSIONS.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_supported_version_is_accepted_and_others_name_both_sides() {
        for version in SUPPORTED_VERSIONS {
            assert_eq!(negotiate(version), Ok(*version));
        }
        for other in ["1999-01-01", "none", "", "2025-06-18 "] {
            let error = negotiate(other).unwrap_err();
            assert_eq!(
                error,
                McpError::Version(
                    other.to_owned(),
                    "2025-06-18, 2025-03-26, 2024-11-05".into()
                )
            );
        }
        let message = negotiate("2030-01-01").unwrap_err().to_string();
        assert!(
            message.contains("2030-01-01") && message.contains("2025-03-26"),
            "{message}"
        );
    }

    #[test]
    fn the_offered_version_is_the_newest() {
        assert_eq!(crate::PROTOCOL_VERSION, SUPPORTED_VERSIONS[0]);
    }
}
