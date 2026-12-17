//! Native minimum hints/positioning for this application's own window only.
#[cfg(target_os = "windows")]
mod windows {
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;
    type Hwnd = *mut c_void;
    type Callback = unsafe extern "system" fn(Hwnd, u32, usize, isize, usize, usize) -> isize;
    const ID: usize = 0x53434f52;
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct MinMax {
        reserved: Point,
        max_size: Point,
        max_position: Point,
        min_track: Point,
        max_track: Point,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    struct Limits {
        width: i32,
        height: i32,
    }
    #[cfg(test)]
    static DROPPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    #[cfg(test)]
    impl Drop for Limits {
        fn drop(&mut self) {
            DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(hwnd: Hwnd, callback: Option<Callback>, id: usize, data: usize)
        -> i32;
        fn GetWindowSubclass(
            hwnd: Hwnd,
            callback: Option<Callback>,
            id: usize,
            data: *mut usize,
        ) -> i32;
        fn RemoveWindowSubclass(hwnd: Hwnd, callback: Option<Callback>, id: usize) -> i32;
        fn DefSubclassProc(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> isize;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn SetWindowPos(
            hwnd: Hwnd,
            after: Hwnd,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
        #[cfg(test)]
        fn CreateWindowExW(
            ex_style: u32,
            class: *const u16,
            name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Hwnd,
            menu: Hwnd,
            instance: Hwnd,
            param: *mut c_void,
        ) -> Hwnd;
        #[cfg(test)]
        fn SendMessageW(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> isize;
        #[cfg(test)]
        fn DestroyWindow(hwnd: Hwnd) -> i32;
    }
    unsafe extern "system" fn callback(
        hwnd: Hwnd,
        message: u32,
        wparam: usize,
        lparam: isize,
        _: usize,
        data: usize,
    ) -> isize {
        // This callback is installed on the GPUI UI thread and owns exactly one
        // Box until WM_NCDESTROY; no unrelated HWND/process is inspected.
        let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
        if message == 0x24 && lparam != 0 {
            let limits = unsafe { &*(data as *const Limits) };
            let info = unsafe { &mut *(lparam as *mut MinMax) };
            info.min_track = Point {
                x: limits.width,
                y: limits.height,
            };
        } else if message == 0x82 {
            unsafe {
                RemoveWindowSubclass(hwnd, Some(callback), ID);
                drop(Box::from_raw(data as *mut Limits));
            }
        }
        result
    }
    pub(crate) fn apply(
        window: &mut Window,
        min: scoria::app_size::Room,
        bounds: Option<scoria::app_size::Rect>,
    ) -> anyhow::Result<()> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)
            .map_err(|error| anyhow::anyhow!("Windows app handle: {error}"))?
            .as_raw()
        else {
            anyhow::bail!("A Windows app window handle is required")
        };
        let hwnd = handle.hwnd.get() as Hwnd;
        let scale = f64::from(window.scale_factor());
        let mut outer = Rect::default();
        let mut client = Rect::default();
        anyhow::ensure!(
            unsafe { GetWindowRect(hwnd, &mut outer) } != 0
                && unsafe { GetClientRect(hwnd, &mut client) } != 0,
            "Windows window bounds unavailable"
        );
        let limits = Limits {
            width: (min.width * scale).round() as i32 + outer.right - outer.left - client.right,
            height: (min.height * scale).round() as i32 + outer.bottom - outer.top - client.bottom,
        };
        install(hwnd, limits)?;
        if let Some(bounds) = bounds {
            let extra_w = outer.right - outer.left - client.right;
            let extra_h = outer.bottom - outer.top - client.bottom;
            anyhow::ensure!(
                unsafe {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        (bounds.x * scale).round() as i32,
                        (bounds.y * scale).round() as i32,
                        (bounds.width * scale).round() as i32 + extra_w,
                        (bounds.height * scale).round() as i32 + extra_h,
                        0x0004 | 0x0010,
                    )
                } != 0,
                "Windows app bounds could not be changed"
            );
        }
        Ok(())
    }
    fn install(hwnd: Hwnd, limits: Limits) -> anyhow::Result<()> {
        let mut data = 0;
        if unsafe { GetWindowSubclass(hwnd, Some(callback), ID, &mut data) } != 0 {
            unsafe {
                *(data as *mut Limits) = limits;
            }
        } else {
            let data = Box::into_raw(Box::new(limits));
            if unsafe { SetWindowSubclass(hwnd, Some(callback), ID, data as usize) } == 0 {
                unsafe {
                    drop(Box::from_raw(data));
                }
                anyhow::bail!("Windows app minimum could not be installed");
            }
        }
        Ok(())
    }
    #[test]
    fn owned_message_only_window_gets_minimum_and_releases_its_subclass_state() {
        let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
        let name = "Scoria owned Size fixture\0"
            .encode_utf16()
            .collect::<Vec<_>>();
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                -3_isize as Hwnd,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert!(!hwnd.is_null());
        let before = DROPPED.load(std::sync::atomic::Ordering::Relaxed);
        install(
            hwnd,
            Limits {
                width: 625,
                height: 675,
            },
        )
        .unwrap();
        let mut info = MinMax {
            reserved: Point::default(),
            max_size: Point::default(),
            max_position: Point::default(),
            min_track: Point::default(),
            max_track: Point::default(),
        };
        unsafe {
            SendMessageW(hwnd, 0x24, 0, &mut info as *mut MinMax as isize);
        }
        assert_eq!((info.min_track.x, info.min_track.y), (625, 675));
        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
        assert_eq!(
            DROPPED.load(std::sync::atomic::Ordering::Relaxed),
            before + 1
        );
    }
}
#[cfg(target_os = "macos")]
mod macos {
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::{c_char, c_void};
    type Object = *mut c_void;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        origin: Point,
        size: Size,
    }
    #[link(name = "objc")]
    unsafe extern "C" {
        fn sel_registerName(name: *const c_char) -> Object;
        fn objc_msgSend();
    }
    #[cfg(target_arch = "x86_64")]
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_msgSend_stret();
    }
    unsafe fn frame(object: Object) -> Rect {
        let selector = unsafe { sel_registerName(c"frame".as_ptr()) };
        #[cfg(target_arch = "x86_64")]
        {
            let mut value = std::mem::MaybeUninit::<Rect>::uninit();
            let call: unsafe extern "C" fn(*mut Rect, Object, Object) =
                unsafe { std::mem::transmute(objc_msgSend_stret as unsafe extern "C" fn()) };
            unsafe {
                call(value.as_mut_ptr(), object, selector);
                value.assume_init()
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let call: unsafe extern "C" fn(Object, Object) -> Rect =
                unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
            unsafe { call(object, selector) }
        }
    }
    pub(crate) fn apply(
        window: &mut Window,
        min: scoria::app_size::Room,
        bounds: Option<scoria::app_size::Rect>,
    ) -> anyhow::Result<()> {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window)
            .map_err(|error| anyhow::anyhow!("macOS app handle: {error}"))?
            .as_raw()
        else {
            anyhow::bail!("A macOS app view handle is required")
        };
        // NSView belongs to this GPUI window; no global window enumeration.
        let get: unsafe extern "C" fn(Object, Object) -> Object =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        let object = unsafe {
            get(
                handle.ns_view.as_ptr(),
                sel_registerName(c"window".as_ptr()),
            )
        };
        anyhow::ensure!(!object.is_null(), "The macOS app view has no window");
        let set: unsafe extern "C" fn(Object, Object, Size) =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        unsafe {
            set(
                object,
                sel_registerName(c"setContentMinSize:".as_ptr()),
                Size {
                    width: min.width,
                    height: min.height,
                },
            );
        }
        if let Some(bounds) = bounds {
            let before = unsafe { frame(object) };
            let old = window.bounds();
            unsafe {
                set(
                    object,
                    sel_registerName(c"setContentSize:".as_ptr()),
                    Size {
                        width: bounds.width,
                        height: bounds.height,
                    },
                );
            }
            let after = unsafe { frame(object) };
            let origin = Point {
                x: before.origin.x + bounds.x - f64::from(old.origin.x),
                y: before.origin.y + before.size.height
                    - after.size.height
                    - (bounds.y - f64::from(old.origin.y)),
            };
            let move_to: unsafe extern "C" fn(Object, Object, Point) =
                unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
            unsafe {
                move_to(
                    object,
                    sel_registerName(c"setFrameOrigin:".as_ptr()),
                    origin,
                );
            }
        }
        Ok(())
    }
}
#[cfg(target_os = "macos")]
pub(crate) use macos::apply;
#[cfg(target_os = "windows")]
pub(crate) use windows::apply;
