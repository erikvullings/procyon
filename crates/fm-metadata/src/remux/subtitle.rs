//! Text subtitles to WebVTT.

use super::Cue;

/// The most lines one subtitle file or track may hold.
pub(super) const MAX_CUES: usize = 50_000;
/// The longest text of one line.
const MAX_CUE_BYTES: usize = 4096;

/// A text subtitle format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleFormat {
    /// SubRip.
    Srt,
    /// (Advanced) SubStation Alpha.
    Ass,
    /// WebVTT.
    Vtt,
}

impl SubtitleFormat {
    /// The format of a file with this extension.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "srt" => Some(Self::Srt),
            "ass" | "ssa" => Some(Self::Ass),
            "vtt" => Some(Self::Vtt),
            _ => None,
        }
    }
}

/// `hh:mm:ss,mmm`, `mm:ss.mmm` or `h:mm:ss.cc` in milliseconds.
fn time(text: &str) -> Option<u64> {
    let (clock, fraction) = text.trim().split_once([',', '.'])?;
    let mut seconds = 0_u64;
    for part in clock.split(':') {
        seconds = seconds
            .checked_mul(60)?
            .checked_add(part.trim().parse().ok()?)?;
    }
    let digits: String = fraction
        .chars()
        .chain(std::iter::repeat('0'))
        .take(3)
        .collect();
    seconds.checked_mul(1000)?.checked_add(digits.parse().ok()?)
}

/// The blank-line separated blocks of SRT and WebVTT that hold a timing line.
fn timed_blocks(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some((from, to)) = line.split_once("-->") else {
            continue;
        };
        // WebVTT puts cue settings after the end time.
        let to = to.trim().split(' ').next().unwrap_or_default();
        let (Some(start_ms), Some(end_ms)) = (time(from), time(to)) else {
            continue;
        };
        let mut body = String::new();
        for line in lines.by_ref() {
            if line.trim().is_empty() {
                break;
            }
            if body.len() + line.len() > MAX_CUE_BYTES {
                break;
            }
            if !body.is_empty() {
                body.push('\n');
            }
            body.push_str(line);
        }
        if cues.len() >= MAX_CUES {
            break;
        }
        cues.push(Cue {
            start_ms,
            end_ms,
            text: body,
        });
    }
    cues
}

/// The visible text of an ASS dialogue: override blocks removed, line breaks kept.
pub(super) fn ass_text(raw: &str) -> String {
    let mut out = String::new();
    let mut braces = false;
    let mut characters = raw.chars().peekable();
    while let Some(character) = characters.next() {
        if out.len() >= MAX_CUE_BYTES {
            break;
        }
        match character {
            '{' => braces = true,
            '}' => braces = false,
            _ if braces => {}
            '\\' if matches!(characters.peek(), Some('N' | 'n')) => {
                characters.next();
                out.push('\n');
            }
            '\\' if characters.peek() == Some(&'h') => {
                characters.next();
                out.push(' ');
            }
            _ => out.push(character),
        }
    }
    out
}

fn ass_cues(text: &str) -> Vec<Cue> {
    text.lines()
        .filter_map(|line| line.strip_prefix("Dialogue:"))
        .filter_map(|line| {
            // Layer, Start, End, Style, Name, three margins, Effect, Text.
            let mut fields = line.splitn(10, ',');
            let start_ms = time(fields.nth(1)?)?;
            let end_ms = time(fields.next()?)?;
            let text = ass_text(fields.nth(6)?);
            Some(Cue {
                start_ms,
                end_ms,
                text,
            })
        })
        .take(MAX_CUES)
        .collect()
}

fn stamp(millis: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        millis / 3_600_000,
        millis / 60_000 % 60,
        millis / 1000 % 60,
        millis % 1000
    )
}

/// Escapes everything but the italic, bold and underline tags, and drops blank lines, which
/// would end a cue.
fn escape(text: &str) -> String {
    let mut out = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    for tag in ["i", "b", "u"] {
        out = out
            .replace(&format!("&lt;{tag}&gt;"), &format!("<{tag}>"))
            .replace(&format!("&lt;/{tag}&gt;"), &format!("</{tag}>"));
    }
    out
}

/// A WebVTT document with `cues` in time order.
pub(super) fn webvtt(mut cues: Vec<Cue>) -> String {
    cues.sort_by_key(|cue| (cue.start_ms, cue.end_ms));
    let mut out = String::from("WEBVTT\n");
    for cue in cues {
        let text = escape(&cue.text);
        if text.is_empty() || cue.end_ms <= cue.start_ms {
            continue;
        }
        out.push_str(&format!(
            "\n{} --> {}\n{text}\n",
            stamp(cue.start_ms),
            stamp(cue.end_ms)
        ));
    }
    out
}

/// Converts a subtitle file to WebVTT.
pub fn subtitle_to_webvtt(format: SubtitleFormat, text: &str) -> String {
    let text = text.trim_start_matches('\u{FEFF}').replace("\r\n", "\n");
    let cues = match format {
        SubtitleFormat::Srt | SubtitleFormat::Vtt => timed_blocks(&text),
        SubtitleFormat::Ass => ass_cues(&text),
    };
    webvtt(cues)
}
