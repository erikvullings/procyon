//! Reading order for a page with columns. A file may draw two columns line by line across the
//! page; where a clear gutter runs between two bodies of running text, each is read in turn.
//! Pages without one keep the order the file draws them in, and so do tables, whose cells are
//! too short to be taken for running text.

/// A stretch of text on one line, without a wide gap in it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Segment {
    pub left: f64,
    pub right: f64,
    /// The baseline, growing down the page.
    pub y: f64,
    /// The size of the type.
    pub size: f64,
    pub text: String,
}

/// A gutter is at least this wide, in units of the type size.
const GUTTER: f64 = 0.8;
/// Running text: the middle line of each column is at least this wide, in type sizes.
const COLUMN_WIDTH: f64 = 9.0;
/// Fewest lines that make a column.
const COLUMN_LINES: usize = 3;

/// The text of a page, its segments given in drawing order.
pub(super) fn assemble(segments: Vec<Segment>) -> String {
    let mut text = String::new();
    for block in blocks(segments, 0) {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(block.trim());
    }
    text
}

/// The page's text in reading order, one piece for each column or full-width band.
fn blocks(segments: Vec<Segment>, depth: usize) -> Vec<String> {
    // Six columns are more than any page has.
    let Some(gutter) = (depth < 3).then(|| gutter(&segments)).flatten() else {
        return vec![flow(&segments)];
    };
    let (mut spanning, mut columns): (Vec<_>, Vec<_>) = segments
        .into_iter()
        .partition(|segment| segment.left < gutter && segment.right > gutter);
    // What crosses the gutter (a title, a wide figure's caption) parts the page into bands.
    spanning.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut pieces = Vec::new();
    let mut across: Vec<Segment> = Vec::new();
    for wide in spanning.into_iter().map(Some).chain([None]) {
        let limit = wide.as_ref().map_or(f64::INFINITY, |wide| wide.y);
        let (above, below): (Vec<_>, Vec<_>) =
            columns.into_iter().partition(|segment| segment.y < limit);
        columns = below;
        if !above.is_empty() {
            if !across.is_empty() {
                pieces.push(flow(&std::mem::take(&mut across)));
            }
            let (left, right): (Vec<_>, Vec<_>) = above
                .into_iter()
                .partition(|segment| segment.right <= gutter);
            for column in [left, right] {
                if !column.is_empty() {
                    pieces.extend(blocks(column, depth + 1));
                }
            }
        }
        across.extend(wide);
    }
    if !across.is_empty() {
        pieces.push(flow(&across));
    }
    pieces
}

/// Where a gutter runs: the place that parts the most text into two columns of running text,
/// crossed by little of it.
fn gutter(segments: &[Segment]) -> Option<f64> {
    let mut best: Option<(usize, f64, f64)> = None;
    for edge in segments.iter().map(|segment| segment.right) {
        let next = segments
            .iter()
            .filter(|segment| segment.left >= edge)
            .map(|segment| (segment.left - edge, segment.size))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((width, size)) = next else {
            continue;
        };
        if width < size * GUTTER {
            continue;
        }
        let at = edge + width / 2.0;
        let left: Vec<&Segment> = segments.iter().filter(|s| s.right <= at).collect();
        let right: Vec<&Segment> = segments.iter().filter(|s| s.left >= at).collect();
        let crossing = segments.len() - left.len() - right.len();
        if crossing * 4 > segments.len() || !is_column(&left) || !is_column(&right) {
            continue;
        }
        if !side_by_side(&left, &right) {
            continue;
        }
        let parted = left.len().min(right.len());
        if best.is_none_or(|(most, widest, _)| (parted, width) > (most, widest)) {
            best = Some((parted, width, at));
        }
    }
    best.map(|(_, _, at)| at)
}

fn is_column(side: &[&Segment]) -> bool {
    if side.len() < COLUMN_LINES {
        return false;
    }
    let mut widths: Vec<f64> = side
        .iter()
        .map(|segment| (segment.right - segment.left) / segment.size)
        .collect();
    widths.sort_by(f64::total_cmp);
    widths[widths.len() / 2] >= COLUMN_WIDTH
}

/// Whether the two share some of the page's height; text set left above text set right does not.
fn side_by_side(left: &[&Segment], right: &[&Segment]) -> bool {
    let span = |side: &[&Segment]| {
        side.iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(top, bottom), s| {
                (top.min(s.y), bottom.max(s.y))
            })
    };
    let ((top, bottom), (other_top, other_bottom)) = (span(left), span(right));
    bottom.min(other_bottom) > top.max(other_top)
}

/// Segments as lines and paragraphs, in the order given.
fn flow(segments: &[Segment]) -> String {
    let mut text = String::new();
    let mut last: Option<&Segment> = None;
    for segment in segments {
        if let Some(last) = last {
            let down = (segment.y - last.y).abs();
            if down > segment.size * 0.5 {
                let gap = if down > segment.size * 1.8 {
                    "\n\n"
                } else {
                    "\n"
                };
                text.push_str(gap);
            } else if !text.ends_with(char::is_whitespace)
                && !segment.text.starts_with(char::is_whitespace)
            {
                text.push(' ');
            }
        }
        text.push_str(&segment.text);
        last = Some(segment);
    }
    text
}
