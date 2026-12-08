//! sd_notify `READY=1`, shared by every Freestar daemon whose unit is `Type=notify`.

use std::os::unix::net::UnixDatagram;

/// Tell systemd the daemon is ready (the unit is `Type=notify`, so `Before=freestar-stock-world` then means the
/// port is bound, not just that the process started). A no-op outside systemd, and when the socket cannot be
/// reached: a daemon must not fail because nobody is listening.
pub fn ready() {
    let Some(path) = std::env::var_os("NOTIFY_SOCKET") else { return };
    let path = path.to_string_lossy().into_owned();
    let Ok(sock) = UnixDatagram::unbound() else { return };
    #[cfg(target_os = "linux")]
    if let Some(name) = path.strip_prefix('@') {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::net::SocketAddr;
        if let Ok(a) = SocketAddr::from_abstract_name(name.as_bytes()) {
            let _ = sock.send_to_addr(b"READY=1", &a);
        }
        return;
    }
    let _ = sock.send_to(b"READY=1", &path);
}

#[cfg(test)]
mod tests;
