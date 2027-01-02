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

/// Whether `path` is git's own folder or lies in it. Its configuration and hooks name programs
/// that git runs for the person, so no tool writes there; git's commands do.
pub fn is_git_internal(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| {
        // Windows drops trailing dots and spaces, and knows the folder by a short name too.
        let name = part.trim_end_matches([' ', '.']);
        name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case("git~1")
    })
}

/// What the model is told when it wants to write to `path`, where [`is_git_internal`] holds.
pub fn git_internal_refusal(path: &str) -> String {
    format!(
        "{path} belongs to git, which runs programs named there. File tools do not change it; use \
         git commands."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_git_is_told_from_names_that_look_like_it() {
        for path in [
            ".git",
            "a/.git/hooks/pre-commit",
            ".GIT\\config",
            ".git./x",
            "git~1/config",
        ] {
            assert!(is_git_internal(path), "{path}");
        }
        for path in [".gitignore", ".github/workflows/ci.yml", "git/x", "a.git/x"] {
            assert!(!is_git_internal(path), "{path}");
        }
    }

    #[test]
    fn env_files_are_secret_except_the_example_that_is_shared() {
        for name in [".env", ".ENV", ".env.local", ".env.example.local"] {
            assert!(is_secret_name(name), "{name}");
        }
        assert!(!is_secret_name(".env.example"));
    }
}
