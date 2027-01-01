use crate::capture::ScreenRect;
use crate::ocr::TextBox;

#[derive(Debug, Clone)]
pub struct OverlayItem {
    pub rect: TextBox,
    pub text: String,
}

#[cfg(windows)]
pub struct OverlayWindow {
    hwnd: windows::Win32::Foundation::HWND,
    visible: bool,
}

#[cfg(windows)]
impl OverlayWindow {
    pub fn new() -> anyhow::Result<Self> {
        use windows::core::w;
        use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, RegisterClassW, SetLayeredWindowAttributes,
            SetWindowDisplayAffinity, LWA_COLORKEY, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
            WS_POPUP,
        };

        unsafe extern "system" fn wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class_name = w!("NoxScreenTranslatorOverlay");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            // WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST;
            let hwnd = CreateWindowExW(
                ex_style,
                class_name,
                w!("NoxOverlay"),
                WS_POPUP,
                0,
                0,
                100,
                40,
                None,
                None,
                Some(hinst.into()),
                None,
            )?;

            // Color-key transparency (#010203 -> BGR 0x00030201)
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0x00030201), 0, LWA_COLORKEY);
            // Exclude overlay from OCR screen capture (prevents self-capture feedback loop)
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);

            Ok(Self {
                hwnd,
                visible: false,
            })
        }
    }

    pub fn hide(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }

    pub fn show(&mut self, screen_rect: ScreenRect, items: &[OverlayItem], is_subtitle: bool) {
        use windows::Win32::Foundation::{COLORREF, RECT};
        use windows::Win32::Graphics::Gdi::{
            BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
            InvalidateRect, SelectObject, SetBkMode, SetTextColor, UpdateWindow, CLIP_DEFAULT_PRECIS,
            DEFAULT_CHARSET, DEFAULT_PITCH, DEFAULT_QUALITY, DT_CENTER, DT_LEFT, DT_NOPREFIX,
            DT_VCENTER, DT_WORDBREAK, FF_SWISS, FW_BOLD, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
            TRANSPARENT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNA,
        };

        let w = screen_rect.width();
        let h = screen_rect.height();
        if w <= 0 || h <= 0 || items.is_empty() {
            self.hide();
            return;
        }

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                screen_rect.left,
                screen_rect.top,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            if !self.visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                self.visible = true;
            }
            let _ = InvalidateRect(Some(self.hwnd), None, true);
            let _ = UpdateWindow(self.hwnd);

            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(self.hwnd, &mut ps);

            // Clear with transparent color-key (#010203 -> BGR 0x00030201)
            let key_brush = CreateSolidBrush(COLORREF(0x00030201));
            let full = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            FillRect(hdc, &full, key_brush);
            let _ = DeleteObject(key_brush.into());

            // Dark pill background (#131820 -> BGR 0x00201813)
            let bg_brush = CreateSolidBrush(COLORREF(0x00201813));
            let text_color = if is_subtitle {
                COLORREF(0x00AEF2FF) // #fff2ae warm subtitle yellow
            } else {
                COLORREF(0x00FFFFFF) // crisp white for novel pages
            };
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, text_color);

            let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
            for item in items {
                let bh = item.rect.height() as i32;
                let px = bh.clamp(14, if is_subtitle { 28 } else { 22 });
                let hfont = CreateFontW(
                    -px,
                    0,
                    0,
                    0,
                    FW_BOLD.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    DEFAULT_QUALITY,
                    (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                    windows::core::PCWSTR(font_name.as_ptr()),
                );
                let old_font = SelectObject(hdc, hfont.into());

                let mut box_rc = RECT {
                    left: (item.rect.left as i32 - 6).max(0),
                    top: (item.rect.top as i32 - 3).max(0),
                    right: (item.rect.right as i32 + 6).min(w),
                    bottom: (item.rect.bottom as i32 + 3).min(h),
                };
                if is_subtitle {
                    // Expand subtitle pill nicely across bottom width for Vietnamese length
                    box_rc.left = (w / 16).min(box_rc.left);
                    box_rc.right = (w - w / 16).max(box_rc.right);
                }
                FillRect(hdc, &box_rc, bg_brush);

                let mut wide: Vec<u16> = item.text.encode_utf16().collect();
                let mut pad_rc = RECT {
                    left: box_rc.left + 6,
                    top: box_rc.top + 2,
                    right: box_rc.right - 6,
                    bottom: box_rc.bottom - 2,
                };
                let flags = if is_subtitle {
                    DT_CENTER | DT_VCENTER | DT_WORDBREAK | DT_NOPREFIX
                } else {
                    DT_LEFT | DT_WORDBREAK | DT_NOPREFIX
                };
                DrawTextW(hdc, &mut wide, &mut pad_rc, flags);

                SelectObject(hdc, old_font);
                let _ = DeleteObject(hfont.into());
            }

            let _ = DeleteObject(bg_brush.into());
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
}

#[cfg(windows)]
impl Drop for OverlayWindow {
    fn drop(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(not(windows))]
pub struct OverlayWindow;

#[cfg(not(windows))]
impl OverlayWindow {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self)
    }
    pub fn hide(&mut self) {}
    pub fn show(&mut self, _screen_rect: ScreenRect, _items: &[OverlayItem], _is_subtitle: bool) {}
}
