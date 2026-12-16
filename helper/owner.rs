//! services/helper/src/service/owner.rs: the command line and the owner check.
#![cfg_attr(not(windows), allow(dead_code))]
use anyhow::{anyhow, bail, Result};
use std::ffi::{OsStr, OsString};
use std::net::SocketAddrV4;
use std::path::PathBuf;

const OWNER_SID_FLAG: &str = "--owner-sid";
const CORE_SHA256_FLAG: &str = "--core-sha256";
const OWNER_PID_FLAG: &str = "--owner-pid";
const CORE_FLAG: &str = "--core";

#[derive(Debug, PartialEq, Eq)]
pub enum ServiceCommand {
    Run { owner_sid: String, core_sha256: String },
    /// The same server in a console, with the caller's own rights and no
    /// service registration: what the client tests drive.
    Serve { owner_sid: String, core_sha256: String },
    Install { owner_pid: u32, core: PathBuf },
    Uninstall,
}

/// The service is registered with its owner and the core's digest on the
/// command line; the service manager keeps both where only administrators
/// can change them. Starting without them fails rather than serve anybody.
pub fn service_command(args: impl IntoIterator<Item = OsString>) -> Result<ServiceCommand> {
    let args: Vec<OsString> = args.into_iter().collect();
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let owner = |sid: &OsStr, digest: &OsStr| -> Result<(String, String)> {
        let sid = sid
            .to_str()
            .filter(|sid| is_valid_owner_sid(sid))
            .ok_or_else(|| anyhow!("{OWNER_SID_FLAG} is not a user SID"))?;
        let digest = digest
            .to_str()
            .filter(|digest| is_sha256(digest))
            .ok_or_else(|| anyhow!("{CORE_SHA256_FLAG} is not a SHA-256 digest"))?;
        Ok((sid.to_string(), digest.to_string()))
    };
    match args.as_slice() {
        [] => bail!("the helper service was registered without an owner; reinstall it"),
        [flag, sid, digest_flag, digest]
            if *flag == OsStr::new(OWNER_SID_FLAG) && *digest_flag == OsStr::new(CORE_SHA256_FLAG) =>
        {
            let (owner_sid, core_sha256) = owner(sid, digest)?;
            Ok(ServiceCommand::Run { owner_sid, core_sha256 })
        }
        [command, flag, sid, digest_flag, digest]
            if *command == OsStr::new("serve")
                && *flag == OsStr::new(OWNER_SID_FLAG)
                && *digest_flag == OsStr::new(CORE_SHA256_FLAG) =>
        {
            let (owner_sid, core_sha256) = owner(sid, digest)?;
            Ok(ServiceCommand::Serve { owner_sid, core_sha256 })
        }
        [flag, ..] if *flag == OsStr::new(OWNER_SID_FLAG) => {
            bail!("the service takes {OWNER_SID_FLAG} <sid> {CORE_SHA256_FLAG} <digest>")
        }
        [command] if *command == OsStr::new("uninstall") => Ok(ServiceCommand::Uninstall),
        [command, flag, pid, core_flag, core]
            if *command == OsStr::new("install")
                && *flag == OsStr::new(OWNER_PID_FLAG)
                && *core_flag == OsStr::new(CORE_FLAG) =>
        {
            let owner_pid = pid
                .to_str()
                .and_then(|pid| pid.parse::<u32>().ok())
                .filter(|pid| *pid != 0)
                .ok_or_else(|| anyhow!("{OWNER_PID_FLAG} is not a process ID"))?;
            let core = PathBuf::from(core);
            if !core.is_absolute() {
                bail!("{CORE_FLAG} must be an absolute path");
            }
            Ok(ServiceCommand::Install { owner_pid, core })
        }
        [command, ..] if *command == OsStr::new("install") => {
            bail!("install takes exactly {OWNER_PID_FLAG} <pid> {CORE_FLAG} <path>")
        }
        [value, ..] => bail!("unknown helper command: {}", value.to_string_lossy()),
    }
}

