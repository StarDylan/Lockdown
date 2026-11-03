//! The tray icon, drawn in code: a disc in the color of the highest active
//! level with the count in it, a gray ring when all is clear, and a hollow
//! dashed ring while offline.

use lockdown_protocol::Level;

pub const SIZE: u32 = 32;

/// 3×5 digits, one row per byte, high bit on the left.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

pub fn color(level: Level) -> [u8; 3] {
    match level {
        Level::Info => [0x8a, 0x8a, 0x8a],
        Level::Notice => [0x2f, 0x6f, 0xae],
        Level::Warning => [0xa8, 0x6f, 0x00],
        Level::Critical => [0xc4, 0x52, 0x0c],
        Level::Emergency => [0xd4, 0x11, 0x1e],
    }
}

/// RGBA pixels, `SIZE`×`SIZE`.
pub fn draw(online: bool, highest: Option<Level>, count: usize) -> Vec<u8> {
    let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
    let c = (SIZE as f32 - 1.0) / 2.0;
    let gray = [0x8a, 0x8a, 0x8a];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let rgb = match (online, highest) {
                (true, Some(l)) if d <= 15.0 => Some(color(l)),
                (true, None) if (11.5..=15.0).contains(&d) => Some(gray),
                (false, _) if (12.5..=15.0).contains(&d) && ((x / 4 + y / 4) % 2 == 0) => {
                    Some(gray)
                }
                _ => None,
            };
            if let Some(rgb) = rgb {
                put(&mut px, x, y, rgb);
            }
        }
    }
    if online && highest.is_some() && count > 0 {
        let n = count.min(9);
        // 3×5 digit scaled by 4 → 12×20, centered.
        let (ox, oy, k) = (10, 6, 4);
        for (row, bits) in DIGITS[n].iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) != 0 {
                    for dy in 0..k {
                        for dx in 0..k {
                            put(
                                &mut px,
                                ox + col * k + dx,
                                oy + row as u32 * k + dy,
                                [255; 3],
                            );
                        }
                    }
                }
            }
        }
    }
    px
}

fn put(px: &mut [u8], x: u32, y: u32, rgb: [u8; 3]) {
    let i = ((y * SIZE + x) * 4) as usize;
    px[i..i + 3].copy_from_slice(&rgb);
    px[i + 3] = 255;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_shows_level_color_and_count() {
        let px = draw(true, Some(Level::Emergency), 2);
        assert_eq!(px.len(), (SIZE * SIZE * 4) as usize);
        // Top-left of the disc is red, the digit's first pixel is white.
        let at = |x: u32, y: u32| &px[((y * SIZE + x) * 4) as usize..][..4];
        assert_eq!(at(16, 2), [0xd4, 0x11, 0x1e, 255]);
        assert_eq!(at(10, 6), [255, 255, 255, 255]);
        assert_eq!(at(0, 0)[3], 0);
    }
}
