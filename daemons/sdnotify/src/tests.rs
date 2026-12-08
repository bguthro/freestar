use super::ready;
use std::os::unix::net::UnixDatagram;
use std::time::Duration;

// NOTIFY_SOCKET is process-wide, so one test walks every case in turn.
#[test]
fn ready_sends_ready_1_to_the_notify_socket_and_is_a_no_op_without_one() {
    let dir = std::env::temp_dir().join(format!("fs-sdnotify-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    std::env::remove_var("NOTIFY_SOCKET");
    ready(); // nothing to tell: must not panic or block

    let path = dir.join("notify.sock");
    let rx = UnixDatagram::bind(&path).unwrap();
    rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    std::env::set_var("NOTIFY_SOCKET", &path);
    ready();
    let mut buf = [0u8; 64];
    let n = rx.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"READY=1");

    // a socket nobody listens on, and a name that is not a socket path: both are ignored
    std::env::set_var("NOTIFY_SOCKET", dir.join("nobody-home.sock"));
    ready();
    std::env::set_var("NOTIFY_SOCKET", "");
    ready();

    #[cfg(target_os = "linux")]
    {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::net::SocketAddr;
        let name = format!("fs-sdnotify-abstract-{}", std::process::id());
        let addr = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
        let rx = UnixDatagram::bind_addr(&addr).unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        std::env::set_var("NOTIFY_SOCKET", format!("@{name}"));
        ready();
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"READY=1", "an @name is an abstract socket");
    }
    std::env::remove_var("NOTIFY_SOCKET");
    let _ = std::fs::remove_dir_all(&dir);
}
