//! The program behind a connection the core gave no process for. This is an
//! addition of this program, agreed with the user on 2026-12-24: upstream
//! shows "—" there.
//!
//! Concord leaves the process empty in two common cases. Without
//! "始终查找进程" it looks one up only when a process rule is reached, and
//! without administrator rights it may not open a service's process for its
//! path. The owner's id is readable either way from the system's connection
//! tables, and its name from the process list.
//!
//! Only what is shown changes: the core has already routed the connection.
use serde_json::Value;
use std::net::{IpAddr, SocketAddr, UdpSocket};

/// Fills `process` and `processPath` of the `request` events without one.
/// The tables are read once for the lot, and not at all when none needs it.
pub fn fill<'a>(events: impl Iterator<Item = &'a mut Value>) {
    let mut tables = Tables::default();
    for event in events {
        let metadata = &mut event["metadata"];
        let Some((udp, source)) = unnamed(metadata) else { continue };
        if let Some((name, path)) = tables.owner(udp, source) {
            metadata["process"] = name.into();
            metadata["processPath"] = path.into();
        }
    }
}

/// Whether it is UDP, and the source, of a connection with no process.
fn unnamed(metadata: &Value) -> Option<(bool, SocketAddr)> {
    let named = |key: &str| metadata[key].as_str().is_some_and(|s| !s.is_empty());
    if named("process") || named("processPath") {
        return None;
    }
    let ip = metadata["sourceIP"].as_str()?.parse::<IpAddr>().ok()?.to_canonical();
    let port = &metadata["sourcePort"];
    let port = port.as_u64().and_then(|p| u16::try_from(p).ok()).or_else(|| port.as_str()?.parse().ok())?;
    let udp = match metadata["network"].as_str()? {
        n if n.eq_ignore_ascii_case("tcp") => false,
        n if n.eq_ignore_ascii_case("udp") => true,
        _ => return None,
    };
    (port != 0).then_some((udp, SocketAddr::new(ip, port)))
}

/// Another device's connection must not be given to a local program that
/// happens to hold the same UDP port on every address.
fn is_local(ip: IpAddr) -> bool {
    ip.is_loopback() || UdpSocket::bind((ip, 0)).is_ok()
}

#[derive(Clone, Copy)]
struct Row {
    ip: IpAddr,
    port: u16,
    pid: u32,
}

fn owner_pid(rows: &[Row], udp: bool, source: SocketAddr, local: impl Fn(IpAddr) -> bool) -> Option<u32> {
    let mut rows = rows.iter().filter(|r| r.port == source.port() && r.pid != 0);
    if let Some(row) = rows.clone().find(|r| r.ip == source.ip()) {
        return Some(row.pid);
    }
    // An unbound UDP socket is listed under the wildcard address.
    let row = rows.find(|r| udp && r.ip.is_unspecified())?;
    local(source.ip()).then_some(row.pid)
}

/// What one batch has read so far.
#[derive(Default)]
struct Tables {
    rows: [Option<Vec<Row>>; 4],
    names: Option<std::collections::HashMap<u32, String>>,
}

impl Tables {
    fn owner(&mut self, udp: bool, source: SocketAddr) -> Option<(String, String)> {
        let v6 = source.is_ipv6();
        let rows = self.rows[usize::from(udp) * 2 + usize::from(v6)].get_or_insert_with(|| system::rows(udp, v6));
        let pid = owner_pid(rows, udp, source, is_local)?;
        if let Some(path) = system::path(pid) {
            return Some((path.rsplit('\\').next()?.to_owned(), path));
        }
        let name = self.names.get_or_insert_with(system::names).get(&pid)?;
        Some((name.clone(), String::new()))
    }
}

