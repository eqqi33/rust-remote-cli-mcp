/// Captured BGRA screen frame (`width * height * 4` bytes, BGRA order).
pub struct CapturedFrame {
    pub width: u16,
    pub height: u16,
    pub bgra: Vec<u8>,
}

pub struct ScreenCapturer {
    scale: f32,
    scaled: Vec<u8>,
    #[cfg(target_os = "windows")]
    gdi: Option<WinGdiCache>,
    #[cfg(not(target_os = "windows"))]
    last_dims: (u16, u16),
}

/// On Windows (when running as LocalSystem service in Session 1), switches the calling thread
/// to the currently active input desktop (e.g. `Default` <-> `Winlogon` for Lock Screen PIN / UAC).
/// Returns `true` if the desktop switched (so callers can reset cached GDI handles).
#[cfg(target_os = "windows")]
pub fn sync_thread_to_input_desktop() -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, GetThreadDesktop,
        GetUserObjectInformationW, OpenInputDesktop, SetThreadDesktop, UOI_NAME,
    };
    use windows::Win32::System::Threading::GetCurrentThreadId;

    unsafe {
        // 0x0200_0000 = MAXIMUM_ALLOWED (requests read/write/switch rights granted to token)
        let Ok(input_desk) = OpenInputDesktop(
            DESKTOP_CONTROL_FLAGS(0),
            false,
            DESKTOP_ACCESS_FLAGS(0x0200_0000),
        ) else {
            return false;
        };

        let mut in_name = [0u16; 128];
        let mut in_len = 0u32;
        let has_in = GetUserObjectInformationW(
            HANDLE(input_desk.0),
            UOI_NAME,
            Some(in_name.as_mut_ptr() as *mut c_void),
            (in_name.len() * 2) as u32,
            Some(&mut in_len),
        )
        .is_ok();

        let mut switched = false;
        if has_in {
            let mut cur_name = [0u16; 128];
            let mut cur_len = 0u32;
            let has_cur = match GetThreadDesktop(GetCurrentThreadId()) {
                Ok(cur_desk) if !cur_desk.is_invalid() => GetUserObjectInformationW(
                    HANDLE(cur_desk.0),
                    UOI_NAME,
                    Some(cur_name.as_mut_ptr() as *mut c_void),
                    (cur_name.len() * 2) as u32,
                    Some(&mut cur_len),
                )
                .is_ok(),
                _ => false,
            };

            if !has_cur || in_len != cur_len || in_name[..(in_len as usize / 2).min(128)] != cur_name[..(cur_len as usize / 2).min(128)] {
                if SetThreadDesktop(input_desk).is_ok() {
                    switched = true;
                }
            }
        }
        let _ = CloseDesktop(input_desk);
        switched
    }
}

#[cfg(not(target_os = "windows"))]
pub fn sync_thread_to_input_desktop() -> bool {
    false
}

#[cfg(target_os = "windows")]
struct WinGdiCache {
    mem_dc: windows::Win32::Graphics::Gdi::HDC,
    hbmp: windows::Win32::Graphics::Gdi::HBITMAP,
    old_obj: windows::Win32::Graphics::Gdi::HGDIOBJ,
    bits: *const u8,
    raw_w: i32,
    raw_h: i32,
}

#[cfg(target_os = "windows")]
impl Drop for WinGdiCache {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, SelectObject};
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            let _ = DeleteObject(self.hbmp);
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

impl ScreenCapturer {
    pub fn new(scale: f32) -> Self {
        Self {
            scale: scale.clamp(0.35, 1.0),
            scaled: Vec::new(),
            #[cfg(target_os = "windows")]
            gdi: None,
            #[cfg(not(target_os = "windows"))]
            last_dims: (1280, 720),
        }
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale.clamp(0.35, 1.0);
    }

