//! What a shell line the assistant proposes does, worked out by Procyon itself so that no approval
//! rests on the model's own explanation (tasks 0356, 0364, 0409 and 0429). One parser serves every
//! decision about a command line:
//!
//! - [`danger_of`]: whether it is too dangerous to run without asking, even in auto-approve mode;
//! - [`effects_of`]: the programs it runs, what it writes or deletes, whether it uses the network or
//!   another user's rights, and a scan of the `python` and `node` code it runs;
//! - [`assess`]: both, and whether the line is read-only so that it may run without asking;
//! - [`rule_refusal`]: why it must never be offered as a standing permission rule;
//! - [`script_files`]: the script files it runs, which the host may read for the scan.
//!
//! The module does no I/O: the caller passes the [`CommandSite`] (the working folder and the home
//! folder) and the text of the script files it could read. Paths are handled as text with `/` and
//! `\` separators, so a Unix line and a Windows line (`cmd`, PowerShell, `C:\` paths) are judged the
//! same way on any host.
//!
//! The classification is a heuristic that only ever widens what asks: a line or script it cannot
//! read safely is unreadable or unknown, never read-only.

mod danger;
mod read_only;
mod scan;
mod shell;

use std::collections::BTreeSet;

use self::scan::{command_script, reaches_outside, script_reads_only};
use self::shell::{
    DOWNLOADERS, HARMLESS_DEVICES, INTERPRETERS, PRIVILEGE, REMOVERS, SHELLS_WITH_C, Simple,
    WRAPPERS, Word, operands_of, parse, program_name, unwrap,
};

/// Where the command runs. Both are native paths; an unknown one makes the check stricter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandSite {
    /// The shell's working folder (the workspace root of an agent).
    pub cwd: Option<String>,
    /// The person's home folder.
    pub home: Option<String>,
}

/// Why a command still asks in auto-approve mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DangerKind {
    /// It deletes, moves or recursively changes the root, the home folder or an ancestor of it.
    Home,
    /// It changes something in a system folder.
    System,
    /// It deletes or moves the working folder itself.
    WorkingFolder,
    /// It changes a path that cannot be worked out before it runs.
    Unresolved,
    /// It writes to a disk device, or formats or partitions a disk.
    Disk,
    /// It runs as another user (`sudo`, `doas`, `su`).
    Privilege,
    /// It shuts down or restarts the machine.
    Power,
    /// It pipes a download into a shell or interpreter.
    RemoteScript,
    /// It is a fork bomb.
    ForkBomb,
    /// The line could not be read as shell words (an unclosed quote, for example).
    Unparsed,
}

/// A script file a command runs, as the host read it from the working folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptText {
    /// The path as the command names it.
    pub path: String,
    /// Its text, as far as it was read.
    pub text: String,
    /// Whether the file goes on past `text`.
    pub truncated: bool,
}

/// The language of a scanned script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptLanguage {
    /// `python`, `python3`, `python3.12`.
    Python,
    /// `node`, `nodejs`.
    Node,
}

/// What one piece of code (inline or a file) does, as far as a scan can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptEffects {
    /// The language it was scanned as.
    pub language: ScriptLanguage,
    /// The file it was read from; absent for inline code.
    pub path: Option<String>,
    /// Its length in lines.
    pub lines: u32,
    /// Whether the whole text was available to scan.
    pub known: bool,
    /// It writes files.
    pub writes: bool,
    /// It deletes or moves files.
    pub deletes: bool,
    /// It uses the network.
    pub network: bool,
    /// It starts other programs.
    pub subprocess: bool,
    /// It builds or loads code at run time (`eval`, `exec`, dynamic imports): it cannot be checked.
    pub dynamic_code: bool,
    /// It names paths outside the working folder, the home folder or the environment.
    pub outside_folder: bool,
    /// Modules it imports that are not known to only read.
    pub modules: Vec<String>,
}

impl ScriptEffects {
    /// Whether the script only reads inside the working folder.
    pub fn reads_only(&self) -> bool {
        script_reads_only(self)
    }
}

/// What a whole command line does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEffects {
    /// Whether the line could be read as shell words.
    pub readable: bool,
    /// The programs it runs, in order of appearance.
    pub programs: Vec<String>,
    /// Paths it writes (redirections, copy destinations, `touch` and the like).
    pub writes: Vec<String>,
    /// Paths it deletes or moves away.
    pub deletes: Vec<String>,
    /// It uses the network.
    pub network: bool,
    /// It runs as another user.
    pub privilege: bool,
    /// The `python` / `node` code it runs.
    pub scripts: Vec<ScriptEffects>,
}

