//! What the TOML document holds. None of these types implement a revealing `Debug`, and each
//! keeps the keys it does not know so a newer version's data survives a save.

use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::{Totp, VaultError};

/// One field of an item type.
pub struct FieldSpec {
    /// Key in [`Item::fields`].
    pub name: &'static str,
    /// Hidden until revealed, and never searched.
    pub secret: bool,
    /// Edited as more than one line.
    pub multiline: bool,
}

/// An item type and its fields, in display order.
pub struct ItemType {
    /// Value of [`Item::kind`].
    pub kind: &'static str,
    /// Its fields.
    pub fields: &'static [FieldSpec],
}

const fn open(name: &'static str) -> FieldSpec {
    FieldSpec {
        name,
        secret: false,
        multiline: false,
    }
}

const fn secret(name: &'static str) -> FieldSpec {
    FieldSpec {
        name,
        secret: true,
        multiline: false,
    }
}

/// The item types this version knows.
pub const ITEM_TYPES: &[ItemType] = &[
    ItemType {
        kind: "computer",
        fields: &[
            open("host"),
            open("username"),
            secret("password"),
            open("protocol"),
        ],
    },
    ItemType {
        kind: "website",
        fields: &[
            FieldSpec {
                name: "urls",
                secret: false,
                multiline: true,
            },
            open("username"),
            secret("password"),
        ],
    },
    ItemType {
        kind: "totp",
        fields: &[],
    },
    ItemType {
        kind: "note",
        fields: &[],
    },
    ItemType {
        kind: "wifi",
        fields: &[open("ssid"), secret("password")],
    },
    ItemType {
        kind: "apiKey",
        fields: &[open("service"), secret("key"), open("expires")],
    },
    ItemType {
        kind: "sshKey",
        fields: &[
            FieldSpec {
                name: "privateKey",
                secret: true,
                multiline: true,
            },
            secret("passphrase"),
        ],
    },
    ItemType {
        kind: "license",
        fields: &[open("software"), secret("key")],
    },
    ItemType {
        kind: "card",
        fields: &[
            open("holder"),
            secret("number"),
            open("expires"),
            secret("cvc"),
            secret("pin"),
        ],
    },
    ItemType {
        kind: "identity",
        fields: &[open("document"), secret("number"), open("expires")],
    },
];

/// Whether a field is hidden. Fields this version does not know are treated as secret.
#[must_use]
pub fn field_is_secret(kind: &str, name: &str) -> bool {
    ITEM_TYPES
        .iter()
        .find(|item_type| item_type.kind == kind)
        .and_then(|item_type| item_type.fields.iter().find(|field| field.name == name))
        .is_none_or(|field| field.secret)
}

/// A field the person added themselves.
#[derive(Clone, Serialize, Deserialize)]
pub struct CustomField {
    /// Its label.
    pub name: String,
    /// Its value.
    #[serde(default)]
    pub value: String,
    /// Hidden until revealed.
    #[serde(default)]
    pub secret: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: toml::Table,
}

/// A one-time recovery code.
#[derive(Clone, Serialize, Deserialize)]
pub struct RecoveryCode {
    /// The code.
    pub code: String,
    /// Already spent.
    #[serde(default)]
    pub used: bool,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: toml::Table,
}

/// One vault entry.
#[derive(Clone, Serialize, Deserialize)]
pub struct Item {
    /// Stable identity.
    pub id: Uuid,
    /// Item type, see [`ITEM_TYPES`].
    pub kind: String,
    /// Shown in lists.
    pub title: String,
    /// Free labels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Markdown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// When it was added.
    pub created: DateTime<Utc>,
    /// When it last changed.
    pub modified: DateTime<Utc>,
    /// The type's fields.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    /// Fields the person added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<CustomField>,
    /// Authenticator entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<Totp>,
    /// Recovery codes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recovery_codes: Vec<RecoveryCode>,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl fmt::Debug for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Item")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        self.notes.zeroize();
        self.fields.values_mut().for_each(Zeroize::zeroize);
        self.custom
            .iter_mut()
            .for_each(|field| field.value.zeroize());
        if let Some(totp) = &mut self.totp {
            totp.secret.zeroize();
        }
        self.recovery_codes
            .iter_mut()
            .for_each(|code| code.code.zeroize());
    }
}

