//! views/config/on_demand.dart, manager/connectivity_manager.dart and
//! providers/state/system.dart:suspend. The Wi-Fi SSID reader and the network
//! watcher are rust_api's `wifi/windows.rs` and `network/` (see
//! `network_watch`), driven by the worker instead of a Dart stream.
use anyhow::{bail, Result};

/// InputDialog maxLength for an SSID.
pub const SSID_MAX: usize = 32;

/// _handleAddOrUpdate's validator: not empty, not already listed.
pub fn check(value: &str, list: &[String], editing: Option<&str>) -> Result<String> {
    if value.is_empty() {
        bail!("SSID不能为空");
    }
    if value.chars().count() > SSID_MAX {
        bail!("SSID最多{SSID_MAX}个字符");
    }
    if Some(value) != editing && list.iter().any(|s| s == value) {
        bail!("SSID当前已存在");
    }
    Ok(value.to_string())
}

/// One edit of excludeSSIDs: add, edit ("OLD\nNEW"), delete (lines),
/// move ("FROM TO").
pub fn edit(list: &[String], key: &str, value: &str) -> Result<Vec<String>> {
    let mut next = list.to_vec();
    match key {
        "add" => next.push(check(value, list, None)?),
        "edit" => {
            let (old, new) = value.split_once('\n').unwrap_or((value, ""));
            let Some(i) = list.iter().position(|s| s == old) else { bail!("SSID不存在") };
            // _handleAddOrUpdate: the set drops the old one and appends the new.
            let new = check(new, list, Some(old))?;
            if new != old {
                next.remove(i);
                next.push(new);
            }
        }
        "delete" => {
            let gone: Vec<&str> = value.split('\n').collect();
            next.retain(|s| !gone.contains(&s.as_str()));
        }
        "move" => {
            let (from, to) = value.split_once(' ').unwrap_or((value, ""));
            let (from, to): (usize, usize) = (from.parse()?, to.parse()?);
            if from >= next.len() || to >= next.len() {
                bail!("无效的位置");
            }
            let item = next.remove(from);
            next.insert(to, item);
        }
        _ => bail!("未知的按需运行设置"),
    }
    Ok(next)
}

pub fn validate(list: &[String]) -> Result<()> {
    for (i, ssid) in list.iter().enumerate() {
        check(ssid, &list[..i], None)?;
    }
    Ok(())
}

/// system.dart suspend: the current Wi-Fi is one of the excluded.
pub fn suspended(exclude: &[String], ssid: Option<&str>) -> bool {
    ssid.is_some_and(|ssid| exclude.iter().any(|s| s == ssid))
}

/// wifi_ssid.dart WifiSsidPermission.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Permission {
    Granted,
    #[default]
    Denied,
    PermanentlyDenied,
}

impl Permission {
    pub fn key(self) -> &'static str {
        match self {
            Permission::Granted => "granted",
            Permission::Denied => "denied",
            Permission::PermanentlyDenied => "permanently-denied",
        }
    }
}

/// What the worker knows: the network, the SSID read for the exclude list,
/// the location consent and whether the run is suspended (parked).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub wifi: bool,
    pub ssid: Option<String>,
    pub permission: Permission,
    pub suspended: bool,
    /// Bumped when a request ends without consent, so the page asks the
    /// user to open the system's location settings.
    pub prompt: u64,
}

/// What a suspension parked, to restore when it ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Park {
    pub system_proxy: bool,
    pub tun: bool,
    pub ports: bool,
}

/// api/network.dart NetworkState, now read by `network_watch`.
pub use crate::network_watch::NetworkState;

#[cfg(windows)]
pub use self::windows::{check_permission, request_permission, ssid};

pub fn network_state() -> Option<NetworkState> {
    crate::network_watch::state()
}

