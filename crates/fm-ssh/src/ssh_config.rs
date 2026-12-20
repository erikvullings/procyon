//! Reading `~/.ssh/config` (task 0505).
//!
//! Pure text in, resolved hosts out: no file access (an [`IncludeLoader`] supplies `Include`d
//! files), so the caller decides what may be read and tests need no files.
//!
//! Follows OpenSSH where it matters for an importer: the first value found for an option wins,
//! so a specific `Host` block placed before `Host *` overrides its defaults; `IdentityFile` and
//! `CertificateFile` accumulate; patterns support `*`, `?` and `!negation`; `Match` blocks are
//! skipped (their conditions need the connection); a host is importable only when its alias is
//! a plain name, not a pattern.

/// What `Include` resolves to: the text of every file matching the (already `~`-expanded by the
/// caller if wanted) pattern, in order. Unreadable or missing files are simply absent.
pub type IncludeLoader<'a> = &'a dyn Fn(&str) -> Vec<String>;

/// Deepest `Include` nesting followed (OpenSSH allows 16).
const MAX_INCLUDE_DEPTH: usize = 8;

/// One importable host, with every matching block already applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshConfigHost {
    /// The `Host` alias, which is also what `ssh <alias>` takes.
    pub alias: String,
    /// `HostName`; the alias itself when absent.
    pub host_name: Option<String>,
    /// `User`.
    pub user: Option<String>,
    /// `Port`.
    pub port: Option<u16>,
    /// `IdentityFile` paths in order, `~` unexpanded.
    pub identity_files: Vec<String>,
    /// `CertificateFile` paths in order.
    pub certificate_files: Vec<String>,
    /// `ProxyJump`, as written (`user@host:port` entries separated by commas), or `None` for
    /// `none` and when absent.
    pub proxy_jump: Option<String>,
    /// `IdentitiesOnly yes`.
    pub identities_only: bool,
}

impl SshConfigHost {
    /// The host to dial.
    #[must_use]
    pub fn target_host(&self) -> &str {
        self.host_name.as_deref().unwrap_or(&self.alias)
    }
}

#[derive(Debug, Default)]
struct Block {
    /// `None` for the lines before any `Host` (they apply to every host).
    patterns: Option<Vec<String>>,
    options: Vec<(String, String)>,
}

/// Parses `text` and returns every concrete host in file order, deduplicated by alias.
#[must_use]
pub fn parse_ssh_config(text: &str, include: IncludeLoader<'_>) -> Vec<SshConfigHost> {
    let mut blocks = vec![Block::default()];
    collect(text, include, 0, &mut blocks);

    let mut aliases: Vec<String> = Vec::new();
    for block in &blocks {
        for pattern in block.patterns.iter().flatten() {
            if !is_pattern(pattern) && !aliases.contains(pattern) {
                aliases.push(pattern.clone());
            }
        }
    }
    aliases
        .into_iter()
        .map(|alias| resolve(&alias, &blocks))
        .collect()
}

fn collect(text: &str, include: IncludeLoader<'_>, depth: usize, blocks: &mut Vec<Block>) {
    // `Match` blocks never apply: options inside one are dropped until the next `Host`.
    let mut skipping = false;
    for line in text.lines() {
        let Some((keyword, value)) = split_line(line) else {
            continue;
        };
        match keyword.as_str() {
            "host" => {
                skipping = false;
                blocks.push(Block {
                    patterns: Some(words(&value)),
                    options: Vec::new(),
                });
            }
            "match" => skipping = true,
            "include" if !skipping => {
                if depth >= MAX_INCLUDE_DEPTH {
                    continue;
                }
                for pattern in words(&value) {
                    for included in include(&pattern) {
                        collect(&included, include, depth + 1, blocks);
                    }
                }
            }
            _ if skipping => {}
            _ => {
                if let Some(block) = blocks.last_mut() {
                    block.options.push((keyword, value));
                }
            }
        }
    }
}

