//! services/helper/src/service/{windows,peer}.rs on windows-sys: the service
//! itself, its owner check and its registration. Adaptation: the install
//! copies the helper and the core into Program Files and records the core's
//! digest there, so the service never runs a file a standard user can swap.
use crate::firewall::{allow_core, remove_rule};
use crate::hub::{self, Hub, SERVICE_NAME};
use crate::install::{check_install_security, sync_install_dir, AllowAce, SecurityDescriptor};
use crate::owner::{
    client_pid, is_valid_owner_sid, run_arguments, same_sid, service_command, ServiceCommand, TcpConnection,
};
use anyhow::{bail, Context, Result};
use std::ffi::c_void;
use std::io::{BufReader, Error};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::core::{GUID, PWSTR};
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, NO_ERROR,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL};
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    GetAce, GetTokenInformation, TokenUser, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION,
    OWNER_SECURITY_INFORMATION, PSID, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_DWORD,
    REG_OPTION_VOLATILE,
};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, CloseServiceHandle, ControlService, CreateServiceW, DeleteService, OpenSCManagerW,
    OpenServiceW, QueryServiceStatus, RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW,
    StartServiceW, SC_ACTION, SC_ACTION_RESTART, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE,
    SERVICE_ACCEPT_STOP, SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_FAILURE_ACTIONS,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_STOP, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONSW,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STATUS_HANDLE, SERVICE_STOP, SERVICE_STOPPED, SERVICE_STOP_PENDING, SERVICE_TABLE_ENTRYW,
    SERVICE_WIN32_OWN_PROCESS,
};
use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;

pub const HELPER_NAME: &str = "FlClashRSHelper.exe";
/// Hyper-V and WinNAT reserve ranges that can cover any fixed port; only
/// administrators write this volatile key under the service's own, and a
/// reboot clears it.
pub const PORT_KEY: &str = r"SYSTEM\CurrentControlSet\Services\FlClashRSHelperService\Runtime";
const PORT_VALUE: &str = "Port";
const INSTALL_FOLDER: &str = r"FlClash-RS\Helper";
const DELETE: u32 = 0x0001_0000;
const OPERATION_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const RESTART_DELAY_MS: u32 = 5_000;
const FAILURE_RESET_SECONDS: u32 = 24 * 60 * 60;
const ERROR_SERVICE_ALREADY_RUNNING: i32 = 1056;
const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
const ERROR_SERVICE_CANNOT_ACCEPT_CTRL: i32 = 1061;
const ERROR_SERVICE_NOT_ACTIVE: i32 = 1062;
const ERROR_SERVICE_MARKED_FOR_DELETE: i32 = 1072;
const AF_INET: u32 = 2;
const TABLE_ATTEMPTS: usize = 5;
/// {905e63b6-c1bf-494e-b29c-65b732d3d21a}
const FOLDERID_PROGRAM_FILES: GUID = GUID {
    data1: 0x905e63b6,
    data2: 0xc1bf,
    data3: 0x494e,
    data4: [0xb2, 0x9c, 0x65, 0xb7, 0x32, 0xd3, 0xd2, 0x1a],
};
const FOLDERID_SYSTEM: GUID = GUID {
    data1: 0x1ac14e77,
    data2: 0x02e7,
    data3: 0x4e5d,
    data4: [0xb7, 0x44, 0x2e, 0xb1, 0xae, 0x51, 0x98, 0xb7],
};
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static RUN: OnceLock<(String, String)> = OnceLock::new();
static STATUS: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static STOPPING: AtomicBool = AtomicBool::new(false);
static PORT: OnceLock<u16> = OnceLock::new();

pub fn main() -> Result<()> {
    match service_command(std::env::args_os().skip(1))? {
        ServiceCommand::Run { owner_sid, core_sha256 } => {
            let _ = RUN.set((owner_sid, core_sha256));
            let mut name = wide(SERVICE_NAME);
            let table = [
                SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) },
                SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None },
            ];
            // SAFETY: the table and the name outlive the dispatcher call.
            if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
                return Err(Error::last_os_error()).context("start the helper service dispatcher");
            }
            Ok(())
        }
        ServiceCommand::Serve { owner_sid, core_sha256 } => {
            let _ = RUN.set((owner_sid, core_sha256));
            serve(false)
        }
        ServiceCommand::Install { owner_pid, core } => install(owner_pid, &core),
        ServiceCommand::Uninstall => uninstall(),
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn report(state: u32, checkpoint: u32, wait_ms: u32, exit_code: u32) {
    let handle = STATUS.load(Ordering::SeqCst) as SERVICE_STATUS_HANDLE;
    if handle.is_null() {
        return;
    }
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP } else { 0 },
        dwWin32ExitCode: exit_code,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: checkpoint,
        dwWaitHint: wait_ms,
    };
    // SAFETY: the handle came from RegisterServiceCtrlHandlerExW.
    unsafe {
        SetServiceStatus(handle, &status);
    }
}

