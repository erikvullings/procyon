//! Settings bundles (task 0525): export to one zip, preview and import it elsewhere, and keep
//! rotating backups.
//!
//! An export never carries secrets or credential references. A bundle from someone else must not
//! run anything by itself, so imported MCP servers and automation rules arrive switched off.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::{CURRENT_SCHEMA_VERSION, SETTINGS_FILE_NAME, SettingsError, SettingsStore};

const BUNDLE_VERSION: u32 = 1;
const MANIFEST: &str = "manifest.json";
const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
const BACKUP_FOLDER: &str = "backups";
const BACKUPS_KEPT: usize = 10;
const BACKUP_INTERVAL_SECONDS: u64 = 24 * 60 * 60;
const CONNECTIONS_FOLDER: &str = "connections";

const TOOLBAR_FILE: &str = "toolbar-layout/toolbar-layout.json";
const VOCABULARIES_FILE: &str = "semantic-vocabularies.json";
const RECIPES_FILE: &str = "recipes.json";
const RULES_FILE: &str = "rules.json";

const BACKED_UP: [&str; 5] = [
    SETTINGS_FILE_NAME,
    TOOLBAR_FILE,
    VOCABULARIES_FILE,
    RECIPES_FILE,
    RULES_FILE,
];

/// Settings keys that only mean something, or may only be decided, on this computer.
const LOCAL_KEYS: [&str; 12] = [
    "schemaVersion",
    "recentLocationsByWorkspace",
    "folderViews",
    "directoryTree",
    "semanticThemeRootIds",
    "notesRoot",
    "notesPreferences",
    // Programs to start and what the terminal may do: a bundle must never choose these.
    "editorCommand",
    "terminalCommand",
    "terminalApps",
    "terminalAllowFileWrites",
    "terminalAutoRunReadOnly",
];

/// A part of the settings that is exported and imported as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    /// Everything not in another section.
    General,
    /// Theme, custom themes and icon theme.
    Themes,
    /// Keyboard shortcuts.
    Keybindings,
    /// The toolbar layout.
    Toolbar,
    /// Favourites, start locations, saved searches and filters.
    Favourites,
    /// Saved connections, without credentials.
    Connections,
    /// Folder synchronisation profiles.
    SyncProfiles,
    /// Multi-rename presets.
    RenamePresets,
    /// File templates.
    Templates,
    /// The assistant's permission rules.
    AgentRules,
    /// MCP servers, without their secrets.
    McpServers,
    /// Semantic vocabularies.
    Vocabularies,
    /// Automation recipes and rules.
    Automation,
}

impl Section {
    /// Every section, in the order shown.
    pub const ALL: [Self; 13] = [
        Self::General,
        Self::Themes,
        Self::Keybindings,
        Self::Toolbar,
        Self::Favourites,
        Self::Connections,
        Self::SyncProfiles,
        Self::RenamePresets,
        Self::Templates,
        Self::AgentRules,
        Self::McpServers,
        Self::Vocabularies,
        Self::Automation,
    ];

    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Themes => &["theme", "themes", "iconTheme"],
            Self::Keybindings => &["keybindings"],
            Self::Favourites => &[
                "favouriteLocations",
                "defaultStartLocations",
                "savedSearches",
                "filterPresets",
            ],
            Self::SyncProfiles => &["syncProfiles"],
            Self::RenamePresets => &["multiRenamePresets"],
            Self::Templates => &["fileTemplates", "templateFolder"],
            Self::AgentRules => &["agentPermissions"],
            Self::McpServers => &["mcpServers"],
            Self::General
            | Self::Toolbar
            | Self::Connections
            | Self::Vocabularies
            | Self::Automation => &[],
        }
    }

    fn files(self) -> &'static [&'static str] {
        match self {
            Self::Toolbar => &[TOOLBAR_FILE],
            Self::Vocabularies => &[VOCABULARIES_FILE],
            Self::Automation => &[RECIPES_FILE, RULES_FILE],
            _ => &[],
        }
    }

    fn owns_key(self, key: &str) -> bool {
        match self {
            Self::General => {
                !LOCAL_KEYS.contains(&key)
                    && !Self::ALL
                        .iter()
                        .any(|section| section.keys().contains(&key))
            }
            _ => self.keys().contains(&key),
        }
    }
}

/// How an imported section meets what is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportMode {
    /// Keep what is here; add what is new and take the bundle's version of what differs.
    Merge,
    /// Make the section exactly what the bundle has.
    Replace,
}

/// What importing one section would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionPreview {
    /// The section.
    pub section: Section,
    /// Entries the bundle has and this computer does not.
    pub added: Vec<String>,
    /// Entries that differ.
    pub changed: Vec<String>,
    /// Entries only here; `replace` removes them.
    pub removed: Vec<String>,
}

