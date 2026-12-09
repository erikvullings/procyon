//! Whether a command is strictly read-only, so it can run without asking (task 0336). The check is
//! deliberately narrow: a plain pipeline of a few allow-listed programs whose arguments stay inside
//! the working folder. Anything it does not understand is "not read-only" and falls back to the
//! person's approval. It never decides that a command is safe in general, only that this exact
//! line cannot write, execute other programs, expand variables or read outside the folder.

use regex::Regex;
use std::sync::LazyLock;

const MAX_LENGTH: usize = 500;
const MAX_STAGES: usize = 5;

/// Hiding error messages writes nothing; allowed unquoted, as a word of its own.
const DISCARD_ERRORS: &str = "2>/dev/null";
/// Programs that only print names, sizes or counts, so a pattern may expand to any file in the
/// folder: whatever it matches (a credential, or a name that starts with `-`) is not read or run.
const GLOB_SAFE: &[&str] = &["ls", "wc", "file", "stat", "du"];

/// Names that hold credentials; an argument naming one is never auto-run.
static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(^|/)(\.env[^/]*|\.ssh|\.aws|\.gnupg|\.netrc|\.npmrc|\.pypirc|\.kube|\.docker|\.git-credentials|id_(rsa|ed25519|ecdsa|dsa)[^/]*|[^/]*\.(pem|key|p12|pfx|kdbx)|[^/]*(secret|credential|password|token)[^/]*)(/|$)",
    )
    .expect("a fixed pattern")
});

struct Stage {
    program: String,
    args: Vec<String>,
    /// Whether an argument has an unquoted `*` or `?` that the shell expands to file names.
    globbed: bool,
}

/// Characters that are refused anywhere in the line, quoted or not.
fn forbidden_anywhere(character: char) -> bool {
    character <= '\u{1f}' || character == '\u{7f}' || matches!(character, '$' | '`' | '\\' | '!')
}

/// Characters that need quotes: they redirect, chain, group, expand or comment.
fn forbidden_unquoted(character: char) -> bool {
    matches!(
        character,
        ';' | '&' | '<' | '>' | '(' | ')' | '{' | '}' | '[' | ']' | '~' | '#'
    )
}

/// Ends the word being read: it becomes the last word of the last stage.
fn finish_word(stages: &mut [(Vec<String>, bool)], word: &mut Option<String>) {
    if let (Some(text), Some(stage)) = (word.take(), stages.last_mut()) {
        stage.0.push(text);
    }
}

/// Splits a line into pipeline stages of words, or `None` when it uses anything beyond that.
fn parse_pipeline(line: &str) -> Option<Vec<Stage>> {
    if line.trim().is_empty()
        || line.chars().count() > MAX_LENGTH
        || line.chars().any(forbidden_anywhere)
    {
        return None;
    }
    let chars: Vec<char> = line.chars().collect();
    let discard: Vec<char> = DISCARD_ERRORS.chars().collect();
    let mut stages: Vec<(Vec<String>, bool)> = vec![(Vec::new(), false)];
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut index = 0;
    while index < chars.len() {
        let character = chars[index];
        if let Some(open) = quote {
            if character == open {
                quote = None;
            } else {
                word.get_or_insert_with(String::new).push(character);
            }
            index += 1;
            continue;
        }
        if word.is_none() && chars[index..].starts_with(&discard) {
            let after = chars.get(index + discard.len());
            if after.is_none_or(|c| *c == '|' || c.is_whitespace()) {
                index += discard.len();
                continue;
            }
        }
        if character == '"' || character == '\'' {
            quote = Some(character);
            word.get_or_insert_with(String::new);
        } else if character == '|' {
            finish_word(&mut stages, &mut word);
            if stages.last().is_none_or(|stage| stage.0.is_empty()) {
                return None;
            }
            stages.push((Vec::new(), false));
        } else if character.is_whitespace() {
            finish_word(&mut stages, &mut word);
        } else if forbidden_unquoted(character) {
            return None;
        } else {
            if matches!(character, '*' | '?')
                && let Some(stage) = stages.last_mut()
            {
                stage.1 = true;
            }
            word.get_or_insert_with(String::new).push(character);
        }
        index += 1;
    }
    if quote.is_some() {
        return None;
    }
    finish_word(&mut stages, &mut word);
    if stages.len() > MAX_STAGES {
        return None;
    }
    stages
        .into_iter()
        .map(|(words, globbed)| {
            let mut words = words.into_iter();
            let program = words.next()?;
            Some(Stage {
                program,
                args: words.collect(),
                globbed,
            })
        })
        .collect()
}

/// Whether an argument could name something outside the working folder or a credential.
fn reaches_outside(argument: &str) -> bool {
    let value = argument
        .split_once('=')
        .map_or(argument, |(_, value)| value);
    value.starts_with('/')
        || value.starts_with('~')
        || value.split('/').any(|part| part == "..")
        || CREDENTIAL.is_match(value)
}

fn options_of(args: &[String]) -> impl Iterator<Item = &String> {
    args.iter().filter(|arg| arg.starts_with('-'))
}

