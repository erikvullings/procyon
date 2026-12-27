//! Alignment of two very long files by their line hashes (patience anchors).
//!
//! Lines that occur exactly once on both sides, in the same order, anchor the alignment; only the
//! regions between anchors are handed to Myers, so the cost grows with the size of the changes
//! rather than with the length of the files.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Instant;

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// Regions of at most this many lines (both sides together) are aligned line by line.
const MYERS_LINES: usize = 20_000;

/// The edit operations turning `old` into `new`, with adjacent changes combined.
pub(super) fn align_hashes(old: &[u64], new: &[u64], deadline: Instant) -> Vec<DiffOp> {
    let mut ops = Vec::new();
    // Depth-first with an explicit stack: recursion depth would follow the number of anchors.
    let mut stack = vec![Task::Region(0..old.len(), 0..new.len())];
    while let Some(task) = stack.pop() {
        match task {
            Task::Emit(op) => push(&mut ops, op),
            Task::Region(old_range, new_range) => {
                split(old, new, old_range, new_range, deadline, &mut stack);
            }
        }
    }
    ops
}

enum Task {
    Region(Range<usize>, Range<usize>),
    Emit(DiffOp),
}

fn equal(old_index: usize, new_index: usize, len: usize) -> Task {
    Task::Emit(DiffOp::Equal {
        old_index,
        new_index,
        len,
    })
}