pub fn run_arguments(owner_sid: &str, core_sha256: &str) -> [String; 4] {
    [
        OWNER_SID_FLAG.into(),
        owner_sid.into(),
        CORE_SHA256_FLAG.into(),
        core_sha256.into(),
    ]
}

fn is_u32_subauthority(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()) && part.parse::<u32>().is_ok()
}

/// v0.9.6 owner.rs: interactive user SIDs only, local/domain/MSA
/// (`S-1-5-21-<d1>-<d2>-<d3>-<rid>`) and Entra ID (`S-1-12-1-<a1>-<a2>-<a3>-<a4>`).
pub fn is_valid_owner_sid(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("S-1-").or_else(|| value.strip_prefix("s-1-")) else {
        return false;
    };
    let mut parts = rest.split('-');
    let (Some(authority), Some(first_sub)) = (parts.next(), parts.next()) else {
        return false;
    };
    if !matches!((authority, first_sub), ("5", "21") | ("12", "1")) {
        return false;
    }
    let mut count = 0usize;
    for part in parts {
        if !is_u32_subauthority(part) {
            return false;
        }
        count += 1;
        if count > 4 {
            return false;
        }
    }
    count == 4
}

pub fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn same_sid(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpConnection {
    pub local: SocketAddrV4,
    pub remote: SocketAddrV4,
    pub pid: u32,
}

/// Both ends of a loopback connection are in the table, each owned by its own
/// process; the client's end is the one whose local address is the peer address
/// the Helper accepted.
pub fn client_pid(connections: &[TcpConnection], client: SocketAddrV4, server: SocketAddrV4) -> Option<u32> {
    connections
        .iter()
        .find(|connection| connection.local == client && connection.remote == server)
        .map(|connection| connection.pid)
        .filter(|pid| *pid != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    const SID: &str = "S-1-5-21-1004336348-1177238915-682003330-1001";
    const DIGEST: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn os(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    fn address(port: u16) -> SocketAddrV4 {
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)
    }

    #[test]
    fn parses_the_service_commands() {
        assert_eq!(
            service_command(os(&["--owner-sid", SID, "--core-sha256", DIGEST])).unwrap(),
            ServiceCommand::Run { owner_sid: SID.into(), core_sha256: DIGEST.into() }
        );
        assert_eq!(
            service_command(os(&["install", "--owner-pid", "4242", "--core", r"C:\app\core\FlClashCore.exe"])).unwrap(),
            ServiceCommand::Install { owner_pid: 4242, core: PathBuf::from(r"C:\app\core\FlClashCore.exe") }
        );
        assert_eq!(service_command(os(&["uninstall"])).unwrap(), ServiceCommand::Uninstall);
        assert_eq!(
            service_command(os(&["serve", "--owner-sid", SID, "--core-sha256", DIGEST])).unwrap(),
            ServiceCommand::Serve { owner_sid: SID.into(), core_sha256: DIGEST.into() }
        );
        assert!(service_command(os(&["serve", "--owner-sid", SID])).is_err());
    }

    #[test]
    fn refuses_to_run_without_an_owner_or_a_digest() {
        assert!(service_command(os(&[])).is_err());
        assert!(service_command(os(&["--owner-sid"])).is_err());
        assert!(service_command(os(&["--owner-sid", SID])).is_err());
        assert!(service_command(os(&["--owner-sid", SID, "--core-sha256", "ABC"])).is_err());
        assert!(service_command(os(&["--owner-sid", SID, "--core-sha256", &DIGEST.to_uppercase()])).is_err());
        assert!(service_command(os(&["--owner-sid", SID, "--core-sha256", DIGEST, "extra"])).is_err());
    }

    #[test]
    fn rejects_an_owner_that_is_not_a_sid() {
        for value in ["", "alice", "S-1-", "S-1-5-", "S-1-5-x", "S-2-5-18", "S-1-5-18 "] {
            assert!(service_command(os(&["--owner-sid", value, "--core-sha256", DIGEST])).is_err(), "{value:?}");
        }
        let long = format!("S-1-{}", vec!["5"; 17].join("-"));
        assert!(service_command(os(&["--owner-sid", &long, "--core-sha256", DIGEST])).is_err());
    }

    #[test]
    fn validates_owner_sids_and_rejects_service_accounts() {
        for valid in [
            SID,
            "S-1-5-21-1004336348-1177238915-682003330-500",
            "s-1-5-21-1004336348-1177238915-682003330-1001",
            "S-1-5-21-4294967295-0-0-1001",
            "S-1-12-1-1234567890-1234567890-1234567890-1234567890",
        ] {
            assert!(is_valid_owner_sid(valid), "{valid:?}");
            assert!(service_command(os(&["--owner-sid", valid, "--core-sha256", DIGEST])).is_ok(), "{valid:?}");
        }
        for invalid in [
            "",
            "alice",
            "S-1-5",
            "S-1-5-21-99999999999-1-2-1001",
            "S-1-5-21-4294967296-1-2-1001",
            "S-1-5-21-1-2-3",
            "S-1-5-21-1-2-3-1001-5",
            "S-1-5-21-+1-2-3-1001",
            "S-1-12-1-1-2-3",
            "S-1-12-1-1-2-3-4-5",
            "S-1-12-2-1-2-3-4",
            "S-1-5-18",
            "S-1-5-19",
            "S-1-5-20",
            "s-1-5-18",
            "S-1-5-6",
            "S-1-5-9",
            "S-1-5-11",
            "S-1-5-17",
            "S-1-1-0",
            "S-1-3-0",
            "S-1-5-32-544",
            "S-1-5-32-551",
            "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
            "S-1-5-82-1",
            "S-1-5-83-1-2",
            "S-1-5-90-0-1",
            "S-1-5-96-0-1",
        ] {
            assert!(!is_valid_owner_sid(invalid), "{invalid:?}");
            assert!(service_command(os(&["--owner-sid", invalid, "--core-sha256", DIGEST])).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn install_needs_a_real_owner_process_and_an_absolute_core() {
        let core = r"C:\app\core\FlClashCore.exe";
        assert!(service_command(os(&["install"])).is_err());
        assert!(service_command(os(&["install", "--owner-pid", "7"])).is_err());
        assert!(service_command(os(&["install", "--owner-pid", "0", "--core", core])).is_err());
        assert!(service_command(os(&["install", "--owner-pid", "-1", "--core", core])).is_err());
        assert!(service_command(os(&["install", "--owner-pid", "abc", "--core", core])).is_err());
        assert!(service_command(os(&["install", "--owner-pid", "7", "--core", "FlClashCore.exe"])).is_err());
        assert!(service_command(os(&["install", "--owner-pid", "7", "--core", core, "extra"])).is_err());
    }

    #[test]
    fn rejects_unknown_or_extra_commands() {
        assert!(service_command(os(&["unknown"])).is_err());
        assert!(service_command(os(&["uninstall", "extra"])).is_err());
    }

    #[test]
    fn registration_arguments_read_back_as_the_same_owner() {
        let arguments = run_arguments(SID, DIGEST).map(OsString::from);
        assert_eq!(
            service_command(arguments).unwrap(),
            ServiceCommand::Run { owner_sid: SID.into(), core_sha256: DIGEST.into() }
        );
    }

    #[test]
    fn compares_sids_regardless_of_case() {
        assert!(same_sid("S-1-5-21-1-2-3-1001", "s-1-5-21-1-2-3-1001"));
        assert!(!same_sid("S-1-5-21-1-2-3-1001", "S-1-5-21-1-2-3-1002"));
    }

    #[test]
    fn finds_the_process_on_the_client_end_of_the_connection() {
        let server = address(47890);
        let client = address(50123);
        let connections = [
            TcpConnection { local: server, remote: client, pid: 700 },
            TcpConnection { local: client, remote: server, pid: 4242 },
            TcpConnection { local: address(50124), remote: server, pid: 9999 },
        ];
        assert_eq!(client_pid(&connections, client, server), Some(4242));
        assert_eq!(client_pid(&connections[..1], client, server), None);
        let unowned = [TcpConnection { local: client, remote: server, pid: 0 }];
        assert_eq!(client_pid(&unowned, client, server), None);
    }
}