unsafe extern "system" fn control(code: u32, _: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP => {
            if !STOPPING.swap(true, Ordering::SeqCst) {
                report(SERVICE_STOP_PENDING, 1, OPERATION_TIMEOUT.as_millis() as u32, 0);
                // Wakes the blocking accept so the loop sees the flag.
                if let Some(port) = PORT.get() {
                    let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, *port));
                }
            }
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => 120, // ERROR_CALL_NOT_IMPLEMENTED
    }
}

unsafe extern "system" fn service_main(_: u32, _: *mut PWSTR) {
    let name = wide(SERVICE_NAME);
    let handle = RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control), null());
    if handle.is_null() {
        return;
    }
    STATUS.store(handle, Ordering::SeqCst);
    report(SERVICE_START_PENDING, 1, OPERATION_TIMEOUT.as_millis() as u32, 0);
    let failed = serve(true).is_err();
    report(SERVICE_STOPPED, 0, 0, u32::from(failed));
}

/// As a service the port is published in the registry; in a console it is
/// printed as `port <n>` and the server runs until the process ends.
fn serve(service: bool) -> Result<()> {
    let (owner_sid, core_sha256) = RUN.get().cloned().context("the helper service has no owner")?;
    let hub: &'static Hub = Box::leak(Box::new(Hub::new(core_sha256)));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("bind helper server")?;
    let port = listener.local_addr()?.port();
    let _ = PORT.set(port);
    let published = if service {
        let published = PublishedPort::publish(port).context("publish helper server port")?;
        report(SERVICE_RUNNING, 0, 0, 0);
        Some(published)
    } else {
        use std::io::Write;
        println!("port {port}");
        std::io::stdout().flush()?;
        None
    };
    not_inherited_listener(&listener);
    let mut rejection_logged = false;
    for stream in listener.incoming() {
        if STOPPING.load(Ordering::SeqCst) {
            break;
        }
        let stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                hub.log(format!("Helper could not accept a connection: {error}"));
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        if !is_owner_connection(&stream, &owner_sid) {
            if !std::mem::replace(&mut rejection_logged, true) {
                hub.log("Helper refused a connection from an account other than its owner".into());
            }
            continue;
        }
        thread::spawn(move || connection(hub, stream));
    }
    drop(published);
    hub.shutdown();
    Ok(())
}

/// A spawned core inherits every inheritable handle; a connection it held
/// would never reach its client's end of stream.
fn not_inherited(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    // SAFETY: the socket handle is valid while `stream` lives.
    unsafe {
        SetHandleInformation(stream.as_raw_socket() as HANDLE, HANDLE_FLAG_INHERIT, 0);
    }
}

fn not_inherited_listener(listener: &TcpListener) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    // SAFETY: the socket handle is valid while `listener` lives.
    unsafe {
        SetHandleInformation(listener.as_raw_socket() as HANDLE, HANDLE_FLAG_INHERIT, 0);
    }
}

fn connection(hub: &'static Hub, stream: TcpStream) {
    not_inherited(&stream);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(mut writer) = stream.try_clone() else { return };
    not_inherited(&writer);
    let mut reader = BufReader::new(stream);
    loop {
        let (response, last) = match hub::read_request(&mut reader) {
            Ok(Some(request)) => {
                let last = request.header("connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
                (hub.handle(&request), last)
            }
            Ok(None) => return,
            Err(response) => (response, true),
        };
        if hub::write_response(&mut writer, &response).is_err() || last || response.closes() {
            return;
        }
    }
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful Open* call.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub fn process_sid(pid: u32) -> std::io::Result<String> {
    // SAFETY: both handles are owned by a Handle; the u64 buffer gives the
    // pointer-bearing TOKEN_USER the alignment it needs.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(Error::last_os_error());
        }
        let process = Handle(process);
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(process.0, TOKEN_QUERY, &mut token) == 0 {
            return Err(Error::last_os_error());
        }
        let token = Handle(token);
        let mut length = 0u32;
        GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut length);
        if length == 0 {
            return Err(Error::last_os_error());
        }
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        if GetTokenInformation(token.0, TokenUser, buffer.as_mut_ptr() as *mut c_void, length, &mut length) == 0 {
            return Err(Error::last_os_error());
        }
        let user = &*(buffer.as_ptr() as *const TOKEN_USER);
        sid_string(user.User.Sid)
    }
}

