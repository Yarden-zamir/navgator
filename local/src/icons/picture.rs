//! Draws any picture that macOS can read, such as png, ico, svg or an app
//! icon, at the exact size in which it shows.

use objc2::{rc::Retained, AnyThread};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage,
    NSImageInterpolation,
};
use objc2_foundation::{NSData, NSDictionary, NSPoint, NSRect, NSSize};

/// Larger sources are no icon and take too much memory to draw.
const LARGEST: isize = 8192;

/// Square and ready to show: a small picture that is scaled while it is drawn
/// looks rough.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub px: u32,
    /// Four bytes for a pixel; the colors are not multiplied with alpha.
    pub rgba: Vec<u8>,
    pub shade: Shade,
}

/// Whether the picture needs help on some backgrounds, such as a black logo on
/// a dark theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shade {
    #[default]
    Any,
    Dark,
    Light,
}

pub(super) struct Drawn {
    pub picture: Picture,
    /// A banner: as an icon, it is a line that nobody can read.
    pub is_banner: bool,
    pub png: Vec<u8>,
}

pub(super) fn from_bytes(bytes: &[u8], px: u32) -> Option<Drawn> {
    let data = NSData::with_bytes(bytes);
    draw(&*NSImage::initWithData(NSImage::alloc(), &data)?, px)
}

/// Fit the image into a square, in the middle.
pub(super) fn draw(image: &NSImage, px: u32) -> Option<Drawn> {
    let too_large = image
        .representations()
        .iter()
        .any(|rep| rep.pixelsWide() > LARGEST || rep.pixelsHigh() > LARGEST);
    let from = image.size();
    if too_large || from.width <= 0. || from.height <= 0. || px == 0 {
        return None;
    }
    let side = px as isize;
    // SAFETY: a null pointer makes the bitmap own its memory, and the numbers
    // describe one 32 bit RGBA pixel.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            side,
            side,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            side * 4,
            32,
        )
    }?;
    let full = f64::from(px);
    let scale = full / from.width.max(from.height);
    let size = NSSize::new(from.width * scale, from.height * scale);
    let at = NSPoint::new((full - size.width) / 2., (full - size.height) / 2.);
    // The current context belongs to this thread only.
    let before = NSGraphicsContext::currentContext();
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
    context.setImageInterpolation(NSImageInterpolation::High);
    NSGraphicsContext::setCurrentContext(Some(&context));
    image.drawInRect(NSRect::new(at, size));
    context.flushGraphics();
    NSGraphicsContext::setCurrentContext(before.as_deref());

    let rgba = pixels(&bitmap, px)?;
    // A file that macOS takes for a picture but that paints nothing.
    if rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
        return None;
    }
    // SAFETY: an empty dictionary has no value of a wrong type.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(Drawn {
        is_banner: size.width.min(size.height) * 1.7 < full,
        picture: Picture {
            px,
            shade: shade(&rgba),
            rgba,
        },
        png: png.to_vec(),
    })
}

fn pixels(bitmap: &Retained<NSBitmapImageRep>, px: u32) -> Option<Vec<u8>> {
    let data = bitmap.bitmapData();
    if data.is_null() {
        return None;
    }
    let length = px as usize * px as usize * 4;
    // SAFETY: the bitmap was made with this many bytes and lives until the copy
    // is done; nothing draws into it any more.
    let mut rgba = unsafe { std::slice::from_raw_parts(data, length) }.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for color in &mut pixel[..3] {
            let full = (u32::from(*color) * 255).checked_div(alpha);
            *color = full.unwrap_or(0).min(255) as u8;
        }
    }
    Some(rgba)
}

fn shade(rgba: &[u8]) -> Shade {
    let (mut dark, mut light, mut all) = (0, 0, 0);
    for pixel in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 100)
    {
        let [red, green, blue] = [pixel[0], pixel[1], pixel[2]].map(u32::from);
        let bright = (red * 299 + green * 587 + blue * 114) / 1000;
        all += 1;
        dark += u32::from(bright < 60);
        light += u32::from(bright > 215);
    }
    // A few pixels of another color do not make a black logo readable.
    if dark * 100 > all * 92 {
        Shade::Dark
    } else if light * 100 > all * 92 {
        Shade::Light
    } else {
        Shade::Any
    }
}
