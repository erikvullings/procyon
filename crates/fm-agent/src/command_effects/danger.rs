//! Whether a command is too dangerous to run without asking, even in auto-approve mode (task 0356):
//! deleting, moving or recursively changing the filesystem root, the home folder or one of its
//! ancestors, the working folder itself, or anything in a system folder; writing to a disk device;
//! formatting or partitioning; running as another user; turning the machine off; a fork bomb; or
//! running a downloaded script. A target the check cannot work out (a variable, a command
//! substitution, `~user`) counts as dangerous when it would be deleted.

use regex::Regex;
use std::sync::LazyLock;

use super::shell::{
    DOWNLOADERS, HARMLESS_DEVICES, INTERPRETERS, PRIVILEGE, REMOVERS, SHELLS_WITH_C, Simple, Word,
    is_absolute, normalize, operands_of, parse, program_name, unwrap,
};
use super::{CommandSite, DangerKind};

const MAX_LENGTH: usize = 4000;

/// Folders whose contents belong to the system; changing anything in them asks.
const SYSTEM_FOLDERS: &[&str] = &[
    "/System",
    "/usr",
    "/bin",
    "/sbin",
    "/etc",
    "/var",
    "/private",
    "/Library",
    "/Applications",
    "/opt",
    "/dev",
    "/boot",
    "/lib",
    "/lib32",
    "/lib64",
    "/proc",
    "/sys",
    "/nix",
    "/snap",
    "/srv",
    "/cores",
];
/// Inside a system folder, but meant for scratch files: entries may be changed freely.
const SCRATCH_FOLDERS: &[&str] = &[
    "/tmp",
    "/var/tmp",
    "/var/folders",
    "/private/tmp",
    "/private/var/tmp",
    "/private/var/folders",
];
/// Folders whose direct entries are mount points or homes: the entries themselves ask.
const MOUNT_PARENTS: &[&str] = &["/Volumes", "/mnt", "/media", "/Users", "/home"];
/// Windows system folders, lower case.
const WINDOWS_SYSTEM: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
];
/// Programs that change ownership or permissions; dangerous when recursive or in a system folder.
const PERMISSIONS: &[&str] = &[
    "chmod", "chown", "chgrp", "chflags", "setfacl", "icacls", "takeown",
];
/// Programs that format, partition or wipe disks.
const DISK_TOOLS: &[&str] = &[
    "mkfs",
    "fdisk",
    "sfdisk",
    "cfdisk",
    "gdisk",
    "sgdisk",
    "parted",
    "wipefs",
    "format",
    "diskpart",
    "newfs",
    "newfs_apfs",
    "newfs_hfs",
    "clear-disk",
    "format-volume",
];
/// `diskutil` verbs that destroy data, besides `erase*`.
const DISKUTIL_DESTRUCTIVE: &[&str] = &[
    "partitiondisk",
    "zerodisk",
    "randomdisk",
    "secureerase",
    "reformat",
    "deletevolume",
    "deletecontainer",
    "splitpartition",
    "mergepartitions",
    "resizevolume",
];
const POWER: &[&str] = &[
    "shutdown",
    "reboot",
    "halt",
    "poweroff",
    "stop-computer",
    "restart-computer",
];

/// `(\w+|:)\s*\(\s*\)\s*\{([^}]*)\}\s*;?\s*`: a function definition. The fork bomb is the one
/// whose body calls itself piped into itself in the background and that is then called; a
/// backreference cannot be written, so the name is compared afterwards.
static FUNCTION_DEFINITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\w+|:)\s*\(\s*\)\s*\{([^}]*)\}\s*;?\s*").expect("a fixed pattern")
});