/// # Safety
/// `sid` must point to a valid SID.
unsafe fn sid_string(sid: PSID) -> std::io::Result<String> {
    let mut text: PWSTR = null_mut();
    if ConvertSidToStringSidW(sid, &mut text) == 0 {
        return Err(Error::last_os_error());
    }
    let value = String::from_utf16_lossy(std::slice::from_raw_parts(text, (0..).take_while(|i| *text.add(*i) != 0).count()));
    LocalFree(text as *mut c_void);
    Ok(value)
}

const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
const ACCESS_ALLOWED_CALLBACK_ACE_TYPE: u8 = 9;
const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_NO_SECURITY_ON_OBJECT: u32 = 1350;

/// v0.9.6 windows.rs read_security_descriptor: the owner and the allow
/// entries of `path`'s DACL.
fn read_security_descriptor(path: &Path) -> std::io::Result<SecurityDescriptor> {
    let wide = wide(&path.to_string_lossy());
    let mut owner: PSID = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut buffer: *mut c_void = null_mut();
    // SAFETY: `wide` is NUL-terminated; `owner`, `dacl` and every ACE point into
    // `buffer`, which is freed only after they are copied out.
    unsafe {
        let status = GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut buffer,
        );
        let result = (|| {
            match status {
                ERROR_SUCCESS => {}
                ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED | ERROR_NO_SECURITY_ON_OBJECT => {
                    return Ok(SecurityDescriptor { owner: None, aces: None });
                }
                _ => return Err(Error::from_raw_os_error(status as i32)),
            }
            let owner = if owner.is_null() { None } else { Some(sid_string(owner)?) };
            if dacl.is_null() {
                return Ok(SecurityDescriptor { owner, aces: None });
            }
            let mut aces = Vec::new();
            for index in 0..u32::from((*dacl).AceCount) {
                let mut ace: *mut c_void = null_mut();
                if GetAce(dacl, index, &mut ace) == 0 {
                    return Err(Error::last_os_error());
                }
                let header = &*(ace as *const ACE_HEADER);
                if matches!(header.AceType, ACCESS_ALLOWED_ACE_TYPE | ACCESS_ALLOWED_CALLBACK_ACE_TYPE) {
                    let allow = &*(ace as *const ACCESS_ALLOWED_ACE);
                    aces.push(AllowAce {
                        sid: sid_string(&allow.SidStart as *const u32 as PSID)?,
                        mask: allow.Mask,
                        flags: header.AceFlags,
                    });
                }
            }
            Ok(SecurityDescriptor { owner, aces: Some(aces) })
        })();
        LocalFree(buffer);
        result
    }
}

fn verify_path(path: &Path, owner_sid: &str) -> Result<()> {
    let descriptor = read_security_descriptor(path)
        .with_context(|| format!("read security descriptor of {}", path.display()))?;
    if let Err(reason) = check_install_security(&descriptor, owner_sid) {
        bail!("refusing to run the helper service from {}: {reason}", path.display());
    }
    Ok(())
}

fn tcp_connections() -> std::io::Result<Vec<TcpConnection>> {
    let mut size = 0u32;
    for _ in 0..TABLE_ATTEMPTS {
        let mut buffer = vec![0u32; (size as usize).div_ceil(4)];
        let pointer = if buffer.is_empty() { null_mut() } else { buffer.as_mut_ptr() as *mut c_void };
        // SAFETY: the buffer holds `size` bytes, or is null to ask for the size.
        let status = unsafe { GetExtendedTcpTable(pointer, &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0) };
        match status {
            NO_ERROR => {
                // SAFETY: a successful call left `dwNumEntries` rows in the buffer.
                return Ok(unsafe {
                    let table = &*(buffer.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                    std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
                        .iter()
                        .map(|row| TcpConnection {
                            local: socket_address(row.dwLocalAddr, row.dwLocalPort),
                            remote: socket_address(row.dwRemoteAddr, row.dwRemotePort),
                            pid: row.dwOwningPid,
                        })
                        .collect()
                });
            }
            ERROR_INSUFFICIENT_BUFFER => continue,
            other => return Err(Error::from_raw_os_error(other as i32)),
        }
    }
    Err(Error::other("the TCP table kept growing"))
}

/// Network byte order, with the port in the low 16 bits.
fn socket_address(address: u32, port: u32) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::from(u32::from_be(address)), u16::from_be(port as u16))
}

