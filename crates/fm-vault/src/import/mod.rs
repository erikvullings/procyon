//! Reading other programs' exports into items (task 0558). Parsing only: nothing is written here,
//! and no error carries anything from the file.

mod authenticator;
mod csv_export;
mod git;

use std::collections::HashMap;

use crate::{Item, VaultError};

/// Larger files are not exports of one person's logins.
const MAX_ENTRIES: usize = 20_000;

/// What kind of export was recognised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFormat {
    /// A password CSV from a browser or the Apple Passwords app.
    Csv,
    /// The plain-text file of git's `store` credential helper.
    GitCredentials,
    /// `otpauth://` links, one per line.
    Otpauth,
    /// An unencrypted Aegis export.
    Aegis,
    /// An unencrypted 2FAS export.
    TwoFas,
    /// Google Authenticator `otpauth-migration://` links.
    GoogleAuthenticator,
}

/// Why an entry cannot be imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportRejection {
    /// Neither a password nor an authenticator secret.
    NoSecret,
    /// The authenticator secret cannot be used.
    BadAuthenticator,
    /// A kind of entry the vault does not hold, such as a counter based code.
    Unsupported,
    /// The line or row could not be read.
    Unreadable,
}

/// An entry that was left out.
#[derive(Debug, Clone, Copy)]
pub struct Rejected {
    /// Line of the file (CSV, git, links) or position in the list, from 1.
    pub row: usize,
    /// Why.
    pub reason: ImportRejection,
}

/// The content of an export.
pub struct ImportFile {
    /// What was recognised.
    pub format: ImportFormat,
    /// The entries that can be imported.
    pub items: Vec<Item>,
    /// The entries that cannot.
    pub rejected: Vec<Rejected>,
}

impl ImportFile {
    fn new(format: ImportFormat) -> Self {
        Self {
            format,
            items: Vec::new(),
            rejected: Vec::new(),
        }
    }

    fn add(&mut self, row: usize, entry: Result<Item, ImportRejection>) -> Result<(), VaultError> {
        if self.items.len() + self.rejected.len() >= MAX_ENTRIES {
            return Err(VaultError::UnknownImport);
        }
        match entry {
            Ok(item) => self.items.push(item),
            Err(reason) => self.rejected.push(Rejected { row, reason }),
        }
        Ok(())
    }
}

/// Recognises an export by its content and reads it.
pub fn parse_import(text: &str) -> Result<ImportFile, VaultError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let start = text.trim_start();
    if start.starts_with('{') {
        authenticator::json(start)
    } else if start.starts_with("otpauth://") || start.starts_with("otpauth-migration://") {
        authenticator::links(text)
    } else if let Some(file) = git::parse(text)? {
        Ok(file)
    } else {
        csv_export::parse(text)
    }
}

/// How an entry compares with what the vault already holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportStatus {
    /// Not there yet.
    New,
    /// Already there; importing skips it.
    Duplicate,
    /// Same account, something else differs; importing adds it beside the existing item.
    Differs,
}

/// Kind, place and user name.
type Account = (String, String, String);

/// What tells two entries of one account apart.
struct Login {
    password: Option<String>,
    secret: Option<String>,
    notes: String,
}

/// Who an item signs in as, where.
fn account(item: &Item) -> Option<Account> {
    // A login without an address is told apart by its title.
    let place = item
        .field("urls")
        .or_else(|| item.field("host"))
        .or_else(|| item.field("password").map(|_| item.title.as_str()))?;
    let place = place.lines().next()?.trim().trim_end_matches('/');
    Some((
        item.kind.clone(),
        place.to_lowercase(),
        item.field("username").unwrap_or_default().to_owned(),
    ))
}

fn authenticator_secret(item: &Item) -> Option<String> {
    item.totp.as_ref().map(|totp| totp.secret.clone())
}

#[derive(Default)]
struct Known {
    accounts: HashMap<Account, Vec<Login>>,
    /// Authenticator secrets, each with the notes kept beside it.
    secrets: HashMap<String, Vec<String>>,
}

impl Known {
    fn check(&self, item: &Item) -> ImportStatus {
        let secret = authenticator_secret(item);
        // An entry without notes adds nothing to one that has them.
        let noted = |notes: &str| item.notes.is_empty() || item.notes == notes;
        match account(item) {
            Some(account) => {
                let Some(logins) = self.accounts.get(&account) else {
                    return ImportStatus::New;
                };
                // A login without a code is already there when the same one has a code.
                let same = logins.iter().any(|known| {
                    known.password.as_deref() == item.field("password")
                        && (secret.is_none() || known.secret == secret)
                        && noted(&known.notes)
                });
                if same {
                    ImportStatus::Duplicate
                } else {
                    ImportStatus::Differs
                }
            }
            None => match secret.and_then(|secret| self.secrets.get(&secret)) {
                Some(notes) if notes.iter().any(|notes| noted(notes)) => ImportStatus::Duplicate,
                Some(_) => ImportStatus::Differs,
                None => ImportStatus::New,
            },
        }
    }

    fn remember(&mut self, item: &Item) {
        let secret = authenticator_secret(item);
        if let Some(secret) = secret.clone() {
            self.secrets
                .entry(secret)
                .or_default()
                .push(item.notes.clone());
        }
        if let Some(account) = account(item) {
            self.accounts.entry(account).or_default().push(Login {
                password: item.field("password").map(str::to_owned),
                secret,
                notes: item.notes.clone(),
            });
        }
    }
}

/// The status of each of `incoming`, against `existing` and the entries before it.
pub(crate) fn status(existing: &[Item], incoming: &[Item]) -> Vec<ImportStatus> {
    let mut known = Known::default();
    existing.iter().for_each(|item| known.remember(item));
    incoming
        .iter()
        .map(|item| {
            let status = known.check(item);
            known.remember(item);
            status
        })
        .collect()
}