fn is_fork_bomb(line: &str) -> bool {
    let mut at = 0;
    // A later start may name the function differently, as a backreference would retry.
    while let Some(captures) = FUNCTION_DEFINITION.captures_at(line, at) {
        let (Some(whole), Some(name), Some(body)) =
            (captures.get(0), captures.get(1), captures.get(2))
        else {
            return false;
        };
        let escaped = regex::escape(name.as_str());
        let calls_itself = Regex::new(&format!(r"{escaped}\s*\|\s*{escaped}\s*&"))
            .is_ok_and(|pattern| pattern.is_match(body.as_str()));
        if calls_itself && line[whole.end()..].starts_with(name.as_str()) {
            return true;
        }
        at = whole.start()
            + line[whole.start()..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
    }
    false
}

fn is_inside(path: &str, folder: &str) -> bool {
    path == folder
        || path.starts_with(&if folder == "/" {
            "/".to_owned()
        } else {
            format!("{folder}/")
        })
}

fn dirname(path: &str) -> &str {
    match path.rfind('/') {
        Some(cut) if cut > 0 => &path[..cut],
        _ => "/",
    }
}

/// `^[A-Za-z]:\/$`: the root of a Windows drive.
fn is_drive_root(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

fn normalized(path: Option<&String>) -> Option<String> {
    path.map(|path| normalize(path))
}

/// Why changing `path` (already normalised) is dangerous, if it is.
fn protected_path(path: &str, site: &CommandSite, recursive: bool) -> Option<DangerKind> {
    if path == "/" || is_drive_root(path) {
        return Some(DangerKind::Home);
    }
    let home = normalized(site.home.as_ref());
    if home.as_deref().is_some_and(|home| is_inside(home, path)) {
        return Some(DangerKind::Home);
    }
    let cwd = normalized(site.cwd.as_ref());
    if cwd.as_deref() == Some(path) {
        return Some(DangerKind::WorkingFolder);
    }
    // Inside the known home folder (not the folder itself) is the person's own work.
    if home.as_deref().is_some_and(|home| is_inside(path, home)) {
        return None;
    }
    if MOUNT_PARENTS
        .iter()
        .any(|parent| path == *parent || dirname(path) == *parent)
    {
        return Some(DangerKind::Home);
    }
    if path == "/root" {
        return Some(DangerKind::Home);
    }
    if SCRATCH_FOLDERS
        .iter()
        .any(|scratch| path != *scratch && is_inside(path, scratch))
    {
        return None;
    }
    if SYSTEM_FOLDERS.iter().any(|folder| is_inside(path, folder)) {
        return Some(DangerKind::System);
    }
    let bytes = path.as_bytes();
    if bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/' {
        let mut parts = path[3..].split('/');
        let top = parts.next().unwrap_or_default().to_lowercase();
        let third = parts.nth(1);
        if WINDOWS_SYSTEM.contains(&top.as_str()) {
            return Some(DangerKind::System);
        }
        if top == "users" && third.is_none() {
            return Some(DangerKind::Home);
        }
    }
    // A recursive change at the top of a disk is as bad as one at the root.
    if recursive && path.split('/').count() == 2 {
        return Some(DangerKind::System);
    }
    None
}

/// Why changing `word` is dangerous. A glob, like the start of a `find -delete`, stands for the
/// entries of its folder: `rm -rf ~/*` empties the home folder as surely as `rm -rf ~` removes it,
/// while `rm -rf /tmp/*` only clears scratch files.
fn target_danger(
    word: &Word,
    site: &CommandSite,
    recursive: bool,
    entries: bool,
) -> Option<DangerKind> {
    if word.dynamic {
        return Some(DangerKind::Unresolved);
    }
    let mut path = word.text.clone();
    if path.is_empty() {
        return None;
    }
    let mut of_entries = entries;
    if word.glob {
        let first = path.find(['*', '?', '[']).unwrap_or(path.len());
        let folder = &path[..first];
        path = match folder.rfind('/') {
            Some(slash) => folder[..=slash].to_owned(),
            None => ".".to_owned(),
        };
        of_entries = true;
    }
    if !is_absolute(&path) {
        match site.cwd.as_deref() {
            None => {
                // Without a known folder, only names that stay below it are known not to be it.
                let parts: Vec<&str> = path
                    .split('/')
                    .filter(|part| !part.is_empty() && *part != ".")
                    .collect();
                if parts.is_empty() || parts.contains(&"..") {
                    return Some(DangerKind::Unresolved);
                }
                return None;
            }
            Some(cwd) => path = format!("{cwd}/{path}"),
        }
    }
    let resolved = normalize(&path);
    if !of_entries {
        return protected_path(&resolved, site, recursive);
    }
    let home = normalized(site.home.as_ref());
    if resolved == "/"
        || is_drive_root(&resolved)
        || home
            .as_deref()
            .is_some_and(|home| is_inside(home, &resolved))
        || MOUNT_PARENTS.contains(&resolved.as_str())
    {
        return Some(DangerKind::Home);
    }
    // An entry of the folder: inside the working folder or a scratch folder is fine.
    let base = if resolved == "/" { "" } else { &resolved };
    protected_path(&format!("{base}/*"), site, recursive)
}

fn is_recursive(options: &[&str]) -> bool {
    options.iter().any(|option| {
        *option == "--recursive"
            || option.eq_ignore_ascii_case("-recurse")
            || option.eq_ignore_ascii_case("/s")
            || (option.len() > 1
                && option.starts_with('-')
                && option[1..].chars().all(|c| c.is_ascii_alphabetic())
                && option.contains(['r', 'R']))
    })
}

fn is_destructive_diskutil_verb(verb: &str) -> bool {
    let verb = verb.to_lowercase();
    DISKUTIL_DESTRUCTIVE.contains(&verb.as_str())
        || verb
            .strip_prefix("erase")
            .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

fn removes(word: &Word) -> bool {
    REMOVERS.contains(&program_name(Some(word)).as_str())
}

/// The danger of one simple command, given the working folder it runs in.
fn command_danger(command: &Simple, site: &CommandSite, depth: usize) -> Option<DangerKind> {
    for target in &command.redirects {
        let path = target.text.as_str();
        if HARMLESS_DEVICES.contains(&path) {
            continue;
        }
        if path.starts_with("/dev/") {
            return Some(DangerKind::Disk);
        }
        // Writing to a file named by a variable is ordinary; overwriting a system file is not.
        if let Some(danger) = target_danger(target, site, false, false)
            && danger != DangerKind::Unresolved
            && danger != DangerKind::WorkingFolder
        {
            return Some(danger);
        }
    }
    let words = unwrap(&command.words);
    let name = program_name(words.first());
    let args = words.get(1..).unwrap_or_default();
    if name.is_empty() {
        return None;
    }
    if PRIVILEGE.contains(&name.as_str()) {
        return Some(DangerKind::Privilege);
    }
    if POWER.contains(&name.as_str())
        || (name == "init" && args.first().is_some_and(|a| a.text == "0" || a.text == "6"))
    {
        return Some(DangerKind::Power);
    }
    if DISK_TOOLS.contains(&name.as_str()) || name.starts_with("mkfs.") {
        return Some(DangerKind::Disk);
    }
    if name == "diskutil" && args.iter().any(|a| is_destructive_diskutil_verb(&a.text)) {
        return Some(DangerKind::Disk);
    }
    if name == "dd" {
        let output = args.iter().find(|a| a.text.starts_with("of="))?;
        let path = &output.text[3..];
        if path.starts_with("/dev/") && !HARMLESS_DEVICES.contains(&path) {
            return Some(DangerKind::Disk);
        }
        let target = Word {
            text: path.to_owned(),
            ..output.clone()
        };
        return target_danger(&target, site, false, false);
    }
    if name == "xargs" {
        // `xargs rm` deletes names it reads at run time.
        let rest: Vec<Word> = args
            .iter()
            .filter(|a| !a.text.starts_with('-'))
            .cloned()
            .collect();
        let inner = unwrap(&rest);
        return inner
            .first()
            .filter(|word| removes(word))
            .map(|_| DangerKind::Unresolved);
    }
    if (SHELLS_WITH_C.contains(&name.as_str()) || name == "eval") && depth < 3 {
        let at = args.iter().position(|a| a.text == "-c");
        if name == "eval" || at.is_some() {
            let script = if name == "eval" {
                args
            } else {
                &args[at.map_or(0, |at| at + 1)..]
            };
            let inner = script.first()?;
            if inner.dynamic {
                return Some(DangerKind::Unresolved);
            }
            let text = if name == "eval" {
                script
                    .iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                inner.text.clone()
            };
            return line_danger(&text, site, depth + 1);
        }
    }
    let (options, operands) = operands_of(args);
    if REMOVERS.contains(&name.as_str()) {
        let recursive = is_recursive(&options) || name == "mv" || name == "move-item";
        return operands
            .iter()
            .find_map(|operand| target_danger(operand, site, recursive, false));
    }
    if PERMISSIONS.contains(&name.as_str()) {
        let recursive = is_recursive(&options);
        // The first operand of chmod/chown is the mode or owner, not a path.
        let paths = if name == "icacls" || name == "takeown" {
            &operands[..]
        } else {
            operands.get(1..).unwrap_or_default()
        };
        for path in paths {
            let danger = target_danger(path, site, recursive, false);
            if danger == Some(DangerKind::System) || (recursive && danger.is_some()) {
                return danger;
            }
        }
        return None;
    }
    if name == "find"
        && args
            .iter()
            .any(|a| matches!(a.text.as_str(), "-delete" | "-exec" | "-execdir"))
    {
        let deletes = args.iter().any(|a| a.text == "-delete") || args.iter().any(removes);
        if !deletes {
            return None;
        }
        let end = args
            .iter()
            .position(|a| a.text.starts_with('-'))
            .unwrap_or(args.len().saturating_sub(1));
        let starts = &args[..end];
        if starts.is_empty() {
            return target_danger(&Word::plain("."), site, true, true);
        }
        return starts
            .iter()
            .find_map(|start| target_danger(start, site, true, true));
    }
    if name == "rsync" && options.iter().any(|o| o.starts_with("--delete")) {
        return operands
            .last()
            .and_then(|destination| target_danger(destination, site, true, false));
    }
    if matches!(name.as_str(), "cp" | "ln" | "install" | "copy-item") {
        let destination = operands.last()?;
        if operands.len() < 2 {
            return None;
        }
        return target_danger(destination, site, false, false)
            .filter(|danger| *danger == DangerKind::System);
    }
    None
}

fn line_danger(line: &str, site: &CommandSite, depth: usize) -> Option<DangerKind> {
    if is_fork_bomb(line) {
        return Some(DangerKind::ForkBomb);
    }
    let Some(parsed) = parse(line, site.home.as_deref()) else {
        return Some(DangerKind::Unparsed);
    };
    let commands = parsed.commands;
    let mut cwd = site.cwd.clone();
    for (index, command) in commands.iter().enumerate() {
        let words = unwrap(&command.words);
        let name = program_name(words.first());
        if command.piped_out && DOWNLOADERS.contains(&name.as_str()) {
            let next_words = commands
                .get(index + 1)
                .map_or(&[][..], |next| unwrap(&next.words));
            let runner = if PRIVILEGE.contains(&program_name(next_words.first()).as_str()) {
                unwrap(next_words.get(1..).unwrap_or_default())
            } else {
                next_words
            };
            if INTERPRETERS.contains(&program_name(runner.first()).as_str()) {
                return Some(DangerKind::RemoteScript);
            }
        }
        if matches!(name.as_str(), "cd" | "pushd" | "set-location") && depth == 0 {
            cwd = changed_folder(words.get(1), cwd.as_deref(), site.home.as_deref());
            continue;
        }
        let here = CommandSite {
            cwd: cwd.clone(),
            home: site.home.clone(),
        };
        if let Some(danger) = command_danger(command, &here, depth) {
            return Some(danger);
        }
    }
    None
}

/// The working folder after `cd target`; unknown when the target cannot be worked out.
fn changed_folder(target: Option<&Word>, cwd: Option<&str>, home: Option<&str>) -> Option<String> {
    let Some(target) = target else {
        return home.map(str::to_owned);
    };
    if target.dynamic || target.glob || target.text == "-" {
        return None;
    }
    if is_absolute(&target.text) {
        return Some(normalize(&target.text));
    }
    cwd.map(|cwd| normalize(&format!("{cwd}/{}", target.text)))
}

/// Why `line` must still be approved in auto-approve mode, or `None` when it may run. `site` gives
/// the working and home folders; without them, relative targets that could be either count as
/// dangerous.
pub(super) fn danger_of(line: &str, site: &CommandSite) -> Option<DangerKind> {
    if line.chars().count() > MAX_LENGTH {
        return Some(DangerKind::Unparsed);
    }
    line_danger(line, site, 0)
}
