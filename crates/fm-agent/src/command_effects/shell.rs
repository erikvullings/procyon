//! Reading a shell line as words: quotes, separators, redirections, wrappers and home expansion.
//! The words are only what the classifier needs; this is not a shell.

/// Programs whose every operand is a path they delete or move.
pub(super) const REMOVERS: &[&str] = &[
    "rm",
    "rmdir",
    "unlink",
    "shred",
    "srm",
    "trash",
    "mv",
    "del",
    "erase",
    "rd",
    "remove-item",
    "ri",
    "move-item",
];
/// Programs that run as another user.
pub(super) const PRIVILEGE: &[&str] = &["sudo", "doas", "su", "pkexec", "runas"];
/// Programs that run another program given as their arguments.
pub(super) const WRAPPERS: &[&str] = &[
    "command",
    "builtin",
    "exec",
    "nice",
    "nohup",
    "time",
    "env",
    "timeout",
    "caffeinate",
];
/// Programs that fetch a URL.
pub(super) const DOWNLOADERS: &[&str] = &[
    "curl",
    "wget",
    "fetch",
    "iwr",
    "invoke-webrequest",
    "irm",
    "invoke-restmethod",
];
/// Programs that run the code they are given.
pub(super) const INTERPRETERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "python",
    "python3",
    "perl",
    "ruby",
    "node",
    "pwsh",
    "powershell",
    "iex",
    "invoke-expression",
];
/// Shells that run the text after `-c`.
pub(super) const SHELLS_WITH_C: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish"];
/// Redirection targets that write nowhere.
pub(super) const HARMLESS_DEVICES: &[&str] = &[
    "/dev/null",
    "/dev/stdout",
    "/dev/stderr",
    "/dev/tty",
    "/dev/zero",
];

/// One shell word: its text, and whether it held something only the shell can resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Word {
    pub(super) text: String,
    /// A variable other than `$HOME`, a command substitution, a backtick or `~user`.
    pub(super) dynamic: bool,
    /// An unquoted `*`, `?` or `[`.
    pub(super) glob: bool,
}

impl Word {
    /// A plain word, as if the person had typed it without anything the shell resolves.
    pub(super) fn plain(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            dynamic: false,
            glob: false,
        }
    }
}

/// A simple command, with the redirections written in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Simple {
    pub(super) words: Vec<Word>,
    pub(super) redirects: Vec<Word>,
    /// Whether its output is piped into the next command.
    pub(super) piped_out: bool,
}

/// A line read as simple commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Parsed {
    pub(super) commands: Vec<Simple>,
    /// Whether the line holds nothing but words: no separator, grouping, redirection or
    /// substitution outside single quotes. A command line like that is one command and nothing
    /// else.
    pub(super) words_only: bool,
}

fn is_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// Whether `text` starts with a Windows drive (`C:`).
pub(super) fn starts_with_drive(text: &str) -> bool {
    let mut characters = text.chars();
    characters.next().is_some_and(|c| c.is_ascii_alphabetic()) && characters.next() == Some(':')
}

/// Whether `text` is an absolute path on Unix or on a Windows drive.
pub(super) fn is_absolute(text: &str) -> bool {
    text.starts_with('/') || {
        let mut characters = text.chars();
        characters.next().is_some_and(|c| c.is_ascii_alphabetic())
            && characters.next() == Some(':')
            && matches!(characters.next(), Some('/' | '\\'))
    }
}

/// How many characters of `$HOME` / `${HOME}` start at `rest`, or 0.
fn home_variable_len(rest: &[char]) -> usize {
    if rest.first() != Some(&'$') {
        return 0;
    }
    let braced: Vec<char> = "{HOME}".chars().collect();
    if rest.get(1..7) == Some(braced.as_slice()) {
        return 7;
    }
    let plain: Vec<char> = "HOME".chars().collect();
    if rest.get(1..5) == Some(plain.as_slice())
        && !rest.get(5).copied().is_some_and(is_word_character)
    {
        return 5;
    }
    0
}

