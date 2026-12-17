//! Read native localized menu labels and request normal close on this window.
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;
type Hwnd = *mut c_void;
#[link(name = "user32")]
unsafe extern "system" {
    fn GetSystemMenu(window: Hwnd, revert: i32) -> *mut c_void;
    fn GetMenuStringW(
        menu: *mut c_void,
        item: u32,
        text: *mut u16,
        capacity: i32,
        flags: u32,
    ) -> i32;
    fn PostMessageW(window: Hwnd, message: u32, wparam: usize, lparam: isize) -> i32;
}
fn handle(window: &Window) -> anyhow::Result<Hwnd> {
    let handle =
        HasWindowHandle::window_handle(window).map_err(|error| anyhow::anyhow!("{error}"))?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get() as Hwnd),
        _ => anyhow::bail!("caption requires an owned Windows window"),
    }
}
pub(super) fn label(window: &Window, command: u32) -> Option<String> {
    let window = handle(window).ok()?;
    menu_label(window, command)
}
fn menu_label(window: Hwnd, command: u32) -> Option<String> {
    // SAFETY: this is the live GPUI window's HWND; the menu is borrowed, never
    // mutated/destroyed. Buffers and lengths remain valid for each synchronous call.
    unsafe {
        let menu = GetSystemMenu(window, 0);
        if menu.is_null() {
            return None;
        }
        let length = GetMenuStringW(menu, command, std::ptr::null_mut(), 0, 0);
        if !(1..4096).contains(&length) {
            return None;
        }
        let mut text = vec![0u16; length as usize + 1];
        let copied = GetMenuStringW(menu, command, text.as_mut_ptr(), text.len() as i32, 0);
        if copied <= 0 {
            return None;
        }
        let label = String::from_utf16(&text[..copied as usize]).ok()?;
        Some(label.split('\t').next()?.replace('&', ""))
    }
}
pub(super) fn request_close(window: &Window) -> anyhow::Result<()> {
    let window = handle(window)?;
    post_close(window)
}
fn post_close(window: Hwnd) -> anyhow::Result<()> {
    // SAFETY: posts only WM_CLOSE to this live owned HWND. It does not destroy
    // the window; the normal GPUI should-close callback keeps ownership policy.
    let posted = unsafe { PostMessageW(window, 0x0010, 0, 0) };
    anyhow::ensure!(
        posted != 0,
        "caption close request could not be posted: {}",
        std::io::Error::last_os_error()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[repr(C)]
    struct Message {
        window: Hwnd,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        x: i32,
        y: i32,
        private: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Hwnd,
            menu: *mut c_void,
            instance: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        fn DestroyWindow(window: Hwnd) -> i32;
        fn PeekMessageW(
            message: *mut Message,
            window: Hwnd,
            min: u32,
            max: u32,
            remove: u32,
        ) -> i32;
    }
    struct Owned(Hwnd);
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: only this test's hidden owned window is destroyed.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
    #[test]
    fn native_caption_keyboard_close_preserves_the_owned_window_message_path() {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let title: Vec<u16> = "Owned caption test\0".encode_utf16().collect();
        // SAFETY: built-in STATIC class, owned hidden window, valid terminated
        // UTF-16 strings; no visible surface or GPU context is created.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0x00cf0000,
                0,
                0,
                200,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert!(!window.is_null());
        let owned = Owned(window);
        for command in [0xf020, 0xf030, 0xf060] {
            assert!(
                menu_label(owned.0, command)
                    .is_some_and(|label| !label.is_empty() && !label.contains('&'))
            );
        }
        post_close(owned.0).unwrap();
        let mut message = Message {
            window: std::ptr::null_mut(),
            message: 0,
            wparam: 0,
            lparam: 0,
            time: 0,
            x: 0,
            y: 0,
            private: 0,
        };
        // SAFETY: reads only this owned window's WM_CLOSE from this test thread's
        // queue, into a correctly sized MSG-compatible buffer.
        assert_eq!(
            unsafe { PeekMessageW(&mut message, owned.0, 0x0010, 0x0010, 1) },
            1
        );
        assert_eq!(message.window, owned.0);
        assert_eq!(message.message, 0x0010);
    }
}
