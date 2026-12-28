//! Icons drawn in code: SF Symbols may not be used outside Apple platforms.

pub type Rgb = [u8; 3];

/// A square picture, rows from top to bottom.
pub struct Pixels {
    pub size: u32,
    pub rgba: Vec<[u8; 4]>,
}

/// Renders `inside` (coordinates are 0..1) with 4x4 supersampling as a transparent image.
fn draw(size: u32, color: Rgb, inside: impl Fn(f32, f32) -> bool) -> Pixels {
    const N: u32 = 4;
    let pixel = |i: u32| {
        let at = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / N as f32) / size as f32;
        let hits = (0..N * N).filter(|s| inside(at(i % size, s % N), at(i / size, s / N))).count() as u32;
        [color[0], color[1], color[2], (hits * 255 / (N * N)) as u8]
    };
    Pixels { size, rgba: (0..size * size).map(pixel).collect() }
}

/// Rounded rectangle from (x0, y0) to (x1, y1) with corner radius r.
fn rrect(x: f32, y: f32, [x0, y0, x1, y1]: [f32; 4], r: f32) -> bool {
    let dx = (x0 + r - x).max(x - (x1 - r)).max(0.0);
    let dy = (y0 + r - y).max(y - (y1 - r)).max(0.0);
    dx * dx + dy * dy <= r * r
}

fn in_cup(x: f32, y: f32) -> bool {
    let body = y >= 0.34 && rrect(x, y, [0.12, 0.14, 0.70, 0.76], 0.2);
    let handle = x > 0.66
        && rrect(x, y, [0.50, 0.38, 0.92, 0.66], 0.13)
        && !rrect(x, y, [0.56, 0.45, 0.85, 0.59], 0.07);
    let saucer = rrect(x, y, [0.06, 0.83, 0.82, 0.90], 0.035);
    let steam = [0.29, 0.47].iter().any(|&s| rrect(x, y, [s, 0.08, s + 0.06, 0.26], 0.03));
    body || handle || saucer || steam
}

pub fn cup(size: u32, color: Rgb) -> Pixels {
    draw(size, color, in_cup)
}

pub fn fork_and_knife(size: u32, color: Rgb) -> Pixels {
    draw(size, color, |x, y| {
        let tines = [0.16, 0.265, 0.37].iter().any(|&s| rrect(x, y, [s, 0.06, s + 0.06, 0.36], 0.03));
        let fork = tines || rrect(x, y, [0.16, 0.28, 0.43, 0.46], 0.09) || rrect(x, y, [0.255, 0.40, 0.335, 0.94], 0.04);
        let blade = x <= 0.76 && rrect(x, y, [0.60, 0.06, 0.92, 0.58], 0.16);
        fork || blade || rrect(x, y, [0.68, 0.40, 0.76, 0.94], 0.04)
    })
}

/// A filled circle with a check mark cut out.
pub fn check(size: u32, color: Rgb) -> Pixels {
    draw(size, color, |x, y| {
        // distance to the segment from a to b
        let near = |a: (f32, f32), b: (f32, f32)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (x - a.0 - t * dx).hypot(y - a.1 - t * dy) < 0.045
        };
        (x - 0.5).hypot(y - 0.5) < 0.46 && !near((0.30, 0.52), (0.44, 0.66)) && !near((0.44, 0.66), (0.70, 0.36))
    })
}

/// 3x5 digits, one row per item, the highest of the three bits is the left column.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7], [2, 6, 2, 2, 7], [7, 1, 7, 4, 7], [7, 1, 7, 1, 7], [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7], [7, 4, 7, 5, 7], [7, 1, 1, 1, 1], [7, 5, 7, 5, 7], [7, 5, 7, 1, 7],
];

const BADGE: u32 = 32;

/// Draws `lit` pixels in white on a colored rounded square.
fn badge(color: Rgb, lit: impl Fn(u32, u32) -> bool) -> Pixels {
    let mut square = draw(BADGE, color, |x, y| rrect(x, y, [0.0, 0.0, 1.0, 1.0], 0.2));
    for (i, px) in square.rgba.iter_mut().enumerate() {
        if lit(i as u32 % BADGE, i as u32 / BADGE) {
            *px = [255; 4];
        }
    }
    square
}

pub fn cup_badge(color: Rgb) -> Pixels {
    let at = |p: u32| (p as f32 + 0.5 - 3.0) / (BADGE as f32 - 6.0);
    badge(color, |x, y| in_cup(at(x), at(y)))
}

/// Up to two digits: there is no text next to a tray icon outside macOS, so the minutes left go into it.
pub fn minutes(n: u32, color: Rgb) -> Pixels {
    const CELL: u32 = 4; // two digits and a gap: 7 cells = 28 px
    let digits = if n < 10 { vec![n] } else { vec![n / 10 % 10, n % 10] };
    let left = (BADGE - (digits.len() as u32 * 4 - 1) * CELL) / 2;
    let top = (BADGE - 5 * CELL) / 2;
    badge(color, |x, y| {
        let (Some(cx), Some(cy)) = (x.checked_sub(left), y.checked_sub(top)) else { return false };
        let (cx, cy) = (cx / CELL, cy / CELL);
        let Some(&d) = digits.get((cx / 4) as usize) else { return false };
        cy < 5 && cx % 4 < 3 && DIGITS[d as usize][cy as usize] >> (2 - cx % 4) & 1 == 1
    })
}
