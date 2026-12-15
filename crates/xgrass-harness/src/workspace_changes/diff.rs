//! Whole-file line comparison producing unified-diff hunks with a bounded
//! edit distance; very large rewrites degrade to one whole-file replacement.

use super::types::{WorkspaceDiffHunk, WorkspaceFileDiff};

/// Context lines around each change, the unified-diff default.
pub const CONTEXT_LINES: usize = 3;

/// Maximum edits or product size we will run Myers over. Beyond this the
/// comparison degrades to whole-file replacement, mirroring DSH's timeout.
const MAX_MYERS_EDITS: usize = 2_000;
const MAX_MYERS_WORK: usize = 2_000_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    pub hunks: Vec<WorkspaceDiffHunk>,
    pub coarse: bool,
    pub added: u64,
    pub deleted: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

/// Content lines of a text; empty text is zero lines. Trailing `\r` is dropped
/// so CRLF and LF files compare by content.
fn lines(text: Option<&str>) -> Vec<String> {
    let Some(text) = text else {
        return Vec::new();
    };
    if text.is_empty() {
        return Vec::new();
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    body.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect()
}

/// Whether a byte slice looks binary: a NUL in the first 8000 bytes, the same
/// probe git uses.
pub fn is_binary_bytes(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|byte| *byte == 0)
}

/// Compare two optional texts line by line. `None` means the file did not
/// exist; both sides absent yields no hunks.
pub fn compare_text(before: Option<&str>, after: Option<&str>) -> Comparison {
    let old = lines(before);
    let new = lines(after);
    let old_refs: Vec<&str> = old.iter().map(String::as_str).collect();
    let new_refs: Vec<&str> = new.iter().map(String::as_str).collect();

    let edits = match diff_lines(&old_refs, &new_refs) {
        Some(edits) => edits,
        None => {
            let hunks = vec![WorkspaceDiffHunk {
                old_start: 1,
                old_lines: old.len() as u64,
                new_start: 1,
                new_lines: new.len() as u64,
                lines: old
                    .iter()
                    .map(|line| format!("-{line}"))
                    .chain(new.iter().map(|line| format!("+{line}")))
                    .collect(),
            }];
            return Comparison {
                hunks,
                coarse: true,
                added: new.len() as u64,
                deleted: old.len() as u64,
            };
        }
    };

    let mut rows: Vec<(char, String, Option<u64>, Option<u64>)> = Vec::new();
    let mut old_no = 1u64;
    let mut new_no = 1u64;
    for edit in edits {
        match edit {
            Edit::Equal(i, _) => {
                rows.push((' ', old[i].clone(), Some(old_no), Some(new_no)));
                old_no += 1;
                new_no += 1;
            }
            Edit::Delete(i) => {
                rows.push(('-', old[i].clone(), Some(old_no), None));
                old_no += 1;
            }
            Edit::Insert(j) => {
                rows.push(('+', new[j].clone(), None, Some(new_no)));
                new_no += 1;
            }
        }
    }

    let changed: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.0 != ' ')
        .map(|(index, _)| index)
        .collect();
    if changed.is_empty() {
        return Comparison::default();
    }

    // Group changed indices into ranges expanded by context, merging overlaps.
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for index in changed {
        let start = index.saturating_sub(CONTEXT_LINES);
        let end = (index + CONTEXT_LINES + 1).min(rows.len());
        match ranges.last_mut() {
            Some((_, last_end)) if start <= *last_end => {
                if end > *last_end {
                    *last_end = end;
                }
            }
            _ => ranges.push((start, end)),
        }
    }

    let mut added = 0u64;
    let mut deleted = 0u64;
    let mut hunks = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        let slice = &rows[start..end];
        let old_count = slice.iter().filter(|row| row.0 != '+').count() as u64;
        let new_count = slice.iter().filter(|row| row.0 != '-').count() as u64;
        let old_start = slice
            .iter()
            .find_map(|row| row.2)
            .unwrap_or_else(|| rows[..start].iter().filter(|row| row.2.is_some()).count() as u64 + 1);
        let new_start = slice
            .iter()
            .find_map(|row| row.3)
            .unwrap_or_else(|| rows[..start].iter().filter(|row| row.3.is_some()).count() as u64 + 1);
        let mut lines = Vec::with_capacity(slice.len());
        for (kind, text, _, _) in slice {
            if *kind == '+' {
                added += 1;
            } else if *kind == '-' {
                deleted += 1;
            }
            lines.push(format!("{kind}{text}"));
        }
        hunks.push(WorkspaceDiffHunk {
            old_start,
            old_lines: old_count,
            new_start,
            new_lines: new_count,
            lines,
        });
    }

    Comparison {
        hunks,
        coarse: false,
        added,
        deleted,
    }
}

