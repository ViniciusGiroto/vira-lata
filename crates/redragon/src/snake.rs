//! A snake for this 63-key board. The firmware's own version also walks the numeric
//! keypad and navigation keys, which the K614 does not have, so it keeps vanishing.

use crate::boards::{Board, KeyDef};

const LENGTH: usize = 9;
/// Keys per second at normal speed.
const KEYS_PER_SECOND: f32 = 12.0;

pub struct Snake {
    path: Vec<usize>,
    head: f32,
}

/// A closed loop over every key. It zigzags down the rows, climbs back along the
/// edge where it ended, and repeats from that side until it is back at the start.
fn path(board: &Board) -> Vec<usize> {
    let rows = board.rows();
    let edge = |f: fn(f32, f32) -> f32, side: fn(&KeyDef) -> f32| {
        board.keys.iter().map(side).reduce(f).unwrap_or_default()
    };
    let (left, right) = (edge(f32::min, |k| k.x1), edge(f32::max, |k| k.x2));
    let mut path = Vec::new();
    let mut from_left = true;
    loop {
        for row in &rows {
            if from_left {
                path.extend(row.iter().map(|k| k.index));
            } else {
                path.extend(row.iter().rev().map(|k| k.index));
            }
            from_left = !from_left;
        }
        // The next row would have started on this side, so the zigzag ended here.
        let inner = rows.get(1..rows.len().saturating_sub(1));
        for row in inner.unwrap_or_default().iter().rev() {
            // Rows that stop short of the edge are skipped, such as the one
            // beside a tall Enter key.
            let Some(key) = (if from_left { row.first() } else { row.last() }) else {
                continue;
            };
            let gap = if from_left {
                key.x1 - left
            } else {
                right - key.x2
            };
            if gap < 20.0 {
                path.push(key.index);
            }
        }
        if from_left {
            return path;
        }
    }
}

impl Snake {
    pub fn new(board: &Board) -> Self {
        Self {
            path: path(board),
            head: 0.0,
        }
    }

    /// Lit keys as `(key, position along the path 0..1, brightness 0..1)`, from
    /// tail to head, so the head wins where the snake crosses itself.
    pub fn step(&mut self, dt: f32) -> impl Iterator<Item = (usize, f32, f32)> {
        let len = self.path.len();
        self.head = (self.head + KEYS_PER_SECOND * dt) % len as f32;
        let head = self.head as usize;
        (0..LENGTH).rev().filter_map(move |i| {
            let at = (head + len).checked_sub(i)?.checked_rem(len)?;
            let value = (1.0 - i as f32 / LENGTH as f32).powf(1.5);
            Some((*self.path.get(at)?, at as f32 / len as f32, value))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boards::BOARDS;

    #[test]
    fn path_visits_every_key_without_jumps() {
        for board in BOARDS {
            let path = path(board);
            assert!((0..board.keys.len()).all(|i| path.contains(&i)));
            for (i, from) in path.iter().enumerate() {
                let (a, b) = (&board.keys[*from], &board.keys[path[(i + 1) % path.len()]]);
                assert_ne!(a.index, b.index);
                // Gap between the two rectangles; keys are about 32 wide, 10 apart.
                let dx = (a.x1.max(b.x1) - a.x2.min(b.x2)).max(0.0);
                let dy = (a.y1.max(b.y1) - a.y2.min(b.y2)).max(0.0);
                assert!(dx < 20.0 && dy < 20.0, "{} -> {}", a.label, b.label);
            }
        }
    }
}