/// Pushes, in reverse order, the tasks that align one region.
fn split(
    old: &[u64],
    new: &[u64],
    mut a: Range<usize>,
    mut b: Range<usize>,
    deadline: Instant,
    stack: &mut Vec<Task>,
) {
    let prefix = old[a.clone()]
        .iter()
        .zip(&new[b.clone()])
        .take_while(|(x, y)| x == y)
        .count();
    let (prefix_a, prefix_b) = (a.start, b.start);
    a.start += prefix;
    b.start += prefix;
    let suffix = old[a.clone()]
        .iter()
        .rev()
        .zip(new[b.clone()].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    a.end -= suffix;
    b.end -= suffix;
    if suffix > 0 {
        stack.push(equal(a.end, b.end, suffix));
    }
    middle(old, new, a, b, deadline, stack);
    if prefix > 0 {
        stack.push(equal(prefix_a, prefix_b, prefix));
    }
}

fn middle(
    old: &[u64],
    new: &[u64],
    a: Range<usize>,
    b: Range<usize>,
    deadline: Instant,
    stack: &mut Vec<Task>,
) {
    let replace = |stack: &mut Vec<Task>| {
        stack.push(Task::Emit(change(a.start, a.len(), b.start, b.len())));
    };
    if a.is_empty() || b.is_empty() {
        if !(a.is_empty() && b.is_empty()) {
            replace(stack);
        }
        return;
    }
    if a.len() + b.len() <= MYERS_LINES {
        let ops = capture_diff_slices_deadline(
            Algorithm::Myers,
            &old[a.clone()],
            &new[b.clone()],
            Some(deadline),
        );
        stack.extend(
            ops.into_iter()
                .rev()
                .map(|op| Task::Emit(shifted(op, a.start, b.start))),
        );
        return;
    }
    let anchors = anchors(&old[a.clone()], &new[b.clone()]);
    if anchors.is_empty() {
        replace(stack);
        return;
    }
    let (mut end_a, mut end_b) = (a.end, b.end);
    for &(x, y) in anchors.iter().rev() {
        let (x, y) = (a.start + x, b.start + y);
        stack.push(Task::Region(x + 1..end_a, y + 1..end_b));
        stack.push(equal(x, y, 1));
        (end_a, end_b) = (x, y);
    }
    stack.push(Task::Region(a.start..end_a, b.start..end_b));
}

/// The longest increasing run of lines that occur exactly once on each side.
fn anchors(old: &[u64], new: &[u64]) -> Vec<(usize, usize)> {
    // Per hash: how often it occurs on each side, and where on the right.
    let mut seen: HashMap<u64, (u32, u32, usize)> = HashMap::new();
    for hash in old {
        seen.entry(*hash).or_default().0 += 1;
    }
    for (index, hash) in new.iter().enumerate() {
        if let Some(entry) = seen.get_mut(hash) {
            entry.1 += 1;
            entry.2 = index;
        }
    }
    let pairs: Vec<(usize, usize)> = old
        .iter()
        .enumerate()
        .filter_map(|(x, hash)| match seen.get(hash) {
            Some(&(1, 1, y)) => Some((x, y)),
            _ => None,
        })
        .collect();
    // Patience sorting: `tails[n]` ends the best run of length `n + 1` found so far.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous = vec![usize::MAX; pairs.len()];
    for (index, &(_, y)) in pairs.iter().enumerate() {
        let length = tails.partition_point(|&tail| pairs[tail].1 < y);
        if length > 0 {
            previous[index] = tails[length - 1];
        }
        if length == tails.len() {
            tails.push(index);
        } else {
            tails[length] = index;
        }
    }
    let mut run = Vec::with_capacity(tails.len());
    let mut next = tails.last().copied().unwrap_or(usize::MAX);
    while next != usize::MAX {
        run.push(pairs[next]);
        next = previous[next];
    }
    run.reverse();
    run
}

fn change(old_index: usize, old_len: usize, new_index: usize, new_len: usize) -> DiffOp {
    if old_len == 0 {
        DiffOp::Insert {
            old_index,
            new_index,
            new_len,
        }
    } else if new_len == 0 {
        DiffOp::Delete {
            old_index,
            old_len,
            new_index,
        }
    } else {
        DiffOp::Replace {
            old_index,
            old_len,
            new_index,
            new_len,
        }
    }
}

fn shifted(op: DiffOp, old_start: usize, new_start: usize) -> DiffOp {
    let (old, new) = (op.old_range(), op.new_range());
    if matches!(op, DiffOp::Equal { .. }) {
        DiffOp::Equal {
            old_index: old_start + old.start,
            new_index: new_start + new.start,
            len: old.len(),
        }
    } else {
        change(
            old_start + old.start,
            old.len(),
            new_start + new.start,
            new.len(),
        )
    }
}

/// Appends `op`, joining it with a previous one of the same nature.
fn push(ops: &mut Vec<DiffOp>, op: DiffOp) {
    let is_equal = |op: &DiffOp| matches!(op, DiffOp::Equal { .. });
    if let Some(last) = ops.last_mut()
        && is_equal(last) == is_equal(&op)
    {
        let old = last.old_range().start..op.old_range().end;
        let new = last.new_range().start..op.new_range().end;
        *last = if is_equal(&op) {
            DiffOp::Equal {
                old_index: old.start,
                new_index: new.start,
                len: old.len(),
            }
        } else {
            change(old.start, old.len(), new.start, new.len())
        };
        return;
    }
    ops.push(op);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn soon() -> Instant {
        Instant::now() + std::time::Duration::from_secs(5)
    }

    /// Applies the operations to `old` and checks they describe `new`, in order and without gaps.
    fn check(old: &[u64], new: &[u64]) -> Vec<DiffOp> {
        let ops = align_hashes(old, new, soon());
        let (mut x, mut y) = (0, 0);
        for op in &ops {
            assert_eq!((op.old_range().start, op.new_range().start), (x, y));
            if matches!(op, DiffOp::Equal { .. }) {
                assert_eq!(old[op.old_range()], new[op.new_range()]);
            }
            x = op.old_range().end;
            y = op.new_range().end;
        }
        assert_eq!((x, y), (old.len(), new.len()));
        ops
    }

    #[test]
    fn small_changes_in_a_long_file_stay_small() {
        let old: Vec<u64> = (0..100_000).collect();
        let mut new = old.clone();
        new[10] = 1_000_000;
        new.remove(50_000);
        new.insert(90_000, 2_000_000);
        let ops = check(&old, &new);
        let changes: Vec<_> = ops
            .iter()
            .filter(|op| !matches!(op, DiffOp::Equal { .. }))
            .collect();
        assert_eq!(changes.len(), 3);
        assert!(
            changes
                .iter()
                .all(|op| op.old_range().len() <= 1 && op.new_range().len() <= 1)
        );
    }

    #[test]
    fn repeated_lines_between_anchors_are_aligned() {
        let old: Vec<u64> = (0..30_000)
            .map(|n| if n % 3 == 0 { n } else { 1 })
            .collect();
        let mut new = old.clone();
        new.insert(15_000, 1);
        check(&old, &new);
    }

    #[test]
    fn a_huge_region_without_unique_lines_is_one_replacement() {
        let old = vec![1_u64; 30_000];
        let new = vec![2_u64; 30_000];
        assert_eq!(check(&old, &new).len(), 1);
    }

    #[test]
    fn empty_sides() {
        assert!(check(&[], &[]).is_empty());
        assert_eq!(check(&[], &[1, 2]).len(), 1);
        assert_eq!(check(&[1], &[]).len(), 1);
    }
}
