use image::{Rgb, RgbImage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn subtitle_band(self) -> Self {
        let w = self.width() as f32;
        let h = self.height() as f32;
        Self {
            left: self.left + (w * 0.04) as i32,
            top: self.top + (h * 0.57) as i32,
            right: self.left + (w * 0.96) as i32,
            bottom: self.top + (h * 0.765) as i32,
        }
    }
}

/// Tiny grayscale signature for ~1ms pixel-diff change detection (used by upcoming OCR loop).
#[allow(dead_code)]
pub fn frame_signature(img: &RgbImage) -> Vec<i16> {
    let thumb = image::imageops::resize(img, 96, 64, image::imageops::FilterType::Triangle);
    thumb
        .pixels()
        .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as i16)
        .collect()
}

#[allow(dead_code)]
pub fn frames_similar(a: &[i16], b: &[i16]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let mut sum_diff: u64 = 0;
    let mut big_pixels: usize = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        let d = (x - y).abs() as u64;
        sum_diff += d;
        if d > 14 {
            big_pixels += 1;
        }
    }
    (sum_diff as f64 / a.len() as f64) < 1.5 && big_pixels < 24
}

#[cfg(windows)]
pub fn find_nox_window() -> Option<ScreenRect> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GetClassNameW, GetWindowRect, GetWindowTextW, IsIconic,
        IsWindowVisible,
    };

    struct State {
        best: Option<(u8, ScreenRect)>,
    }

    unsafe extern "system" fn enum_children(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam.0 as *mut Option<ScreenRect>);
        if IsWindowVisible(hwnd).as_bool() {
            let mut cls = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut cls);
            let name = String::from_utf16_lossy(&cls[..len as usize]);
            if name == "subWin" {
                let mut r = RECT::default();
                if GetWindowRect(hwnd, &mut r).is_ok() {
                    let sr = ScreenRect {
                        left: r.left,
                        top: r.top,
                        right: r.right,
                        bottom: r.bottom,
                    };
                    if sr.width() > 150 && sr.height() > 150 {
                        let better = match *state {
                            Some(cur) => sr.width() * sr.height() > cur.width() * cur.height(),
                            None => true,
                        };
                        if better {
                            *state = Some(sr);
                        }
                    }
                }
            }
        }
        BOOL(1)
    }

    unsafe extern "system" fn enum_top(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam.0 as *mut State);
        if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
            let mut buf = [0u16; 256];
            let len = GetWindowTextW(hwnd, &mut buf);
            let title = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
            if title.starts_with("noxplayer") {
                let prio = if title == "noxplayer1" { 0 } else { 1 };
                let mut best_child: Option<ScreenRect> = None;
                let _ = EnumChildWindows(
                    Some(hwnd),
                    Some(enum_children),
                    LPARAM(&mut best_child as *mut _ as isize),
                );
                let rect = if let Some(c) = best_child {
                    Some(c)
                } else {
                    let mut r = RECT::default();
                    if GetWindowRect(hwnd, &mut r).is_ok() {
                        let sr = ScreenRect {
                            left: r.left + 4,
                            top: r.top + 40,
                            right: r.right - 52,
                            bottom: r.bottom - 8,
                        };
                        if sr.width() > 150 && sr.height() > 150 {
                            Some(sr)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                if let Some(sr) = rect {
                    let replace = match state.best {
                        Some((p, _)) => prio < p,
                        None => true,
                    };
                    if replace {
                        state.best = Some((prio, sr));
                    }
                }
            }
        }
        BOOL(1)
    }

    let mut state = State { best: None };
    unsafe {
        let _ = EnumWindows(Some(enum_top), LPARAM(&mut state as *mut _ as isize));
    }
    state.best.map(|(_, r)| r)
}

#[allow(dead_code)]
#[cfg(windows)]
pub fn capture_rect(rect: ScreenRect) -> Option<RgbImage> {
    use std::ffi::c_void;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        SRCCOPY,
    };

    let w = rect.width();
    let h = rect.height();
    if w <= 0 || h <= 0 {
        return None;
    }

    unsafe {
        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbm = CreateCompatibleBitmap(hdc_screen, w, h);
        let old = SelectObject(hdc_mem, hbm.into());
        let ok = BitBlt(hdc_mem, 0, 0, w, h, Some(hdc_screen), rect.left, rect.top, SRCCOPY);
        if ok.is_err() {
            SelectObject(hdc_mem, old);
            let _ = DeleteObject(hbm.into());
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(None, hdc_screen);
            return None;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        GetDIBits(
            hdc_mem,
            hbm,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbm.into());
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);

        let mut img = RgbImage::new(w as u32, h as u32);
        for (idx, p) in img.pixels_mut().enumerate() {
            let b = buf[idx * 4];
            let g = buf[idx * 4 + 1];
            let r = buf[idx * 4 + 2];
            *p = Rgb([r, g, b]);
        }
        Some(img)
    }
}

#[cfg(not(windows))]
pub fn find_nox_window() -> Option<ScreenRect> {
    None
}

#[cfg(not(windows))]
pub fn capture_rect(_rect: ScreenRect) -> Option<RgbImage> {
    None
}
