//! FlClash-RS Helper: services/helper of upstream FlClash, a Windows service
//! that starts the bundled event core with system rights so it can create the
//! TUN adapter. Same routes and protocol (`/ping`, `/start`, `/stop`, `/logs`,
//! protocol 8); adaptations are listed in UPSTREAM_SYNC.md.
#[cfg(windows)]
mod hub;
#[cfg(any(windows, test))]
mod firewall;
mod install;
mod owner;
#[cfg(windows)]
mod service;

#[cfg(windows)]
fn main() {
    if let Err(error) = service::main() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("the helper service is Windows only");
    std::process::exit(1);
}