fn resolve(alias: &str, blocks: &[Block]) -> SshConfigHost {
    let mut host = SshConfigHost {
        alias: alias.to_owned(),
        ..SshConfigHost::default()
    };
    let (mut seen_host, mut seen_user, mut seen_port, mut seen_jump, mut seen_only) =
        (false, false, false, false, false);
    for block in blocks {
        let applies = match &block.patterns {
            None => true,
            Some(patterns) => matches_patterns(patterns, alias),
        };
        if !applies {
            continue;
        }
        for (keyword, value) in &block.options {
            let first = words(value).into_iter().next().unwrap_or_default();
            match keyword.as_str() {
                "hostname" if !seen_host => {
                    seen_host = true;
                    host.host_name = Some(first.replace("%h", alias));
                }
                "user" if !seen_user => {
                    seen_user = true;
                    host.user = Some(first);
                }
                "port" if !seen_port => {
                    seen_port = true;
                    host.port = first.parse().ok();
                }
                "proxyjump" if !seen_jump => {
                    seen_jump = true;
                    host.proxy_jump =
                        (!first.eq_ignore_ascii_case("none") && !first.is_empty()).then_some(first);
                }
                "identitiesonly" if !seen_only => {
                    seen_only = true;
                    host.identities_only = first.eq_ignore_ascii_case("yes");
                }
                "identityfile" if !first.is_empty() && !first.eq_ignore_ascii_case("none") => {
                    host.identity_files.push(first);
                }
                "certificatefile" if !first.is_empty() && !first.eq_ignore_ascii_case("none") => {
                    host.certificate_files.push(first);
                }
                _ => {}
            }
        }
    }
    host
}

/// A line's lower-cased keyword and its value (`Key value`, `Key=value`, `Key = value`).
fn split_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let split = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let keyword = line[..split].to_ascii_lowercase();
    let value = line[split..]
        .trim_start_matches(|c: char| c.is_whitespace() || c == '=')
        .trim();
    Some((keyword, value.to_owned()))
}

/// Splits on whitespace, honouring double quotes and dropping a trailing `# comment`.
fn words(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in value.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '#' if !quoted && !started => break,
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

fn is_pattern(pattern: &str) -> bool {
    pattern.contains(['*', '?', '!'])
}

/// OpenSSH rule: some positive pattern matches and no negated pattern does.
fn matches_patterns(patterns: &[String], alias: &str) -> bool {
    let mut matched = false;
    for pattern in patterns {
        if let Some(negated) = pattern.strip_prefix('!') {
            if glob(negated, alias) {
                return false;
            }
        } else if glob(pattern, alias) {
            matched = true;
        }
    }
    matched
}

fn glob(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|skip| go(rest, &t[skip..])),
            Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
            Some((c, rest)) => t
                .split_first()
                .is_some_and(|(first, tail)| first.eq_ignore_ascii_case(c) && go(rest, tail)),
        }
    }
    go(
        &pattern.chars().collect::<Vec<_>>(),
        &text.chars().collect::<Vec<_>>(),
    )
}

/// Splits a `ProxyJump` value into its hops (`user@host:port`, comma separated).
#[must_use]
pub fn proxy_jump_hops(value: &str) -> Vec<SshJumpHop> {
    value
        .split(',')
        .filter_map(|hop| {
            let hop = hop.trim().trim_start_matches("ssh://");
            if hop.is_empty() {
                return None;
            }
            let (user, rest) = match hop.split_once('@') {
                Some((user, rest)) => (Some(user.to_owned()), rest),
                None => (None, hop),
            };
            let (host, port) = match rest.rsplit_once(':') {
                Some((host, port)) if port.parse::<u16>().is_ok() => {
                    (host.to_owned(), port.parse().ok())
                }
                _ => (rest.to_owned(), None),
            };
            Some(SshJumpHop { user, host, port })
        })
        .collect()
}