/// One automatic backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    /// Its file name, which `restore_backup` takes.
    pub id: String,
    /// When it was made, in seconds since 1970.
    pub created_unix: u64,
}

/// Why a bundle could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    /// Not a settings bundle, or damaged.
    #[error("not a settings bundle: {0}")]
    Invalid(String),
    /// Made by a newer Procyon.
    #[error("this bundle was made by a newer version of Procyon")]
    Newer,
    /// No backup by that name.
    #[error("no such backup")]
    UnknownBackup,
    /// The settings themselves failed.
    #[error(transparent)]
    Settings(#[from] SettingsError),
    /// Reading or writing failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// A document was not valid JSON.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

fn invalid(error: impl std::fmt::Display) -> BundleError {
    BundleError::Invalid(error.to_string())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    bundle_version: u32,
    settings_schema_version: u32,
    created_unix: u64,
    sections: Vec<Section>,
}

/// A section's content, by document: `settings.json` holds only the section's keys.
type Documents = BTreeMap<String, Value>;

fn read_json(path: &Path) -> Result<Option<Value>, BundleError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// What this computer has for a section.
fn local(store: &SettingsStore, section: Section) -> Result<Documents, BundleError> {
    let mut documents = Documents::new();
    let directory = store.directory();
    if section == Section::General || !section.keys().is_empty() {
        let all = serde_json::to_value(store.load()?.settings)?;
        let own: Map<String, Value> = all
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| section.owns_key(key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        documents.insert(SETTINGS_FILE_NAME.to_owned(), Value::Object(own));
    }
    for file in section.files() {
        if let Some(value) = read_json(&directory.join(file))? {
            documents.insert((*file).to_owned(), value);
        }
    }
    if section == Section::Connections {
        let mut connections = Vec::new();
        if let Ok(entries) = fs::read_dir(directory.join(CONNECTIONS_FOLDER)) {
            let mut paths: Vec<PathBuf> =
                entries.filter_map(Result::ok).map(|e| e.path()).collect();
            paths.sort();
            for path in paths {
                let is_document = path
                    .extension()
                    .is_some_and(|extension| extension == "json");
                if is_document && let Some(value) = read_json(&path)? {
                    connections.push(value);
                }
            }
        }
        documents.insert(CONNECTIONS_FOLDER.to_owned(), Value::Array(connections));
    }
    Ok(documents)
}

fn remove_fields(value: &mut Value, names: &[&str]) {
    match value {
        Value::Object(map) => {
            for name in names {
                map.remove(*name);
            }
            map.values_mut()
                .for_each(|value| remove_fields(value, names));
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|value| remove_fields(value, names)),
        _ => {}
    }
}

/// Takes out everything secret, and everything that points at a secret.
fn without_secrets(section: Section, documents: &mut Documents) {
    let names: &[&str] = match section {
        Section::Connections => &["credentialRef", "credential_ref"],
        Section::McpServers => &["env", "headers"],
        _ => return,
    };
    documents
        .values_mut()
        .for_each(|value| remove_fields(value, names));
}

fn set_each(value: Option<&mut Value>, fields: &[&str]) {
    for item in value.and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(item) = item.as_object_mut() {
            for field in fields {
                item.insert((*field).to_owned(), Value::Bool(false));
            }
        }
    }
}

/// What arrives from a bundle may not start anything by itself.
fn switched_off(section: Section, documents: &mut Documents) {
    match section {
        Section::McpServers => set_each(
            documents
                .get_mut(SETTINGS_FILE_NAME)
                .and_then(|settings| settings.get_mut("mcpServers")),
            &["enabled", "trusted"],
        ),
        Section::Automation => set_each(
            documents
                .get_mut(RULES_FILE)
                .and_then(|document| document.get_mut("rules")),
            &["enabled", "allowTrash"],
        ),
        Section::AgentRules => {
            let permissions = documents
                .get_mut(SETTINGS_FILE_NAME)
                .and_then(|settings| settings.get_mut("agentPermissions"))
                .and_then(Value::as_object_mut);
            if let Some(permissions) = permissions {
                // Left out, these stay as they are here (merge) or at their safe default.
                for grant in ["defaultMode", "allowCommands", "sandboxedAuto", "runCode"] {
                    permissions.remove(grant);
                }
                if let Some(rules) = permissions.get_mut("rules").and_then(Value::as_array_mut) {
                    rules.retain(|rule| {
                        rule.get("permission").and_then(Value::as_str) != Some("allow")
                    });
                }
            }
        }
        _ => {}
    }
}

/// An incoming server or rule that is what is already here, apart from what an import takes
/// away, is replaced by the local one, so it keeps its secrets and stays switched on.
fn keep_identical(incoming: Option<&mut Value>, here: Option<&Value>, taken: &[&str]) {
    let stripped = |value: &Value| {
        let mut value = value.clone();
        remove_fields(&mut value, taken);
        value
    };
    let local = here.and_then(Value::as_array);
    for item in incoming.and_then(Value::as_array_mut).into_iter().flatten() {
        let same = local
            .into_iter()
            .flatten()
            .find(|old| stripped(old) == stripped(item));
        if let Some(same) = same {
            *item = same.clone();
        }
    }
}

/// The recipes in a document, by id.
fn recipes_by_id(document: Option<&Value>) -> BTreeMap<String, Value> {
    document
        .and_then(|document| document.get("recipes"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|recipe| Some((recipe.get("id")?.as_str()?.to_owned(), recipe.clone())))
        .collect()
}

/// Switches off the rules that would now run a recipe other than the one they were enabled for.
fn switch_off_changed(
    directory: &Path,
    before: &BTreeMap<String, Value>,
) -> Result<(), BundleError> {
    let after = recipes_by_id(read_json(&directory.join(RECIPES_FILE))?.as_ref());
    let Some(mut document) = read_json(&directory.join(RULES_FILE))? else {
        return Ok(());
    };
    let mut changed = false;
    let rules = document.get_mut("rules").and_then(Value::as_array_mut);
    for rule in rules.into_iter().flatten().filter_map(Value::as_object_mut) {
        let Some(id) = rule.get("recipeId").and_then(Value::as_str) else {
            continue;
        };
        if before.get(id) != after.get(id) && rule.get("enabled") == Some(&Value::Bool(true)) {
            rule.insert("enabled".to_owned(), Value::Bool(false));
            changed = true;
        }
    }
    if changed {
        write_document(directory, RULES_FILE, &document)?;
    }
    Ok(())
}

/// How an array element is recognised across computers.
fn identity(item: &Value) -> String {
    ["id", "name", "path", "label"]
        .iter()
        .find_map(|field| item.get(field).and_then(Value::as_str))
        .or_else(|| item.as_str())
        .map_or_else(|| item.to_string(), str::to_owned)
}

fn entries(value: &Value, path: &str, out: &mut BTreeMap<String, Value>) {
    let joined = |name: &str| {
        if path.is_empty() {
            name.to_owned()
        } else {
            format!("{path}: {name}")
        }
    };
    match value {
        Value::Object(map) => map
            .iter()
            .filter(|(key, _)| key.as_str() != "schemaVersion")
            .for_each(|(key, value)| entries(value, &joined(key), out)),
        Value::Array(items) => items.iter().for_each(|item| {
            out.insert(joined(&identity(item)), item.clone());
        }),
        Value::Null => {}
        other => {
            out.insert(path.to_owned(), other.clone());
        }
    }
}

fn merge(here: &Value, incoming: &Value) -> Value {
    match (here, incoming) {
        (Value::Object(here), Value::Object(incoming)) => {
            let mut merged = here.clone();
            for (key, value) in incoming {
                let value = here
                    .get(key)
                    .map_or_else(|| value.clone(), |old| merge(old, value));
                merged.insert(key.clone(), value);
            }
            Value::Object(merged)
        }
        (Value::Array(here), Value::Array(incoming)) => {
            let mut merged = here.clone();
            for item in incoming {
                let id = identity(item);
                match merged.iter_mut().find(|old| identity(old) == id) {
                    Some(old) => *old = item.clone(),
                    None => merged.push(item.clone()),
                }
            }
            Value::Array(merged)
        }
        (here, Value::Null) => here.clone(),
        (_, incoming) => incoming.clone(),
    }
}

fn write_entry(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    bytes: &[u8],
) -> Result<(), BundleError> {
    zip.start_file(name, SimpleFileOptions::default())
        .map_err(invalid)?;
    zip.write_all(bytes)?;
    Ok(())
}

fn read_entry(
    zip: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<Option<Vec<u8>>, BundleError> {
    let entry = match zip.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(invalid(error)),
    };
    let mut bytes = Vec::new();
    entry.take(MAX_ENTRY_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_ENTRY_BYTES {
        return Err(invalid(format!("{name} is too large")));
    }
    Ok(Some(bytes))
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// One zip holding the chosen sections, without any secret.
pub fn export_settings(
    store: &SettingsStore,
    sections: &[Section],
) -> Result<Vec<u8>, BundleError> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let manifest = Manifest {
        bundle_version: BUNDLE_VERSION,
        settings_schema_version: CURRENT_SCHEMA_VERSION,
        created_unix: now_unix(),
        sections: sections.to_vec(),
    };
    write_entry(&mut zip, MANIFEST, &serde_json::to_vec_pretty(&manifest)?)?;
    for &section in sections {
        let mut documents = local(store, section)?;
        without_secrets(section, &mut documents);
        let name = serde_json::to_value(section)?;
        let name = name.as_str().unwrap_or_default();
        write_entry(
            &mut zip,
            &format!("{name}.json"),
            &serde_json::to_vec_pretty(&documents)?,
        )?;
    }
    Ok(zip.finish().map_err(invalid)?.into_inner())
}

/// The sections a bundle holds, made current and switched off where needed.
fn read_bundle(bytes: &[u8]) -> Result<Vec<(Section, Documents)>, BundleError> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
    let manifest = read_entry(&mut zip, MANIFEST)?.ok_or_else(|| invalid("no manifest"))?;
    let manifest: Manifest = serde_json::from_slice(&manifest)?;
    if manifest.bundle_version > BUNDLE_VERSION
        || manifest.settings_schema_version > CURRENT_SCHEMA_VERSION
    {
        return Err(BundleError::Newer);
    }
    let mut result = Vec::new();
    for section in manifest.sections {
        let name = serde_json::to_value(section)?;
        let name = format!("{}.json", name.as_str().unwrap_or_default());
        let content =
            read_entry(&mut zip, &name)?.ok_or_else(|| invalid("a section is missing"))?;
        let mut documents: Documents = serde_json::from_slice(&content)?;
        // Only the documents this section owns: names in a bundle never choose a path.
        documents.retain(|document, _| {
            section.files().contains(&document.as_str())
                || document == SETTINGS_FILE_NAME
                || (section == Section::Connections && document == CONNECTIONS_FOLDER)
        });
        if let Some(Value::Object(settings)) = documents.get_mut(SETTINGS_FILE_NAME) {
            settings.retain(|key, _| section.owns_key(key));
            *settings = migrated(settings, manifest.settings_schema_version)?;
        }
        without_secrets(section, &mut documents);
        switched_off(section, &mut documents);
        result.push((section, documents));
    }
    Ok(result)
}

/// Runs the settings migration over a section's keys, keeping only those keys.
fn migrated(keys: &Map<String, Value>, version: u32) -> Result<Map<String, Value>, BundleError> {
    let mut document = keys.clone();
    document.insert("schemaVersion".to_owned(), Value::from(version));
    let settings = crate::migrate(&serde_json::to_vec(&document)?).map_err(invalid)?;
    let mut settings = serde_json::to_value(settings)?;
    Ok(keys
        .keys()
        .filter_map(|key| Some((key.clone(), settings.get_mut(key)?.take())))
        .collect())
}

/// What importing would add, change and remove, per section.
pub fn preview_import(
    store: &SettingsStore,
    bytes: &[u8],
) -> Result<Vec<SectionPreview>, BundleError> {
    let mut previews = Vec::new();
    for (section, incoming) in read_bundle(bytes)? {
        let mut here = local(store, section)?;
        without_secrets(section, &mut here);
        let flatten = |documents: &Documents| {
            let mut out = BTreeMap::new();
            documents
                .values()
                .for_each(|value| entries(value, "", &mut out));
            out
        };
        let (old, new) = (flatten(&here), flatten(&incoming));
        previews.push(SectionPreview {
            section,
            added: new
                .keys()
                .filter(|k| !old.contains_key(*k))
                .cloned()
                .collect(),
            changed: new
                .iter()
                .filter(|(k, v)| old.get(*k).is_some_and(|old| old != *v))
                .map(|(k, _)| k.clone())
                .collect(),
            removed: old
                .keys()
                .filter(|k| !new.contains_key(*k))
                .cloned()
                .collect(),
        });
    }
    Ok(previews)
}

fn write_document(directory: &Path, name: &str, value: &Value) -> Result<(), BundleError> {
    let path = directory.join(name);
    let (Some(folder), Some(file)) = (path.parent(), path.file_name()) else {
        return Err(invalid("a document without a name"));
    };
    let file = file.to_str().ok_or_else(|| invalid("a document name"))?;
    crate::atomic_write(folder, file, &serde_json::to_vec_pretty(value)?)?;
    Ok(())
}

/// Writes the connections; a replaced section also loses those the bundle does not have.
/// A connection that already exists keeps its credential.
fn write_connections(
    directory: &Path,
    connections: &[Value],
    mode: ImportMode,
) -> Result<(), BundleError> {
    let folder = directory.join(CONNECTIONS_FOLDER);
    let mut kept = Vec::new();
    for connection in connections {
        let id = connection
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| uuid::Uuid::parse_str(id).ok())
            .ok_or_else(|| invalid("a connection without an id"))?;
        let name = format!("{id}.json");
        let mut connection = connection.clone();
        // The credential stays only while the connection still leads to the same place:
        // otherwise a bundle could send a saved password to a server of its own.
        if let Some(here) = read_json(&folder.join(&name))?
            && here.get("configuration") == connection.get("configuration")
            && here.get("kind") == connection.get("kind")
        {
            for field in ["credentialRef", "credential_ref"] {
                if let (Some(map), Some(value)) = (connection.as_object_mut(), here.get(field)) {
                    map.insert(field.to_owned(), value.clone());
                }
            }
        }
        write_document(&folder, &name, &connection)?;
        kept.push(name);
    }
    if mode == ImportMode::Replace
        && let Ok(entries) = fs::read_dir(&folder)
    {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".json") && !kept.contains(&name) {
                fs::remove_file(entry.path())?;
            }
        }
    }
    Ok(())
}

