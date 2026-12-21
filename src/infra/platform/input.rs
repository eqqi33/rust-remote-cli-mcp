use std::collections::HashSet;

#[cfg(target_os = "windows")]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1,
    VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_F10, VK_F11, VK_F12, VK_HOME,
    VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR,
    VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB,
    VK_UP,
};

#[derive(Default)]
pub struct InputState {
    last_buttons: u8,
    held_vks: HashSet<u16>,
}

impl Drop for InputState {
    fn drop(&mut self) {
        self.release_all();
    }
}

impl InputState {
    /// Fail-safe release of all held mouse buttons and virtual keys on disconnect/error.
    #[cfg(target_os = "windows")]
    pub fn release_all(&mut self) {
        let mut inputs = Vec::new();
        if self.last_buttons & 0x01 != 0 {
            inputs.push(mouse_input(0, 0, 0, MOUSEEVENTF_LEFTUP));
        }
        if self.last_buttons & 0x02 != 0 {
            inputs.push(mouse_input(0, 0, 0, MOUSEEVENTF_MIDDLEUP));
        }
        if self.last_buttons & 0x04 != 0 {
            inputs.push(mouse_input(0, 0, 0, MOUSEEVENTF_RIGHTUP));
        }
        self.last_buttons = 0;

        for vk in self.held_vks.drain() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if !inputs.is_empty() {
            unsafe {
                let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            }
        }
    }

    #[cfg(target_os = "linux")]
    pub fn release_all(&mut self) {
        use std::process::Command;
        if self.last_buttons & 0x01 != 0 {
            let _ = Command::new("xdotool").args(["mouseup", "1"]).status();
        }
        if self.last_buttons & 0x02 != 0 {
            let _ = Command::new("xdotool").args(["mouseup", "2"]).status();
        }
        if self.last_buttons & 0x04 != 0 {
            let _ = Command::new("xdotool").args(["mouseup", "3"]).status();
        }
        self.last_buttons = 0;
        self.held_vks.clear();
    }

    #[cfg(target_os = "macos")]
    pub fn release_all(&mut self) {
        for vk in self.held_vks.drain() {
            macos_cg::post_key(vk, false);
        }
        self.last_buttons = 0;
    }

