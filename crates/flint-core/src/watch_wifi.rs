//! What the background sync asks a player over Wi-Fi, and what counts as Wi-Fi. A child of
//! `watch.rs`, whose `locate` is the one place that lets anything be copied over it.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

/// How long to leave a player that will not be copied to on battery. Longer than the ten minutes
/// of Cinder's Wi-Fi idle-off: today's Cinder counts every request as use, so asking more often
/// would keep its Wi-Fi on for good.
pub(super) const ASK_AGAIN: u64 = 15 * 60;

/// `http://host:port/code(-sd)` as (`host:port`, code).
pub fn split_address(address: &str) -> Option<(String, String)> {
    let rest = address.trim().strip_prefix("http://")?;
    let rest = rest.strip_suffix("(-sd)").unwrap_or(rest).trim_end_matches('/');
    let (host, code) = rest.split_once('/')?;
    let host = if host.contains(':') { host.to_string() } else { format!("{host}:80") };
    (!host.starts_with(':') && !code.is_empty()).then(|| (host, code.to_string()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Here,
    /// USB storage has the drive.
    Busy,
    /// Too many wrong codes, for a minute.
    Locked,
    BadCode,
    Gone,
    /// Something answers that is not a player's share. It is not sent the code.
    Stranger,
}

/// One request: the answer's status, and its bytes. `whole` reads past the head to the end.
fn ask(host: &str, request: &str, whole: bool) -> Option<(u16, String)> {
    let to = host.to_socket_addrs().ok()?.next()?;
    let mut c = TcpStream::connect_timeout(&to, Duration::from_secs(3)).ok()?;
    c.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    c.set_write_timeout(Some(Duration::from_secs(10))).ok()?;
    c.write_all(request.as_bytes()).ok()?;
    let mut answer = Vec::new();
    let mut buf = [0; 512];
    while answer.len() < 8192 && (whole || !answer.windows(4).any(|w| w == b"\r\n\r\n")) {
        match c.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => answer.extend_from_slice(&buf[..n]),
        }
    }
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let status = answer.split_whitespace().nth(1)?.parse().ok()?;
    Some((status, answer))
}

fn headers(host: &str) -> String {
    format!("Host: {host}\r\nContent-Length: 0\r\nConnection: close\r\n")
}

/// Is the player's share answering at `address`, and does it take the code?
pub fn probe(address: &str) -> Reach {
    let Some((host, code)) = split_address(address) else { return Reach::BadCode };
    let head = headers(&host);
    match ask(&host, &format!("OPTIONS / HTTP/1.1\r\n{head}\r\n"), false) {
        None => return Reach::Gone,
        Some((200, h)) if h.to_ascii_lowercase().contains("\r\ndav:") => {}
        Some(_) => return Reach::Stranger,
    }
    match ask(&host, &format!("PROPFIND /{code}/ HTTP/1.1\r\nDepth: 0\r\n{head}\r\n"), false) {
        None => Reach::Gone,
        Some((207, _)) => Reach::Here,
        Some((503, _)) => Reach::Busy,
        Some((429, _)) => Reach::Locked,
        Some((404, _)) => Reach::BadCode,
        Some(_) => Reach::Stranger,
    }
}

/// Does the player say it is charging? Only ask one that [`probe`] found. `None`: no answer.
/// `Some(None)`: it does not say, as no Cinder up to v0.5 does.
pub(super) fn charging(address: &str) -> Option<Option<bool>> {
    let (host, code) = split_address(address)?;
    let request = format!("GET /{code}/.cinder-status HTTP/1.1\r\n{}\r\n", headers(&host));
    let (status, answer) = ask(&host, &request, true)?;
    let body = answer.split_once("\r\n\r\n").filter(|_| status == 200).map(|(_, body)| body);
    Some(body.and_then(charging_in))
}

/// `"charging":true` or `false` in a whole JSON object; anything else says nothing.
fn charging_in(body: &str) -> Option<bool> {
    let t: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    let inside = t.strip_prefix('{')?.strip_suffix('}')?;
    inside.split(',').find_map(|field| field.strip_prefix("\"charging\":")?.parse().ok())
}

/// Is `path` reached over the network (a share, a mapped or mounted drive) rather than a cable?
#[cfg(windows)]
pub fn over_network(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    // Not there (which a dropped network letter can be) or a network drive.
    const NOT_A_CABLE: [u32; 3] = [0, 1, 4];
    let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
            // Safety: a NUL-terminated string that lives through the call.
            NOT_A_CABLE.contains(&unsafe { GetDriveTypeW(root.as_ptr()) })
        }
        _ => true,
    }
}

#[cfg(target_os = "linux")]
pub fn over_network(path: &Path) -> bool {
    network_mount(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default(), path)
}

/// `/proc/self/mounts`: is the deepest mount that holds `path` a network or FUSE one? (A USB
/// drive on FUSE, exFAT say, is `fuseblk`.)
#[cfg(any(target_os = "linux", test))]
fn network_mount(mounts: &str, path: &Path) -> bool {
    mounts
        .lines()
        .filter_map(|l| {
            let mut fields = l.split(' ').skip(1);
            Some((fields.next()?.replace("\\040", " "), fields.next()?))
        })
        .filter(|(at, _)| path.starts_with(at))
        // Of two mounts at one place, the later one is on top.
        .max_by_key(|(at, _)| at.len())
        .is_some_and(|(_, kind)| {
            matches!(kind, "davfs" | "cifs" | "smb3" | "nfs" | "nfs4" | "fuse") || kind.starts_with("fuse.")
        })
}

/// macOS's `mount`: `<what> on <where> (<type>, …)`.
// ponytail: runs `mount` at each look while something is pending, and like the Linux one does not
// follow a symlink into a mount. `statfs` would do both.
#[cfg(not(any(windows, target_os = "linux")))]
pub fn over_network(path: &Path) -> bool {
    let out = std::process::Command::new("/sbin/mount").output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines()
        .filter_map(|l| l.split_once(" on ")?.1.rsplit_once(" ("))
        .filter(|(at, _)| path.starts_with(at))
        .max_by_key(|(at, _)| at.len())
        .is_some_and(|(_, how)| {
            ["webdav", "smbfs", "nfs", "afpfs", "macfuse", "osxfuse"].iter().any(|k| how.starts_with(k))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_yes_or_no_counts_as_said() {
        assert_eq!(charging_in("{ \"usb\": false, \"charging\": true }\n"), Some(true));
        assert_eq!(charging_in("{\"charging\":false,\"free\":1}"), Some(false));
        for unreadable in ["", "{}", "{\"charging\":1}", "{\"charging\":\"true\"}", "{\"charging\":true", "true"] {
            assert_eq!(charging_in(unreadable), None, "{unreadable}");
        }
    }

    #[test]
    fn a_mounted_share_is_not_a_cable() {
        let mounts = "/dev/sdc / ext4 rw 0 0\n\
                      /dev/sda1 /media/me/WALKMAN vfat rw 0 0\n\
                      /dev/sdb1 /media/me/CARD fuseblk rw 0 0\n\
                      http://192.0.2.1:8081/x /mnt/my\\040walkman davfs rw 0 0\n\
                      me@nas:/music /mnt/nas fuse.sshfs rw 0 0\n";
        let is = |p: &str| network_mount(mounts, Path::new(p));
        assert!(!is("/media/me/WALKMAN/MUSIC") && !is("/media/me/CARD") && !is("/home/me"));
        assert!(is("/mnt/my walkman/MUSIC") && is("/mnt/nas"));
    }
}
