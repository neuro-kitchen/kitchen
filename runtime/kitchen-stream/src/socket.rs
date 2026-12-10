//! Low-latency options for a UDP socket (the one a QUIC endpoint is made on, with
//! `quinn::Endpoint::new`), and what the machine's network offers.
//!
//! - ECN `ECT(1)` in the IP header (`IP_TOS`): L4S routers (RFC 9331) keep their queues short for
//!   such packets; others ignore it.
//! - `SO_BUSY_POLL`: the kernel polls the network card for this long before sleeping, which cuts
//!   wake-up delay. It usually needs `CAP_NET_ADMIN`; refused otherwise, and [`tune`] says so.
//! - Larger send and receive buffers (bursts of video slices).
//!
//! Moved from dsp-kitchen `dspk-stream` (live/kernel_bypass.rs). Changed on the way: [`tune`]
//! reports each option the kernel refused (they were ignored), and the probe no longer claims
//! io_uring from the kernel's version alone, nor carries a loopback benchmark (two sockets on one
//! machine do not measure a network).

use std::net::UdpSocket;

/// What to set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tuning {
    /// Mark packets ECN `ECT(1)` (L4S).
    pub l4s: bool,
    /// `SO_BUSY_POLL` in µs (0: not set).
    pub busy_poll_us: u32,
    /// Send and receive buffer size in bytes (0: the system's).
    pub buffer_bytes: u32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self { l4s: true, busy_poll_us: 50, buffer_bytes: 4 * 1024 * 1024 }
    }
}

/// Each option the kernel refused, with why (empty: all set; always empty off Linux, where
/// nothing is set).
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
    if tuning.l4s {
        set("IP_TOS (ECN ECT(1))", libc::IPPROTO_IP, libc::IP_TOS, 0x01);
    }
    if tuning.busy_poll_us > 0 {
        set("SO_BUSY_POLL", libc::SOL_SOCKET, libc::SO_BUSY_POLL, tuning.busy_poll_us.min(i32::MAX as u32) as i32);
    }
    if tuning.buffer_bytes > 0 {
        let bytes = tuning.buffer_bytes.min(i32::MAX as u32) as i32;
        set("SO_SNDBUF", libc::SOL_SOCKET, libc::SO_SNDBUF, bytes);
        set("SO_RCVBUF", libc::SOL_SOCKET, libc::SO_RCVBUF, bytes);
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
    Network { kernel: read("/proc/sys/kernel/osrelease").unwrap_or_default(), rdma: names("/sys/class/infiniband"), interfaces }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuning_says_what_was_refused() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let refused = tune(&socket, Tuning { busy_poll_us: 0, ..Tuning::default() });
        // ECN and buffer sizes need no privilege
        assert!(refused.is_empty(), "{refused:?}");
        // Busy polling may be refused (no CAP_NET_ADMIN): either way it is reported, never hidden
        let busy = tune(&socket, Tuning { l4s: false, busy_poll_us: 50, buffer_bytes: 0 });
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
