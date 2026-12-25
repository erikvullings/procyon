//! Symbol-aware lexical relevance for concept labels.
//!
//! The authorized corpus visitor supplies complete chunk text. This module normalizes that text
//! once per chunk and returns scored label evidence directly; it never collects document IDs or
//! uses document order as relevance. Matching is literal after case/whitespace normalization, with
//! a second accent-folded pass. Grapheme clusters keep coded symbols and emoji sequences intact.

use unicode_categories::UnicodeCategories;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use unicode_segmentation::UnicodeSegmentation;

use crate::corpus_themes::CorpusThemeError;
use crate::vocabulary_labelling::{ConceptLexicalLabel, LabellingConfig, MAX_LEXICAL_LABEL_BYTES};

const EXACT_MATCH_SCORE: f32 = 1.0;
const ACCENT_FOLDED_MATCH_SCORE: f32 = 0.9;
const KEYCAP: char = '\u{20e3}';
const ZERO_WIDTH_JOINER: char = '\u{200d}';

#[derive(Debug, Clone)]
pub(crate) struct LexicalLabel {
    pub(crate) uri: String,
    pub(crate) text: String,
    normalized_graphemes: Vec<String>,
    folded_graphemes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LexicalHit {
    pub(crate) label: usize,
    pub(crate) score: f32,
}

pub(crate) struct LexicalMatcher {
    labels: Vec<LexicalLabel>,
}

impl LexicalMatcher {
    pub(crate) fn new(
        labels: &[ConceptLexicalLabel],
        config: &LabellingConfig,
    ) -> Result<Self, CorpusThemeError> {
        config.validate()?;
        let mut normalized_labels = Vec::with_capacity(labels.len());
        for label in labels {
            if label.uri.is_empty()
                || label.text.trim().is_empty()
                || label.text.len() > MAX_LEXICAL_LABEL_BYTES
                || label.text.contains('\0')
            {
                return Err(CorpusThemeError::InvalidConfiguration);
            }
            let normalized = normalize_exact(&label.text);
            let folded = fold_accents(&normalized);
            if normalized.is_empty() || folded.is_empty() || normalized_text_is_empty(&label.text) {
                return Err(CorpusThemeError::InvalidConfiguration);
            }
            let normalized_graphemes = string_graphemes(&normalized);
            let folded_graphemes = string_graphemes(&folded);
            normalized_labels.push(LexicalLabel {
                uri: label.uri.clone(),
                text: label.text.clone(),
                normalized_graphemes,
                folded_graphemes,
            });
        }
        Ok(Self {
            labels: normalized_labels,
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.labels.is_empty()
    }

    pub(crate) fn labels(&self) -> &[LexicalLabel] {
        &self.labels
    }

    /// Scores every authorized lexical label against one complete chunk. The caller reuses `hits`
    /// so memory stays bounded by the request's labels, not by the number of matching documents.
    pub(crate) fn score_into(&self, content: &str, hits: &mut Vec<LexicalHit>) {
        hits.clear();
        let normalized = normalize_exact(content);
        let folded = fold_accents(&normalized);
        let normalized_graphemes = string_graphemes(&normalized);
        let folded_graphemes = string_graphemes(&folded);
        for (index, label) in self.labels.iter().enumerate() {
            let score =
                if literal_grapheme_match(&normalized_graphemes, &label.normalized_graphemes) {
                    EXACT_MATCH_SCORE
                } else if literal_grapheme_match(&folded_graphemes, &label.folded_graphemes) {
                    ACCENT_FOLDED_MATCH_SCORE
                } else {
                    continue;
                };
            hits.push(LexicalHit {
                label: index,
                score,
            });
        }
    }
}

/// Rust and JavaScript both treat FEFF as whitespace for vocabulary validation. Rust's
/// `char::is_whitespace` does not include it, so keep the small explicit extension here.
fn is_unicode_whitespace(character: char) -> bool {
    character.is_whitespace() || character == '\u{feff}'
}

fn normalize_whitespace(input: &str) -> String {
    input
        .split(is_unicode_whitespace)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Case-folded, canonically normalized, whitespace-normalized text with accents retained.
/// NFC is applied both before and after case folding so canonically equivalent NFC/NFD inputs
/// take the exact-match path rather than falling through to accent folding. Grapheme segmentation
/// happens only afterwards, which keeps keycap and emoji sequences intact.
fn normalize_exact(input: &str) -> String {
    let canonical = input.nfc().collect::<String>();
    let case_folded = caseless::default_case_fold_str(&canonical);
    let canonical = case_folded.nfc().collect::<String>();
    normalize_whitespace(&canonical)
}

/// Case- and accent-folded, whitespace-normalized text with symbols retained.
#[cfg(test)]
pub(crate) fn normalize(input: &str) -> String {
    fold_accents(&normalize_exact(input))
}

/// Emptiness is checked before case folding, matching the host-side Unicode validation exactly.
pub(crate) fn normalized_text_is_empty(input: &str) -> bool {
    fold_accents(input).is_empty()
}

fn is_variation_selector(character: char) -> bool {
    matches!(character as u32, 0xfe00..=0xfe0f | 0xe0100..=0xe01ef)
}

fn is_emoji_modifier(character: char) -> bool {
    matches!(character as u32, 0x1f3fb..=0x1f3ff)
}

fn is_tag(character: char) -> bool {
    matches!(character as u32, 0xe0020..=0xe007f)
}

/// NFD must not dismantle an emoji sequence. In particular, U+20E3 is a combining mark but is
/// semantically part of a keycap and must survive folding.
fn preserves_emoji_sequence(grapheme: &str) -> bool {
    grapheme.chars().any(|character| {
        character == KEYCAP
            || character == ZERO_WIDTH_JOINER
            || is_emoji_modifier(character)
            || is_tag(character)
    })
}

fn fold_accents(input: &str) -> String {
    let folded = input
        .graphemes(true)
        .map(|grapheme| {
            if preserves_emoji_sequence(grapheme) {
                grapheme.to_owned()
            } else {
                grapheme
                    .nfd()
                    .filter(|character| {
                        !is_combining_mark(*character)
                            || is_variation_selector(*character)
                            || *character == KEYCAP
                    })
                    .collect::<String>()
            }
        })
        .collect::<String>();
    normalize_whitespace(&folded)
}

fn is_sentence_punctuation(character: char) -> bool {
    if character.is_ascii() {
        // Keep coded ASCII symbols such as `#` and `+` word constituents. The other ASCII
        // punctuation characters, including angle-bracket quotation marks, are boundaries.
        matches!(
            character,
            '.' | ','
                | '!'
                | '?'
                | ';'
                | ':'
                | '\''
                | '"'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
        )
    } else {
        character.is_punctuation()
    }
}

/// Token constituents include coded symbols and emoji sequence components, while sentence
/// punctuation remains a boundary. Thus `C` cannot match inside `C++`, and a base emoji cannot
/// match only the base of a modified emoji sequence.
fn is_word_grapheme(grapheme: &str) -> bool {
    if is_apostrophe_grapheme(grapheme) {
        return false;
    }
    grapheme.chars().any(|character| {
        character.is_alphanumeric()
            || character == '_'
            || character == ZERO_WIDTH_JOINER
            || is_variation_selector(character)
            || (!character.is_whitespace() && !is_sentence_punctuation(character))
    })
}

fn is_sentence_punctuation_grapheme(grapheme: &str) -> bool {
    !grapheme.is_empty() && grapheme.chars().all(is_sentence_punctuation)
}

fn is_apostrophe(character: char) -> bool {
    matches!(
        character,
        '\'' | '\u{2019}' | '\u{02bc}' | '\u{ff07}' | '\u{02bb}' | '\u{02b9}'
    )
}

fn is_apostrophe_grapheme(grapheme: &str) -> bool {
    let mut characters = grapheme.chars();
    characters.next().is_some_and(is_apostrophe) && characters.next().is_none()
}

/// An apostrophe is word-internal only when it connects word characters on both sides. This makes
/// `don` and `t` fail to match inside `don't`, while `'don'` and `“don”` remain matchable.
fn word_internal_apostrophe(content: &[String], index: usize) -> bool {
    is_apostrophe_grapheme(&content[index])
        && index > 0
        && index + 1 < content.len()
        && is_word_grapheme(&content[index - 1])
        && is_word_grapheme(&content[index + 1])
}

/// Prevents a punctuation-only label from matching just part of a Unicode punctuation run. The
/// edge must itself be sentence punctuation so coded labels such as `C#` and `C++` keep working.
fn continues_punctuation_run(neighbor: &str, edge: &str) -> bool {
    is_sentence_punctuation_grapheme(neighbor) && is_sentence_punctuation_grapheme(edge)
}

fn string_graphemes(value: &str) -> Vec<String> {
    value.graphemes(true).map(str::to_owned).collect()
}

/// Finds a literal occurrence only at symbol-aware grapheme boundaries.
#[cfg(test)]
fn literal_boundary_match(content: &str, label: &str) -> bool {
    literal_grapheme_match(&string_graphemes(content), &string_graphemes(label))
}

fn literal_grapheme_match(content: &[String], label: &[String]) -> bool {
    if label.is_empty() || label.len() > content.len() {
        return false;
    }
    for start in 0..=content.len() - label.len() {
        let end = start + label.len();
        if content[start] != label[0] || !content[start..end].iter().eq(label.iter()) {
            continue;
        }
        let previous_index = start.checked_sub(1);
        let previous = previous_index.map(|index| content[index].as_str());
        let next_index = content.get(end).map(|_| end);
        let next = next_index.map(|index| content[index].as_str());
        let left_ok = previous.is_none_or(|neighbor| {
            !is_word_grapheme(neighbor)
                && !previous_index.is_some_and(|index| word_internal_apostrophe(content, index))
                && !continues_punctuation_run(neighbor, label[0].as_str())
        });
        let right_ok = next.is_none_or(|neighbor| {
            !is_word_grapheme(neighbor)
                && !next_index.is_some_and(|index| word_internal_apostrophe(content, index))
                && !continues_punctuation_run(neighbor, label[label.len() - 1].as_str())
        });
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_folds_case_and_accents_without_losing_symbols() {
        assert_eq!(normalize("  CAFÉ\tC++ 🕵️ "), "cafe c++ 🕵️");
        assert!(normalized_text_is_empty("\u{0301}"));
        assert!(normalized_text_is_empty("\u{0345}"));
        assert!(normalized_text_is_empty("\u{feff}\u{0301}"));
        assert!(!normalized_text_is_empty("👍"));
        assert!(!normalized_text_is_empty("\u{20e3}"));
        assert_eq!(normalize("1\u{fe0f}\u{20e3}"), "1\u{fe0f}\u{20e3}");
        assert_eq!(normalize("a\u{feff}b"), "a b");
    }

    #[test]
    fn literal_boundaries_keep_coded_symbols_and_emoji_intact() {
        assert!(literal_boundary_match(
            &normalize("a C++ guide"),
            &normalize("c++")
        ));
        assert!(!literal_boundary_match(
            &normalize("a C guide"),
            &normalize("c++")
        ));
        assert!(!literal_boundary_match(
            &normalize("C+++ guide"),
            &normalize("c++")
        ));
        assert!(!literal_boundary_match(
            &normalize("C++17"),
            &normalize("c++")
        ));
        assert!(!literal_boundary_match("C", "C++"));
        assert!(!literal_boundary_match("C++", "C"));
        assert!(!literal_boundary_match("C#", "C"));
        assert!(!literal_boundary_match("C", "C#"));
        assert!(!literal_boundary_match("....", "..."));
        assert!(literal_boundary_match("a ... b", "..."));
        assert!(literal_boundary_match(" clue 🕵️ done", "🕵️"));
        assert!(literal_boundary_match("👍", "👍"));
        assert!(literal_boundary_match("👍🏽", "👍🏽"));
        assert!(!literal_boundary_match("👍🏽", "👍"));
        assert!(!literal_boundary_match("👍", "👍🏽"));
        assert!(!literal_boundary_match("1\u{fe0f}\u{20e3}", "1"));
        assert!(literal_boundary_match(
            "1\u{fe0f}\u{20e3}",
            "1\u{fe0f}\u{20e3}"
        ));
        assert!(!literal_boundary_match("harbourfront", "harbour"));
    }

    #[test]
    fn zwj_and_tag_sequences_are_not_matched_by_their_base_emoji() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        let tag_flag = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
        assert!(literal_boundary_match(family, family));
        assert!(!literal_boundary_match(family, "👨"));
        assert!(literal_boundary_match(tag_flag, tag_flag));
        assert!(!literal_boundary_match(tag_flag, "\u{1f3f4}"));
        assert_eq!(normalize(family), family);
        assert_eq!(normalize(tag_flag), tag_flag);
    }

    #[test]
    fn lexical_scores_are_exact_then_accent_folded_and_never_fuzzy() {
        let config = LabellingConfig {
            // The legacy wire value is accepted but deliberately has no matching effect.
            lexical_fuzzy_distance: 2,
            ..LabellingConfig::default()
        };
        let exact = LexicalMatcher::new(
            &[ConceptLexicalLabel {
                uri: "urn:concept:a".into(),
                text: "cafe".into(),
            }],
            &config,
        )
        .expect("matcher");
        let mut hits = Vec::new();
        exact.score_into("cafe", &mut hits);
        assert_eq!(hits[0].score, EXACT_MATCH_SCORE);
        exact.score_into("CAFÉ", &mut hits);
        assert_eq!(hits[0].score, ACCENT_FOLDED_MATCH_SCORE);

        let near = LexicalMatcher::new(
            &[ConceptLexicalLabel {
                uri: "urn:concept:a".into(),
                text: "harbour".into(),
            }],
            &config,
        )
        .expect("matcher");
        near.score_into("harbou", &mut hits);
        assert!(hits.is_empty());
    }

    #[test]
    fn canonical_equivalents_are_exact_in_both_directions_and_keycaps_do_not_degrade() {
        let config = LabellingConfig::default();
        let score = |label: &str, content: &str| {
            let matcher = LexicalMatcher::new(
                &[ConceptLexicalLabel {
                    uri: "urn:concept:a".into(),
                    text: label.into(),
                }],
                &config,
            )
            .expect("matcher");
            let mut hits = Vec::new();
            matcher.score_into(content, &mut hits);
            hits.first().map(|hit| hit.score)
        };

        assert_eq!(score("caf\u{e9}", "cafe\u{301}"), Some(EXACT_MATCH_SCORE));
        assert_eq!(score("cafe\u{301}", "caf\u{e9}"), Some(EXACT_MATCH_SCORE));
        assert_eq!(score("1", "1\u{fe0f}\u{20e3}"), None);
        assert_eq!(score("1\u{fe0f}\u{20e3}", "1"), None);
        assert_eq!(
            score("1\u{fe0f}\u{20e3}", "1\u{fe0f}\u{20e3}"),
            Some(EXACT_MATCH_SCORE)
        );
    }

    #[test]
    fn apostrophes_quotes_and_unicode_punctuation_runs_have_symmetric_boundaries() {
        for apostrophe in ["'", "\u{2019}", "\u{02bc}"] {
            let contraction = format!("don{apostrophe}t");
            assert!(!literal_boundary_match(&contraction, "don"));
            assert!(!literal_boundary_match(&contraction, "t"));
            assert!(literal_boundary_match(
                &format!("{apostrophe}don{apostrophe}"),
                "don"
            ));
        }
        assert!(literal_boundary_match("\"don\"", "don"));
        assert!(literal_boundary_match("\u{201c}don\u{201d}", "don"));
        assert!(literal_boundary_match("\u{00ab}don\u{00bb}", "don"));
        assert!(literal_boundary_match("<don>", "don"));
        assert!(!literal_boundary_match("\u{2026}\u{2026}", "\u{2026}"));
        assert!(!literal_boundary_match("\u{2026}\u{2014}", "\u{2026}"));
        assert!(literal_boundary_match("\u{2026}", "\u{2026}"));
        assert!(literal_boundary_match("C#.", "C#"));
        assert!(literal_boundary_match("C++.", "C++"));
    }
}