/// How many characters of `~name` start at `rest`, or 0.
fn tilde_user_len(rest: &[char]) -> usize {
    if rest.first() != Some(&'~') {
        return 0;
    }
    match rest.get(1) {
        Some(&c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return 0,
    }
    1 + rest[1..]
        .iter()
        .take_while(|&&c| is_word_character(c) || c == '.' || c == '-')
        .count()
}

#[derive(Default)]
struct Builder {
    commands: Vec<Simple>,
    words: Vec<Word>,
    redirects: Vec<Word>,
    text: Option<String>,
    dynamic: bool,
    glob: bool,
    redirect_next: bool,
}

impl Builder {
    fn end_word(&mut self) {
        let Some(text) = self.text.take() else {
            return;
        };
        let word = Word {
            text,
            dynamic: self.dynamic,
            glob: self.glob,
        };
        if self.redirect_next {
            self.redirects.push(word);
        } else {
            self.words.push(word);
        }
        self.redirect_next = false;
        self.dynamic = false;
        self.glob = false;
    }

    fn end_command(&mut self, piped_out: bool) {
        self.end_word();
        if !self.words.is_empty() || !self.redirects.is_empty() {
            self.commands.push(Simple {
                words: std::mem::take(&mut self.words),
                redirects: std::mem::take(&mut self.redirects),
                piped_out,
            });
        }
    }

    fn push(&mut self, text: &str) {
        self.text.get_or_insert_with(String::new).push_str(text);
    }
}

/// Splits `line` into simple commands, or `None` when a quote is left open. `$HOME`, `${HOME}`
/// and a leading `~` become `home` when it is known. A newline separates commands like `;`.
pub(super) fn parse(line: &str, home: Option<&str>) -> Option<Parsed> {
    let chars: Vec<char> = line.chars().collect();
    let mut builder = Builder::default();
    let mut words_only = true;
    let mut quote: Option<char> = None;
    let mut index = 0;
    while index < chars.len() {
        let character = chars[index];
        let rest = &chars[index..];
        if quote == Some('\'') {
            if character == '\'' {
                quote = None;
            } else {
                builder.push(&character.to_string());
            }
            index += 1;
            continue;
        }
        // A Windows path keeps its backslashes (`C:\Users`); elsewhere a backslash escapes.
        if character == '\\' && builder.text.as_deref().is_some_and(starts_with_drive) {
            builder.push("\\");
            index += 1;
            continue;
        }
        if character == '\\' && quote.is_none() {
            match chars.get(index + 1) {
                Some(escaped) => builder.push(&escaped.to_string()),
                None => builder.push(""),
            }
            index += 2;
            continue;
        }
        if character == '$' || character == '`' {
            words_only = false;
            let variable = home_variable_len(rest);
            match home {
                Some(home) if variable > 0 => {
                    builder.push(home);
                    index += variable;
                }
                _ => {
                    builder.dynamic = true;
                    builder.push(&character.to_string());
                    index += 1;
                }
            }
            continue;
        }
        if quote == Some('"') {
            if character == '"' {
                quote = None;
            } else {
                builder.push(&character.to_string());
            }
            index += 1;
            continue;
        }
        if character == '"' || character == '\'' {
            quote = Some(character);
            builder.push("");
            index += 1;
            continue;
        }
        if character == '~' && builder.text.is_none() {
            let user = tilde_user_len(rest);
            if user > 0 {
                builder.dynamic = true;
                builder.push(&rest[..user].iter().collect::<String>());
                index += user;
            } else if let Some(home) = home {
                builder.push(home);
                index += 1;
            } else {
                builder.dynamic = true;
                builder.push("~");
                index += 1;
            }
            continue;
        }
        if character == '\n' || character == '\r' {
            words_only = false;
            builder.end_command(false);
        } else if character.is_whitespace() {
            builder.end_word();
        } else if character == '|' {
            words_only = false;
            let doubled = rest.get(1) == Some(&'|');
            builder.end_command(!doubled);
            if doubled {
                index += 1;
            }
        } else if matches!(character, ';' | '&' | '(' | ')') {
            words_only = false;
            builder.end_command(false);
            if character == '&' && rest.get(1) == Some(&'&') {
                index += 1;
            }
        } else if character == '{' || character == '}' {
            words_only = false;
            if builder.text.is_none() {
                builder.end_command(false);
            } else {
                builder.push(&character.to_string());
            }
        } else if character == '>' || character == '<' {
            // `2>file`, `&>file`, `>>file`, `>|file`: the next word is where it goes.
            words_only = false;
            if builder
                .text
                .as_deref()
                .is_some_and(|text| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()))
            {
                builder.text = None;
            }
            builder.end_word();
            while matches!(chars.get(index + 1), Some('>' | '|' | '&')) {
                index += 1;
            }
            if character == '>' {
                builder.redirect_next = true;
            }
        } else {
            if matches!(character, '*' | '?' | '[') {
                builder.glob = true;
            }
            builder.push(&character.to_string());
        }
        index += 1;
    }
    if quote.is_some() {
        return None;
    }
    builder.end_command(false);
    Some(Parsed {
        commands: builder.commands,
        words_only,
    })
}

