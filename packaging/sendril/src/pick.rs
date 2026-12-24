//! Lists a person moves through with the arrow keys, as `config refresh` shows them.

use std::io::Write as _;

use console::{Key, Term, truncate_str};

/// A list and where the person is in it.
#[derive(Debug, Clone)]
pub struct Menu {
    items: Vec<String>,
    cursor: usize,
    /// One box per item when several may be chosen; `None` picks the item the cursor is on.
    ticked: Option<Vec<bool>>,
}

/// What a key did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The person is still choosing.
    On,
    /// Enter: the choice stands.
    Done,
    /// Escape or `q`: nothing changes.
    Cancelled,
}

impl Menu {
    /// A list to pick one item of, starting on `start`.
    pub fn one(items: Vec<String>, start: usize) -> Self {
        Self {
            cursor: start.min(items.len().saturating_sub(1)),
            items,
            ticked: None,
        }
    }

    /// A list to tick items of; `ticked` says which are on already.
    pub fn many(items: Vec<String>, ticked: Vec<bool>) -> Self {
        Self {
            items,
            cursor: 0,
            ticked: Some(ticked),
        }
    }

    /// The item the cursor is on.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The boxes of a list of many.
    pub fn ticked(&self) -> &[bool] {
        self.ticked.as_deref().unwrap_or_default()
    }

    /// Does what `key` asks.
    pub fn press(&mut self, key: &Key) -> Step {
        let last = self.items.len().saturating_sub(1);
        match key {
            Key::ArrowUp | Key::Char('k') => {
                self.cursor = self.cursor.checked_sub(1).unwrap_or(last);
            }
            Key::ArrowDown | Key::Char('j') => {
                self.cursor = if self.cursor >= last {
                    0
                } else {
                    self.cursor + 1
                };
            }
            Key::Char(' ') => {
                if let Some(ticked) = &mut self.ticked
                    && let Some(tick) = ticked.get_mut(self.cursor)
                {
                    *tick = !*tick;
                }
            }
            Key::Char('a') => {
                if let Some(ticked) = &mut self.ticked {
                    let all = ticked.iter().all(|tick| *tick);
                    ticked.fill(!all);
                }
            }
            Key::Enter => return Step::Done,
            Key::Escape | Key::Char('q') => return Step::Cancelled,
            _ => {}
        }
        Step::On
    }

    /// The lines that show the list in `rows` rows: the cursor is marked `>` and stays in view.
    pub fn lines(&self, rows: usize) -> Vec<String> {
        let rows = rows.max(1);
        let first = self
            .cursor
            .saturating_sub(rows / 2)
            .min(self.items.len().saturating_sub(rows));
        self.items
            .iter()
            .enumerate()
            .skip(first)
            .take(rows)
            .map(|(index, item)| {
                let mark = if index == self.cursor { '>' } else { ' ' };
                match &self.ticked {
                    Some(ticked) => {
                        let tick = if ticked.get(index) == Some(&true) {
                            'x'
                        } else {
                            ' '
                        };
                        format!("{mark} [{tick}] {item}")
                    }
                    None => format!("{mark} {item}"),
                }
            })
            .collect()
    }

    /// Shows the list under `title` on `term` until Enter or Escape; `false` when cancelled.
    pub fn show(&mut self, term: &Term, title: &str) -> std::io::Result<bool> {
        let mut out = term.clone();
        writeln!(out, "{title}")?;
        loop {
            let (height, width) = term.size();
            // Two rows stay for the title and the cursor line; a wrapped line could not be
            // cleared again.
            let lines = self.lines(usize::from(height).saturating_sub(2));
            for line in &lines {
                writeln!(out, "{}", truncate_str(line, usize::from(width), "…"))?;
            }
            let step = self.press(&term.read_key()?);
            term.clear_last_lines(lines.len())?;
            if step != Step::On {
                term.clear_last_lines(1)?;
                return Ok(step == Step::Done);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<String> {
        ["a", "b", "c"].map(str::to_owned).to_vec()
    }

    #[test]
    fn arrows_move_round_and_enter_takes_the_item_under_the_cursor() {
        let mut menu = Menu::one(items(), 1);
        assert_eq!(menu.lines(9), ["  a", "> b", "  c"]);
        assert_eq!(menu.press(&Key::ArrowDown), Step::On);
        menu.press(&Key::ArrowDown);
        assert_eq!(menu.cursor(), 0);
        menu.press(&Key::ArrowUp);
        assert_eq!(menu.cursor(), 2);
        assert_eq!(menu.lines(2), ["  b", "> c"]);
        assert_eq!(menu.press(&Key::Enter), Step::Done);
        assert_eq!(menu.press(&Key::Escape), Step::Cancelled);
    }

    #[test]
    fn space_ticks_one_and_a_ticks_or_clears_all() {
        let mut menu = Menu::many(items(), vec![true, false, false]);
        menu.press(&Key::ArrowDown);
        menu.press(&Key::Char(' '));
        assert_eq!(menu.ticked(), [true, true, false]);
        assert_eq!(menu.lines(9), ["  [x] a", "> [x] b", "  [ ] c"]);
        menu.press(&Key::Char('a'));
        assert_eq!(menu.ticked(), [true, true, true]);
        menu.press(&Key::Char('a'));
        assert_eq!(menu.ticked(), [false, false, false]);
    }
}
