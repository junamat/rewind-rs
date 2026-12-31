//! Texture with the digits of combo numbers.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

const CELL: [u32; 2] = [64, 96];
const HEIGHT: f32 = 88.0;

/// Width of a digit relative to the height of its cell.
pub const ASPECT: f32 = CELL[0] as f32 / CELL[1] as f32;

pub struct Atlas {
    pub size: [u32; 2],
    /// One byte per pixel, starting with the largest mipmap.
    pub levels: Vec<Vec<u8>>,
}

/// Texture coordinates of a digit as `[left, top, right, bottom]`.
pub fn uv(digit: usize) -> [f32; 4] {
    [digit as f32 / 10.0, 0.0, (digit + 1) as f32 / 10.0, 1.0]
}

pub fn atlas() -> Atlas {
    let size = [CELL[0] * 10, CELL[1]];
    let mut pixels = vec![0u8; (size[0] * size[1]) as usize];
    let font = FontRef::try_from_slice(damascene_fonts_roboto::ROBOTO_MEDIUM).expect("the font is built in");
    let scaled = font.as_scaled(PxScale::from(HEIGHT));
    let baseline = (CELL[1] as f32 + scaled.scale().y * 0.60) * 0.5;
    for digit in 0..10u32 {
        let id = font.glyph_id(char::from(b'0' + digit as u8));
        let left = digit * CELL[0];
        let x = left as f32 + (CELL[0] as f32 - scaled.h_advance(id)) * 0.5;
        let Some(outline) = font.outline_glyph(id.with_scale_and_position(HEIGHT, point(x, baseline))) else {
            continue;
        };
        let bounds = outline.px_bounds();
        outline.draw(|dx, dy, coverage| {
            let (x, y) = (bounds.min.x as i32 + dx as i32, bounds.min.y as i32 + dy as i32);
            let inside = (left as i32..(left + CELL[0]) as i32).contains(&x) && (0..size[1] as i32).contains(&y);
            if inside {
                pixels[y as usize * size[0] as usize + x as usize] = (coverage.min(1.0) * 255.0) as u8;
            }
        });
    }

    let mut levels = vec![pixels];
    let (mut width, mut height) = (size[0] as usize, size[1] as usize);
    // Stops while the cells still have whole sizes, so digits never bleed into each other.
    for _ in 0..4 {
        let source = &levels[levels.len() - 1];
        let (w, h) = (width / 2, height / 2);
        let at = |x: usize, y: usize| source[y * width + x] as u32;
        let half = (0..w * h)
            .map(|i| (i % w * 2, i / w * 2))
            .map(|(x, y)| ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)) / 4) as u8)
            .collect();
        levels.push(half);
        (width, height) = (w, h);
    }
    Atlas { size, levels }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_digit_is_drawn_inside_its_cell() {
        let atlas = super::atlas();
        let width = atlas.size[0] as usize;
        for digit in 0..10 {
            let column = |x: usize| (0..atlas.size[1] as usize).any(|y| atlas.levels[0][y * width + x] > 0);
            let left = digit * width / 10;
            let right = left + width / 10;
            assert!((left..right).any(column));
            assert!(!column(left) && !column(right - 1), "digit {digit} touches its neighbour");
        }
    }
}
