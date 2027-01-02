//! Text from a model, a file or a command on its way to the terminal. Escape sequences in it
//! could move the cursor and draw over what sendril itself wrote, such as the command a question
//! is about, and some characters make text read otherwise than it is. Both are written out.

use std::borrow::Cow;

/// `text` with every character that could change how other text looks written as its code. Line
/// breaks and tabs stay.
pub fn visible(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_deceptive) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        // A file with Windows line ends is no trick.
        if character == '\r' && characters.peek() == Some(&'\n') {
            continue;
        }
        if is_deceptive(character) {
            out.push_str(&format!("<U+{:04X}>", u32::from(character)));
        } else {
            out.push(character);
        }
    }
    Cow::Owned(out)
}

/// [`visible`], and on one line.
pub fn visible_line(text: &str) -> String {
    visible(text).replace('\n', "<U+000A>")
}

/// Control characters, and the characters that reorder or hide text.
fn is_deceptive(character: char) -> bool {
    match character {
        '\n' | '\t' => false,
        '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' => true,
        '\u{2060}'..='\u{2069}' | '\u{061c}' | '\u{feff}' => true,
        _ => character.is_control(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_could_draw_over_or_reorder_text_is_written_out() {
        assert_eq!(
            visible("\x1b[2A\x1b[2K$ ls\rx\u{9b}1m"),
            "<U+001B>[2A<U+001B>[2K$ ls<U+000D>x<U+009B>1m"
        );
        assert_eq!(visible("a\u{202e}b"), "a<U+202E>b");
        assert_eq!(visible_line("a\nb"), "a<U+000A>b");
    }

    #[test]
    fn ordinary_text_stays_as_it_is() {
        for text in ["fn main() {\n\tx\n}", "café 日本語 👩‍💻 ✓"] {
            assert!(matches!(visible(text), Cow::Borrowed(same) if same == text));
        }
        assert_eq!(visible("one\r\ntwo\r\n"), "one\ntwo\n");
    }
}