/// `path` with `.` and `..` resolved, no trailing `/`, `\` read as `/` on a Windows drive.
pub(super) fn normalize(path: &str) -> String {
    let windows = {
        let mut characters = path.chars();
        characters.next().is_some_and(|c| c.is_ascii_alphabetic()) && characters.next() == Some(':')
    };
    let unified = if windows {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let drive = if windows { &unified[..2] } else { "" };
    let mut parts: Vec<&str> = Vec::new();
    for part in unified[drive.len()..].split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    format!("{drive}/{}", parts.join("/"))
}

/// The program a word names: lower case, without its folder and `.exe`.
pub(super) fn program_name(word: Option<&Word>) -> String {
    let name = word.map_or_else(String::new, |word| word.text.to_lowercase());
    let name = name.rsplit('/').next().unwrap_or_default();
    name.strip_suffix(".exe").unwrap_or(name).to_owned()
}

fn is_assignment(text: &str) -> bool {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    for character in characters {
        if character == '=' {
            return true;
        }
        if !is_word_character(character) {
            return false;
        }
    }
    false
}

/// `^\d+[smhd]?$`: a value such as `nice -n 5` or `timeout 10s`.
fn is_duration(text: &str) -> bool {
    let digits = text.trim_end_matches(['s', 'm', 'h', 'd']);
    let suffix = text.len() - digits.len();
    suffix <= 1 && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

/// The words after a wrapper such as `nice -n 5` or `env FOO=1`, starting at the real program.
pub(super) fn unwrap(words: &[Word]) -> &[Word] {
    let mut index = 0;
    while index < words.len() {
        let word = &words[index];
        let name = program_name(Some(word));
        if is_assignment(&word.text) {
            index += 1;
        } else if WRAPPERS.contains(&name.as_str()) {
            index += 1;
            // Options of the wrapper, and `timeout`'s duration.
            while words.get(index).is_some_and(|w| w.text.starts_with('-')) {
                index += 1;
            }
            if words.get(index).is_some_and(|w| is_duration(&w.text)) {
                index += 1;
            }
        } else {
            break;
        }
    }
    &words[index..]
}

/// `^\/[a-z?]$` (case-insensitive): a Windows-style option such as `/s`.
fn is_slash_option(text: &str) -> bool {
    let mut characters = text.chars();
    characters.next() == Some('/')
        && characters
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '?')
        && characters.next().is_none()
}

/// Splits arguments into options and operands; everything after `--` is an operand.
pub(super) fn operands_of(args: &[Word]) -> (Vec<&str>, Vec<&Word>) {
    let mut options = Vec::new();
    let mut operands = Vec::new();
    let mut ended = false;
    for arg in args {
        if !ended && arg.text == "--" {
            ended = true;
        } else if !ended
            && arg.text.chars().count() > 1
            && (arg.text.starts_with('-') || is_slash_option(&arg.text))
        {
            options.push(arg.text.as_str());
        } else {
            operands.push(arg);
        }
    }
    (options, operands)
}
