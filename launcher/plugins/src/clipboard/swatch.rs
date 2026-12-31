//! A picture of one color.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

const WIDTH: u32 = 160;
const HEIGHT: u32 = 160;

/// The color is in its name, so it is as private as the clip.
pub fn name([r, g, b, a]: [u8; 4]) -> String {
    format!("{r:02x}{g:02x}{b:02x}{a:02x}.png")
}

pub fn save(folder: &Path, color: [u8; 4]) -> io::Result<PathBuf> {
    let path = folder.join(name(color));
    if !path.exists() {
        fs::create_dir_all(folder)?;
        fs::write(&path, png(color))?;
    }
    Ok(path)
}

/// One color needs a palette with one entry, so all pixels are zero.
fn png([r, g, b, a]: [u8; 4]) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        file.extend((data.len() as u32).to_be_bytes());
        let start = file.len();
        file.extend(kind);
        file.extend(data);
        let sum = crc(&file[start..]);
        file.extend(sum.to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend(WIDTH.to_be_bytes());
    head.extend(HEIGHT.to_be_bytes());
    // One bit for each pixel, from the palette.
    head.extend([1, 3, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"PLTE", &[r, g, b]);
    chunk(b"tRNS", &[a]);
    // Each line begins with a byte that says "no filter".
    let pixels = vec![0; (HEIGHT * (1 + WIDTH / 8)) as usize];
    let size = pixels.len() as u16;
    let mut data = vec![0x78, 0x01, 1];
    data.extend(size.to_le_bytes());
    data.extend((!size).to_le_bytes());
    data.extend(&pixels);
    // The checksum of only zeros: the first half stays 1, the second counts.
    data.extend(((u32::from(size)) << 16 | 1).to_be_bytes());
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    file
}

fn crc(bytes: &[u8]) -> u32 {
    let mut sum = u32::MAX;
    for byte in bytes {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = (sum >> 1) ^ (0xedb8_8320 & (sum & 1).wrapping_neg());
        }
    }
    !sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::AnyThread;
    use objc2_app_kit::NSBitmapImageRep;
    use objc2_foundation::NSData;

    #[test]
    fn macos_can_read_it() {
        assert_eq!(crc(b"IEND"), 0xae42_6082);
        let data = NSData::with_bytes(&png([255, 136, 0, 255]));
        let picture = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data);
        let picture = picture.expect("a picture");
        assert_eq!((picture.pixelsWide(), picture.pixelsHigh()), (160, 160));
    }
}
