//! A heuristic scan of the code a `python` or `node` command runs, inline or from a script file.
//! It only ever widens what asks: code it cannot read safely is unknown, never read-only.

use regex::{Captures, Regex};
use std::collections::BTreeSet;
use std::sync::LazyLock;

use super::shell::{Word, normalize, program_name};
use super::{ScriptEffects, ScriptLanguage, ScriptText};

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a fixed pattern")
}

/// Interpreter options that change nothing about what the code may do.
const PYTHON_OPTIONS: &[&str] = &["-u", "-B", "-I", "-E", "-s", "-S", "-O", "-OO", "-q"];
const NODE_OPTIONS: &[&str] = &["--no-warnings", "--no-deprecation"];

/// Python modules that only compute or read; anything else may do more.
const PYTHON_READ_ONLY_MODULES: &[&str] = &[
    "os",
    "sys",
    "re",
    "json",
    "pathlib",
    "collections",
    "itertools",
    "functools",
    "math",
    "statistics",
    "csv",
    "datetime",
    "time",
    "glob",
    "fnmatch",
    "hashlib",
    "textwrap",
    "string",
    "operator",
    "typing",
    "dataclasses",
    "pprint",
    "struct",
    "base64",
    "unicodedata",
    "decimal",
    "fractions",
    "random",
    "enum",
    "heapq",
    "bisect",
    "difflib",
    "argparse",
    "io",
    "codecs",
    "calendar",
    "tomllib",
    "configparser",
    "uuid",
    "shlex",
    "html",
    "mimetypes",
    "copy",
    "contextlib",
    "abc",
    "array",
    "numbers",
    "zlib",
    "gzip",
    "bz2",
    "lzma",
    "zipfile",
    "tarfile",
    "xml",
    "yaml",
    "numpy",
    "pandas",
];
/// Node modules that only compute or read; anything else may do more.
const NODE_READ_ONLY_MODULES: &[&str] = &[
    "fs",
    "fs/promises",
    "path",
    "os",
    "util",
    "url",
    "crypto",
    "readline",
    "assert",
    "events",
    "string_decoder",
    "zlib",
    "buffer",
];

