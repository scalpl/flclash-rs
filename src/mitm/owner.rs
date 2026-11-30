//! MitmExchangeSummary.app (models/core.dart:MitmApp): the process behind a
//! client connection, which upstream's core fills from its own process
//! lookup. Here the browser dials this proxy over loopback, so the client's
//! socket is found in the TCP table and its owner's image is read, as
//! mihomo's Windows process finder does.
use super::MitmApp;
use std::net::{SocketAddr, TcpStream};

pub fn app_of(stream: &TcpStream) -> Option<MitmApp> {
    let (peer, local) = (stream.peer_addr().ok()?, stream.local_addr().ok()?);
    if !peer.ip().is_loopback() {
        return None;
    }
    let path = image_path(owner_pid(peer, local)?)?;
    let process = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
    Some(MitmApp { process, process_path: path })
}

#[cfg(windows)]
fn owner_pid(peer: SocketAddr, local: SocketAddr) -> Option<u32> {
    use std::ffi::c_void;
    use windows_sys_061::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys_061::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
    };
    use windows_sys_061::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    let family = if peer.is_ipv4() { AF_INET } else { AF_INET6 };
    // u32 words keep the table's rows aligned.
    let mut buffer: Vec<u32> = Vec::new();
    let mut size = 0u32;
    let mut result = ERROR_INSUFFICIENT_BUFFER;
    for _ in 0..4 {
        if result != ERROR_INSUFFICIENT_BUFFER {
            break;
        }
        buffer.resize((size as usize).div_ceil(4) + 64, 0);
        size = (buffer.len() * 4) as u32;
        result = unsafe {
            GetExtendedTcpTable(buffer.as_mut_ptr().cast::<c_void>(), &mut size, 0, u32::from(family), TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
        };
    }
    if result != NO_ERROR || buffer.is_empty() {
        return None;
    }
    let port = |value: u32| u16::from_be(value as u16);
    let count = buffer[0] as usize;
    unsafe {
        if peer.is_ipv4() {
            let rows = std::slice::from_raw_parts(buffer.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(), count);
            rows.iter().find(|r| port(r.dwLocalPort) == peer.port() && port(r.dwRemotePort) == local.port()).map(|r| r.dwOwningPid)
        } else {
            let rows = std::slice::from_raw_parts(buffer.as_ptr().add(1).cast::<MIB_TCP6ROW_OWNER_PID>(), count);
            rows.iter().find(|r| port(r.dwLocalPort) == peer.port() && port(r.dwRemotePort) == local.port()).map(|r| r.dwOwningPid)
        }
    }
}

#[cfg(windows)]
fn image_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut name = [0u16; 1024];
        let mut len = name.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, name.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        (ok != 0).then(|| String::from_utf16_lossy(&name[..len as usize]))
    }
}

#[cfg(not(windows))]
fn owner_pid(_: SocketAddr, _: SocketAddr) -> Option<u32> {
    None
}

#[cfg(not(windows))]
fn image_path(_: u32) -> Option<String> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn a_loopback_client_is_this_process() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let app = super::app_of(&server).expect("the test's own connection");
        let me = std::env::current_exe().unwrap();
        assert_eq!(app.process, me.file_name().unwrap().to_string_lossy());
        assert!(app.process_path.eq_ignore_ascii_case(&me.to_string_lossy()), "{}", app.process_path);
        drop(client);
    }
}
