//! Icons stored in program files.

use std::{os::windows::ffi::OsStrExt, path::Path};

use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
        HBITMAP, HDC, ReleaseDC,
    },
    UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, HICON, ICONINFO, LR_DEFAULTCOLOR, PrivateExtractIconsW,
    },
};

/// Sharp at twice the size it is shown at, for screens with scaling.
const SIZE: usize = 32;

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the icon was created for this process and is destroyed once.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: GetIconInfo created the bitmap for the caller, who deletes it once.
            let _ = unsafe { DeleteObject(self.0.into()) };
        }
    }
}

struct Screen(HDC);

impl Drop for Screen {
    fn drop(&mut self) {
        // SAFETY: the context came from GetDC with the same window.
        unsafe { ReleaseDC(None::<HWND>, self.0) };
    }
}

/// The first icon in a program file, as a PNG image. `None` when it has none. The file is
/// only read as data, never run.
pub fn program_icon(path: &Path) -> Option<Vec<u8>> {
    let mut name = [0u16; 260];
    for (length, unit) in path.as_os_str().encode_wide().enumerate() {
        // The last unit must stay zero, so longer paths cannot be asked for.
        if length + 1 == name.len() {
            return None;
        }
        name[length] = unit;
    }
    let mut icons = [HICON::default()];
    // SAFETY: `name` is null-terminated and `icons` is writable.
    let found = unsafe {
        PrivateExtractIconsW(
            &name,
            0,
            SIZE as i32,
            SIZE as i32,
            Some(&mut icons),
            None,
            LR_DEFAULTCOLOR.0,
        )
    };
    if found != 1 || icons[0].is_invalid() {
        return None;
    }
    encode(pixels(&Icon(icons[0]))?)
}

/// Red, green, blue and opacity of every pixel, from the top left.
fn pixels(icon: &Icon) -> Option<Vec<u8>> {
    let mut info = ICONINFO::default();
    // SAFETY: the icon is valid and `info` is writable.
    unsafe { GetIconInfo(icon.0, &mut info) }.ok()?;
    let mask = Bitmap(info.hbmMask);
    let color = Bitmap(info.hbmColor);
    // Icons in black and white only have a mask. No current program uses them.
    if color.0.is_invalid() {
        return None;
    }
    // SAFETY: without a window this is the context of the whole screen.
    let screen = Screen(unsafe { GetDC(None) });
    let mut pixels = read(&screen, &color)?;
    let has_opacity = pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0);
    let mask = if has_opacity {
        None
    } else {
        read(&screen, &mask)
    };
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // Windows stores blue first.
        pixel.swap(0, 2);
        if !has_opacity {
            // Old icons mark transparent pixels as white in the mask.
            let transparent = mask.as_ref().is_some_and(|mask| mask[index * 4] != 0);
            pixel[3] = if transparent { 0 } else { 255 };
        }
    }
    Some(pixels)
}

fn read(screen: &Screen, bitmap: &Bitmap) -> Option<Vec<u8>> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE as i32,
            // Negative means that the first row is the top one.
            biHeight: -(SIZE as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buffer = vec![0u8; SIZE * SIZE * 4];
    // SAFETY: `buffer` holds SIZE rows of SIZE pixels of 32 bits, as `info` describes.
    let rows = unsafe {
        GetDIBits(
            screen.0,
            bitmap.0,
            0,
            SIZE as u32,
            Some(buffer.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    (rows == SIZE as i32).then_some(buffer)
}

fn encode(pixels: Vec<u8>) -> Option<Vec<u8>> {
    let mut image = Vec::new();
    let mut encoder = png::Encoder::new(&mut image, SIZE as u32, SIZE as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_has_an_icon_with_visible_and_transparent_pixels() {
        let windows = std::env::var("SystemRoot").unwrap();
        let image = program_icon(&Path::new(&windows).join("explorer.exe")).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(image))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; SIZE * SIZE * 4];
        reader.next_frame(&mut pixels).unwrap();
        let opacity = || pixels.as_chunks::<4>().0.iter().map(|pixel| pixel[3]);
        assert!(opacity().any(|a| a == 255) && opacity().any(|a| a == 0));
    }

    #[test]
    fn files_without_an_icon_have_none() {
        assert_eq!(program_icon(Path::new(file!())), None);
        assert_eq!(program_icon(Path::new(r"C:\no\such.exe")), None);
        assert_eq!(program_icon(Path::new(&"x".repeat(400))), None);
    }
}