static PYTHON_DYNAMIC: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\b(eval|exec|compile|__import__|getattr|setattr|delattr|globals|locals|vars|breakpoint)\s*\(|\bimportlib\b|__builtins__|\b(pickle|marshal|shelve|ctypes|cffi)\b",
    )
});
static PYTHON_SUBPROCESS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\bsubprocess\b|\bos\.(system|popen|exec\w*|spawn\w*|fork\w*|kill\w*|startfile)\b|\bpty\b|\bmultiprocessing\b|create_subprocess",
    )
});
static PYTHON_NETWORK: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\b(socket|ssl|requests|urllib\d?|httpx|aiohttp|ftplib|smtplib|poplib|imaplib|telnetlib|paramiko|websockets?|xmlrpc|webbrowser)\b|\bhttp\.(client|server)\b",
    )
});
static PYTHON_DELETES: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\bos\.(remove|unlink|rmdir|removedirs)\b|\bshutil\.(rmtree|move)\b|\bsend2trash\b|\.(unlink|rmdir)\s*\(",
    )
});
/// Patterns of code that writes. `open(path, 'w')` and friends, `to_csv(...)` and the like.
static PYTHON_WRITES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r#"\bopen\s*\([^)]*?,\s*(mode\s*=\s*)?['"][^'"]*[wax+][^'"]*['"]"#,
        r"\.(write_text|write_bytes|touch|mkdir|rename|replace|symlink_to|hardlink_to|chmod|lchmod)\s*\(",
        r"\bos\.(rename|renames|replace|mkdir|makedirs|chmod|chown|lchown|symlink|link|truncate|utime|mkfifo|mknod)\b",
        r"\bshutil\.(copy\w*|chown|make_archive|unpack_archive)\b",
        r"\.to_(csv|excel|parquet|json|pickle|sql|feather|hdf|html|latex|markdown|xml|stata|clipboard)\s*\(",
        r"\.(savefig|save|tofile|extractall|extract)\s*\(",
        r"\bnp\.save\w*\s*\(",
    ]
    .iter()
    .map(|source| pattern(source))
    .collect()
});
/// `open(path, mode)` with a mode that is a variable, not a literal or a keyword argument.
static PYTHON_OPEN_WITH_VARIABLE_MODE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\bopen\s*\(\s*[^,)]+,\s*([A-Za-z_])"));
/// A `mode=` argument; whether it is a plain read literal is decided by the text after it.
static PYTHON_MODE_ARGUMENT: LazyLock<Regex> = LazyLock::new(|| pattern(r"\bmode\s*=(\s*)"));
static PLAIN_READ_MODE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"^['"]r?b?t?['"]"#));
static NODE_DYNAMIC: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"\beval\s*\(|\bnew\s+Function\b|\bFunction\s*\(|\brequire\s*\(\s*[^'"\s)]|\bimport\s*\(\s*[^'"\s)]|\bvm\b"#,
    )
});
static NODE_SUBPROCESS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\bchild_process\b|\bworker_threads\b|\bprocess\.(kill|dlopen|binding)\b|\bDeno\.(run|Command)\b|\bBun\.spawn",
    )
});
static NODE_NETWORK: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"\bfetch\s*\(|\bWebSocket\b|\baxios\b|\bundici\b|XMLHttpRequest|['"](node:)?(https?|net|dgram|tls|http2|dns)['"]"#,
    )
});
static NODE_DELETES: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\b(rm|rmSync|rmdir|rmdirSync|unlink|unlinkSync)\s*\(|\brimraf\b"));
static NODE_WRITES: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\b(writeFile|writeFileSync|appendFile|appendFileSync|copyFile|copyFileSync|cp|cpSync|rename|renameSync|mkdir|mkdirSync|mkdtemp\w*|chmod\w*|chown\w*|symlink\w*|link|linkSync|truncate\w*|utimes\w*|createWriteStream|open|openSync)\s*\(",
    )
});
/// A `.write(` call, unless it prints to standard output or error (checked on the text before it).
static WRITE_CALL: LazyLock<Regex> = LazyLock::new(|| pattern(r"\.write\s*\("));
/// A string that names a path outside the working folder: absolute, home or a parent.
static OUTSIDE_LITERAL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"['"`](/[^'"`\s]+|~[^'"`]*|[A-Za-z]:\\[^'"`]*|(\.\./|[^'"`]*/\.\./)[^'"`]*|\.\.)['"`]"#,
    )
});
static PYTHON_ENVIRONMENT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\b(os\.environ|getenv|expanduser|Path\.home|home\s*\(\s*\))"));
static NODE_ENVIRONMENT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\bprocess\.env\b|\bhomedir\s*\("));
/// Names that hold credentials.
pub(super) static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(^|/)(\.env|\.ssh|\.aws|\.gnupg|\.netrc|\.npmrc|\.pypirc|\.kube|\.docker|id_(rsa|ed25519|ecdsa|dsa)|[^/]*\.(pem|key|p12|pfx|kdbx)|[^/]*(secret|credential|password|token))",
    )
});
static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s+"));
static PYTHON_IMPORT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?:^|[;\n])\s*(?:from\s+([\w.]+)\s+import\b|import\s+([\w.]+(?:\s+as\s+\w+)?(?:\s*,\s*[\w.]+(?:\s+as\s+\w+)?)*))",
    )
});
static NODE_IMPORT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"\brequire\s*\(\s*['"]([^'"]+)['"]\s*\)|\bfrom\s+['"]([^'"]+)['"]|\bimport\s+['"]([^'"]+)['"]|\bimport\s*\(\s*['"]([^'"]+)['"]\s*\)"#,
    )
});

/// Whether any match of `pattern` in `code` satisfies `accept`. Starts are tried one by one, as a
/// regular expression with a lookaround would try them.
fn any_match(pattern: &Regex, code: &str, accept: impl Fn(&Captures<'_>) -> bool) -> bool {
    let mut at = 0;
    while let Some(captures) = pattern.captures_at(code, at) {
        if accept(&captures) {
            return true;
        }
        let Some(start) = captures.get(0).map(|found| found.start()) else {
            return false;
        };
        at = start + code[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// `open(path, mode)` whose mode is a variable (a name that is not a keyword argument).
fn opens_with_variable_mode(code: &str) -> bool {
    const KEYWORDS: &[&str] = &["encoding", "errors", "newline", "buffering", "closefd"];
    any_match(&PYTHON_OPEN_WITH_VARIABLE_MODE, code, |captures| {
        captures.get(1).is_some_and(|name| {
            !KEYWORDS
                .iter()
                .any(|keyword| code[name.start()..].starts_with(keyword))
        })
    })
}

/// `mode=` followed by anything but a plain read literal. Whitespace after the `=` always counts,
/// as in the TypeScript this was ported from: a conservative reading.
fn has_non_read_mode(code: &str) -> bool {
    any_match(&PYTHON_MODE_ARGUMENT, code, |captures| {
        let Some(space) = captures.get(1) else {
            return false;
        };
        !space.as_str().is_empty() || !PLAIN_READ_MODE.is_match(&code[space.end()..])
    })
}

fn writes_through_call(code: &str, printing: [&str; 2]) -> bool {
    any_match(&WRITE_CALL, code, |captures| {
        let start = captures.get(0).map_or(0, |found| found.start());
        !printing
            .iter()
            .any(|stream| code[..start].ends_with(stream))
    })
}

fn python_modules(code: &str) -> Vec<String> {
    let mut modules = Vec::new();
    for captures in PYTHON_IMPORT.captures_iter(code) {
        let names = captures
            .get(1)
            .or_else(|| captures.get(2))
            .map_or("", |found| found.as_str());
        for name in names.split(',') {
            let root = name
                .split_whitespace()
                .next()
                .and_then(|name| name.split('.').next())
                .unwrap_or_default();
            if !root.is_empty() {
                modules.push(root.to_owned());
            }
        }
    }
    modules
}

fn node_modules(code: &str) -> Vec<String> {
    let mut modules = Vec::new();
    for captures in NODE_IMPORT.captures_iter(code) {
        let name = (1..=4)
            .find_map(|group| captures.get(group))
            .map_or("", |found| found.as_str());
        let name = name.strip_prefix("node:").unwrap_or(name);
        if !name.is_empty() {
            modules.push(name.to_owned());
        }
    }
    modules
}

/// Whether a string in the code names a path outside `cwd`.
fn names_outside(code: &str, cwd: Option<&str>) -> bool {
    for captures in OUTSIDE_LITERAL.captures_iter(code) {
        let path = captures.get(1).map_or("", |found| found.as_str());
        if let Some(cwd) = cwd
            && path.starts_with('/')
            && normalize(path).starts_with(&format!("{cwd}/"))
        {
            continue;
        }
        if matches!(path, "/dev/null" | "/dev/stdout" | "/dev/stderr") {
            continue;
        }
        return true;
    }
    let spaced: String = code
        .chars()
        .map(|c| {
            if matches!(c, '"' | '\'' | '`') {
                ' '
            } else {
                c
            }
        })
        .collect();
    CREDENTIAL.is_match(&WHITESPACE.replace_all(&spaced, "/"))
}

/// Where the code of a scan came from.
pub(super) struct ScanSource<'a> {
    /// The file it was read from; absent for inline code.
    pub(super) path: Option<&'a str>,
    /// Whether the whole text was available to scan.
    pub(super) known: bool,
    pub(super) cwd: Option<&'a str>,
}

/// Scans one piece of code.
pub(super) fn scan_script(
    language: ScriptLanguage,
    code: &str,
    source: &ScanSource<'_>,
) -> ScriptEffects {
    let python = language == ScriptLanguage::Python;
    let mut modules: Vec<String> = if python {
        python_modules(code)
    } else {
        node_modules(code)
    }
    .into_iter()
    .filter(|module| {
        if python {
            !PYTHON_READ_ONLY_MODULES.contains(&module.as_str()) && !PYTHON_NETWORK.is_match(module)
        } else {
            !NODE_READ_ONLY_MODULES.contains(&module.as_str())
                && !NODE_NETWORK.is_match(&format!("'{module}'"))
        }
    })
    .collect();
    let mut seen = BTreeSet::new();
    modules.retain(|module| seen.insert(module.clone()));
    let writes = if python {
        PYTHON_WRITES.iter().any(|pattern| pattern.is_match(code))
            || opens_with_variable_mode(code)
            || has_non_read_mode(code)
            || writes_through_call(code, ["sys.stdout", "sys.stderr"])
    } else {
        NODE_WRITES.is_match(code)
            || writes_through_call(code, ["process.stdout", "process.stderr"])
    };
    let environment = if python {
        &PYTHON_ENVIRONMENT
    } else {
        &NODE_ENVIRONMENT
    };
    ScriptEffects {
        language,
        path: source.path.map(str::to_owned),
        lines: u32::try_from(code.split('\n').count()).unwrap_or(u32::MAX),
        known: source.known,
        writes,
        deletes: if python {
            &PYTHON_DELETES
        } else {
            &NODE_DELETES
        }
        .is_match(code),
        network: if python {
            &PYTHON_NETWORK
        } else {
            &NODE_NETWORK
        }
        .is_match(code),
        subprocess: if python {
            &PYTHON_SUBPROCESS
        } else {
            &NODE_SUBPROCESS
        }
        .is_match(code),
        dynamic_code: if python {
            &PYTHON_DYNAMIC
        } else {
            &NODE_DYNAMIC
        }
        .is_match(code),
        outside_folder: names_outside(code, source.cwd) || environment.is_match(code),
        modules,
    }
}

/// Whether a scanned script only reads inside the working folder.
pub(super) fn script_reads_only(script: &ScriptEffects) -> bool {
    script.known
        && !script.writes
        && !script.deletes
        && !script.network
        && !script.subprocess
        && !script.dynamic_code
        && !script.outside_folder
        && script.modules.is_empty()
}

fn language_of(name: &str) -> Option<ScriptLanguage> {
    let python = name == "python"
        || name
            .strip_prefix("python3")
            .is_some_and(|rest| rest.is_empty() || is_minor_version(rest));
    if python {
        Some(ScriptLanguage::Python)
    } else if matches!(name, "node" | "nodejs") {
        Some(ScriptLanguage::Node)
    } else {
        None
    }
}

/// `.12` in `python3.12`.
fn is_minor_version(text: &str) -> bool {
    text.strip_prefix('.')
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

/// Whether a path names something outside the working folder: absolute, home or with `..`.
pub(super) fn reaches_outside(text: &str) -> bool {
    text.starts_with('/') || text.starts_with('~') || text.split('/').any(|part| part == "..")
}

/// The code a `python`/`node` command runs (inline with `-c`/`-e`, or the script file it names)
/// and the words after it.
pub(super) fn command_script<'a>(
    words: &'a [Word],
    scripts: &[ScriptText],
    cwd: Option<&str>,
) -> Option<(ScriptEffects, &'a [Word])> {
    let language = language_of(&program_name(words.first()))?;
    let harmless = if language == ScriptLanguage::Python {
        PYTHON_OPTIONS
    } else {
        NODE_OPTIONS
    };
    let mut index = 1;
    while words
        .get(index)
        .is_some_and(|w| harmless.contains(&w.text.as_str()))
    {
        index += 1;
    }
    let option = words.get(index).map_or("", |w| w.text.as_str());
    let inline = if language == ScriptLanguage::Python {
        "-c"
    } else {
        "-e"
    };
    if option == inline {
        let code = words.get(index + 1)?;
        if code.dynamic {
            return None;
        }
        let source = ScanSource {
            path: None,
            known: true,
            cwd,
        };
        return Some((
            scan_script(language, &code.text, &source),
            words.get(index + 2..).unwrap_or_default(),
        ));
    }
    let operand = words.get(index)?;
    if operand.text.starts_with('-') {
        return None;
    }
    let file = scripts
        .iter()
        .find(|script| script.path == operand.text || format!("./{}", script.path) == operand.text);
    let known = file.is_some_and(|file| !file.truncated)
        && !operand.dynamic
        && !operand.glob
        && !reaches_outside(&operand.text);
    let source = ScanSource {
        path: Some(&operand.text),
        known,
        cwd,
    };
    Some((
        scan_script(
            language,
            file.map_or("", |file| file.text.as_str()),
            &source,
        ),
        words.get(index + 1..).unwrap_or_default(),
    ))
}
