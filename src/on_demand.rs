//! views/config/on_demand.dart, manager/connectivity_manager.dart and
//! providers/state/system.dart:suspend. The Wi-Fi SSID reader and the network
//! watcher are rust_api's `wifi/windows.rs` and `network/windows.rs` (with
//! `network/mod.rs`'s settling), driven by the worker instead of a Dart
//! stream.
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

/// api/network.dart NetworkState.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkState {
    pub wifi: bool,
    pub vpn: bool,
}

#[cfg(windows)]
pub use self::windows::{check_permission, network_state, request_permission, ssid, watch};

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
#[cfg(not(windows))]
pub fn network_state() -> Option<NetworkState> {
    None
}
#[cfg(not(windows))]
pub fn watch(_: impl Fn() + Send + 'static) {}

/// network/mod.rs: one switch reaches the OS as a burst of notifications,
/// reported once it goes quiet (or after a second).
const QUIET: std::time::Duration = std::time::Duration::from_millis(300);
const MAX_DELAY: std::time::Duration = std::time::Duration::from_secs(1);

fn settle(receiver: &std::sync::mpsc::Receiver<()>, quiet: std::time::Duration, max: std::time::Duration) -> bool {
    use std::sync::mpsc::RecvTimeoutError;
    let deadline = std::time::Instant::now() + max;
    loop {
        let wait = quiet.min(deadline.saturating_duration_since(std::time::Instant::now()));
        if wait.is_zero() {
            return true;
        }
        match receiver.recv_timeout(wait) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// Starts the watcher thread; `changed` runs once per settled burst.
pub fn listen(changed: impl Fn() + Send + 'static) -> Option<()> {
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    let notify = std::sync::Mutex::new(sender);
    watch(move || {
        if let Ok(sender) = notify.lock() {
            let _ = sender.send(());
        }
    });
    std::thread::Builder::new()
        .name("network-watch".into())
        .spawn(move || {
            while receiver.recv().is_ok() {
                if !settle(&receiver, QUIET, MAX_DELAY) {
                    return;
                }
                changed();
            }
        })
        .ok()
        .map(|_| ())
}

#[cfg(windows)]
mod windows {
    use super::{NetworkState, Permission};
    use std::collections::{HashMap, HashSet};
    use std::ffi::{c_void, CStr};
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows_sys_061::core::GUID;
    use windows_sys_061::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS, HANDLE, HMODULE,
    };
    use windows_sys_061::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetAdaptersAddresses, GetIpForwardTable2, GetIpInterfaceEntry, GetIpInterfaceTable,
        MibAddInstance, MibDeleteInstance, NotifyIpInterfaceChange, NotifyRouteChange2,
        NotifyUnicastIpAddressChange, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST,
        IP_ADAPTER_ADDRESSES_LH, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2, MIB_IPINTERFACE_ROW,
        MIB_IPINTERFACE_TABLE, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW,
    };
    use windows_sys_061::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys_061::Win32::NetworkManagement::WiFi::{
        wlan_interface_state_connected, wlan_intf_opcode_current_connection, WLAN_API_VERSION_2_0,
        WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST, WLAN_INTF_OPCODE, WLAN_OPCODE_VALUE_TYPE,
    };
    use windows_sys_061::Win32::Networking::WinSock::AF_UNSPEC;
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

    const IF_TYPE_PPP: u32 = 23;
    const IF_TYPE_IEEE80211: u32 = 71;
    const IF_TYPE_TUNNEL: u32 = 131;

    /// An adapter counts once it is up and holds a default route; Wi-Fi and
    /// the tunnel and PPP types are the ones reported as wifi and vpn.
    pub fn network_state() -> Option<NetworkState> {
        let routed = default_route_interfaces()?;
        let mut state = NetworkState::default();
        for (if_type, luid) in up_adapters()? {
            if !routed.contains(&luid) {
                continue;
            }
            state.wifi |= if_type == IF_TYPE_IEEE80211;
            state.vpn |= matches!(if_type, IF_TYPE_PPP | IF_TYPE_TUNNEL);
        }
        Some(state)
    }

    fn default_route_interfaces() -> Option<HashSet<u64>> {
        let mut table: *mut MIB_IPFORWARD_TABLE2 = null_mut();
        // SAFETY: the table is read within its entry count and freed once.
        unsafe {
            if GetIpForwardTable2(AF_UNSPEC, &mut table) != ERROR_SUCCESS {
                return None;
            }
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            let interfaces = rows
                .iter()
                .filter(|row| row.DestinationPrefix.PrefixLength == 0)
                .map(|row| row.InterfaceLuid.Value)
                .collect();
            FreeMibTable(table.cast());
            Some(interfaces)
        }
    }

    fn up_adapters() -> Option<Vec<(u32, u64)>> {
        let flags = GAA_FLAG_SKIP_UNICAST
            | GAA_FLAG_SKIP_ANYCAST
            | GAA_FLAG_SKIP_MULTICAST
            | GAA_FLAG_SKIP_DNS_SERVER
            | GAA_FLAG_SKIP_FRIENDLY_NAME;
        let mut size = 16 * 1024u32;
        let mut buffer: Vec<u64> = Vec::new();
        for _ in 0..4 {
            buffer.resize((size as usize).div_ceil(8), 0);
            let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            // SAFETY: `buffer` is 8-byte aligned and `size` bytes long.
            let status = unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, null(), first, &mut size) };
            if status == ERROR_BUFFER_OVERFLOW {
                continue;
            }
            if status != ERROR_SUCCESS {
                return None;
            }
            let mut adapters = Vec::new();
            let mut adapter = first.cast_const();
            // SAFETY: the list lives in `buffer` and ends with a null `Next`.
            while let Some(current) = unsafe { adapter.as_ref() } {
                if current.OperStatus == IfOperStatusUp {
                    adapters.push((current.IfType, unsafe { current.Luid.Value }));
                }
                adapter = current.Next;
            }
            return Some(adapters);
        }
        None
    }

    type Notify = Box<dyn Fn() + Send + Sync>;

    unsafe fn notify(context: *const c_void) {
        (unsafe { &*context.cast::<Notify>() })();
    }

    fn added_or_removed(kind: MIB_NOTIFICATION_TYPE) -> bool {
        kind == MibAddInstance || kind == MibDeleteInstance
    }

    /// A pulled cable leaves the adapter's address and default route in
    /// place and only clears its `Connected` flag.
    static CONNECTED: Mutex<Option<HashMap<(u64, u16), bool>>> = Mutex::new(None);

    fn seed_connected() {
        let mut table: *mut MIB_IPINTERFACE_TABLE = null_mut();
        let rows = unsafe {
            if GetIpInterfaceTable(AF_UNSPEC, &mut table) != ERROR_SUCCESS {
                return;
            }
            let rows: HashMap<(u64, u16), bool> =
                std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
                    .iter()
                    .map(|row| ((row.InterfaceLuid.Value, row.Family), row.Connected))
                    .collect();
            FreeMibTable(table.cast());
            rows
        };
        if let Ok(mut connected) = CONNECTED.lock() {
            *connected = Some(rows);
        }
    }

    fn connected_changed(row: &MIB_IPINTERFACE_ROW, kind: MIB_NOTIFICATION_TYPE) -> bool {
        let key = (unsafe { row.InterfaceLuid.Value }, row.Family);
        let Ok(mut connected) = CONNECTED.lock() else {
            return true;
        };
        let connected = connected.get_or_insert_with(HashMap::new);
        if kind == MibDeleteInstance {
            connected.remove(&key);
            return true;
        }
        let mut entry: MIB_IPINTERFACE_ROW = unsafe { std::mem::zeroed() };
        entry.Family = row.Family;
        entry.InterfaceLuid = row.InterfaceLuid;
        entry.InterfaceIndex = row.InterfaceIndex;
        if unsafe { GetIpInterfaceEntry(&mut entry) } != ERROR_SUCCESS {
            return kind == MibAddInstance;
        }
        connected.insert(key, entry.Connected) != Some(entry.Connected) || kind == MibAddInstance
    }

    unsafe extern "system" fn interface_changed(context: *const c_void, row: *const MIB_IPINTERFACE_ROW, kind: MIB_NOTIFICATION_TYPE) {
        if unsafe { row.as_ref() }.is_some_and(|row| connected_changed(row, kind)) {
            unsafe { notify(context) };
        }
    }

    unsafe extern "system" fn address_changed(context: *const c_void, _row: *const MIB_UNICASTIPADDRESS_ROW, kind: MIB_NOTIFICATION_TYPE) {
        if added_or_removed(kind) {
            unsafe { notify(context) };
        }
    }

    /// A metric change on a default route can move the default to another
    /// adapter, so every notification about one counts.
    unsafe extern "system" fn route_changed(context: *const c_void, row: *const MIB_IPFORWARD_ROW2, _kind: MIB_NOTIFICATION_TYPE) {
        if unsafe { row.as_ref() }.is_some_and(|row| row.DestinationPrefix.PrefixLength == 0) {
            unsafe { notify(context) };
        }
    }

    /// The three registrations live for the process and call back on system
    /// threads, which only hand a signal to the watcher.
    pub fn watch(changed: impl Fn() + Send + Sync + 'static) {
        seed_connected();
        let notifier: &'static Notify = Box::leak(Box::new(Box::new(changed) as Notify));
        let context = (notifier as *const Notify).cast::<c_void>();
        let mut handle: HANDLE = null_mut();
        // SAFETY: the callbacks match the documented signatures and the
        // context outlives every registration.
        unsafe {
            NotifyIpInterfaceChange(AF_UNSPEC, Some(interface_changed), context, false, &mut handle);
            NotifyUnicastIpAddressChange(AF_UNSPEC, Some(address_changed), context, false, &mut handle);
            NotifyRouteChange2(AF_UNSPEC, Some(route_changed), context, false, &mut handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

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

    #[test]
    fn a_burst_settles_once_quiet_or_at_the_cap() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let started = Instant::now();
        let burst = std::thread::spawn(move || {
            for _ in 0..5 {
                sender.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(20));
            }
            sender
        });
        assert!(settle(&receiver, Duration::from_millis(80), Duration::from_secs(5)));
        assert!(started.elapsed() >= Duration::from_millis(160));
        let sender = burst.join().unwrap();
        drop(sender);
        assert!(!settle(&receiver, Duration::from_millis(50), Duration::from_secs(1)));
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
