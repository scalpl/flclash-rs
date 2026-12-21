//! Windows subset of FlClash v0.9.6 window/windows/style.rs and common/window.dart.
//! Keep the native title bar. Slint tints just the side pane after DWM accepts.
use crate::AppWindow;

#[cfg(not(windows))]
pub fn sync(_: &AppWindow) {}

#[cfg(windows)]
pub fn sync(app: &AppWindow) {
    use slint::{
        winit_030::{
            winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
            WinitWindowAccessor,
        },
        ComponentHandle,
    };
    let active = app
        .window()
        .with_winit_window(|window| {
            let Ok(handle) = window.window_handle() else {
                return false;
            };
            let RawWindowHandle::Win32(raw) = handle.as_raw() else {
                return false;
            };
            let palette = app.global::<crate::Appearance>();
            let tint = if app.get_dark() {
                palette.get_side_dark()
            } else {
                palette.get_side_light()
            };
            // SAFETY: the borrowed HWND stays alive throughout this UI-thread call.
            unsafe {
                native::apply(
                    raw.hwnd.get() as _,
                    app.get_sidebar_blur(),
                    app.get_dark(),
                    tint.as_argb_encoded(),
                )
            }
        })
        .unwrap_or(false);
    app.set_backdrop_active(active);
}

#[cfg(windows)]
mod native {
    use std::{ffi::c_void, mem::size_of, sync::OnceLock};
    use windows_sys_061::{
        core::BOOL,
        Win32::{
            Foundation::HWND,
            Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute},
            System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
            UI::Controls::MARGINS,
        },
    };
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMWA_MICA_EFFECT: u32 = 1029;
    const DWMSBT_NONE: i32 = 1;
    const DWMSBT_MAINWINDOW: i32 = 2;
    const SYSTEM_BACKDROP_BUILD: u32 = 22621;
    const WINDOWS_11_BUILD: u32 = 22000;
    const ACCENT_DISABLED: i32 = 0;
    const ACCENT_ENABLE_BLURBEHIND: i32 = 3;
    const WCA_ACCENT_POLICY: i32 = 19;

    #[repr(C)]
    struct AccentPolicy {
        accent_state: i32,
        accent_flags: i32,
        gradient_color: u32,
        animation_id: i32,
    }

    #[repr(C)]
    struct CompositionAttributeData {
        attribute: i32,
        data: *mut c_void,
        size: usize,
    }

    type SetWindowCompositionAttribute =
        unsafe extern "system" fn(HWND, *mut CompositionAttributeData) -> BOOL;
    type Farproc = unsafe extern "system" fn() -> isize;

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn composition_attribute() -> Option<SetWindowCompositionAttribute> {
        static FUNCTION: OnceLock<Option<SetWindowCompositionAttribute>> = OnceLock::new();
        *FUNCTION.get_or_init(|| unsafe {
            let user32 = GetModuleHandleW(wide("user32.dll").as_ptr());
            if user32.is_null() {
                return None;
            }
            GetProcAddress(user32, c"SetWindowCompositionAttribute".as_ptr().cast()).map(
                |function| std::mem::transmute::<Farproc, SetWindowCompositionAttribute>(function),
            )
        })
    }

    fn mica_attr(build: u32, enabled: bool) -> Option<(u32, i32)> {
        if build >= SYSTEM_BACKDROP_BUILD {
            Some((
                DWMWA_SYSTEMBACKDROP_TYPE,
                if enabled {
                    DWMSBT_MAINWINDOW
                } else {
                    DWMSBT_NONE
                },
            ))
        } else if build >= WINDOWS_11_BUILD {
            Some((DWMWA_MICA_EFFECT, enabled as i32))
        } else {
            None
        }
    }

    pub(super) unsafe fn apply(hwnd: HWND, enabled: bool, dark: bool, tint: u32) -> bool {
        let build = crate::tray::os_build().unwrap_or_default();
        // SAFETY: each attribute receives a DWORD or BOOL, and DWM copies it synchronously.
        unsafe {
            let set = |key, value: i32| {
                DwmSetWindowAttribute(hwnd, key, (&value as *const i32).cast(), 4) >= 0
            };
            set(if build >= 18985 { 20 } else { 19 }, dark as i32);
            let accent = |on: bool| {
                let Some(call) = composition_attribute() else {
                    return false;
                };
                let mut policy = AccentPolicy {
                    accent_state: if on {
                        ACCENT_ENABLE_BLURBEHIND
                    } else {
                        ACCENT_DISABLED
                    },
                    accent_flags: 2,
                    gradient_color: if on {
                        accent_color(0x80000000 | (tint & 0xffffff))
                    } else {
                        0
                    },
                    animation_id: 0,
                };
                let mut data = CompositionAttributeData {
                    attribute: WCA_ACCENT_POLICY,
                    data: (&mut policy as *mut AccentPolicy).cast(),
                    size: size_of::<AccentPolicy>(),
                };
                call(hwnd, &mut data) != 0
            };
            let frame = |n| {
                DwmExtendFrameIntoClientArea(
                    hwnd,
                    &MARGINS {
                        cxLeftWidth: n,
                        cxRightWidth: n,
                        cyTopHeight: n,
                        cyBottomHeight: n,
                    },
                ) >= 0
            };
            accent(false);
            if let Some((key, value)) = mica_attr(build, enabled) {
                if enabled && frame(-1) && set(key, value) {
                    return true;
                }
                if let Some((key, off)) = mica_attr(build, false) {
                    set(key, off);
                }
            }
            frame(0);
            enabled && accent(true)
        }
    }

    pub fn accent_color(argb: u32) -> u32 {
        let a = argb >> 24 & 0xFF;
        let r = argb >> 16 & 0xFF;
        let g = argb >> 8 & 0xFF;
        let b = argb & 0xFF;
        a << 24 | b << 16 | g << 8 | r
    }

    #[test]
    fn windows_builds_choose_mica_or_fallback() {
        assert_eq!(mica_attr(19045, true), None);
        assert_eq!(mica_attr(22000, true), Some((1029, 1)));
        assert_eq!(mica_attr(22000, false), Some((1029, 0)));
        assert_eq!(mica_attr(22621, true), Some((38, 2)));
        assert_eq!(mica_attr(22621, false), Some((38, 1)));
        assert_eq!(accent_color(0x80112233), 0x80332211);
    }
}
