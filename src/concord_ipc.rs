//! The handshake a Concord core makes on the pipe before any RPC
//! (concord crates/ipc/src/auth.rs, upstream v0.9.6 lib/core/desktop/ipc_auth.dart).
//!
//! The core dials and initiates; this program listened, so it responds. Both
//! prove they hold the 32-hex-digit session token the core was given on stdin:
//! HMAC-SHA256 keyed with the token over `concord-ipc/1`, a role byte and both
//! nonces. Frames are the same `u32` little-endian length and body the RPC uses.

use std::io::{self, Read, Write};

use anyhow::{bail, Context, Result};

pub const TOKEN_LEN: usize = 32;
/// auth.rs HANDSHAKE_TIMEOUT.
pub const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const NONCE_LEN: usize = 16;
const PROOF_LEN: usize = 32;
const LABEL: &[u8] = b"concord-ipc/1";
const INITIATOR: u8 = 1;
const RESPONDER: u8 = 2;

/// auth.rs Token::parse: exactly 32 lowercase hex digits.
pub fn valid_token(token: &str) -> bool {
    token.len() == TOKEN_LEN && token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The listening side, auth.rs `respond`: read the core's nonce, answer with
/// ours and our proof, then check the core's proof, the last thing read.
pub fn respond(io: &mut (impl Read + Write), token: &str) -> Result<()> {
    if !valid_token(token) {
        bail!("会话令牌不是 32 位十六进制数字");
    }
    let theirs = receive(io, NONCE_LEN)?;
    let ours = nonce()?;
    let mut reply = ours.to_vec();
    reply.extend_from_slice(&proof(token, RESPONDER, &theirs, &ours)?);
    send(io, &reply)?;
    let claimed = receive(io, PROOF_LEN)?;
    if !same(&claimed, &proof(token, INITIATOR, &theirs, &ours)?) {
        bail!("内核不知道本次会话令牌");
    }
    Ok(())
}

/// The dialling side, auth.rs `initiate`. Only tests play the core.
#[cfg(test)]
pub fn initiate(io: &mut (impl Read + Write), token: &str) -> Result<()> {
    let ours = nonce()?;
    send(io, &ours)?;
    let reply = receive(io, NONCE_LEN + PROOF_LEN)?;
    let (theirs, claimed) = reply.split_at(NONCE_LEN);
    if !same(claimed, &proof(token, RESPONDER, &ours, theirs)?) {
        bail!("对端不知道本次会话令牌");
    }
    send(io, &proof(token, INITIATOR, &ours, theirs)?)
}

fn proof(token: &str, role: u8, initiator: &[u8], responder: &[u8]) -> Result<[u8; PROOF_LEN]> {
    let mut message = Vec::with_capacity(LABEL.len() + 1 + initiator.len() + responder.len());
    message.extend_from_slice(LABEL);
    message.push(role);
    message.extend_from_slice(initiator);
    message.extend_from_slice(responder);
    hmac_sha256(token.as_bytes(), &message)
}

/// Constant time, as `verify_slice` is.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn send(io: &mut impl Write, body: &[u8]) -> Result<()> {
    let mut frame = (body.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(body);
    io.write_all(&frame)?;
    io.flush()?;
    Ok(())
}

/// A handshake frame has a fixed length; anything else is not a handshake.
fn receive(io: &mut impl Read, len: usize) -> Result<Vec<u8>> {
    let mut header = [0u8; 4];
    io.read_exact(&mut header).context("内核握手中断")?;
    if u32::from_le_bytes(header) as usize != len {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a handshake")).context("内核发来的不是握手");
    }
    let mut body = vec![0u8; len];
    io.read_exact(&mut body).context("内核握手中断")?;
    Ok(body)
}

#[cfg(windows)]
fn nonce() -> Result<[u8; NONCE_LEN]> {
    use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut bytes = [0u8; NONCE_LEN];
    let status = unsafe {
        BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
    };
    if status < 0 {
        bail!("无法生成握手随机数");
    }
    Ok(bytes)
}

#[cfg(windows)]
fn hmac_sha256(key: &[u8], message: &[u8]) -> Result<[u8; 32]> {
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_HMAC_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    let status = unsafe {
        BCryptHash(
            BCRYPT_HMAC_SHA256_ALG_HANDLE,
            key.as_ptr(),
            key.len() as u32,
            message.as_ptr(),
            message.len() as u32,
            out.as_mut_ptr(),
            out.len() as u32,
        )
    };
    if status < 0 {
        bail!("无法计算握手校验值");
    }
    Ok(out)
}

#[cfg(not(windows))]
fn nonce() -> Result<[u8; NONCE_LEN]> {
    bail!("Concord 握手仅在 Windows 上实现")
}

#[cfg(not(windows))]
fn hmac_sha256(_: &[u8], _: &[u8]) -> Result<[u8; 32]> {
    bail!("Concord 握手仅在 Windows 上实现")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn hmac_matches_rfc_4231() {
        let hex: String = hmac_sha256(b"Jefe", b"what do ya want for nothing?")
            .unwrap()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    }

    #[test]
    fn tokens_are_32_lowercase_hex_digits() {
        assert!(valid_token(&"a".repeat(32)));
        assert!(!valid_token(&"A".repeat(32)));
        assert!(!valid_token(&"a".repeat(31)));
        assert!(!valid_token(&"g".repeat(32)));
    }

    fn pair(core_token: &'static str, our_token: &'static str) -> (Result<()>, Result<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let core = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            initiate(&mut stream, core_token)
        });
        let (mut stream, _) = listener.accept().unwrap();
        let ours = respond(&mut stream, our_token);
        drop(stream);
        (ours, core.join().unwrap())
    }

    #[test]
    fn both_sides_holding_the_token_agree() {
        let token = "0123456789abcdef0123456789abcdef";
        let (ours, core) = pair(token, token);
        ours.unwrap();
        core.unwrap();
    }

    #[test]
    fn a_core_with_another_token_is_refused_before_any_rpc() {
        let (ours, core) = pair("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
        assert!(core.is_err(), "the core checks our proof first");
        assert!(ours.is_err());
    }
}