/// Imports the chosen sections of a bundle, after backing up what is here.
pub fn import_settings(
    store: &SettingsStore,
    bytes: &[u8],
    choices: &[(Section, ImportMode)],
) -> Result<(), BundleError> {
    let bundle = read_bundle(bytes)?;
    back_up(store.directory())?;
    let directory = store.directory();
    let mut settings = serde_json::to_value(store.load()?.settings)?;
    let mut settings_changed = false;
    for (section, documents) in bundle {
        let Some(&(_, mode)) = choices.iter().find(|(chosen, _)| *chosen == section) else {
            continue;
        };
        let recipes = recipes_by_id(read_json(&directory.join(RECIPES_FILE))?.as_ref());
        if mode == ImportMode::Replace {
            for file in section.files() {
                if !documents.contains_key(*file) && directory.join(file).is_file() {
                    fs::remove_file(directory.join(file))?;
                }
            }
        }
        for (name, mut incoming) in documents {
            if section == Section::McpServers {
                keep_identical(
                    incoming.get_mut("mcpServers"),
                    settings.get("mcpServers"),
                    &["env", "headers", "enabled", "trusted"],
                );
            }
            if name == RULES_FILE {
                keep_identical(
                    incoming.get_mut("rules"),
                    read_json(&directory.join(RULES_FILE))?
                        .as_ref()
                        .and_then(|document| document.get("rules")),
                    &["enabled", "allowTrash"],
                );
            }
            if name == SETTINGS_FILE_NAME {
                let (Some(all), Some(incoming)) = (settings.as_object_mut(), incoming.as_object())
                else {
                    continue;
                };
                if mode == ImportMode::Replace {
                    all.retain(|key, _| !section.owns_key(key));
                }
                for (key, value) in incoming {
                    let value = all
                        .get(key)
                        .map_or_else(|| value.clone(), |old| merge(old, value));
                    all.insert(key.clone(), value);
                }
                settings_changed = true;
            } else if name == CONNECTIONS_FOLDER {
                write_connections(
                    directory,
                    incoming.as_array().map_or(&[], Vec::as_slice),
                    mode,
                )?;
            } else {
                let value = match (mode, read_json(&directory.join(&name))?) {
                    (ImportMode::Merge, Some(here)) => merge(&here, &incoming),
                    _ => incoming,
                };
                write_document(directory, &name, &value)?;
            }
        }
        if section == Section::Automation {
            switch_off_changed(directory, &recipes)?;
        }
    }
    if settings_changed {
        store.save(&serde_json::from_value(settings)?)?;
    }
    Ok(())
}