/// Loopback TCP has no peer credential, so the TCP table names the process
/// holding the client end, and that process must run as the owner's account.
fn is_owner_connection(stream: &TcpStream, owner_sid: &str) -> bool {
    let (Ok(SocketAddr::V4(client)), Ok(SocketAddr::V4(server))) = (stream.peer_addr(), stream.local_addr()) else {
        return false;
    };
    let Ok(connections) = tcp_connections() else { return false };
    let Some(pid) = client_pid(&connections, client, server) else { return false };
    matches!(process_sid(pid), Ok(sid) if same_sid(&sid, owner_sid))
}

struct PublishedPort;

impl PublishedPort {
    fn publish(port: u16) -> std::io::Result<Self> {
        let key_path = wide(PORT_KEY);
        let value_name = wide(PORT_VALUE);
        let data = u32::from(port).to_le_bytes();
        // SAFETY: the buffers outlive the calls, and the opened key is closed.
        let status = unsafe {
            let mut key: HKEY = null_mut();
            let status = RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                key_path.as_ptr(),
                0,
                null(),
                REG_OPTION_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut key,
                null_mut(),
            );
            if status != ERROR_SUCCESS {
                return Err(Error::from_raw_os_error(status as i32));
            }
            let status = RegSetValueExW(key, value_name.as_ptr(), 0, REG_DWORD, data.as_ptr(), data.len() as u32);
            RegCloseKey(key);
            status
        };
        if status != ERROR_SUCCESS {
            return Err(Error::from_raw_os_error(status as i32));
        }
        Ok(Self)
    }
}

impl Drop for PublishedPort {
    fn drop(&mut self) {
        let key_path = wide(PORT_KEY);
        // SAFETY: a plain registry call on a null-terminated path.
        unsafe {
            RegDeleteKeyW(HKEY_LOCAL_MACHINE, key_path.as_ptr());
        }
    }
}

/// `%ProgramFiles%\FlClash-RS\Helper`, read from the known folder rather than
/// the environment, which the installing user controls.
pub fn install_directory() -> Result<PathBuf> {
    Ok(known_folder(&FOLDERID_PROGRAM_FILES).context("cannot locate Program Files")?.join(INSTALL_FOLDER))
}

fn known_folder(id: &GUID) -> Result<PathBuf> {
    let mut path: PWSTR = null_mut();
    // SAFETY: the returned buffer is freed with CoTaskMemFree.
    let status = unsafe { SHGetKnownFolderPath(id, 0, null_mut(), &mut path) };
    if status < 0 || path.is_null() {
        unsafe { CoTaskMemFree(path as *const c_void) };
        bail!("SHGetKnownFolderPath failed ({status:#x})");
    }
    let value = unsafe {
        let length = (0..).take_while(|i| *path.add(*i) != 0).count();
        let value = String::from_utf16_lossy(std::slice::from_raw_parts(path, length));
        CoTaskMemFree(path as *const c_void);
        value
    };
    Ok(PathBuf::from(value))
}

/// netsh from System32, read from the known folder rather than PATH.
fn netsh(arguments: &[std::ffi::OsString]) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let system = known_folder(&FOLDERID_SYSTEM).map_err(Error::other)?;
    let output = std::process::Command::new(system.join("netsh.exe"))
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(Error::other(format!(
        "netsh {arguments:?}: {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout).trim()
    )))
}

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenSCManagerW / OpenServiceW / CreateServiceW.
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}

fn last_error() -> i32 {
    Error::last_os_error().raw_os_error().unwrap_or_default()
}