/// Everything the classifier says about one command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandAssessment {
    /// What the line does.
    pub effects: CommandEffects,
    /// Why it must be approved even in auto-approve mode, or `None` when it may run.
    pub danger: Option<DangerKind>,
    /// Whether it is read-only: a pipeline of read-only programs inside the working folder, or one
    /// `python` / `node` command whose code (inline, or a script file the host read in full) only
    /// reads. Such a line may run without asking.
    pub read_only: bool,
    /// Whether the host runs it in an operating-system sandbox (task 0476); `None` where that is
    /// no question, as for a command in the person's own shell. The host fills it in.
    pub sandboxed: Option<bool>,
}

/// Why a command line must never be offered as a standing permission rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleRefusal {
    /// The line could not be read as shell words.
    Unreadable,
    /// It chains, pipes, redirects, groups or substitutes: it is not one command.
    NotOneCommand,
    /// It is dangerous (see [`DangerKind`]), which includes running as another user.
    Dangerous(DangerKind),
    /// It deletes or moves files.
    Deletes,
    /// It writes outside the working folder.
    WritesOutside,
    /// It runs code that was not read in full, or that deletes or names paths outside the folder.
    Script,
    /// The program runs whatever it is given (a shell, an interpreter, a wrapper), or is
    /// destructive: a rule for it would cover far more than the command that was approved.
    OpenEnded,
}

/// Programs a rule must not be built on, besides the shells, interpreters, wrappers, removers and
/// privilege tools the parser already knows: they run any program they are given, or are
/// destructive.
const OPEN_ENDED: &[&str] = &[
    "csh",
    "tcsh",
    "cmd",
    "python2",
    "deno",
    "bun",
    "php",
    "lua",
    "osascript",
    "su",
    "eval",
    "exec",
    "xargs",
    "watch",
    "ssh",
    "source",
    "dd",
    "mkfs",
    "chmod",
    "chown",
    "kill",
    "killall",
    "pkill",
];

/// Whether a rule for `program` would cover far more than a call of it: it runs whatever it is
/// given, or it is destructive.
pub fn is_open_ended(program: &str) -> bool {
    let name = program.to_lowercase();
    [OPEN_ENDED, INTERPRETERS, WRAPPERS, PRIVILEGE, REMOVERS]
        .iter()
        .any(|table| table.contains(&name.as_str()))
}

/// Programs that use the network whatever their arguments.
const NETWORK_PROGRAMS: &[&str] = &[
    "ssh", "scp", "sftp", "ftp", "nc", "netcat", "telnet", "ping", "dig", "nslookup", "gh",
];
/// Programs whose listed subcommands use the network; `""` stands for every subcommand.
const NETWORK_SUBCOMMANDS: &[(&str, &[&str])] = &[
    (
        "git",
        &["clone", "fetch", "pull", "push", "ls-remote", "submodule"],
    ),
    ("pip", &["install", "download"]),
    ("pip3", &["install", "download"]),
    ("npm", &["install", "i", "ci", "add", "update", "publish"]),
    ("pnpm", &["install", "i", "add", "update", "publish", "dlx"]),
    ("yarn", &["install", "add", "upgrade", "publish", "dlx"]),
    ("bun", &["install", "add", "update", "x"]),
    ("npx", &[""]),
    (
        "brew",
        &["install", "update", "upgrade", "fetch", "reinstall"],
    ),
    ("apt", &["install", "update", "upgrade"]),
    ("apt-get", &["install", "update", "upgrade"]),
    ("dnf", &["install", "update", "upgrade"]),
    (
        "cargo",
        &["install", "fetch", "update", "add", "publish", "search"],
    ),
    ("uv", &["add", "sync", "pip", "lock", "tool", "run"]),
    ("docker", &["pull", "push", "login", "run", "build"]),
];
/// Programs that write their operands.
const WRITE_OPERANDS: &[&str] = &["touch", "mkdir", "truncate", "tee"];
/// Programs that write their last operand.
const WRITE_DESTINATION: &[&str] = &[
    "cp",
    "install",
    "ln",
    "rsync",
    "copy-item",
    "mv",
    "move-item",
];
/// What a download writes when the file's name is not on the command line.
const DOWNLOADED_FILE: &str = "(a downloaded file)";
/// Deepest nesting of `sh -c '…'` that is read.
const MAX_DEPTH: usize = 3;

