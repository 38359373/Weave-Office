//! Geometry for numbers split across fonts or aligned on the right of a column.
//! Leave the source blocks untouched so paragraphs keep their original runs.
use super::{Block, COL_TOL, CONTINUATION_PROBE, is_cell_like};

pub(super) struct Position {
    pub left: f64,
    pub right: f64,
    pub suffix: Option<usize>,
    pub attached: bool,
}

fn amount_parts(left: &Block, right: &Block) -> bool {
    let a = left.text.trim();
    let b = right.text.trim();
    let prefix = a.strip_prefix('-').unwrap_or(a);
    let digit = |c: char| c.is_ascii_digit();
    (left.rotation - right.rotation).abs() <= 0.1
        && left.rect[0] < right.rect[0]
        && ((matches!(prefix, "¥" | "￥" | "$" | "€" | "£") && b.strip_prefix('-').unwrap_or(b).starts_with(digit))
            || (a.ends_with(digit) && matches!(b, "%" | "％")))
}

fn numeric(text: &str) -> bool {
    text.len() <= 96
        && text.bytes().any(|b| b.is_ascii_digit())
        && text.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || ".,-+()¥￥$€£%％".contains(c))
}

pub(super) fn positions(blocks: &[Block], from: &[Option<usize>], order: &[usize]) -> Vec<Position> {
    let mut pos: Vec<_> = blocks.iter().map(|b| Position { left: b.rect[0], right: b.rect[2], suffix: None, attached: false }).collect();
    // A currency sign and its digits may use different fonts. Keep their source
    // indices separate until the cell has actually been emitted.
    for (i, &parent) in from.iter().enumerate() {
        if let Some(p) = parent
            && pos[p].suffix.is_none()
            && !pos[p].attached
            && pos[i].suffix.is_none()
            && amount_parts(&blocks[p], &blocks[i])
        {
            pos[p].suffix = Some(i);
            pos[p].right = pos[i].right;
            pos[i].attached = true;
        }
    }
    let mut numbers: Vec<usize> = order
        .iter()
        .copied()
        .filter(|&i| {
            let b = &blocks[i];
            !pos[i].attached && b.rotation.abs() <= 0.1 && is_cell_like(b) && (pos[i].suffix.is_some() || numeric(&b.text))
        })
        .collect();
    numbers.sort_by(|&a, &b| pos[a].right.total_cmp(&pos[b].right));
    // Keep a tighter tolerance than the usual left-edge check. Equal-width
    // numbers already work, and close, left-aligned columns must stay separate.
    let mut remaining = numbers.as_slice();
    while let Some(&first) = remaining.first() {
        let len = remaining.iter().take_while(|&&i| pos[i].right - pos[first].right <= 1.).count();
        let (group, rest) = remaining.split_at(len.max(1));
        remaining = rest;
        if group.len() < 3 {
            continue;
        }
        let mut left = group.iter().map(|&i| pos[i].left).fold(f64::INFINITY, f64::min);
        if !group.iter().any(|&i| pos[i].left > left + COL_TOL) {
            continue;
        }
        let Some(&top) = group.iter().max_by(|&&a, &&b| blocks[a].rect[3].total_cmp(&blocks[b].rect[3])) else { continue };
        if let Some(header) = header_above(blocks, &pos, order, top, left) {
            left = left.min(pos[header].left);
            pos[header].left = left;
        }
        for &i in group {
            pos[i].left = left;
        }
    }
    pos
}

/// A label is often left-aligned even when all amounts are right-aligned.
/// Only look in the preceding row, between the neighbouring column and the
/// right edge of the amounts. Cap the probes on dense pages.
fn header_above(blocks: &[Block], pos: &[Position], order: &[usize], top: usize, left: f64) -> Option<usize> {
    let y = |i: usize| blocks[i].rect[3];
    let size = blocks[top].size.clamp(1., 72.);
    let start = order.partition_point(|&i| y(i) > y(top) + 0.55 * size);
    let prev = order.get(..start)?.iter().rev().take(CONTINUATION_PROBE).copied();
    let header_y = y(prev.clone().next()?);
    if header_y - y(top) > 3.5 * size {
        return None;
    }
    let lower = order
        .get(start..)?
        .iter()
        .copied()
        .take(CONTINUATION_PROBE)
        .take_while(|&i| y(i) >= y(top) - 0.55 * size)
        .filter(|&i| !pos[i].attached && pos[i].right < left)
        .map(|i| pos[i].right)
        .fold(left - 10. * size, f64::max);
    prev.take_while(|&i| header_y - y(i) <= 0.55 * size)
        .filter(|&i| !pos[i].attached && pos[i].left >= lower && pos[i].right <= pos[top].right + COL_TOL)
        .filter(|&i| is_cell_like(&blocks[i]) && !numeric(&blocks[i].text))
        .max_by(|&a, &b| pos[a].left.total_cmp(&pos[b].left))
}