fn manager(access: u32) -> Result<Service> {
    // SAFETY: a plain SCM call; the handle is owned by Service.
    let handle = unsafe { OpenSCManagerW(null(), null(), access) };
    if handle.is_null() {
        return Err(Error::last_os_error()).context("open Windows service manager");
    }
    Ok(Service(handle))
}

fn state(service: &Service) -> Result<u32> {
    let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: the status buffer is a valid SERVICE_STATUS.
    if unsafe { QueryServiceStatus(service.0, &mut status) } == 0 {
        return Err(Error::last_os_error()).context("query helper service");
    }
    Ok(status.dwCurrentState)
}

fn install(owner_pid: u32, core: &Path) -> Result<()> {
    let owner_sid = process_sid(owner_pid).with_context(|| format!("read the account of process {owner_pid}"))?;
    if !is_valid_owner_sid(&owner_sid) {
        bail!("refusing to register the helper service for non-user account {owner_sid}");
    }
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    remove_existing(&manager)?;
    let directory = install_directory()?;
    std::fs::create_dir_all(&directory).with_context(|| format!("create {}", directory.display()))?;
    verify_path(&directory, &owner_sid)?;
    let helper = directory.join(HELPER_NAME);
    // v0.9.6 install_copy_of_helper: a Concord core's Tailscale library
    // goes with it; a Go core has none, so an old copy is removed.
    let mut files = vec![(HELPER_NAME, std::env::current_exe()?), (hub::CORE_NAME, core.to_path_buf())];
    if let Some(library) = core.parent().map(|parent| parent.join(hub::CORE_LIBRARY)).filter(|source| source.is_file()) {
        files.push((hub::CORE_LIBRARY, library));
    }
    let digest = sync_install_dir(&directory, &files, hub::CORE_NAME)
        .with_context(|| format!("copy the helper to {}", directory.display()))?;
    verify_path(&directory, &owner_sid)?;
    verify_path(&helper, &owner_sid)?;
    let core = directory.join(hub::CORE_NAME);
    if let Err(error) = allow_core(&core, netsh) {
        eprintln!("could not allow {} through Windows Firewall: {error}", core.display());
    }
    let arguments = run_arguments(&owner_sid, &digest);
    let command = format!("\"{}\" {}", helper.display(), arguments.join(" "));
    let name = wide(SERVICE_NAME);
    let display = wide("FlClash-RS Helper");
    let command = wide(&command);
    // SAFETY: every string is null-terminated and outlives the call.
    let service = unsafe {
        CreateServiceW(
            manager.0,
            name.as_ptr(),
            display.as_ptr(),
            SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_CHANGE_CONFIG,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            command.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        )
    };
    if service.is_null() {
        return Err(Error::last_os_error()).context("create helper service");
    }
    let service = Service(service);
    // The SCM side of the Linux unit's Restart=on-failure; a clean stop stays stopped.
    let mut actions = [SC_ACTION { Type: SC_ACTION_RESTART, Delay: RESTART_DELAY_MS }; 3];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: FAILURE_RESET_SECONDS,
        lpRebootMsg: null_mut(),
        lpCommand: null_mut(),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    // SAFETY: the actions outlive the call.
    if unsafe { ChangeServiceConfig2W(service.0, SERVICE_CONFIG_FAILURE_ACTIONS, &failure as *const _ as *const c_void) } == 0 {
        return Err(Error::last_os_error()).context("configure helper service recovery");
    }
    // SAFETY: no arguments are passed.
    if unsafe { StartServiceW(service.0, 0, null()) } == 0 && last_error() != ERROR_SERVICE_ALREADY_RUNNING {
        return Err(Error::last_os_error()).context("start helper service");
    }
    let started = Instant::now();
    loop {
        match state(&service)? {
            SERVICE_RUNNING => return Ok(()),
            SERVICE_STOPPED => bail!("helper service stopped during startup"),
            _ => {}
        }
        if started.elapsed() >= OPERATION_TIMEOUT {
            bail!("timed out waiting for helper service to run");
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn uninstall() -> Result<()> {
    remove_existing(&manager(SC_MANAGER_CONNECT)?)?;
    let directory = install_directory()?;
    if let Err(error) = remove_rule(&directory.join(hub::CORE_NAME), netsh) {
        eprintln!("could not remove the Windows Firewall rule: {error}");
    }
    for name in [HELPER_NAME, hub::CORE_NAME, hub::CORE_LIBRARY] {
        let path = directory.join(name);
        // The running copy of this very file cannot delete itself.
        if path.exists() && std::env::current_exe().ok().as_deref() != Some(path.as_path()) {
            std::fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
        }
    }
    let _ = std::fs::remove_dir(&directory);
    Ok(())
}

fn remove_existing(manager: &Service) -> Result<()> {
    let name = wide(SERVICE_NAME);
    // SAFETY: the name is null-terminated.
    let handle = unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS | SERVICE_STOP | DELETE) };
    if handle.is_null() {
        return match last_error() {
            ERROR_SERVICE_DOES_NOT_EXIST => Ok(()),
            ERROR_SERVICE_MARKED_FOR_DELETE => wait_for_deletion(manager),
            _ => Err(Error::last_os_error()).context("open existing helper service"),
        };
    }
    let service = Service(handle);
    let started = Instant::now();
    loop {
        let current = state(&service)?;
        if current == SERVICE_STOPPED {
            break;
        }
        if current != SERVICE_STOP_PENDING {
            let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
            // SAFETY: the status buffer is a valid SERVICE_STATUS.
            if unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } == 0 {
                match last_error() {
                    ERROR_SERVICE_NOT_ACTIVE => break,
                    ERROR_SERVICE_CANNOT_ACCEPT_CTRL => {}
                    _ => return Err(Error::last_os_error()).context("stop helper service"),
                }
            }
        }
        if started.elapsed() >= OPERATION_TIMEOUT {
            bail!("timed out waiting for helper service to stop");
        }
        thread::sleep(POLL_INTERVAL);
    }
    // SAFETY: the handle has DELETE access.
    if unsafe { DeleteService(service.0) } == 0
        && !matches!(last_error(), ERROR_SERVICE_MARKED_FOR_DELETE | ERROR_SERVICE_DOES_NOT_EXIST)
    {
        return Err(Error::last_os_error()).context("delete helper service");
    }
    drop(service);
    wait_for_deletion(manager)
}

