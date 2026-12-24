//! The model's reasoning as it arrives, made into whole lines for the terminal.

use std::time::Instant;

/// A line is cut at a space once it is this long.
const WIDTH: usize = 100;

/// One block of reasoning being shown.
#[derive(Debug, Default)]
pub struct Thinking {
    since: Option<Instant>,
    line: String,
}

impl Thinking {
    /// Takes a fragment and gives the lines it completed to `show`, the heading first.
    pub fn push(&mut self, fragment: &str, show: &mut dyn FnMut(&str)) {
        if self.since.is_none() {
            if fragment.trim().is_empty() {
                return;
            }
            self.since = Some(Instant::now());
            show("✻ Thinking");
        }
        for character in fragment.chars() {
            if character == '\n' {
                self.flush(show);
                continue;
            }
            self.line.push(character);
            if character == ' ' && self.line.chars().count() > WIDTH {
                self.flush(show);
            }
        }
    }

    /// Ends the block, if one is open: the rest of its last line and how long it took.
    pub fn end(&mut self, show: &mut dyn FnMut(&str)) {
        if let Some(since) = self.since.take() {
            self.flush(show);
            show(&format!(
                "✻ Thought for {} s",
                since.elapsed().as_secs().max(1)
            ));
        }
    }

    fn flush(&mut self, show: &mut dyn FnMut(&str)) {
        let line = self.line.trim_end();
        if !line.is_empty() {
            show(&format!("  │ {line}"));
        }
        self.line.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(fragments: &[&str]) -> Vec<String> {
        let (mut thinking, mut lines) = (Thinking::default(), Vec::new());
        let mut show = |line: &str| lines.push(line.to_owned());
        for fragment in fragments {
            thinking.push(fragment, &mut show);
        }
        thinking.end(&mut show);
        lines
    }

    #[test]
    fn fragments_are_shown_as_lines_between_a_heading_and_a_time() {
        assert_eq!(
            shown(&["\n", "Look ", "first.\n\nThen", " answer."]),
            [
                "✻ Thinking",
                "  │ Look first.",
                "  │ Then answer.",
                "✻ Thought for 1 s"
            ]
        );
        assert!(shown(&["  ", ""]).is_empty());
    }

    #[test]
    fn a_long_line_is_shown_before_it_ends() {
        let long = "word ".repeat(30);
        let lines = shown(&[&long]);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines[1].len() < 120);
    }
}