    #[cfg(target_os = "windows")]
    pub fn dimensions(&self) -> (u16, u16, i32, i32) {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        let raw_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1);
        let raw_h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(1);
        let w = ((raw_w as f32 * self.scale).round() as i32).clamp(320, raw_w) as u16;
        let h = ((raw_h as f32 * self.scale).round() as i32).clamp(240, raw_h) as u16;
        (w, h, raw_w, raw_h)
    }

    #[cfg(not(target_os = "windows"))]
    pub fn dimensions(&mut self) -> (u16, u16, i32, i32) {
        if let Ok(frame) = self.capture() {
            self.last_dims = (frame.width, frame.height);
        }
        let (w, h) = self.last_dims;
        (w, h, i32::from(w), i32::from(h))
    }

    #[cfg(target_os = "windows")]
    pub fn capture(&mut self) -> Result<CapturedFrame, String> {
        use std::ffi::c_void;
        use windows::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
        };

        // Follow Secure Desktop transitions (Default <-> Winlogon for Lock Screen PIN & UAC)
        if sync_thread_to_input_desktop() {
            self.gdi = None;
        }

        let (out_w, out_h, raw_w, raw_h) = self.dimensions();

        // Reuse persistent memory DC + DIBSection across frames, but acquire/release GetDC(None) per frame
        // so Windows' shared DC pool never goes stale or stalls BitBlt.
        let screen_dc = unsafe { GetDC(None) };
        if screen_dc.is_invalid() {
            return Err("GetDC(NULL) failed".to_string());
        }

        let needs_init = match &self.gdi {
            Some(c) => c.raw_w != raw_w || c.raw_h != raw_h,
            None => true,
        };
        if needs_init {
            self.gdi = None;
            unsafe {
                let mem_dc = CreateCompatibleDC(screen_dc);
                if mem_dc.is_invalid() {
                    ReleaseDC(None, screen_dc);
                    return Err("CreateCompatibleDC failed".to_string());
                }
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: raw_w,
                        biHeight: -raw_h, // top-down
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                    .map_err(|e| {
                        let _ = DeleteDC(mem_dc);
                        ReleaseDC(None, screen_dc);
                        format!("CreateDIBSection: {e}")
                    })?;
                if bits.is_null() {
                    let _ = DeleteObject(hbmp);
                    let _ = DeleteDC(mem_dc);
                    ReleaseDC(None, screen_dc);
                    return Err("CreateDIBSection returned null bits".to_string());
                }
                let old_obj = SelectObject(mem_dc, hbmp);
                self.gdi = Some(WinGdiCache {
                    mem_dc,
                    hbmp,
                    old_obj,
                    bits: bits as *const u8,
                    raw_w,
                    raw_h,
                });
            }
        }

        let cache = self.gdi.as_ref().unwrap();
        let byte_len = (raw_w as usize) * (raw_h as usize) * 4;
        let blt_res = unsafe {
            let r = BitBlt(
                cache.mem_dc,
                0,
                0,
                raw_w,
                raw_h,
                screen_dc,
                0,
                0,
                SRCCOPY,
            );
            ReleaseDC(None, screen_dc);
            r
        };
        if let Err(e) = blt_res {
            self.gdi = None; // self-heal on next frame
            return Err(format!("BitBlt failed: {e}"));
        }

        let cache = self.gdi.as_ref().unwrap();
        let out_bytes = unsafe {
            // Overlay live Windows mouse cursor directly onto cached mem_dc
            use windows::Win32::UI::WindowsAndMessaging::{
                CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo,
                HICON, ICONINFO,
            };
            let mut ci = CURSORINFO {
                cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            if GetCursorInfo(&mut ci).is_ok()
                && (ci.flags.0 & CURSOR_SHOWING.0) != 0
                && !ci.hCursor.is_invalid()
            {
                let hicon = HICON(ci.hCursor.0);
                let mut ii = ICONINFO::default();
                let (hx, hy) = if GetIconInfo(hicon, &mut ii).is_ok() {
                    if !ii.hbmMask.is_invalid() {
                        let _ = DeleteObject(ii.hbmMask);
                    }
                    if !ii.hbmColor.is_invalid() {
                        let _ = DeleteObject(ii.hbmColor);
                    }
                    (ii.xHotspot as i32, ii.yHotspot as i32)
                } else {
                    (0, 0)
                };
                let _ = DrawIconEx(
                    cache.mem_dc,
                    ci.ptScreenPos.x - hx,
                    ci.ptScreenPos.y - hy,
                    hicon,
                    0,
                    0,
                    0,
                    None,
                    DI_NORMAL,
                );
            }

            // Downscale directly from DIBSection memory without an extra 8MB memcpy
            let raw_slice = std::slice::from_raw_parts(cache.bits, byte_len);
            downscale_bgra(
                raw_slice,
                raw_w as usize,
                raw_h as usize,
                out_w as usize,
                out_h as usize,
                &mut self.scaled,
            )
        };

        Ok(CapturedFrame {
            width: out_w,
            height: out_h,
            bgra: out_bytes,
        })
    }

    /// Linux X11 / Wayland screen capture:
    /// - Wayland (`WAYLAND_DISPLAY`): uses `grim -t ppm -`
    /// - X11: uses `import -window root -silent ppm:-` (ImageMagick)
    #[cfg(target_os = "linux")]
    pub fn capture(&mut self) -> Result<CapturedFrame, String> {
        use std::process::Command;

        let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let output = if is_wayland {
            Command::new("grim")
                .args(["-t", "ppm", "-"])
                .output()
                .map_err(|e| format!("Wayland capture requires `grim` installed: {e}"))?
        } else {
            Command::new("import")
                .args(["-window", "root", "-silent", "ppm:-"])
                .output()
                .map_err(|e| format!("X11 capture requires `imagemagick` (`import`) installed: {e}"))?
        };

        if !output.status.success() {
            return Err(format!(
                "Linux screen capture failed ({})",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }

        let (raw_w, raw_h, raw_bgra) = parse_ppm_p6_to_bgra(&output.stdout)
            .ok_or_else(|| "Failed to parse PPM P6 screenshot".to_string())?;
        let out_w = ((f32::from(raw_w) * self.scale).round() as u16).clamp(320, raw_w);
        let out_h = ((f32::from(raw_h) * self.scale).round() as u16).clamp(240, raw_h);
        self.last_dims = (out_w, out_h);

        let bgra = downscale_bgra(
            &raw_bgra,
            raw_w as usize,
            raw_h as usize,
            out_w as usize,
            out_h as usize,
            &mut self.scaled,
        );
        Ok(CapturedFrame {
            width: out_w,
            height: out_h,
            bgra,
        })
    }

    /// macOS CoreGraphics screen capture via built-in `screencapture -x -t bmp`
    /// (respects macOS TCC Screen Recording permission cleanly).
    #[cfg(target_os = "macos")]
    pub fn capture(&mut self) -> Result<CapturedFrame, String> {
        use std::process::Command;

        let tmp = std::env::temp_dir().join(format!(
            "rust-remote-mac-cap-{}.bmp",
            std::process::id()
        ));
        let status = Command::new("screencapture")
            .args(["-x", "-t", "bmp"])
            .arg(&tmp)
            .status()
            .map_err(|e| format!("macOS screencapture failed: {e}"))?;
        if !status.success() {
            return Err("macOS screencapture failed (grant Screen Recording permission)".to_string());
        }
        let bytes = std::fs::read(&tmp).map_err(|e| format!("read screencapture bmp: {e}"))?;
        let _ = std::fs::remove_file(&tmp);

        let (raw_w, raw_h, raw_bgra) = parse_bmp_to_bgra(&bytes)
            .ok_or_else(|| "Failed to parse macOS BMP screenshot".to_string())?;
        let out_w = ((f32::from(raw_w) * self.scale).round() as u16).clamp(320, raw_w);
        let out_h = ((f32::from(raw_h) * self.scale).round() as u16).clamp(240, raw_h);
        self.last_dims = (out_w, out_h);

        let bgra = downscale_bgra(
            &raw_bgra,
            raw_w as usize,
            raw_h as usize,
            out_w as usize,
            out_h as usize,
            &mut self.scaled,
        );
        Ok(CapturedFrame {
            width: out_w,
            height: out_h,
            bgra,
        })
    }
}

fn downscale_bgra(
    src: &[u8],
    rw: usize,
    rh: usize,
    ow: usize,
    oh: usize,
    scratch: &mut Vec<u8>,
) -> Vec<u8> {
    if ow == rw && oh == rh {
        return src.to_vec();
    }
    scratch.resize(ow * oh * 4, 0);
    for y in 0..oh {
        let sy = (y * rh) / oh;
        let src_row = sy * rw * 4;
        let dst_row = y * ow * 4;
        for x in 0..ow {
            let sx = (x * rw) / ow;
            let s = src_row + sx * 4;
            let d = dst_row + x * 4;
            scratch[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    scratch.clone()
}

/// Pure-Rust binary PPM (`P6`) parser -> `(width, height, bgra)` for Linux `grim`/`import`.
#[allow(dead_code)]
pub fn parse_ppm_p6_to_bgra(bytes: &[u8]) -> Option<(u16, u16, Vec<u8>)> {
    if !bytes.starts_with(b"P6") {
        return None;
    }
    let mut i = 2usize;
    let mut nums = Vec::with_capacity(3);
    while nums.len() < 3 && i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let val: usize = std::str::from_utf8(&bytes[start..i]).ok()?.parse().ok()?;
        nums.push(val);
    }
    if nums.len() < 3 || i >= bytes.len() {
        return None;
    }
    i += 1; // single whitespace byte after maxval
    let (w, h, maxval) = (nums[0], nums[1], nums[2]);
    if w == 0 || h == 0 || maxval != 255 {
        return None;
    }
    let rgb_len = w.checked_mul(h)?.checked_mul(3)?;
    if bytes.len() < i + rgb_len {
        return None;
    }
    let rgb = &bytes[i..i + rgb_len];
    let mut bgra = Vec::with_capacity(w * h * 4);
    for px in rgb.chunks_exact(3) {
        bgra.push(px[2]); // B
        bgra.push(px[1]); // G
        bgra.push(px[0]); // R
        bgra.push(255);   // A
    }
    Some((w as u16, h as u16, bgra))
}

/// Pure-Rust uncompressed 24/32-bit BMP parser -> `(width, height, top-down bgra)` for macOS `screencapture`.
#[allow(dead_code)]
pub fn parse_bmp_to_bgra(bytes: &[u8]) -> Option<(u16, u16, Vec<u8>)> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return None;
    }
    let data_offset = u32::from_le_bytes(bytes[10..14].try_into().ok()?) as usize;
    let raw_w = i32::from_le_bytes(bytes[18..22].try_into().ok()?);
    let raw_h = i32::from_le_bytes(bytes[22..26].try_into().ok()?);
    let bpp = u16::from_le_bytes(bytes[28..30].try_into().ok()?);
    if raw_w <= 0 || raw_h == 0 || (bpp != 24 && bpp != 32) {
        return None;
    }
    let w = raw_w as usize;
    let h = raw_h.unsigned_abs() as usize;
    let top_down = raw_h < 0;
    let bytes_per_px = (bpp / 8) as usize;
    let row_stride = (w * bytes_per_px).div_ceil(4) * 4;
    if bytes.len() < data_offset + row_stride * h {
        return None;
    }

    let mut bgra = vec![0u8; w * h * 4];
    for y in 0..h {
        let src_y = if top_down { y } else { h - 1 - y };
        let src_row = data_offset + src_y * row_stride;
        let dst_row = y * w * 4;
        for x in 0..w {
            let s = src_row + x * bytes_per_px;
            let d = dst_row + x * 4;
            bgra[d] = bytes[s];
            bgra[d + 1] = bytes[s + 1];
            bgra[d + 2] = bytes[s + 2];
            bgra[d + 3] = 255;
        }
    }
    Some((w as u16, h as u16, bgra))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ppm_p6_to_bgra() {
        let mut ppm = b"P6\n2 1\n255\n".to_vec();
        ppm.extend_from_slice(&[255, 0, 0, 0, 128, 255]); // red, sky
        let (w, h, bgra) = parse_ppm_p6_to_bgra(&ppm).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(&bgra[0..4], &[0, 0, 255, 255]);
        assert_eq!(&bgra[4..8], &[255, 128, 0, 255]);
    }

    #[test]
    fn parses_24bit_bmp_to_bgra() {
        let mut bmp = vec![0u8; 54 + 8]; // 2x1 24-bit (stride 8)
        bmp[0..2].copy_from_slice(b"BM");
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&2i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&1i32.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        bmp[54..60].copy_from_slice(&[10, 20, 30, 40, 50, 60]);
        let (w, h, bgra) = parse_bmp_to_bgra(&bmp).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(&bgra[0..4], &[10, 20, 30, 255]);
        assert_eq!(&bgra[4..8], &[40, 50, 60, 255]);
    }
}