    #[cfg(target_os = "windows")]
    pub fn handle_pointer(
        &mut self,
        button_mask: u8,
        x: u16,
        y: u16,
        fb_width: u16,
        fb_height: u16,
    ) {
        let abs_x = if fb_width > 1 {
            ((u32::from(x) * 65535) / u32::from(fb_width - 1)) as i32
        } else {
            0
        };
        let abs_y = if fb_height > 1 {
            ((u32::from(y) * 65535) / u32::from(fb_height - 1)) as i32
        } else {
            0
        };

        let mut inputs = Vec::with_capacity(4);
        inputs.push(mouse_input(
            abs_x,
            abs_y,
            0,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
        ));

        let changed = self.last_buttons ^ button_mask;
        if changed & 0x01 != 0 {
            let flag = if button_mask & 0x01 != 0 {
                MOUSEEVENTF_LEFTDOWN
            } else {
                MOUSEEVENTF_LEFTUP
            };
            inputs.push(mouse_input(abs_x, abs_y, 0, flag));
        }
        if changed & 0x02 != 0 {
            let flag = if button_mask & 0x02 != 0 {
                MOUSEEVENTF_MIDDLEDOWN
            } else {
                MOUSEEVENTF_MIDDLEUP
            };
            inputs.push(mouse_input(abs_x, abs_y, 0, flag));
        }
        if changed & 0x04 != 0 {
            let flag = if button_mask & 0x04 != 0 {
                MOUSEEVENTF_RIGHTDOWN
            } else {
                MOUSEEVENTF_RIGHTUP
            };
            inputs.push(mouse_input(abs_x, abs_y, 0, flag));
        }
        if (button_mask & 0x08 != 0) && (self.last_buttons & 0x08 == 0) {
            inputs.push(mouse_input(0, 0, 120, MOUSEEVENTF_WHEEL));
        }
        if (button_mask & 0x10 != 0) && (self.last_buttons & 0x10 == 0) {
            inputs.push(mouse_input(0, 0, -120i32 as u32, MOUSEEVENTF_WHEEL));
        }
        if (button_mask & 0x20 != 0) && (self.last_buttons & 0x20 == 0) {
            inputs.push(mouse_input(0, 0, -120i32 as u32, MOUSEEVENTF_HWHEEL));
        }
        if (button_mask & 0x40 != 0) && (self.last_buttons & 0x40 == 0) {
            inputs.push(mouse_input(0, 0, 120, MOUSEEVENTF_HWHEEL));
        }

        self.last_buttons = button_mask;
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    /// Linux X11 (`xdotool`) / Wayland (`ydotool`) pointer injection.
    #[cfg(target_os = "linux")]
    pub fn handle_pointer(
        &mut self,
        button_mask: u8,
        x: u16,
        y: u16,
        _fb_width: u16,
        _fb_height: u16,
    ) {
        use std::process::Command;
        let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let changed = self.last_buttons ^ button_mask;

        if is_wayland {
            let _ = Command::new("ydotool")
                .args(["mousemove", "--absolute", "-x", &x.to_string(), "-y", &y.to_string()])
                .status();
            if changed & 0x01 != 0 {
                let code = if button_mask & 0x01 != 0 { "0x40" } else { "0x80" };
                let _ = Command::new("ydotool").args(["click", code]).status();
            }
            if changed & 0x04 != 0 {
                let code = if button_mask & 0x04 != 0 { "0x41" } else { "0x81" };
                let _ = Command::new("ydotool").args(["click", code]).status();
            }
        } else {
            let _ = Command::new("xdotool")
                .args(["mousemove", "--sync", &x.to_string(), &y.to_string()])
                .status();
            if changed & 0x01 != 0 {
                let act = if button_mask & 0x01 != 0 { "mousedown" } else { "mouseup" };
                let _ = Command::new("xdotool").args([act, "1"]).status();
            }
            if changed & 0x02 != 0 {
                let act = if button_mask & 0x02 != 0 { "mousedown" } else { "mouseup" };
                let _ = Command::new("xdotool").args([act, "2"]).status();
            }
            if changed & 0x04 != 0 {
                let act = if button_mask & 0x04 != 0 { "mousedown" } else { "mouseup" };
                let _ = Command::new("xdotool").args([act, "3"]).status();
            }
            if (button_mask & 0x08 != 0) && (self.last_buttons & 0x08 == 0) {
                let _ = Command::new("xdotool").args(["click", "4"]).status();
            }
            if (button_mask & 0x10 != 0) && (self.last_buttons & 0x10 == 0) {
                let _ = Command::new("xdotool").args(["click", "5"]).status();
            }
        }
        self.last_buttons = button_mask;
    }

    /// macOS CoreGraphics native pointer injection.
    #[cfg(target_os = "macos")]
    pub fn handle_pointer(
        &mut self,
        button_mask: u8,
        x: u16,
        y: u16,
        fb_width: u16,
        fb_height: u16,
    ) {
        let (disp_w, disp_h) = macos_cg::main_display_size();
        let gx = if fb_width > 1 {
            (f64::from(x) / f64::from(fb_width - 1)) * disp_w
        } else {
            0.0
        };
        let gy = if fb_height > 1 {
            (f64::from(y) / f64::from(fb_height - 1)) * disp_h
        } else {
            0.0
        };
        let changed = self.last_buttons ^ button_mask;
        macos_cg::post_mouse_move(gx, gy, button_mask & 0x01 != 0);
        if changed & 0x01 != 0 {
            macos_cg::post_mouse_button(gx, gy, 0, button_mask & 0x01 != 0);
        }
        if changed & 0x04 != 0 {
            macos_cg::post_mouse_button(gx, gy, 1, button_mask & 0x04 != 0);
        }
        if (button_mask & 0x08 != 0) && (self.last_buttons & 0x08 == 0) {
            macos_cg::post_scroll(3);
        }
        if (button_mask & 0x10 != 0) && (self.last_buttons & 0x10 == 0) {
            macos_cg::post_scroll(-3);
        }
        self.last_buttons = button_mask;
    }

    #[cfg(target_os = "windows")]
    pub fn handle_key(&mut self, down: bool, keysym: u32) {
        if let Some(vk) = keysym_to_vk(keysym) {
            if down {
                self.held_vks.insert(vk.0);
            } else {
                self.held_vks.remove(&vk.0);
            }
            let flags = if down {
                KEYBD_EVENT_FLAGS(0)
            } else {
                KEYEVENTF_KEYUP
            };
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            unsafe {
                let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
            }
            return;
        }

        let ch = if (0x0020..=0x007E).contains(&keysym) {
            char::from_u32(keysym)
        } else if (keysym & 0xFF00_0000) == 0x0100_0000 {
            char::from_u32(keysym & 0x00FF_FFFF)
        } else {
            None
        };

        if let Some(c) = ch {
            let mut buf = [0u16; 2];
            for code_unit in c.encode_utf16(&mut buf) {
                let flags = if down {
                    KEYEVENTF_UNICODE
                } else {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                };
                let input = INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: *code_unit,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                unsafe {
                    let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
                }
            }
        }
    }

    /// Linux X11 (`xdotool`) / Wayland (`wtype`) keyboard injection.
    #[cfg(target_os = "linux")]
    pub fn handle_key(&mut self, down: bool, keysym: u32) {
        use std::process::Command;
        let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if is_wayland {
            if down {
                if let Some(c) = keysym_to_char(keysym) {
                    let _ = Command::new("wtype").arg(c.to_string()).status();
                } else if let Some(name) = keysym_to_x11_name(keysym) {
                    let _ = Command::new("wtype").args(["-k", name]).status();
                }
            }
            return;
        }
        let act = if down { "keydown" } else { "keyup" };
        let key_arg = if let Some(name) = keysym_to_x11_name(keysym) {
            name.to_string()
        } else {
            format!("0x{keysym:04x}")
        };
        let _ = Command::new("xdotool").args([act, &key_arg]).status();
    }

    /// macOS CoreGraphics native keyboard injection.
    #[cfg(target_os = "macos")]
    pub fn handle_key(&mut self, down: bool, keysym: u32) {
        if let Some(vk) = keysym_to_macos_vk(keysym) {
            if down {
                self.held_vks.insert(vk);
            } else {
                self.held_vks.remove(&vk);
            }
            macos_cg::post_key(vk, down);
        } else if let Some(c) = keysym_to_char(keysym) {
            macos_cg::post_unicode(c, down);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn keysym_to_char(keysym: u32) -> Option<char> {
    if (0x0020..=0x007E).contains(&keysym) {
        char::from_u32(keysym)
    } else if (keysym & 0xFF00_0000) == 0x0100_0000 {
        char::from_u32(keysym & 0x00FF_FFFF)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn keysym_to_x11_name(keysym: u32) -> Option<&'static str> {
    match keysym {
        0xFF08 => Some("BackSpace"),
        0xFF09 => Some("Tab"),
        0xFF0D | 0xFF8D => Some("Return"),
        0xFF1B => Some("Escape"),
        0xFF50 => Some("Home"),
        0xFF51 => Some("Left"),
        0xFF52 => Some("Up"),
        0xFF53 => Some("Right"),
        0xFF54 => Some("Down"),
        0xFF55 => Some("Page_Up"),
        0xFF56 => Some("Page_Down"),
        0xFF57 => Some("End"),
        0xFFFF => Some("Delete"),
        0x0020 => Some("space"),
        0xFFE1 => Some("Shift_L"),
        0xFFE2 => Some("Shift_R"),
        0xFFE3 => Some("Control_L"),
        0xFFE4 => Some("Control_R"),
        0xFFE9 => Some("Alt_L"),
        0xFFEA => Some("Alt_R"),
        0xFFEB => Some("Super_L"),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn keysym_to_macos_vk(keysym: u32) -> Option<u16> {
    match keysym {
        0xFF08 => Some(51),  // Delete/Backspace
        0xFF09 => Some(48),  // Tab
        0xFF0D | 0xFF8D => Some(36), // Return
        0xFF1B => Some(53),  // Escape
        0x0020 => Some(49),  // Space
        0xFF51 => Some(123), // Left
        0xFF52 => Some(126), // Up
        0xFF53 => Some(124), // Right
        0xFF54 => Some(125), // Down
        0xFFFF => Some(117), // Forward Delete
        0xFFE1 | 0xFFE2 => Some(56), // Shift
        0xFFE3 | 0xFFE4 => Some(59), // Control
        0xFFE9 | 0xFFEA => Some(58), // Option/Alt
        0xFFEB | 0xFFEC => Some(55), // Command
        _ => None,
    }
}

#[cfg(target_os = "macos")]
mod macos_cg {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    const K_CG_HID_EVENT_TAP: u32 = 0;
    const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
    const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
    const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
    const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
    const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
    const K_CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
    const K_CG_SCROLL_EVENT_UNIT_LINE: u32 = 1;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayPixelsWide(display: u32) -> usize;
        fn CGDisplayPixelsHigh(display: u32) -> usize;
        fn CGEventCreateMouseEvent(
            source: *const c_void,
            mouse_type: u32,
            pos: CGPoint,
            button: u32,
        ) -> *mut c_void;
        fn CGEventCreateScrollWheelEvent(
            source: *const c_void,
            units: u32,
            wheel_count: u32,
            wheel1: i32,
        ) -> *mut c_void;
        fn CGEventCreateKeyboardEvent(
            source: *const c_void,
            virtual_key: u16,
            key_down: bool,
        ) -> *mut c_void;
        fn CGEventKeyboardSetUnicodeString(
            event: *mut c_void,
            len: usize,
            unicode_str: *const u16,
        );
        fn CGEventPost(tap: u32, event: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    pub fn main_display_size() -> (f64, f64) {
        unsafe {
            let id = CGMainDisplayID();
            (CGDisplayPixelsWide(id) as f64, CGDisplayPixelsHigh(id) as f64)
        }
    }

    pub fn post_mouse_move(x: f64, y: f64, left_drag: bool) {
        let ev_type = if left_drag {
            K_CG_EVENT_LEFT_MOUSE_DRAGGED
        } else {
            K_CG_EVENT_MOUSE_MOVED
        };
        unsafe {
            let ev = CGEventCreateMouseEvent(std::ptr::null(), ev_type, CGPoint { x, y }, 0);
            if !ev.is_null() {
                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                CFRelease(ev);
            }
        }
    }

    pub fn post_mouse_button(x: f64, y: f64, button: u32, down: bool) {
        let ev_type = match (button, down) {
            (0, true) => K_CG_EVENT_LEFT_MOUSE_DOWN,
            (0, false) => K_CG_EVENT_LEFT_MOUSE_UP,
            (_, true) => K_CG_EVENT_RIGHT_MOUSE_DOWN,
            (_, false) => K_CG_EVENT_RIGHT_MOUSE_UP,
        };
        unsafe {
            let ev = CGEventCreateMouseEvent(std::ptr::null(), ev_type, CGPoint { x, y }, button);
            if !ev.is_null() {
                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                CFRelease(ev);
            }
        }
    }

    pub fn post_scroll(lines: i32) {
        unsafe {
            let ev = CGEventCreateScrollWheelEvent(
                std::ptr::null(),
                K_CG_SCROLL_EVENT_UNIT_LINE,
                1,
                lines,
            );
            if !ev.is_null() {
                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                CFRelease(ev);
            }
        }
    }

    pub fn post_key(vk: u16, down: bool) {
        unsafe {
            let ev = CGEventCreateKeyboardEvent(std::ptr::null(), vk, down);
            if !ev.is_null() {
                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                CFRelease(ev);
            }
        }
    }

    pub fn post_unicode(ch: char, down: bool) {
        let mut buf = [0u16; 2];
        let encoded = ch.encode_utf16(&mut buf);
        unsafe {
            let ev = CGEventCreateKeyboardEvent(std::ptr::null(), 0, down);
            if !ev.is_null() {
                CGEventKeyboardSetUnicodeString(ev, encoded.len(), encoded.as_ptr());
                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                CFRelease(ev);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn mouse_input(dx: i32, dy: i32, mouse_data: u32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(target_os = "windows")]
fn keysym_to_vk(keysym: u32) -> Option<VIRTUAL_KEY> {
    match keysym {
        0xFF08 => Some(VK_BACK),
        0xFF09 => Some(VK_TAB),
        0xFF0D | 0xFF8D => Some(VK_RETURN),
        0xFF1B => Some(VK_ESCAPE),
        0xFF50 => Some(VK_HOME),
        0xFF51 => Some(VK_LEFT),
        0xFF52 => Some(VK_UP),
        0xFF53 => Some(VK_RIGHT),
        0xFF54 => Some(VK_DOWN),
        0xFF55 => Some(VK_PRIOR),
        0xFF56 => Some(VK_NEXT),
        0xFF57 => Some(VK_END),
        0xFF63 => Some(VK_INSERT),
        0xFFFF => Some(VK_DELETE),
        0x0020 => Some(VK_SPACE),
        0xFFBE => Some(VK_F1),
        0xFFBF => Some(VK_F2),
        0xFFC0 => Some(VK_F3),
        0xFFC1 => Some(VK_F4),
        0xFFC2 => Some(VK_F5),
        0xFFC3 => Some(VK_F6),
        0xFFC4 => Some(VK_F7),
        0xFFC5 => Some(VK_F8),
        0xFFC6 => Some(VK_F9),
        0xFFC7 => Some(VK_F10),
        0xFFC8 => Some(VK_F11),
        0xFFC9 => Some(VK_F12),
        0xFFE1 => Some(VK_LSHIFT),
        0xFFE2 => Some(VK_RSHIFT),
        0xFFE3 => Some(VK_LCONTROL),
        0xFFE4 => Some(VK_RCONTROL),
        0xFFE9 => Some(VK_LMENU),
        0xFFEA => Some(VK_RMENU),
        0xFFEB => Some(VK_LWIN),
        0xFFEC => Some(VK_RWIN),
        0xFFE7 | 0xFFE8 => Some(VK_MENU),
        0xFFE5 => Some(VK_SHIFT),
        0xFFE6 => Some(VK_CONTROL),
        _ => None,
    }
}