impl Item {
    /// A new item read from another program's export; empty values are left out.
    pub(crate) fn imported(
        kind: &str,
        title: &str,
        fields: &[(&str, &str)],
        notes: &str,
        totp: Option<Totp>,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            kind: kind.to_owned(),
            title: title.trim().to_owned(),
            tags: Vec::new(),
            notes: notes.to_owned(),
            created: now,
            modified: now,
            fields: fields
                .iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            custom: Vec::new(),
            totp,
            recovery_codes: Vec::new(),
            extra: toml::Table::new(),
        }
    }

    /// The value of a type field.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }

    /// Whether `query` (lower case) is in anything that is not a secret.
    pub(crate) fn matches(&self, query: &str) -> bool {
        let open_fields = self
            .fields
            .iter()
            .filter(|(name, _)| !field_is_secret(&self.kind, name))
            .map(|(_, value)| value.as_str());
        let open_custom = self
            .custom
            .iter()
            .flat_map(|field| {
                [
                    Some(field.name.as_str()),
                    (!field.secret).then_some(field.value.as_str()),
                ]
            })
            .flatten();
        let totp = self
            .totp
            .iter()
            .flat_map(|totp| [totp.issuer.as_str(), totp.account.as_str()]);
        [self.title.as_str(), self.kind.as_str(), self.notes.as_str()]
            .into_iter()
            .chain(self.tags.iter().map(String::as_str))
            .chain(open_fields)
            .chain(open_custom)
            .chain(totp)
            .any(|text| text.to_lowercase().contains(query))
    }
}

/// A custom field as edited: no value keeps the stored one.
#[derive(Clone)]
pub struct CustomDraft {
    /// Its label.
    pub name: String,
    /// `None` keeps the value of the field with this name.
    pub value: Option<String>,
    /// Hidden until revealed.
    pub secret: bool,
}

/// A new item or an edit. An edit never needs the stored secrets sent back.
#[derive(Clone)]
pub struct ItemDraft {
    /// The item to change; `None` adds one.
    pub id: Option<Uuid>,
    /// The item's `modified` when the edit started; a later change refuses the edit.
    pub expected_modified: Option<DateTime<Utc>>,
    /// Item type.
    pub kind: String,
    /// Title.
    pub title: String,
    /// Tags.
    pub tags: Vec<String>,
    /// Notes.
    pub notes: String,
    /// Only the named fields change; an empty value removes one.
    pub fields: BTreeMap<String, String>,
    /// Replaces the list of custom fields.
    pub custom: Vec<CustomDraft>,
    /// `None` keeps the authenticator entry, empty removes it, otherwise a URI or secret.
    pub totp: Option<String>,
    /// `None` keeps the codes, otherwise replaces them (a code kept stays used).
    pub recovery_codes: Option<Vec<String>>,
}

impl ItemDraft {
    /// The item this draft makes of `current`.
    pub(crate) fn apply(
        self,
        current: Option<&Item>,
        now: DateTime<Utc>,
    ) -> Result<Item, VaultError> {
        let title = self.title.trim().to_owned();
        if title.is_empty() || self.kind.trim().is_empty() {
            return Err(VaultError::InvalidItem);
        }
        if let (Some(current), Some(expected)) = (current, self.expected_modified)
            && current.modified != expected
        {
            return Err(VaultError::ItemChanged);
        }
        let mut names = std::collections::BTreeSet::new();
        if !self
            .custom
            .iter()
            .all(|field| names.insert(field.name.as_str()))
        {
            return Err(VaultError::DuplicateField);
        }
        let mut item = match current {
            Some(current) => current.clone(),
            None => Item {
                id: Uuid::new_v4(),
                kind: String::new(),
                title: String::new(),
                tags: Vec::new(),
                notes: String::new(),
                created: now,
                modified: now,
                fields: BTreeMap::new(),
                custom: Vec::new(),
                totp: None,
                recovery_codes: Vec::new(),
                extra: toml::Table::new(),
            },
        };
        item.kind = self.kind;
        item.title = title;
        item.tags = self
            .tags
            .into_iter()
            .map(|tag| tag.trim().to_owned())
            .filter(|tag| !tag.is_empty())
            .collect();
        item.notes = self.notes;
        item.modified = now;
        for (name, value) in self.fields {
            if value.is_empty() {
                item.fields.remove(&name);
            } else {
                item.fields.insert(name, value);
            }
        }
        item.custom = self
            .custom
            .into_iter()
            .filter(|draft| !draft.name.trim().is_empty())
            .map(|draft| {
                let previous = item.custom.iter().find(|field| field.name == draft.name);
                CustomField {
                    value: draft
                        .value
                        .or_else(|| previous.map(|field| field.value.clone()))
                        .unwrap_or_default(),
                    extra: previous
                        .map(|field| field.extra.clone())
                        .unwrap_or_default(),
                    name: draft.name,
                    secret: draft.secret,
                }
            })
            .collect();
        match self.totp.as_deref().map(str::trim) {
            None => {}
            Some("") => item.totp = None,
            Some(input) => item.totp = Some(Totp::parse(input)?),
        }
        if let Some(codes) = self.recovery_codes {
            item.recovery_codes = codes
                .into_iter()
                .map(|code| code.trim().to_owned())
                .filter(|code| !code.is_empty())
                .map(|code| {
                    let previous = item.recovery_codes.iter().find(|old| old.code == code);
                    RecoveryCode {
                        used: previous.is_some_and(|old| old.used),
                        extra: previous.map(|old| old.extra.clone()).unwrap_or_default(),
                        code,
                    }
                })
                .collect();
        }
        Ok(item)
    }
}
