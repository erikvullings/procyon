//! Expansion of a leading `%NAME%` environment reference in a typed path.
//!
//! Windows users type `%TEMP%\work` or `%USERPROFILE%\Downloads` into an address bar. Only a
//! reference at the very start is expanded, so a path that merely contains `%` elsewhere is never
//! rewritten, and an unknown variable leaves the text untouched (so the caller reports it as the
//! path it was typed as, instead of navigating somewhere unintended).

/// Replaces a leading `%NAME%` with `lookup(NAME)`; returns `input` unchanged when it does not
/// start with a reference or the variable is unknown.
pub(crate) fn expand_leading_variable(
    input: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> String {
    let Some(after_open) = input.strip_prefix('%') else {
        return input.to_owned();
    };
    let Some((name, rest)) = after_open.split_once('%') else {
        return input.to_owned();
    };
    // `std::env::var_os` panics on an empty name, `=` or NUL, and a separator can never be part of
    // a variable name, so such text is a literal path, not a reference.
    if name.is_empty() || name.contains(['=', '\0', '/', '\\']) {
        return input.to_owned();
    }
    let Some(value) = lookup(name) else {
        return input.to_owned();
    };
    let starts_with_separator = rest.starts_with(['/', '\\']);
    let value = if starts_with_separator {
        value.trim_end_matches(['/', '\\'])
    } else {
        value.as_str()
    };
    format!("{value}{rest}")
}

#[cfg(test)]
mod tests {
    use super::expand_leading_variable;

    fn env(name: &str) -> Option<String> {
        match name {
            "TEMP" => Some(r"C:\Users\erik\AppData\Local\Temp".to_owned()),
            "ROOT" => Some(r"D:\".to_owned()),
            _ => None,
        }
    }

    #[test]
    fn expands_a_leading_reference() {
        assert_eq!(
            expand_leading_variable(r"%TEMP%\t1", env),
            r"C:\Users\erik\AppData\Local\Temp\t1"
        );
        assert_eq!(
            expand_leading_variable("%TEMP%", env),
            r"C:\Users\erik\AppData\Local\Temp"
        );
    }

    #[test]
    fn does_not_double_a_separator_at_the_join() {
        assert_eq!(expand_leading_variable(r"%ROOT%\data", env), r"D:\data");
        assert_eq!(expand_leading_variable("%ROOT%", env), r"D:\");
    }

    #[test]
    fn leaves_everything_else_untouched() {
        for text in [
            r"C:\%TEMP%\t1",
            "%UNKNOWN%/x",
            "%TEMP",
            "%%",
            "%a=b%/x",
            r"%a\b%",
            "/plain/path",
            "",
        ] {
            assert_eq!(expand_leading_variable(text, env), text);
        }
    }
}
