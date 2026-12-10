//! Low-latency options for a UDP socket (the one a QUIC endpoint is made on, with
//! `quinn::Endpoint::new`), and what the machine's network offers.
//!
//! - `SO_BUSY_POLL`: the kernel polls the network card for this long before sleeping, which cuts
//!   wake-up delay. Some kernels refuse it without `CAP_NET_ADMIN` (Linux 7.3 allowed it unprivileged,
//!   2026-12-10); a refusal is reported by [`tune`].
//! - Larger send and receive buffers (bursts of video slices).
//!
//! Moved from dsp-kitchen `dspk-stream` (live/kernel_bypass.rs). Changed on the way: [`tune`]
//! reports each option the kernel refused (they were ignored), and the probe no longer claims
//! io_uring from the kernel's version alone, nor carries a loopback benchmark (two sockets on one
//! machine do not measure a network), and it no longer marks packets ECN `ECT(1)` (L4S): quinn sets
//! the ECN bits of every packet itself (`ECT(0)` or none, quinn-udp's `sendmsg`), so the socket's
//! `IP_TOS` never reached the network, and RFC 9331 allows `ECT(1)` only to senders with a
//! scalable congestion control (Prague, SCReAM), which quinn does not have.

use std::net::UdpSocket;

/// What to set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tuning {
    /// `SO_BUSY_POLL` in µs (0: not set).
    pub busy_poll_us: u32,
    /// Send and receive buffer size in bytes (0: the system's).
    pub buffer_bytes: u32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self { busy_poll_us: 50, buffer_bytes: 4 * 1024 * 1024 }
    }
}

/// Each option the kernel refused or granted less of, with why (empty: all set as asked; always
/// empty off Linux, where nothing is set).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refused(pub Vec<(&'static str, String)>);

impl Refused {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Sets `tuning` on `socket`; what the kernel refused.
#[cfg(target_os = "linux")]
pub fn tune(socket: &UdpSocket, tuning: Tuning) -> Refused {
    use std::os::fd::AsRawFd;
    let fd = socket.as_raw_fd();
    let mut refused = Vec::new();
    let mut set = |name: &'static str, level: libc::c_int, option: libc::c_int, value: libc::c_int| {
        let size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: `fd` is an open socket owned by `socket` for this call; `value` lives on the
        // stack for the call and `size` is its size.
        let r = unsafe { libc::setsockopt(fd, level, option, (&value as *const libc::c_int).cast(), size) };
        if r != 0 {
            refused.push((name, std::io::Error::last_os_error().to_string()));
        }
    };
    if tuning.busy_poll_us > 0 {
        set("SO_BUSY_POLL", libc::SOL_SOCKET, libc::SO_BUSY_POLL, tuning.busy_poll_us.min(i32::MAX as u32) as i32);
    }
    if tuning.buffer_bytes > 0 {
        let bytes = tuning.buffer_bytes.min(i32::MAX as u32 / 2) as i32;
        set("SO_SNDBUF", libc::SOL_SOCKET, libc::SO_SNDBUF, bytes);
        set("SO_RCVBUF", libc::SOL_SOCKET, libc::SO_RCVBUF, bytes);
        // The kernel caps them at net.core.wmem_max / rmem_max without an error: read them back.
        // Linux reports twice what it grants (half is its own bookkeeping, socket(7)).
        for (name, option, limit) in
            [("SO_SNDBUF", libc::SO_SNDBUF, "net.core.wmem_max"), ("SO_RCVBUF", libc::SO_RCVBUF, "net.core.rmem_max")]
        {
            let mut got: libc::c_int = 0;
            let mut size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
            // SAFETY: as above; `got` and `size` live for the call and `size` is `got`'s size.
            let r = unsafe {
                libc::getsockopt(fd, libc::SOL_SOCKET, option, (&mut got as *mut libc::c_int).cast(), &mut size)
            };
            if r == 0 && got / 2 < bytes && !refused.iter().any(|(n, _)| *n == name) {
                refused.push((name, format!("capped at {} bytes, not {bytes} (raise {limit})", got / 2)));
            }
        }
    }
    Refused(refused)
}

/// Off Linux: nothing is set.
#[cfg(not(target_os = "linux"))]
pub fn tune(_socket: &UdpSocket, _tuning: Tuning) -> Refused {
    Refused::default()
}

/// What the machine's network offers (Linux; empty elsewhere).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Network {
    /// The kernel's release (`/proc/sys/kernel/osrelease`).
    pub kernel: String,
    /// RDMA devices (`/sys/class/infiniband`).
    pub rdma: Vec<String>,
    /// Network interfaces and their link speed in Mb/s (`None`: not reported), fastest first;
    /// loopback left out.
    pub interfaces: Vec<(String, Option<u64>)>,
}

/// Reads [`Network`] from `/proc` and `/sys`.
pub fn network() -> Network {
    let read = |p: &str| std::fs::read_to_string(p).map(|s| s.trim().to_string()).ok();
    let names = |dir: &str| -> Vec<String> {
        std::fs::read_dir(dir)
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default()
    };
    let mut interfaces: Vec<(String, Option<u64>)> = names("/sys/class/net")
        .into_iter()
        .filter(|n| n != "lo")
        .map(|n| {
            let speed = read(&format!("/sys/class/net/{n}/speed")).and_then(|s| s.parse::<i64>().ok());
            (n, speed.filter(|s| *s > 0).map(|s| s as u64))
        })
        .collect();
    interfaces.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Network {
        kernel: read("/proc/sys/kernel/osrelease").unwrap_or_default(),
        rdma: names("/sys/class/infiniband"),
        interfaces,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuning_says_what_was_refused() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let refused = tune(&socket, Tuning { busy_poll_us: 0, ..Tuning::default() });
        // Buffer sizes need no privilege, but the kernel may cap them: then it is said
        assert!(refused.0.iter().all(|(_, why)| why.starts_with("capped at")), "{refused:?}");
        // Asking for more than any limit allows is always reported
        let huge = tune(&socket, Tuning { busy_poll_us: 0, buffer_bytes: 1 << 30 });
        assert_eq!(huge.0.iter().map(|(n, _)| *n).collect::<Vec<_>>(), ["SO_SNDBUF", "SO_RCVBUF"], "{huge:?}");
        // Busy polling may be refused (some kernels want CAP_NET_ADMIN): either way it is reported, never hidden
        let busy = tune(&socket, Tuning { busy_poll_us: 50, buffer_bytes: 0 });
        assert!(busy.0.iter().all(|(name, _)| *name == "SO_BUSY_POLL"), "{busy:?}");
    }

    #[test]
    fn the_network_is_read() {
        let n = network();
        assert!(n.interfaces.iter().all(|(name, _)| name != "lo"));
        if cfg!(target_os = "linux") {
            assert!(!n.kernel.is_empty());
        }
    }
}