/// One `ProxyJump` hop. `host` is an alias from the same config or a real host name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshJumpHop {
    /// `user@` part, if any.
    pub user: Option<String>,
    /// Host or alias.
    pub host: String,
    /// `:port` part, if any.
    pub port: Option<u16>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_includes(_: &str) -> Vec<String> {
        Vec::new()
    }

    fn parse(text: &str) -> Vec<SshConfigHost> {
        parse_ssh_config(text, &no_includes)
    }

    #[test]
    fn reads_the_common_options() {
        let hosts = parse(
            "# my servers\nHost web\n  HostName web.example.org\n  User deploy\n  Port 2222\n  \
             IdentityFile ~/.ssh/web_ed25519\n  IdentityFile ~/.ssh/backup\n  \
             CertificateFile ~/.ssh/web_ed25519-cert.pub\n  IdentitiesOnly yes\n  ProxyJump bastion\n",
        );
        assert_eq!(
            hosts,
            vec![SshConfigHost {
                alias: "web".into(),
                host_name: Some("web.example.org".into()),
                user: Some("deploy".into()),
                port: Some(2222),
                identity_files: vec!["~/.ssh/web_ed25519".into(), "~/.ssh/backup".into()],
                certificate_files: vec!["~/.ssh/web_ed25519-cert.pub".into()],
                proxy_jump: Some("bastion".into()),
                identities_only: true,
            }]
        );
        assert_eq!(hosts[0].target_host(), "web.example.org");
    }

    #[test]
    fn the_first_value_wins_and_star_supplies_defaults() {
        let hosts = parse(
            "Host a\n  User alice\nHost b\n  HostName b.example.org\nHost *\n  User fallback\n  \
             Port 2200\n  IdentityFile ~/.ssh/id_default\nHost a\n  User ignored\n",
        );
        assert_eq!(hosts.len(), 2, "the repeated alias is listed once");
        assert_eq!(hosts[0].user.as_deref(), Some("alice"));
        assert_eq!(hosts[0].port, Some(2200));
        assert_eq!(hosts[1].user.as_deref(), Some("fallback"));
        assert_eq!(hosts[1].identity_files, vec!["~/.ssh/id_default"]);
    }

    #[test]
    fn wildcard_only_hosts_are_not_listed_but_still_apply() {
        let hosts = parse(
            "Host *.internal !secret.internal\n  User ops\nHost db.internal\n  Port 5\nHost secret.internal\n  Port 6\n",
        );
        let names: Vec<_> = hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(names, ["db.internal", "secret.internal"]);
        assert_eq!(hosts[0].user.as_deref(), Some("ops"));
        assert_eq!(hosts[1].user, None, "negated pattern");
    }

    #[test]
    fn accepts_equals_quotes_comments_and_any_keyword_case() {
        let hosts = parse(
            "host   \"my box\" other # trailing\n  hostname=10.0.0.5\n  PORT = 22 # ssh\n  ProxyJump none\n",
        );
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].alias, "my box");
        assert_eq!(hosts[0].host_name.as_deref(), Some("10.0.0.5"));
        assert_eq!(hosts[0].port, Some(22));
        assert_eq!(hosts[0].proxy_jump, None);
    }

    #[test]
    fn match_blocks_are_skipped() {
        let hosts =
            parse("Host a\n  User one\nMatch host a\n  User two\n  Port 9\nHost b\n  Port 3\n");
        assert_eq!(hosts[0].user.as_deref(), Some("one"));
        assert_eq!(hosts[0].port, None);
        assert_eq!(hosts[1].port, Some(3));
    }

    #[test]
    fn includes_are_followed_and_depth_is_bounded() {
        let loader = |pattern: &str| match pattern {
            "conf.d/*" => vec!["Host inc\n  User included\n".to_owned()],
            "loop" => vec!["Include loop\nHost looped\n".to_owned()],
            _ => Vec::new(),
        };
        let hosts = parse_ssh_config(
            "Include conf.d/*\nHost own\n  Port 1\nInclude loop\n",
            &loader,
        );
        let names: Vec<_> = hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(names[0], "inc");
        assert_eq!(hosts[0].user.as_deref(), Some("included"));
        assert!(names.contains(&"own") && names.contains(&"looped"));
    }

    #[test]
    fn proxy_jump_chains_split_into_hops() {
        let hops = proxy_jump_hops("alice@bastion:2200, inner");
        assert_eq!(
            hops,
            vec![
                SshJumpHop {
                    user: Some("alice".into()),
                    host: "bastion".into(),
                    port: Some(2200)
                },
                SshJumpHop {
                    user: None,
                    host: "inner".into(),
                    port: None
                },
            ]
        );
    }
}
