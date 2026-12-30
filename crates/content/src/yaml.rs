//! What the YAML grammar can read.

/// Whether `text` nests its blocks deeper than the grammar's scanner can keep (its state holds some 250 levels, and past
/// them the parser aborts the process): such a text must not be parsed. Every level is a further column, or two (a list
/// may stand at its key's own column).
pub fn too_deep(text: &str) -> bool {
    const MAX_COLUMNS: usize = 120;
    let mut columns: Vec<usize> = Vec::new();
    for line in text.lines() {
        let b = line.as_bytes();
        for (i, &c) in b.iter().enumerate() {
            if matches!(c, b' ' | b'\t') { continue; }
            while columns.last().is_some_and(|&last| last > i) { columns.pop(); }
            if columns.last() != Some(&i) { columns.push(i); }
            if columns.len() > MAX_COLUMNS { return true; }
            if !(matches!(c, b'-' | b'?' | b':') && b.get(i + 1).is_none_or(|n| matches!(n, b' ' | b'\t'))) { break; }
        }
    }
    false
}