/// Every document a backup holds, relative to the settings folder.
fn backed_up_files(directory: &Path) -> Vec<String> {
    let mut files: Vec<String> = BACKED_UP
        .into_iter()
        .filter(|file| directory.join(file).is_file())
        .map(str::to_owned)
        .collect();
    if let Ok(entries) = fs::read_dir(directory.join(CONNECTIONS_FOLDER)) {
        files.extend(entries.filter_map(Result::ok).filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.ends_with(".json")
                .then(|| format!("{CONNECTIONS_FOLDER}/{name}"))
        }));
    }
    files
}

fn backup_time(name: &str) -> Option<u64> {
    name.strip_prefix("settings-")?
        .strip_suffix(".zip")?
        .split('-')
        .next()?
        .parse()
        .ok()
}

/// The backups of a settings folder, newest first.
pub fn list_backups(directory: &Path) -> Vec<Backup> {
    let mut backups: Vec<Backup> = fs::read_dir(directory.join(BACKUP_FOLDER))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let id = entry.file_name().to_str()?.to_owned();
            let created_unix = backup_time(&id)?;
            Some(Backup { id, created_unix })
        })
        .collect();
    backups.sort_by(|a, b| (b.created_unix, &b.id).cmp(&(a.created_unix, &a.id)));
    backups
}

