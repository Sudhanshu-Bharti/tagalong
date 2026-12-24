//! What a hit looks like, by the type of the attack. No OS calls.

use Move::*;
use Shape::*;

/// How long one lasts, in ms.
pub const MS: u32 = 480;

#[derive(Clone, Copy)]
enum Move {
    /// Away from the middle.
    Burst,
    Rise,
    Fall,
    /// Around the middle.
    Circle,
}

/// Rows of up to 5 bits, in art pixels. Lit ones get the first colour, or the second one in the middle.
#[derive(Clone, Copy)]
enum Shape {
    Star,
    Flame,
    Drop,
    Bolt,
    Leaf,
    Rock,
    Bubble,
    Dot,
}

impl Shape {
    fn rows(self) -> [u8; 5] {
        match self {
            Star => [0b00100, 0b00100, 0b11111, 0b00100, 0b00100],
            Flame => [0b00100, 0b01100, 0b01110, 0b11111, 0b01110],
            Drop => [0b00100, 0b01110, 0b11111, 0b11111, 0b01110],
            Bolt => [0b00011, 0b00110, 0b01111, 0b00110, 0b01000],
            Leaf => [0b00011, 0b01111, 0b11110, 0b11100, 0b10000],
            Rock => [0b01100, 0b11110, 0b11111, 0b01110, 0b00000],
            Bubble => [0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
            Dot => [0b00000, 0b01100, 0b01100, 0b00000, 0b00000],
        }
    }
}

const EFFECTS: [(&str, Shape, Move, u32, u32); 18] = [
    ("Normal", Star, Burst, 0xfff0f0f0, 0xffffffff),
    ("Fire", Flame, Rise, 0xfff06820, 0xffffd848),
    ("Water", Drop, Burst, 0xff3890f0, 0xffb0e0ff),
    ("Electric", Bolt, Burst, 0xfff8d030, 0xfffff8b0),
    ("Grass", Leaf, Circle, 0xff58b048, 0xffa8e070),
    ("Ice", Star, Fall, 0xff70d0e8, 0xfff0ffff),
    ("Fighting", Star, Burst, 0xffe05030, 0xffffe070),
    ("Poison", Bubble, Rise, 0xffa048c0, 0xffe0a0f0),
    ("Ground", Rock, Burst, 0xffc8a050, 0xffe8d090),
    ("Flying", Leaf, Burst, 0xffb8c8f8, 0xffffffff),
    ("Psychic", Bubble, Circle, 0xfff05888, 0xffffc0d8),
    ("Bug", Dot, Circle, 0xffa8b820, 0xffe0f070),
    ("Rock", Rock, Fall, 0xff988048, 0xffd0b878),
    ("Ghost", Flame, Circle, 0xff705898, 0xffb8a0e0),
    ("Dragon", Flame, Burst, 0xff7038f8, 0xffc0a0ff),
    ("Dark", Bubble, Fall, 0xff483848, 0xff887888),
    ("Steel", Star, Burst, 0xffa8a8c0, 0xfff0f0ff),
    ("Fairy", Star, Rise, 0xfff090b0, 0xffffe0f0),
];

/// Draw it over a picture that is `across` pixels wide, `ms` after the hit. `reach` is how far it
/// spreads from the middle, and `zoom` is the size of an art pixel. Parts outside are left out.
pub fn draw(px: &mut [u32], across: usize, middle: (i32, i32), reach: f32, zoom: i32, kind: &str, ms: u32) {
    let Some(&(_, shape, way, outer, inner)) = EFFECTS.iter().find(|e| e.0 == kind).filter(|_| ms < MS) else { return };
    let t = ms as f32 / MS as f32;
    let down = px.len() as i32 / across as i32;
    for i in 0..7 {
        // Spread evenly, but not in step.
        let angle = i as f32 / 7.0 * std::f32::consts::TAU + 0.4;
        let own = (t * 1.3 - (i % 3) as f32 * 0.15).clamp(0.0, 1.0);
        if own <= 0.0 || own >= 1.0 {
            continue;
        }
        let (sin, cos) = angle.sin_cos();
        let (x, y) = match way {
            Burst => (cos * own, sin * own),
            Rise => (cos * 0.7, 0.6 - own * 1.4 + sin * 0.3),
            Fall => (cos * 0.7, own * 1.5 - 0.9 + sin * 0.2),
            Circle => ((angle + own * 3.0).cos() * 0.8, (angle + own * 3.0).sin() * 0.6),
        };
        // Whole art pixels, like the sprites.
        let at = |middle: i32, off: f32| middle + (off * reach / zoom as f32) as i32 * zoom - 5 * zoom / 2;
        let (left, top) = (at(middle.0, x), at(middle.1, y));
        for (row, bits) in shape.rows().into_iter().enumerate() {
            for col in (0..5).filter(|c| bits >> (4 - c) & 1 == 1) {
                let color = if (1..4).contains(&row) && (1..4).contains(&col) { inner } else { outer };
                for (dx, dy) in (0..zoom * zoom).map(|n| (n % zoom, n / zoom)) {
                    let (x, y) = (left + col * zoom + dx, top + row as i32 * zoom + dy);
                    if (0..across as i32).contains(&x) && (0..down).contains(&y) {
                        px[y as usize * across + x as usize] = color;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_has_an_effect_that_ends() {
        for kind in crate::wild::types() {
            let lit = |ms, middle| {
                let mut px = vec![0; 80 * 60];
                draw(&mut px, 80, middle, 24.0, 2, kind, ms);
                px.iter().filter(|p| **p != 0).count()
            };
            assert!((MS / 4..MS * 3 / 4).step_by(30).all(|ms| lit(ms, (40, 30)) > 50), "{kind}");
            assert_eq!(lit(MS, (40, 30)), 0);
            // Most of it is outside.
            lit(200, (-5, 58));
        }
    }
}