fn diff_lines(a: &[&str], b: &[&str]) -> Option<Vec<Edit>> {
    // Trim common prefix and suffix first; typical edits shrink to a few lines.
    let mut prefix = 0usize;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let a_mid = &a[prefix..a.len() - suffix];
    let b_mid = &b[prefix..b.len() - suffix];
    let mut edits = Vec::with_capacity(a.len().max(b.len()));
    for index in 0..prefix {
        edits.push(Edit::Equal(index, index));
    }
    if !a_mid.is_empty() || !b_mid.is_empty() {
        let mid = myers(a_mid, b_mid)?;
        for edit in mid {
            edits.push(match edit {
                Edit::Equal(i, j) => Edit::Equal(i + prefix, j + prefix),
                Edit::Delete(i) => Edit::Delete(i + prefix),
                Edit::Insert(j) => Edit::Insert(j + prefix),
            });
        }
    }
    for offset in 0..suffix {
        edits.push(Edit::Equal(
            a.len() - suffix + offset,
            b.len() - suffix + offset,
        ));
    }
    Some(edits)
}

fn myers(a: &[&str], b: &[&str]) -> Option<Vec<Edit>> {
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return Some((0..m).map(Edit::Insert).collect());
    }
    if m == 0 {
        return Some((0..n).map(Edit::Delete).collect());
    }
    if n > MAX_MYERS_EDITS || m > MAX_MYERS_EDITS || n.saturating_mul(m) > MAX_MYERS_WORK {
        return None;
    }
    let max = n + m;
    let offset = max as isize + 1;
    let mut v = vec![0isize; 2 * max + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=max {
        trace.push(v.clone());
        let mut k = -(d as isize);
        while k <= d as isize {
            let idx = (offset + k) as usize;
            let mut x = if k == -(d as isize)
                || (k != d as isize && v[idx - 1] < v[idx + 1])
            {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k;
            while x < n as isize
                && y < m as isize
                && a[x as usize] == b[y as usize]
            {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x >= n as isize && y >= m as isize {
                return Some(backtrack(&trace, offset, n, m, d));
            }
            k += 2;
        }
    }
    None
}

fn backtrack(trace: &[Vec<isize>], offset: isize, n: usize, m: usize, d_final: usize) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut x = n as isize;
    let mut y = m as isize;
    for d in (1..=d_final).rev() {
        let v = &trace[d];
        let k = x - y;
        let prev_k = if k == -(d as isize)
            || (k != d as isize && v[(offset + k - 1) as usize] < v[(offset + k + 1) as usize])
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = v[(offset + prev_k) as usize];
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            edits.push(Edit::Equal((x - 1) as usize, (y - 1) as usize));
            x -= 1;
            y -= 1;
        }
        if x == prev_x {
            edits.push(Edit::Insert(prev_y as usize));
            y = prev_y;
        } else {
            edits.push(Edit::Delete(prev_x as usize));
            x = prev_x;
        }
    }
    while x > 0 && y > 0 {
        edits.push(Edit::Equal((x - 1) as usize, (y - 1) as usize));
        x -= 1;
        y -= 1;
    }
    edits.reverse();
    edits
}

/// Build a text comparison payload for a listed file.
pub fn text_diff(before: Option<&str>, after: Option<&str>) -> (WorkspaceFileDiff, Comparison) {
    let comparison = compare_text(before, after);
    let diff = WorkspaceFileDiff {
        kind: "text".into(),
        before: before.is_some(),
        after: after.is_some(),
        hunks: comparison.hunks.clone(),
        coarse: comparison.coarse,
    };
    (diff, comparison)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_file_counts_and_marks_creation() {
        let (diff, comparison) = text_diff(None, Some("a\nb\nc"));
        assert_eq!(comparison.added, 3);
        assert_eq!(comparison.deleted, 0);
        assert!(diff.before == false && diff.after);
        assert_eq!(diff.hunks.len(), 1);
        assert_eq!(diff.hunks[0].new_start, 1);
        assert_eq!(diff.hunks[0].lines, vec!["+a", "+b", "+c"]);
    }

    #[test]
    fn edits_keep_context_and_line_numbers() {
        let before = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        let after = "1\n2\n3\n4\nfive\n6\n7\n8\n9\n";
        let comparison = compare_text(Some(before), Some(after));
        assert_eq!(comparison.added, 1);
        assert_eq!(comparison.deleted, 1);
        assert_eq!(comparison.hunks.len(), 1);
        let hunk = &comparison.hunks[0];
        assert_eq!(hunk.old_start, 2);
        assert_eq!(hunk.old_lines, 7);
        assert_eq!(hunk.new_start, 2);
        assert_eq!(hunk.new_lines, 7);
        assert!(hunk.lines.contains(&"-5".to_string()));
        assert!(hunk.lines.contains(&"+five".to_string()));
    }

    #[test]
    fn identical_text_has_no_hunks() {
        let comparison = compare_text(Some("a\n"), Some("a"));
        assert!(comparison.hunks.is_empty());
        assert_eq!(comparison.added, 0);
        assert_eq!(comparison.deleted, 0);
    }

    #[test]
    fn empty_text_is_zero_lines_and_crlf_matches_lf() {
        let comparison = compare_text(Some("a\r\nb\r\n"), Some("a\nb\n"));
        assert!(comparison.hunks.is_empty());
    }
}