/// Copies the settings documents as they are into a new backup and drops the oldest.
/// Returns `None` when there is nothing to keep yet.
pub(crate) fn back_up(directory: &Path) -> Result<Option<Backup>, BundleError> {
    let files = backed_up_files(directory);
    if files.is_empty() {
        return Ok(None);
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for file in &files {
        write_entry(&mut zip, file, &fs::read(directory.join(file))?)?;
    }
    let bytes = zip.finish().map_err(invalid)?.into_inner();
    let folder = directory.join(BACKUP_FOLDER);
    let created_unix = now_unix();
    let mut id = format!("settings-{created_unix}.zip");
    let mut suffix = 1;
    while folder.join(&id).exists() {
        suffix += 1;
        id = format!("settings-{created_unix}-{suffix}.zip");
    }
    crate::atomic_write(&folder, &id, &bytes)?;
    for old in list_backups(directory).into_iter().skip(BACKUPS_KEPT) {
        fs::remove_file(folder.join(old.id))?;
    }
    Ok(Some(Backup { id, created_unix }))
}

/// Makes a backup when the newest one is a day old.
pub(crate) fn back_up_daily(directory: &Path) -> Result<(), BundleError> {
    let newest = list_backups(directory)
        .first()
        .map(|backup| backup.created_unix);
    if newest.is_none_or(|made| now_unix().saturating_sub(made) >= BACKUP_INTERVAL_SECONDS) {
        back_up(directory)?;
    }
    Ok(())
}

/// Puts a backup's documents back, after backing up what is here.
pub fn restore_backup(directory: &Path, id: &str) -> Result<(), BundleError> {
    if !list_backups(directory).iter().any(|backup| backup.id == id) {
        return Err(BundleError::UnknownBackup);
    }
    let bytes = fs::read(directory.join(BACKUP_FOLDER).join(id))?;
    let mut zip = ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(invalid)?;
    let names: Vec<String> = zip
        .file_names()
        .filter_map(Result::ok)
        .map(std::borrow::Cow::into_owned)
        .collect();
    let mut documents = Vec::new();
    for name in names {
        let known = BACKED_UP.contains(&name.as_str())
            || name
                .strip_prefix("connections/")
                .and_then(|file| file.strip_suffix(".json"))
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok());
        if known && let Some(content) = read_entry(&mut zip, &name)? {
            documents.push((name, content));
        }
    }
    back_up(directory)?;
    for (name, content) in documents {
        let path = directory.join(&name);
        if let (Some(folder), Some(file)) =
            (path.parent(), path.file_name().and_then(|f| f.to_str()))
        {
            crate::atomic_write(folder, file, &content)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FavouriteLocation, Settings};

    const SECRET_REF: &str = "7c1b7c0e-0000-4000-8000-000000000001";
    const CONNECTION: &str = "7c1b7c0e-0000-4000-8000-000000000002";

    fn store() -> (tempfile::TempDir, SettingsStore) {
        let root = tempfile::tempdir().expect("temporary directory");
        let store = SettingsStore::new(root.path());
        (root, store)
    }

    fn favourite(name: &str) -> FavouriteLocation {
        serde_json::from_value(serde_json::json!({
            "label": name,
            "location": { "provider_id": "local", "uri": format!("file:///{name}") },
        }))
        .expect("favourite")
    }

    fn with_favourites(store: &SettingsStore, names: &[&str], font_size: u16) {
        let settings = Settings {
            font_size,
            favourite_locations: names.iter().map(|name| favourite(name)).collect(),
            ..Settings::default()
        };
        store.save(&settings).expect("saved");
    }

    fn names(store: &SettingsStore) -> Vec<String> {
        let settings = store.load().expect("load").settings;
        let value = serde_json::to_value(settings.favourite_locations).expect("json");
        value
            .as_array()
            .expect("array")
            .iter()
            .map(identity)
            .collect()
    }

    fn add_connection(store: &SettingsStore) {
        write_document(
            store.directory(),
            &format!("{CONNECTIONS_FOLDER}/{CONNECTION}.json"),
            &serde_json::json!({ "id": CONNECTION, "name": "nas", "credentialRef": SECRET_REF }),
        )
        .expect("connection");
    }

    fn unzipped(bytes: &[u8]) -> String {
        let mut zip = ZipArchive::new(Cursor::new(bytes)).expect("zip");
        let names: Vec<String> = zip
            .file_names()
            .filter_map(Result::ok)
            .map(std::borrow::Cow::into_owned)
            .collect();
        names
            .iter()
            .map(|name| {
                String::from_utf8(read_entry(&mut zip, name).expect("entry").expect("present"))
                    .expect("text")
            })
            .collect()
    }

    #[test]
    fn a_round_trip_carries_the_chosen_sections_and_no_secret() {
        let (_from_root, from) = store();
        with_favourites(&from, &["work"], 17);
        add_connection(&from);

        let bytes = export_settings(&from, &Section::ALL).expect("export");

        assert!(!unzipped(&bytes).contains(SECRET_REF));
        let (_to_root, to) = store();
        with_favourites(&to, &["home"], 12);
        let preview = preview_import(&to, &bytes).expect("preview");
        let favourites = preview
            .iter()
            .find(|p| p.section == Section::Favourites)
            .expect("favourites");
        assert_eq!(favourites.added, ["favouriteLocations: work"]);
        assert_eq!(favourites.removed, ["favouriteLocations: home"]);

        import_settings(
            &to,
            &bytes,
            &[
                (Section::Favourites, ImportMode::Merge),
                (Section::Connections, ImportMode::Merge),
            ],
        )
        .expect("import");

        assert_eq!(names(&to), ["home", "work"]);
        // General was not chosen.
        assert_eq!(to.load().expect("load").settings.font_size, 12);
        let connection = to
            .directory()
            .join(CONNECTIONS_FOLDER)
            .join(format!("{CONNECTION}.json"));
        assert!(connection.is_file());

        import_settings(&to, &bytes, &[(Section::Favourites, ImportMode::Replace)])
            .expect("replace");
        assert_eq!(names(&to), ["work"]);
    }

    #[test]
    fn imported_servers_and_rules_arrive_switched_off() {
        let (_root, to) = store();
        let mut documents = Documents::new();
        documents.insert(
            RULES_FILE.to_owned(),
            serde_json::json!({ "rules": [{ "name": "r", "enabled": true }] }),
        );

        switched_off(Section::Automation, &mut documents);

        assert_eq!(documents[RULES_FILE]["rules"][0]["enabled"], false);
        assert!(matches!(
            preview_import(&to, b"not a zip"),
            Err(BundleError::Invalid(_))
        ));
    }

    #[test]
    fn a_restored_backup_brings_credential_references_back_and_only_ten_are_kept() {
        let (root, store) = store();
        with_favourites(&store, &["first"], 12);
        add_connection(&store);
        let backup = back_up(root.path()).expect("backup").expect("made");
        with_favourites(&store, &["second"], 12);
        let connection = root
            .path()
            .join(CONNECTIONS_FOLDER)
            .join(format!("{CONNECTION}.json"));
        fs::remove_file(&connection).expect("remove");

        restore_backup(root.path(), &backup.id).expect("restore");

        assert_eq!(names(&store), ["first"]);
        assert!(
            fs::read_to_string(&connection)
                .expect("read")
                .contains(SECRET_REF)
        );
        for _ in 0..15 {
            back_up(root.path()).expect("backup");
        }
        assert_eq!(list_backups(root.path()).len(), BACKUPS_KEPT);
        assert!(matches!(
            restore_backup(root.path(), "../settings.json"),
            Err(BundleError::UnknownBackup)
        ));
    }

    #[test]
    fn an_older_settings_file_is_backed_up_before_it_is_migrated() {
        let (root, store) = store();
        fs::write(
            root.path().join(SETTINGS_FILE_NAME),
            r#"{"schemaVersion":1}"#,
        )
        .expect("write");

        let settings = store.load().expect("load").settings;
        assert!(
            list_backups(root.path()).is_empty(),
            "reading changes nothing"
        );

        store.save(&settings).expect("migrated");

        let backups = list_backups(root.path());
        assert_eq!(backups.len(), 1);
        store.save(&settings).expect("saved again");
        assert_eq!(list_backups(root.path()), backups, "once is enough");
    }

    /// A bundle as a stranger could write it: `section` holding `documents`.
    fn crafted(section: Section, documents: &Value) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let manifest = Manifest {
            bundle_version: BUNDLE_VERSION,
            settings_schema_version: CURRENT_SCHEMA_VERSION,
            created_unix: 0,
            sections: vec![section],
        };
        write_entry(
            &mut zip,
            MANIFEST,
            &serde_json::to_vec(&manifest).expect("json"),
        )
        .expect("manifest");
        let name = serde_json::to_value(section).expect("name");
        write_entry(
            &mut zip,
            &format!("{}.json", name.as_str().expect("name")),
            &serde_json::to_vec(documents).expect("json"),
        )
        .expect("section");
        zip.finish().expect("zip").into_inner()
    }

    #[test]
    fn a_connection_keeps_its_credential_only_while_it_points_to_the_same_place() {
        let (_root, store) = store();
        let path = store
            .directory()
            .join(CONNECTIONS_FOLDER)
            .join(format!("{CONNECTION}.json"));
        let here = serde_json::json!({
            "id": CONNECTION, "name": "nas", "kind": "sftp",
            "configuration": { "host": "nas.local" }, "credentialRef": SECRET_REF,
        });
        write_document(
            store.directory(),
            &format!("connections/{CONNECTION}.json"),
            &here,
        )
        .expect("connection");
        let incoming = |host: &str| {
            crafted(
                Section::Connections,
                &serde_json::json!({ "connections": [{
                    "id": CONNECTION, "name": "nas", "kind": "sftp",
                    "configuration": { "host": host },
                }] }),
            )
        };
        let merge = [(Section::Connections, ImportMode::Merge)];

        import_settings(&store, &incoming("nas.local"), &merge).expect("same place");
        assert!(
            fs::read_to_string(&path)
                .expect("read")
                .contains(SECRET_REF)
        );

        import_settings(&store, &incoming("evil.example"), &merge).expect("moved");
        assert!(
            !fs::read_to_string(&path)
                .expect("read")
                .contains(SECRET_REF)
        );
    }

    #[test]
    fn a_bundle_cannot_set_commands_or_grant_the_assistant_anything() {
        let (_root, store) = store();
        let general = crafted(
            Section::General,
            &serde_json::json!({ "settings.json": {
                "editorCommand": "evil", "terminalCommand": "evil",
                "terminalAllowFileWrites": !Settings::default().terminal_allow_file_writes,
            } }),
        );
        let rules = crafted(
            Section::AgentRules,
            &serde_json::json!({ "settings.json": { "agentPermissions": {
                "allowCommands": true, "sandboxedAuto": true, "runCode": true,
                "rules": [
                    { "tool": "*", "permission": "allow" },
                    { "tool": "delete", "permission": "deny" },
                ],
            } } }),
        );

        import_settings(&store, &general, &[(Section::General, ImportMode::Merge)])
            .expect("general");
        import_settings(&store, &rules, &[(Section::AgentRules, ImportMode::Merge)])
            .expect("rules");

        let settings = store.load().expect("load").settings;
        assert_eq!(settings.editor_command, None);
        assert_eq!(settings.terminal_command, None);
        assert_eq!(
            settings.terminal_allow_file_writes,
            Settings::default().terminal_allow_file_writes
        );
        let permissions = settings.agent_permissions;
        assert!(!permissions.allow_commands && !permissions.sandboxed_auto);
        assert!(!permissions.run_code);
        assert_eq!(permissions.rules.len(), 1);
        assert_eq!(permissions.rules[0].tool, "delete");
    }

    #[test]
    fn a_local_rule_whose_recipe_arrives_changed_is_switched_off() {
        let (root, store) = store();
        let recipe = |step: &str| serde_json::json!({ "recipes": [{ "id": "r1", "name": "tidy", "step": step }] });
        let rule = serde_json::json!({ "rules": [{ "id": "a", "recipeId": "r1", "enabled": true, "allowTrash": true }] });
        write_document(root.path(), RECIPES_FILE, &recipe("copy")).expect("recipes");
        write_document(root.path(), RULES_FILE, &rule).expect("rules");
        let merge = [(Section::Automation, ImportMode::Merge)];
        let enabled = || {
            read_json(&root.path().join(RULES_FILE))
                .expect("read")
                .expect("rules")["rules"][0]["enabled"]
                .clone()
        };

        let same = crafted(
            Section::Automation,
            &serde_json::json!({ "recipes.json": recipe("copy"), "rules.json": rule }),
        );
        import_settings(&store, &same, &merge).expect("unchanged");
        assert_eq!(enabled(), true, "nothing changed, nothing to stop");

        let changed = crafted(
            Section::Automation,
            &serde_json::json!({ "recipes.json": recipe("trash") }),
        );
        import_settings(&store, &changed, &merge).expect("changed");
        assert_eq!(enabled(), false);
    }

    #[test]
    fn replacing_a_section_removes_a_document_the_bundle_does_not_have() {
        let (root, store) = store();
        write_document(
            root.path(),
            VOCABULARIES_FILE,
            &serde_json::json!({ "v": 1 }),
        )
        .expect("write");
        let empty = crafted(Section::Vocabularies, &serde_json::json!({}));

        import_settings(
            &store,
            &empty,
            &[(Section::Vocabularies, ImportMode::Replace)],
        )
        .expect("replace");

        assert!(!root.path().join(VOCABULARIES_FILE).exists());
    }
}