fn wait_for_deletion(manager: &Service) -> Result<()> {
    let name = wide(SERVICE_NAME);
    let started = Instant::now();
    loop {
        // SAFETY: the name is null-terminated.
        let handle = unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
        if handle.is_null() {
            match last_error() {
                ERROR_SERVICE_DOES_NOT_EXIST => return Ok(()),
                ERROR_SERVICE_MARKED_FOR_DELETE => {}
                _ => return Err(Error::last_os_error()).context("check helper service deletion"),
            }
        } else {
            drop(Service(handle));
        }
        if started.elapsed() >= OPERATION_TIMEOUT {
            bail!("timed out waiting for helper service deletion");
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(address: SocketAddr) -> SocketAddrV4 {
        match address {
            SocketAddr::V4(address) => address,
            SocketAddr::V6(_) => panic!("expected an IPv4 address"),
        }
    }

    #[test]
    fn the_tcp_table_names_this_process_on_its_own_loopback_connection() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let server = v4(listener.local_addr().unwrap());
        let client = TcpStream::connect(server).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        let client = v4(client.local_addr().unwrap());
        assert_eq!(client_pid(&tcp_connections().unwrap(), client, server), Some(std::process::id()));
        let owner = process_sid(std::process::id()).unwrap();
        assert!(owner.starts_with("S-1-5-"), "{owner}");
        assert!(is_owner_connection(&accepted, &owner));
        assert!(!is_owner_connection(&accepted, "S-1-5-21-1-2-3-1001"));
        assert!(process_sid(u32::MAX - 3).is_err());
    }

    #[test]
    fn netsh_comes_from_system32() {
        let system = known_folder(&FOLDERID_SYSTEM).unwrap();
        assert!(system.ends_with("System32") || system.ends_with("system32"), "{}", system.display());
        assert!(system.join("netsh.exe").is_file());
    }

    #[test]
    fn installs_under_program_files() {
        let directory = install_directory().unwrap();
        assert!(directory.ends_with(INSTALL_FOLDER));
        assert!(directory.is_absolute());
        // Program Files itself passes the check the install makes.
        let owner = process_sid(std::process::id()).unwrap();
        verify_path(directory.parent().unwrap().parent().unwrap(), &owner).unwrap();
        let descriptor = read_security_descriptor(&std::env::current_exe().unwrap()).unwrap();
        assert!(descriptor.owner.is_some() && descriptor.aces.is_some());
    }
}