#[cfg(not(windows))]
pub fn ssid() -> Result<Option<String>, String> {
    Ok(None)
}
#[cfg(not(windows))]
pub fn check_permission() -> Permission {
    Permission::Granted
}
#[cfg(not(windows))]
pub fn request_permission() -> Permission {
    Permission::Granted
}
#[cfg(windows)]
mod windows {
    use super::Permission;
    use std::ffi::{c_void, CStr};
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;
    use windows_sys_061::core::GUID;
    use windows_sys_061::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, HANDLE, HMODULE};
    use windows_sys_061::Win32::NetworkManagement::WiFi::{
        wlan_interface_state_connected, wlan_intf_opcode_current_connection, WLAN_API_VERSION_2_0,
        WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST, WLAN_INTF_OPCODE, WLAN_OPCODE_VALUE_TYPE,
    };
    use windows_sys_061::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

    // ---- wifi/windows.rs ----

    // From Windows 11 24H2 the WLAN API withholds the SSID without location consent.
    const LOCATION_GATED_BUILD: u32 = 26100;

    static REQUESTING: AtomicBool = AtomicBool::new(false);

    type OpenHandle = unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut HANDLE) -> u32;
    type CloseHandle = unsafe extern "system" fn(HANDLE, *const c_void) -> u32;
    type FreeMemory = unsafe extern "system" fn(*const c_void);
    type EnumInterfaces = unsafe extern "system" fn(HANDLE, *const c_void, *mut *mut WLAN_INTERFACE_INFO_LIST) -> u32;
    type QueryInterface = unsafe extern "system" fn(
        HANDLE,
        *const GUID,
        WLAN_INTF_OPCODE,
        *const c_void,
        *mut u32,
        *mut *mut c_void,
        *mut WLAN_OPCODE_VALUE_TYPE,
    ) -> u32;

    // Windows Server and any install without the Wireless LAN feature ships no
    // wlanapi.dll, and a load-time import of it would stop the app from starting.
    struct WlanApi {
        open_handle: OpenHandle,
        close_handle: CloseHandle,
        free_memory: FreeMemory,
        enum_interfaces: EnumInterfaces,
        query_interface: QueryInterface,
    }

    fn wlan_api() -> Option<&'static WlanApi> {
        static API: OnceLock<Option<WlanApi>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let name: Vec<u16> = "wlanapi.dll\0".encode_utf16().collect();
            let module = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if module.is_null() {
                return None;
            }
            Some(WlanApi {
                open_handle: symbol(module, c"WlanOpenHandle")?,
                close_handle: symbol(module, c"WlanCloseHandle")?,
                free_memory: symbol(module, c"WlanFreeMemory")?,
                enum_interfaces: symbol(module, c"WlanEnumInterfaces")?,
                query_interface: symbol(module, c"WlanQueryInterface")?,
            })
        })
        .as_ref()
    }

    unsafe fn symbol<F: Copy>(module: HMODULE, name: &CStr) -> Option<F> {
        let address = unsafe { GetProcAddress(module, name.as_ptr().cast()) }?;
        Some(unsafe { std::mem::transmute_copy::<unsafe extern "system" fn() -> isize, F>(&address) })
    }

    struct Client<'a> {
        api: &'a WlanApi,
        handle: HANDLE,
    }

    impl Drop for Client<'_> {
        fn drop(&mut self) {
            unsafe { (self.api.close_handle)(self.handle, null()) };
        }
    }

    struct WlanMemory<'a, T> {
        api: &'a WlanApi,
        data: *mut T,
    }

    impl<T> Drop for WlanMemory<'_, T> {
        fn drop(&mut self) {
            if !self.data.is_null() {
                unsafe { (self.api.free_memory)(self.data.cast()) };
            }
        }
    }

    pub fn ssid() -> Result<Option<String>, String> {
        let Some(api) = wlan_api() else {
            return Ok(None);
        };
        let mut version = 0;
        let mut handle: HANDLE = null_mut();
        match unsafe { (api.open_handle)(WLAN_API_VERSION_2_0, null(), &mut version, &mut handle) } {
            ERROR_SUCCESS => {}
            ERROR_ACCESS_DENIED => return Ok(None),
            code => return Err(format!("WlanOpenHandle failed: {code}")),
        }
        let client = Client { api, handle };
        let mut list = WlanMemory::<WLAN_INTERFACE_INFO_LIST> { api, data: null_mut() };
        match unsafe { (api.enum_interfaces)(client.handle, null(), &mut list.data) } {
            ERROR_SUCCESS => {}
            ERROR_ACCESS_DENIED => return Ok(None),
            code => return Err(format!("WlanEnumInterfaces failed: {code}")),
        }
        let interfaces = unsafe {
            std::slice::from_raw_parts((*list.data).InterfaceInfo.as_ptr(), (*list.data).dwNumberOfItems as usize)
        };
        for interface in interfaces {
            if interface.isState != wlan_interface_state_connected {
                continue;
            }
            let mut connection = WlanMemory::<WLAN_CONNECTION_ATTRIBUTES> { api, data: null_mut() };
            let mut size = 0;
            let code = unsafe {
                (api.query_interface)(
                    client.handle,
                    &interface.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    null(),
                    &mut size,
                    (&raw mut connection.data).cast(),
                    null_mut(),
                )
            };
            if code == ERROR_ACCESS_DENIED {
                return Ok(None);
            }
            if code != ERROR_SUCCESS || connection.data.is_null() {
                continue;
            }
            let ssid = unsafe { &(*connection.data).wlanAssociationAttributes.dot11Ssid };
            if let Some(bytes) = ssid.ucSSID.get(..ssid.uSSIDLength as usize) {
                if !bytes.is_empty() {
                    return Ok(Some(String::from_utf8_lossy(bytes).into_owned()));
                }
            }
        }
        Ok(None)
    }

    fn location_gated() -> bool {
        static GATED: OnceLock<bool> = OnceLock::new();
        *GATED.get_or_init(|| crate::tray::os_build().unwrap_or(0) >= LOCATION_GATED_BUILD)
    }

    pub fn check_permission() -> Permission {
        use windows::core::HSTRING;
        use windows::Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus};
        if !location_gated() {
            return Permission::Granted;
        }
        match AppCapability::Create(&HSTRING::from("wiFiControl")).and_then(|c| c.CheckAccess()) {
            Ok(AppCapabilityAccessStatus::UserPromptRequired) => Permission::Denied,
            Ok(AppCapabilityAccessStatus::DeniedByUser | AppCapabilityAccessStatus::DeniedBySystem) => {
                Permission::PermanentlyDenied
            }
            _ => Permission::Granted,
        }
    }

    /// RequestAccessAsync completes once the user answers; a request made
    /// while the prompt is up reports the current state instead. Blocks, so
    /// it runs on its own thread.
    pub fn request_permission() -> Permission {
        let permission = check_permission();
        if permission != Permission::Denied || REQUESTING.swap(true, Ordering::AcqRel) {
            return permission;
        }
        let _ = windows::Devices::WiFi::WiFiAdapter::RequestAccessAsync().and_then(|operation| operation.join());
        REQUESTING.store(false, Ordering::Release);
        check_permission()
    }

    // ---- network/windows.rs ----

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ssid_list_edits_as_upstream() {
        let list = edit(&[], "add", "Home").unwrap();
        let list = edit(&list, "add", "Office").unwrap();
        assert_eq!(edit(&list, "add", "").unwrap_err().to_string(), "SSID不能为空");
        assert_eq!(edit(&list, "add", "Home").unwrap_err().to_string(), "SSID当前已存在");
        assert!(edit(&list, "add", &"x".repeat(33)).is_err());
        // The set drops the old name and appends the new one.
        assert_eq!(edit(&list, "edit", "Home\nCafe").unwrap(), ["Office", "Cafe"]);
        assert_eq!(edit(&list, "edit", "Home\nHome").unwrap(), ["Home", "Office"]);
        assert_eq!(edit(&list, "move", "1 0").unwrap(), ["Office", "Home"]);
        assert_eq!(edit(&list, "delete", "Home\nOffice").unwrap(), Vec::<String>::new());
        assert!(suspended(&list, Some("Office")));
        assert!(!suspended(&list, Some("Cafe")) && !suspended(&list, None));
        assert!(validate(&list).is_ok());
        assert!(validate(&["a".into(), "a".into()]).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn the_platform_readers_answer() {
        // The machine may be on any network; only that the calls return.
        let _ = network_state();
        let _ = ssid();
        let _ = check_permission();
    }
}