#[derive(Default)]
struct Collected {
    programs: Vec<String>,
    writes: Vec<String>,
    deletes: Vec<String>,
    network: bool,
    privilege: bool,
    scripts: Vec<ScriptEffects>,
    unreadable: bool,
}

fn subcommand(words: &[Word]) -> &str {
    words
        .iter()
        .skip(1)
        .find(|word| !word.text.starts_with('-'))
        .map_or("", |word| word.text.as_str())
}

fn texts(words: &[&Word]) -> impl Iterator<Item = String> {
    words
        .iter()
        .map(|word| word.text.clone())
        .collect::<Vec<_>>()
        .into_iter()
}

fn add_command(
    command: &Simple,
    site: &CommandSite,
    scripts: &[ScriptText],
    into: &mut Collected,
    depth: usize,
) {
    for target in &command.redirects {
        if !HARMLESS_DEVICES.contains(&target.text.as_str()) {
            into.writes.push(target.text.clone());
        }
    }
    let mut words = command.words.as_slice();
    if PRIVILEGE.contains(&program_name(words.first()).as_str()) {
        into.privilege = true;
        words = &words[1..];
    }
    let words = unwrap(words);
    let name = program_name(words.first());
    if name.is_empty() {
        return;
    }
    if !into.programs.contains(&name) {
        into.programs.push(name.clone());
    }
    let args = &words[1..];
    let (options, operands) = operands_of(args);
    if NETWORK_PROGRAMS.contains(&name.as_str()) || DOWNLOADERS.contains(&name.as_str()) {
        into.network = true;
    }
    if let Some((_, verbs)) = NETWORK_SUBCOMMANDS
        .iter()
        .find(|(program, _)| *program == name)
        && (verbs.contains(&"") || verbs.contains(&subcommand(words)))
    {
        into.network = true;
    }
    if name == "rsync"
        && operands.iter().any(|operand| {
            operand
                .text
                .split('/')
                .next()
                .is_some_and(|head| head.contains(':'))
        })
    {
        into.network = true;
    }
    let moves = name == "mv" || name == "move-item";
    if REMOVERS.contains(&name.as_str()) && !moves {
        into.deletes.extend(texts(&operands));
    }
    if moves {
        into.deletes
            .extend(texts(&operands[..operands.len().saturating_sub(1)]));
    }
    if WRITE_DESTINATION.contains(&name.as_str())
        && operands.len() >= 2
        && let Some(last) = operands.last()
    {
        into.writes.push(last.text.clone());
    }
    if WRITE_OPERANDS.contains(&name.as_str()) {
        into.writes.extend(texts(&operands));
    }
    if name == "sed" && options.iter().any(|option| option.starts_with("-i")) {
        into.writes
            .extend(texts(operands.get(1..).unwrap_or_default()));
    }
    if name == "find" && args.iter().any(|arg| arg.text == "-delete") {
        into.deletes.push(
            operands
                .first()
                .map_or_else(|| ".".to_owned(), |o| o.text.clone()),
        );
    }
    if name == "git" && subcommand(words) == "clean" {
        into.deletes.push(".".to_owned());
    }
    let downloads_to_file = (name == "curl"
        && args.iter().any(|arg| {
            ["-o", "--output", "-O", "--remote-name"]
                .iter()
                .any(|prefix| arg.text.starts_with(prefix))
        }))
        || (name == "wget" && !args.iter().any(|arg| arg.text == "-O-" || arg.text == "-"));
    if downloads_to_file {
        into.writes.push(DOWNLOADED_FILE.to_owned());
    }
    if SHELLS_WITH_C.contains(&name.as_str())
        && depth < MAX_DEPTH
        && let Some(at) = args.iter().position(|arg| arg.text == "-c")
        && let Some(inner) = args.get(at + 1)
    {
        if inner.dynamic {
            into.unreadable = true;
        } else {
            add_line(&inner.text, site, scripts, into, depth + 1);
        }
    }
    if let Some((script, _)) = command_script(words, scripts, site.cwd.as_deref()) {
        into.scripts.push(script);
    }
}

fn add_line(
    line: &str,
    site: &CommandSite,
    scripts: &[ScriptText],
    into: &mut Collected,
    depth: usize,
) {
    let Some(parsed) = parse(line, site.home.as_deref()) else {
        into.unreadable = true;
        return;
    };
    for command in &parsed.commands {
        add_command(command, site, scripts, into, depth);
    }
}