mod system {
    use super::Row;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use windows_sys_061::Win32::{
        Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, INVALID_HANDLE_VALUE, NO_ERROR},
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID,
            MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS, UDP_TABLE_OWNER_PID,
        },
        Networking::WinSock::{AF_INET, AF_INET6},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };

    /// One of the four owner tables; empty when it cannot be read.
    pub fn rows(udp: bool, v6: bool) -> Vec<Row> {
        let family = u32::from(if v6 { AF_INET6 } else { AF_INET });
        // u64 words keep every row type aligned.
        let mut buffer: Vec<u64> = Vec::new();
        let mut size = 0u32;
        // The table may grow between the size and the read.
        for _ in 0..4 {
            let table = if buffer.is_empty() { std::ptr::null_mut() } else { buffer.as_mut_ptr().cast() };
            // SAFETY: `table` is null, or writable for the `size` bytes asked for.
            let result = unsafe {
                if udp {
                    GetExtendedUdpTable(table, &mut size, 0, family, UDP_TABLE_OWNER_PID, 0)
                } else {
                    GetExtendedTcpTable(table, &mut size, 0, family, TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
                }
            };
            match result {
                NO_ERROR if !buffer.is_empty() => {
                    let port = |p: u32| u16::from_be(p as u16);
                    let v4 = |a: u32| Ipv4Addr::from(a.to_ne_bytes()).into();
                    // SAFETY: a successful call filled the matching table.
                    return unsafe {
                        match (udp, v6) {
                            (false, false) => read::<MIB_TCPROW_OWNER_PID>(&buffer)
                                .map(|r| Row { ip: v4(r.dwLocalAddr), port: port(r.dwLocalPort), pid: r.dwOwningPid })
                                .collect(),
                            (false, true) => read::<MIB_TCP6ROW_OWNER_PID>(&buffer)
                                .map(|r| Row { ip: Ipv6Addr::from(r.ucLocalAddr).into(), port: port(r.dwLocalPort), pid: r.dwOwningPid })
                                .collect(),
                            (true, false) => read::<MIB_UDPROW_OWNER_PID>(&buffer)
                                .map(|r| Row { ip: v4(r.dwLocalAddr), port: port(r.dwLocalPort), pid: r.dwOwningPid })
                                .collect(),
                            (true, true) => read::<MIB_UDP6ROW_OWNER_PID>(&buffer)
                                .map(|r| Row { ip: Ipv6Addr::from(r.ucLocalAddr).into(), port: port(r.dwLocalPort), pid: r.dwOwningPid })
                                .collect(),
                        }
                    };
                }
                NO_ERROR | ERROR_INSUFFICIENT_BUFFER => buffer = vec![0; (size as usize).div_ceil(8).max(1)],
                _ => break,
            }
        }
        Vec::new()
    }

    /// The rows after a table's leading count.
    ///
    /// # Safety
    /// `table` must hold a `MIB_*TABLE_OWNER_PID` of `R` rows.
    unsafe fn read<R>(table: &[u64]) -> std::slice::Iter<'_, R> {
        let start = table.as_ptr().cast::<u32>();
        let count = *start as usize;
        let fits = (table.len() * 8 - 4) / size_of::<R>();
        std::slice::from_raw_parts(start.add(1).cast::<R>(), count.min(fits)).iter()
    }

    /// Its full path, when this user may ask for it.
    pub fn path(pid: u32) -> Option<String> {
        let mut buffer = vec![0u16; 32_768];
        let mut size = buffer.len() as u32;
        // SAFETY: the handle is closed here, and `buffer` holds `size` units.
        let ok = unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size);
            CloseHandle(process);
            ok
        };
        (ok != 0 && size != 0).then(|| String::from_utf16_lossy(&buffer[..size as usize]))
    }

    /// Every process's file name, which needs no right to open it.
    pub fn names() -> std::collections::HashMap<u32, String> {
        let mut names = std::collections::HashMap::new();
        // SAFETY: `entry` states its size, and the snapshot is closed here.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return names;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry);
            while more != 0 {
                let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                names.insert(entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..end]));
                more = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::net::{TcpListener, TcpStream};

    fn exe() -> String {
        std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned()
    }
    fn event(network: &str, ip: &str, port: Value) -> Value {
        json!({"id": "1", "metadata": {"network": network, "sourceIP": ip, "sourcePort": port, "process": null, "processPath": ""}})
    }

    #[test]
    fn a_nameless_connection_gets_the_program_holding_its_port() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let udp = UdpSocket::bind("0.0.0.0:0").unwrap();
        let mut events = [
            event("tcp", "127.0.0.1", tcp.local_addr().unwrap().port().into()),
            event("UDP", "127.0.0.1", udp.local_addr().unwrap().port().to_string().into()),
        ];
        fill(events.iter_mut());
        for event in &events {
            assert_eq!(event["metadata"]["process"], exe().as_str());
            assert!(event["metadata"]["processPath"].as_str().unwrap().ends_with(&exe()));
        }
    }

    #[test]
    fn a_name_from_the_core_and_an_unusable_source_stay() {
        let mut named = event("tcp", "127.0.0.1", 1.into());
        named["metadata"]["process"] = "core.exe".into();
        let mut events = [named, event("tcp", "", 0.into()), event("tcp", "127.0.0.1", 0.into()), json!({"id": "2"})];
        let before = events.clone();
        fill(events.iter_mut());
        assert_eq!(events[..3], before[..3]);
        assert!(events[3]["metadata"]["process"].is_null());
    }

    #[test]
    fn another_devices_port_is_not_a_local_programs() {
        let row = |ip: &str, pid| Row { ip: ip.parse().unwrap(), port: 5353, pid };
        let rows = [row("0.0.0.0", 7), row("192.168.0.9", 8)];
        let from = |ip: &str| SocketAddr::new(ip.parse().unwrap(), 5353);
        assert_eq!(owner_pid(&rows, true, from("192.168.0.9"), |_| true), Some(8));
        assert_eq!(owner_pid(&rows, true, from("192.168.0.10"), |_| true), Some(7));
        assert_eq!(owner_pid(&rows, true, from("192.168.0.10"), |_| false), None);
        assert_eq!(owner_pid(&rows, false, from("192.168.0.10"), |_| true), None);
        // A closed connection waits under process 0.
        assert_eq!(owner_pid(&[row("192.168.0.9", 0)], false, from("192.168.0.9"), |_| true), None);
        assert!(!is_local("203.0.113.7".parse().unwrap()));
    }

    #[test]
    fn a_process_that_cannot_be_opened_still_has_a_name() {
        let names = system::names();
        assert_eq!(names[&std::process::id()], exe());
        assert!(names.values().any(|n| n.eq_ignore_ascii_case("lsass.exe")));
    }
}
