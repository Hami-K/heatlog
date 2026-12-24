//! Program icons as pixels: from an exe on disk for the Library, from a
//! window's class for "Pick from running". Neither opens a process.

use std::path::Path;

use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

/// Width, height and RGBA pixels.
pub type Pixels = (usize, usize, Vec<u8>);

/// A game's picture for the Library: the first of its icon sources that
/// gives one, an exe's icon or a launcher's PNG or JPEG.
pub fn of_game(game: &heatlog::library::Game) -> Option<Pixels> {
    heatlog::library::icon_sources(game)
        .iter()
        .find_map(|path| {
            let is_exe = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("exe"));
            match is_exe {
                true => of_exe(path),
                false => {
                    let rgba = image::open(path).ok()?.into_rgba8();
                    let (w, h) = rgba.dimensions();
                    Some((w as usize, h as usize, rgba.into_raw()))
                }
            }
        })
}

/// The large icon an exe carries, as Explorer shows it.
pub fn of_exe(exe: &Path) -> Option<Pixels> {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ExtractIconExW;
    let mut large = HICON::default();
    // SAFETY: one icon out, into a handle we own and destroy below.
    let found = unsafe {
        ExtractIconExW(
            &HSTRING::from(exe.as_os_str()),
            0,
            Some(&mut large),
            None,
            1,
        )
    };
    if found == 0 || large.is_invalid() {
        return None;
    }
    let pixels = pixels(large);
    // SAFETY: ExtractIconExW's icon is ours to destroy, once.
    unsafe {
        let _ = DestroyIcon(large);
    }
    pixels
}

/// A window's icon, from its class: no message is sent to the window.
/// The class owns the icon, so it is not destroyed here.
pub fn of_window(window: windows::Win32::Foundation::HWND) -> Option<Pixels> {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassLongPtrW, GCLP_HICON, GCLP_HICONSM};
    // SAFETY: a read-only query of the window's class.
    let icon = unsafe {
        match GetClassLongPtrW(window, GCLP_HICON) {
            0 => GetClassLongPtrW(window, GCLP_HICONSM),
            icon => icon,
        }
    };
    (icon != 0).then(|| pixels(HICON(icon as *mut _))).flatten()
}

fn pixels(icon: HICON) -> Option<Pixels> {
    // SAFETY: GDI queries on bitmaps GetIconInfo hands us, which we delete;
    // the buffer is sized from the bitmap's own dimensions.
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let color = info.hbmColor;
        let result = (|| {
            if color.is_invalid() {
                return None;
            }
            let mut bitmap = BITMAP::default();
            if GetObjectW(
                HGDIOBJ(color.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some((&mut bitmap as *mut BITMAP).cast()),
            ) == 0
            {
                return None;
            }
            let (w, h) = (bitmap.bmWidth as usize, bitmap.bmHeight as usize);
            if w == 0 || h == 0 || w > 256 || h > 256 {
                return None;
            }
            let mut header = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bgra = vec![0u8; w * h * 4];
            let dc = CreateCompatibleDC(None);
            let lines = GetDIBits(
                dc,
                color,
                0,
                h as u32,
                Some(bgra.as_mut_ptr().cast()),
                &mut header,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(dc);
            if lines == 0 {
                return None;
            }
            // Old icons have no alpha at all: show them opaque.
            let no_alpha = bgra.chunks(4).all(|p| p[3] == 0);
            for p in bgra.chunks_mut(4) {
                p.swap(0, 2);
                if no_alpha {
                    p[3] = 255;
                }
            }
            Some((w, h, bgra))
        })();
        let _ = DeleteObject(HGDIOBJ(color.0));
        let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        result
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_exe_on_disk_gives_its_icon_with_alpha() {
        let notepad = std::path::Path::new(r"C:\Windows\System32\notepad.exe");
        let (w, h, rgba) = super::of_exe(notepad).expect("notepad has an icon");
        assert!(w >= 16 && h >= 16);
        assert_eq!(rgba.len(), w * h * 4);
        assert!(rgba.chunks(4).any(|p| p[3] > 0), "not all transparent");
        assert!(super::of_exe(std::path::Path::new(r"C:\nope\none.exe")).is_none());
    }
}
