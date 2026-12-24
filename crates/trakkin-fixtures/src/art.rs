use std::io::{self, Write};

use flate2::{Compression, write::ZlibEncoder};

fn chunk(png: &mut Vec<u8>, tag: &[u8; 4], bytes: &[u8]) {
    png.extend((bytes.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend(tag);
    png.extend(bytes);
    png.extend(crc32fast::hash(&png[start..]).to_be_bytes());
}

/// Draws the middle of a scene that is 180 pixels tall.
pub fn picture(seed: u32, width: u8, height: u8) -> io::Result<Vec<u8>> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(
        &mut png,
        b"IHDR",
        &[0, 0, 0, width, 0, 0, 0, height, 8, 2, 0, 0, 0],
    );
    let mut pixels = ZlibEncoder::new(Vec::new(), Compression::fast());
    let [r, g, b, x] = seed.to_le_bytes();
    let (width, height) = (i32::from(width), i32::from(height));
    let top = (180 - height) / 2;
    let mut line = Vec::with_capacity(1 + width as usize * 3);
    for row in top..top + height {
        line.clear();
        line.push(0);
        for col in 0..width {
            let color = if row > 128 + (col - 75).abs() / 3 {
                [r / 6, g / 6, 44]
            } else if row > 85 + (col - 32).abs() / 2 {
                [r / 3, g / 3, 70]
            } else if (col - 30 - i32::from(x % 60)).pow(2) + (row - 67).pow(2) < 605 {
                [255, 215, 145]
            } else {
                [r / 2 + (row / 2) as u8, g / 2 + 35, b / 2 + 72]
            };
            line.extend(color);
        }
        pixels.write_all(&line)?;
    }
    chunk(&mut png, b"IDAT", &pixels.finish()?);
    chunk(&mut png, b"IEND", &[]);
    Ok(png)
}