fn positionals_of(args: &[String]) -> Vec<&String> {
    args.iter().filter(|arg| !arg.starts_with('-')).collect()
}

fn has_any(args: &[String], blocked: &[&str]) -> bool {
    args.iter().any(|arg| {
        blocked.contains(&arg.as_str())
            || blocked.iter().any(|b| {
                b.len() > 2
                    && arg
                        .strip_prefix(b)
                        .is_some_and(|rest| rest.starts_with('='))
            })
    })
}

/// `(\d+|\$)?(,(\d+|\$))?` at the start of a sed script: the length of the address and the rest.
fn sed_address(script: &str) -> Option<&str> {
    fn one(text: &str) -> &str {
        if let Some(rest) = text.strip_prefix('$') {
            return rest;
        }
        let digits = text.chars().take_while(char::is_ascii_digit).count();
        &text[digits..]
    }
    let rest = one(script);
    match rest.strip_prefix(',') {
        Some(after) => {
            let end = one(after);
            // `,` must be followed by an address; otherwise the script is not an address range.
            if end.len() == after.len() {
                None
            } else {
                Some(end)
            }
        }
        None => Some(rest),
    }
}

/// `sed` may only print or delete lines or substitute; no files written, no commands run.
fn safe_sed_script(script: &str) -> bool {
    let Some(rest) = sed_address(script) else {
        return false;
    };
    if matches!(rest, "p" | "d") {
        return true;
    }
    let Some(rest) = rest.strip_prefix('s') else {
        return false;
    };
    let mut characters = rest.chars();
    let Some(delimiter) = characters.next() else {
        return false;
    };
    if delimiter.is_ascii_alphanumeric()
        || delimiter == '_'
        || delimiter.is_whitespace()
        || delimiter == '\\'
    {
        return false;
    }
    let body = characters.as_str();
    // Two parts, each ending at the next delimiter, and `.` does not match line breaks.
    let mut parts = body.splitn(3, delimiter);
    let (Some(pattern), Some(replacement), Some(flags)) =
        (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let plain = |text: &str| !text.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    plain(pattern)
        && plain(replacement)
        && flags
            .chars()
            .all(|c| matches!(c, 'g' | 'I' | 'p' | 'i') || c.is_ascii_digit())
}

fn pdftotext_allowed(args: &[String]) -> bool {
    const TAKES_VALUE: &[&str] = &["-f", "-l", "-enc", "-eol"];
    const FLAGS: &[&str] = &["-layout", "-raw", "-nopgbrk", "-q"];
    let mut positionals: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        if TAKES_VALUE.contains(&arg) {
            index += 1;
        } else if FLAGS.contains(&arg) {
        } else if arg == "-" || !arg.starts_with('-') {
            positionals.push(arg);
        } else {
            return false;
        }
        index += 1;
    }
    // Output must be stdout: `pdftotext in.pdf -` (a second plain name would be a file written).
    positionals.len() == 2 && positionals[1] == "-"
}

/// How many plain operands a program needs, or `None` when it is not on the list or its
/// arguments are not allowed. A program that reads the terminal when it is given no file would
/// hang, which is why the first stage needs its operands.
fn needs(program: &str, args: &[String]) -> Option<usize> {
    let outcome = match program {
        "ls" | "pwd" | "du" | "df" | "tr" => (0, true),
        "cat" | "head" | "wc" | "file" | "stat" | "cut" => (1, true),
        "tail" => (1, !has_any(args, &["-f", "-F", "--follow"])),
        "sort" => (
            1,
            !has_any(args, &["-o", "--output", "-T", "--compress-program"]),
        ),
        "uniq" => (1, positionals_of(args).len() <= 1),
        "grep" | "egrep" | "fgrep" => (2, true),
        "rg" => (1, !has_any(args, &["--pre", "--hostname-bin"])),
        "find" => (
            0,
            !has_any(
                args,
                &[
                    "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0",
                    "-fprintf", "-fls",
                ],
            ),
        ),
        "sed" => (
            2,
            options_of(args)
                .all(|o| ["-n", "-E", "-r", "--quiet", "--silent"].contains(&o.as_str()))
                && positionals_of(args)
                    .first()
                    .is_some_and(|script| safe_sed_script(script)),
        ),
        "pdftotext" => (2, pdftotext_allowed(args)),
        _ => return None,
    };
    outcome.1.then_some(outcome.0)
}

/// Whether `line` is a pipeline of read-only programs that stays inside the working folder.
pub(super) fn is_read_only_command(line: &str) -> bool {
    let Some(stages) = parse_pipeline(line) else {
        return false;
    };
    stages.iter().enumerate().all(|(index, stage)| {
        let Some(needed) = needs(&stage.program, &stage.args) else {
            return false;
        };
        if stage.globbed && !GLOB_SAFE.contains(&stage.program.as_str()) {
            return false;
        }
        if stage.args.iter().any(|arg| reaches_outside(arg)) {
            return false;
        }
        // Only the first stage reads the terminal when it has nothing to read; later stages read
        // the pipe.
        if index == 0 && stage.program != "pdftotext" {
            return positionals_of(&stage.args).len() >= needed;
        }
        true
    })
}
