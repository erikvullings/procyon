//! Names that must never be read by a tool: files and folders that usually hold secrets.

const EXACT: &[&str] = &[
    ".env",
    ".netrc",
    ".npmrc",
    ".pgpass",
    ".pypirc",
    ".htpasswd",
    ".git-credentials",
];
const PREFIXES: &[&str] = &[".env.", "id_rsa", "id_dsa", "id_ed25519", "id_ecdsa"];
const SUFFIXES: &[&str] = &[
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    ".p8",
    ".keystore",
    ".jks",
    ".tfstate",
];

/// Names that usually hold secrets; never read.
pub fn is_secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    // The template that is committed beside `.env`, to show which keys it takes.
    if lower == ".env.example" {
        return false;
    }
    EXACT.contains(&lower.as_str())
        || PREFIXES.iter().any(|prefix| lower.starts_with(prefix))
        || SUFFIXES.iter().any(|suffix| lower.ends_with(suffix))
}

/// The secret names as one extended regular expression over a whole path, matching either case,
/// for a sandbox that hides files by name. [`SHARED_TEMPLATE_PATTERN`] is the exception to it.
pub(crate) fn secret_path_pattern() -> String {
    let any = |names: &[&str]| {
        names
            .iter()
            .map(|name| either_case(name))
            .collect::<Vec<_>>()
            .join("|")
    };
    format!(
        "/(({})|({})[^/]*|[^/]*({}))$",
        any(EXACT),
        any(PREFIXES),
        any(SUFFIXES)
    )
}

/// `.env.example`, which [`secret_path_pattern`] covers and is no secret.
pub(crate) fn shared_template_pattern() -> String {
    format!("/{}$", either_case(".env.example"))
}

fn either_case(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '.' => "\\.".to_owned(),
            c if c.is_ascii_alphabetic() => {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            }
            c => c.to_string(),
        })
        .collect()
}

/// Folders that hold credentials; nothing under them is read or searched.
pub fn is_credential_folder(name: &str) -> bool {
    matches!(
        name,
        ".ssh" | ".aws" | ".kube" | ".gnupg" | ".docker" | ".azure"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_files_are_secret_except_the_example_that_is_shared() {
        for name in [".env", ".ENV", ".env.local", ".env.example.local"] {
            assert!(is_secret_name(name), "{name}");
        }
        assert!(!is_secret_name(".env.example"));
    }
}
