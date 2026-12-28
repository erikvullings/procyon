//! Parses what a launch asks Procyon to open (task 0540): the command line
//! `procyon [--new-window] [--left PATH] [--right PATH] [--select FILE] [PATH…]` and the
//! `procyon://open?path=…` deep link. Purely textual; [`crate::launch`] turns it into locations.

use percent_encoding::percent_decode_str;
use thiserror::Error;

/// The scheme of the deep link other applications use.
pub(crate) const DEEP_LINK_PREFIX: &str = "procyon://";

/// What one launch asks for, still as the text that was typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LaunchArgs {
    pub(crate) new_window: bool,
    /// Folders for the first pane.
    pub(crate) left: Vec<String>,
    /// Folders for the second pane.
    pub(crate) right: Vec<String>,
    /// Files to show with the cursor on them.
    pub(crate) select: Vec<String>,
    /// Folders (or files) for the active pane.
    pub(crate) paths: Vec<String>,
    /// Came from a `procyon://` link, so another application wrote it and a remote location
    /// needs the user's consent before connecting.
    pub(crate) untrusted: bool,
    /// `--data-dir`: the portable data folder. Read at startup, never from a link.
    pub(crate) data_dir: Option<String>,
}

impl LaunchArgs {
    /// Whether there is nothing to open (a plain launch).
    pub(crate) fn is_empty(&self) -> bool {
        self.left.is_empty()
            && self.right.is_empty()
            && self.select.is_empty()
            && self.paths.is_empty()
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum LaunchArgsError {
    #[error("{0} needs a value")]
    MissingValue(&'static str),
    #[error("unknown option {0}")]
    UnknownOption(String),
    #[error("unsupported link: {0}")]
    UnsupportedLink(String),
}

/// Parses the arguments after the program name.
pub(crate) fn parse<I>(args: I) -> Result<LaunchArgs, LaunchArgsError>
where
    I: IntoIterator<Item = String>,
{
    let mut parsed = LaunchArgs::default();
    let mut args = args.into_iter();
    let mut options_ended = false;
    while let Some(arg) = args.next() {
        if arg.starts_with(DEEP_LINK_PREFIX) {
            parsed.merge(parse_deep_link(&arg)?);
            continue;
        }
        if options_ended || !arg.starts_with('-') {
            if !arg.is_empty() {
                parsed.paths.push(arg);
            }
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        let mut value = |option: &'static str| {
            inline
                .clone()
                .or_else(|| args.next())
                .filter(|value| !value.is_empty())
                .ok_or(LaunchArgsError::MissingValue(option))
        };
        match name {
            "--" => options_ended = true,
            "--new-window" => parsed.new_window = true,
            "--data-dir" => parsed.data_dir = Some(value("--data-dir")?),
            "--left" => parsed.left.push(value("--left")?),
            "--right" => parsed.right.push(value("--right")?),
            "--select" => parsed.select.push(value("--select")?),
            // Finder adds a process serial number to a bundle it launches on old macOS.
            _ if name.starts_with("-psn_") => {}
            _ => return Err(LaunchArgsError::UnknownOption(arg.clone())),
        }
    }
    Ok(parsed)
}

/// Parses `procyon://open?path=…`, with the optional `left`, `right`, `select` and `newWindow`
/// parameters. Each path parameter may repeat.
pub(crate) fn parse_deep_link(link: &str) -> Result<LaunchArgs, LaunchArgsError> {
    let unsupported = || LaunchArgsError::UnsupportedLink(link.to_owned());
    let rest = link
        .strip_prefix(DEEP_LINK_PREFIX)
        .ok_or_else(unsupported)?;
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    if action.trim_end_matches('/') != "open" {
        return Err(unsupported());
    }
    let mut parsed = LaunchArgs {
        untrusted: true,
        ..LaunchArgs::default()
    };
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = percent_decode_str(value)
            .decode_utf8()
            .map_err(|_| unsupported())?
            .into_owned();
        if key == "newWindow" {
            parsed.new_window = value != "false";
            continue;
        }
        if value.is_empty() {
            continue;
        }
        match key {
            "path" => parsed.paths.push(value),
            "left" => parsed.left.push(value),
            "right" => parsed.right.push(value),
            "select" => parsed.select.push(value),
            _ => return Err(unsupported()),
        }
    }
    Ok(parsed)
}

impl LaunchArgs {
    fn merge(&mut self, other: Self) {
        self.new_window |= other.new_window;
        self.untrusted |= other.untrusted;
        self.left.extend(other.left);
        self.right.extend(other.right);
        self.select.extend(other.select);
        self.paths.extend(other.paths);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_all(args: &[&str]) -> Result<LaunchArgs, LaunchArgsError> {
        parse(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn no_arguments_ask_for_nothing() {
        let parsed = parse_all(&[]).expect("parses");
        assert!(parsed.is_empty());
        assert!(!parsed.new_window);
    }

    #[test]
    fn reads_every_option_and_positional_paths() {
        let parsed = parse_all(&[
            "--new-window",
            "--left",
            "src",
            "--right=docs",
            "--select",
            "a.txt",
            "one",
            "two",
        ])
        .expect("parses");
        assert_eq!(
            parsed,
            LaunchArgs {
                data_dir: None,
                new_window: true,
                left: vec!["src".into()],
                right: vec!["docs".into()],
                select: vec!["a.txt".into()],
                paths: vec!["one".into(), "two".into()],
                untrusted: false,
            }
        );
    }

    #[test]
    fn a_double_dash_makes_the_rest_paths() {
        let parsed = parse_all(&["--", "--left"]).expect("parses");
        assert_eq!(parsed.paths, vec!["--left".to_owned()]);
    }

    #[test]
    fn rejects_a_missing_value_and_an_unknown_option() {
        assert_eq!(
            parse_all(&["--left"]),
            Err(LaunchArgsError::MissingValue("--left"))
        );
        assert_eq!(
            parse_all(&["--frobnicate"]),
            Err(LaunchArgsError::UnknownOption("--frobnicate".into()))
        );
    }

    #[test]
    fn a_deep_link_is_decoded_and_untrusted() {
        let parsed =
            parse_all(&["procyon://open?path=%2Fsrv%2Fmy%20files&newWindow=true"]).expect("parses");
        assert_eq!(parsed.paths, vec!["/srv/my files".to_owned()]);
        assert!(parsed.new_window);
        assert!(parsed.untrusted);
    }

    #[test]
    fn a_link_for_anything_but_opening_is_refused() {
        for link in ["procyon://delete?path=x", "procyon://open?command=rm"] {
            assert!(matches!(
                parse_deep_link(link),
                Err(LaunchArgsError::UnsupportedLink(_))
            ));
        }
    }
}