fn unique(paths: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    paths
        .into_iter()
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

/// What `line` does, with the text of the script files it runs when the host could read them.
pub fn effects_of(line: &str, site: &CommandSite, scripts: &[ScriptText]) -> CommandEffects {
    let mut into = Collected::default();
    add_line(line, site, scripts, &mut into, 0);
    CommandEffects {
        readable: !into.unreadable,
        programs: into.programs,
        writes: unique(into.writes),
        deletes: unique(into.deletes),
        network: into.network,
        privilege: into.privilege,
        scripts: into.scripts,
    }
}

/// Why `line` must still be approved in auto-approve mode, or `None` when it may run. Without the
/// working and home folders in `site`, relative targets that could be either count as dangerous.
pub fn danger_of(line: &str, site: &CommandSite) -> Option<DangerKind> {
    danger::danger_of(line, site)
}

/// Whether `line` is one `python` or `node` command whose code (inline, or a script file the host
/// read in full) only reads inside the working folder. One command, no pipes or redirections,
/// plain arguments.
fn is_read_only_script_command(line: &str, site: &CommandSite, scripts: &[ScriptText]) -> bool {
    let Some(parsed) = parse(line, site.home.as_deref()) else {
        return false;
    };
    let [command] = parsed.commands.as_slice() else {
        return false;
    };
    if command.piped_out
        || command
            .redirects
            .iter()
            .any(|target| target.text != "/dev/null")
    {
        return false;
    }
    let Some((script, rest)) = command_script(&command.words, scripts, site.cwd.as_deref()) else {
        return false;
    };
    script_reads_only(&script)
        && rest.iter().all(|arg| {
            !arg.dynamic
                && !arg.glob
                && !reaches_outside(&arg.text)
                && !scan::CREDENTIAL.is_match(&arg.text)
        })
}

/// Everything the classifier says about `line`: its effects, its danger and whether it is
/// read-only. `scripts` holds the text of the script files the host could read.
pub fn assess(line: &str, site: &CommandSite, scripts: &[ScriptText]) -> CommandAssessment {
    CommandAssessment {
        effects: effects_of(line, site, scripts),
        danger: danger_of(line, site),
        read_only: read_only::is_read_only_command(line)
            || is_read_only_script_command(line, site, scripts),
        sandboxed: None,
    }
}

/// Whether a path a command writes stays inside the working folder.
fn inside_workspace(path: &str, site: &CommandSite) -> bool {
    if path.starts_with(['(', '~', '$']) || path.split(['/', '\\']).any(|part| part == "..") {
        return false;
    }
    let absolute = path.starts_with(['/', '\\']) || shell::starts_with_drive(path);
    if !absolute {
        return true;
    }
    let Some(cwd) = site
        .cwd
        .as_deref()
        .map(|cwd| cwd.trim_end_matches(['/', '\\']))
    else {
        return false;
    };
    !cwd.is_empty()
        && path
            .strip_prefix(cwd)
            .is_some_and(|rest| rest.starts_with(['/', '\\']))
}

/// Whether `line`, run inside an operating-system sandbox that writes only in the working folder,
/// does nothing that needs the person (task 0476): it can be read, is not dangerous, runs as no
/// other user, deletes nothing, writes only in the working folder, runs no code the classifier did
/// not read and uses no network. Unlike [`rule_refusal`] it may be a pipeline or use redirections
/// and shells and interpreters, because the sandbox contains what the classifier cannot read; only
/// the effects the sandbox does not contain (deleting inside the folder) need the person.
pub fn harmless_in_sandbox(line: &str, site: &CommandSite) -> bool {
    let effects = effects_of(line, site, &[]);
    effects.readable
        && danger_of(line, site).is_none()
        && !effects.privilege
        && !effects.network
        && effects.deletes.is_empty()
        && effects
            .writes
            .iter()
            .all(|path| inside_workspace(path, site))
        && effects
            .scripts
            .iter()
            .all(|script| script.known && !script.deletes && !script.outside_folder)
}

/// Why `line` must never be offered as a standing permission rule (task 0409), or `None` when it
/// may be. The line must be one command that the classifier can read and that is not dangerous,
/// deletes nothing, writes nowhere outside the working folder and runs no script that does. Scripts
/// are not read here, so one that is run from a file counts as unknown.
pub fn rule_refusal(line: &str, site: &CommandSite) -> Option<RuleRefusal> {
    if !is_one_command(line) {
        return Some(match parse(line, site.home.as_deref()) {
            None => RuleRefusal::Unreadable,
            Some(_) => RuleRefusal::NotOneCommand,
        });
    }
    let effects = effects_of(line, site, &[]);
    if !effects.readable {
        return Some(RuleRefusal::Unreadable);
    }
    if let Some(danger) = danger_of(line, site) {
        return Some(RuleRefusal::Dangerous(danger));
    }
    if effects.privilege {
        return Some(RuleRefusal::Dangerous(DangerKind::Privilege));
    }
    if !effects.deletes.is_empty() {
        return Some(RuleRefusal::Deletes);
    }
    if !effects
        .writes
        .iter()
        .all(|path| inside_workspace(path, site))
    {
        return Some(RuleRefusal::WritesOutside);
    }
    if !effects
        .scripts
        .iter()
        .all(|script| script.known && !script.deletes && !script.outside_folder)
    {
        return Some(RuleRefusal::Script);
    }
    // The first word as written: a wrapper (`env`, `nohup`) runs what follows it.
    let first = parse(line, site.home.as_deref())
        .and_then(|parsed| parsed.commands.into_iter().next())
        .map(|command| program_name(command.words.first()));
    let open_ended = first
        .iter()
        .chain(&effects.programs)
        .any(|program| is_open_ended(program));
    if open_ended {
        return Some(RuleRefusal::OpenEnded);
    }
    None
}

/// Whether `line` is exactly one command: words only, with no separator, pipe, redirection,
/// grouping or substitution outside single quotes. A pattern in an `allow` rule must never cover
/// a line that is more than the command it names (`git status*` must not allow
/// `git status; rm -rf x`).
pub fn is_one_command(line: &str) -> bool {
    parse(line, None).is_some_and(|parsed| parsed.words_only && parsed.commands.len() <= 1)
}

/// Extensions of scripts that can be run directly (`./build.sh`).
const SCRIPT_EXTENSIONS: &[&str] = &[
    ".py", ".js", ".mjs", ".cjs", ".ts", ".sh", ".bash", ".zsh", ".rb", ".pl",
];
/// Programs that run a script named as their first operand, or given with `-c` / `-e`.
const SCRIPT_RUNNERS: &[&str] = &[
    "python", "python3", "node", "bash", "sh", "zsh", "ruby", "perl", "deno", "bun",
];
/// Options that take the code itself as their value.
const CODE_OPTIONS: &[&str] = &["-c", "-e", "--eval", "-p", "--print", "-m", "-"];

fn is_script_runner(name: &str) -> bool {
    SCRIPT_RUNNERS.contains(&name)
        || name
            .strip_prefix("python3.")
            .is_some_and(|minor| !minor.is_empty() && minor.chars().all(|c| c.is_ascii_digit()))
}

fn is_script_name(word: &str) -> bool {
    let lower = word.to_lowercase();
    SCRIPT_EXTENSIONS
        .iter()
        .any(|extension| lower.ends_with(extension))
}

/// The script files `line` runs: the first operand of an interpreter, or a script run directly
/// (`./build.sh`). The host reads them (inside the working folder) and passes their text to
/// [`assess`]. A rough reading: it only has to find script names.
pub fn script_files(line: &str, home: Option<&str>) -> Vec<String> {
    let Some(parsed) = parse(line, home) else {
        return Vec::new();
    };
    let mut paths: Vec<String> = Vec::new();
    for command in &parsed.commands {
        let words = unwrap(&command.words);
        let Some(first) = words.first() else {
            continue;
        };
        let name = program_name(Some(first));
        let path = if is_script_runner(&name) {
            // Options first; code or a module given as an option means there is no file.
            let mut rest = words[1..]
                .iter()
                .skip_while(|word| word.text.starts_with('-'));
            let code_given = words[1..]
                .iter()
                .take_while(|word| word.text.starts_with('-'))
                .any(|word| CODE_OPTIONS.contains(&word.text.as_str()));
            if code_given {
                None
            } else {
                rest.next().filter(|word| is_script_name(&word.text))
            }
        } else if is_script_name(&first.text) && first.text.contains('/') {
            Some(first)
        } else {
            None
        };
        if let Some(word) = path.filter(|word| !word.dynamic && !word.glob)
            && !paths.contains(&word.text)
        {
            paths.push(word.text.clone());
        }
    }
    paths
}

#[cfg(test)]
mod tests;
