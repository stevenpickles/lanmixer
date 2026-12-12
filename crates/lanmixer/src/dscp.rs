//! DSCP EF marking of the control and audio sockets (SPEC §3.3, §4.D;
//! story 1655a2).
//!
//! With `network.dscp_ef = true`, [`mark`] sets `IP_TOS` to [`TOS_EF`]
//! through `socket2`. With `false` it does not touch the option. Marked:
//! the server's TCP listener, every accepted control stream (explicitly,
//! not by inheritance), the server's UDP socket, and the client's TCP
//! control and UDP audio sockets. The server's wake socket is local only
//! and is not marked.
//!
//! The mark is best effort: a failure is logged once per process at
//! `warn` (one latch for all sockets, naming the first one that failed)
//! and is never fatal. [`Dscp::On`] means the option call succeeded, not
//! that the wire carries the mark: Windows may ignore `IP_TOS` unless a
//! Policy-based QoS policy matches the program. [`mark`] logs, so it runs
//! on the host, control and session threads only.

use std::sync::atomic::{AtomicBool, Ordering};

use socket2::SockRef;
use tracing::warn;

/// The TOS byte for DSCP EF (46 << 2).
pub const TOS_EF: u32 = 0xB8;

/// What [`mark`] did to one socket, or to several combined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dscp {
    /// `dscp_ef = false`: the option was not touched.
    Off,
    /// The option call succeeded.
    On,
    /// The option call failed (logged once per process).
    Failed,
}

impl Dscp {
    /// The log form: `off`, `on` or `failed`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
            Self::Failed => "failed",
        }
    }

    /// The state of two sockets together: any failure wins, then any mark.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Failed, _) | (_, Self::Failed) => Self::Failed,
            (Self::On, _) | (_, Self::On) => Self::On,
            _ => Self::Off,
        }
    }
}

/// One latch for every socket of the process.
static WARNED: AtomicBool = AtomicBool::new(false);

/// True the first time it is called on `latch`, false after.
pub(crate) fn first_time(latch: &AtomicBool) -> bool {
    !latch.swap(true, Ordering::Relaxed)
}

/// Sets DSCP EF on `socket` when `enabled`. `which` names the socket in
/// the warning (for example `"server UDP"`).
pub fn mark<'s>(socket: impl Into<SockRef<'s>>, which: &'static str, enabled: bool) -> Dscp {
    if !enabled {
        return Dscp::Off;
    }
    match socket.into().set_tos_v4(TOS_EF) {
        Ok(()) => Dscp::On,
        Err(e) => {
            if first_time(&WARNED) {
                warn!(
                    socket = which,
                    error = %e,
                    "network.dscp_ef: cannot set IP_TOS; continuing without the mark \
                     (logged once)"
                );
            }
            Dscp::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::client::session::{Conn, open_udp};
    use crate::server::runtime::control::prepare_accepted;
    use crate::server::runtime::{bind_tcp, bind_udp};

    /// The five marked sockets of SPEC §4.D, opened by the runtime's own
    /// functions: (name, what [`mark`] reported, `IP_TOS` read back).
    fn five_sockets(dscp_ef: bool) -> Vec<(&'static str, Dscp, u32)> {
        let any = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
        let tos = |s: SockRef<'_>| s.tos_v4().expect("IP_TOS readable");
        let (listener, d_listener) = bind_tcp(any, dscp_ef).expect("listener");
        let (udp, d_udp) = bind_udp(any, dscp_ef).expect("server UDP");
        let Ok(SocketAddr::V4(addr)) = listener.local_addr() else {
            panic!("listener address");
        };
        let (conn, d_conn) = Conn::connect(Ipv4Addr::LOCALHOST, addr, dscp_ef).expect("connect");
        let t = Instant::now();
        let accepted = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(t.elapsed() < Duration::from_secs(2), "no accept");
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("accept: {e}"),
            }
        };
        let d_accepted = prepare_accepted(&accepted, dscp_ef).expect("prepare");
        let (client_udp, d_client_udp) =
            open_udp(Ipv4Addr::LOCALHOST, dscp_ef).expect("client UDP");
        vec![
            ("server TCP listener", d_listener, tos((&listener).into())),
            ("server TCP accepted", d_accepted, tos((&accepted).into())),
            ("server UDP", d_udp, tos((&udp).into())),
            ("client TCP", d_conn, tos((&conn.stream).into())),
            ("client UDP", d_client_udp, tos((&client_udp).into())),
        ]
    }

    // Run on every OS: Windows stores and reads back the byte too (it
    // may ignore it on the wire without a QoS policy, SPEC §4.D).
    #[test]
    fn dscp_ef_sets_tos() {
        for (name, state, tos) in five_sockets(true) {
            assert_eq!(state, Dscp::On, "{name}");
            assert_eq!(tos, TOS_EF, "{name}");
        }
    }

    #[test]
    fn dscp_ef_false_leaves_tos_alone() {
        for (name, state, tos) in five_sockets(false) {
            assert_eq!(state, Dscp::Off, "{name}");
            assert_eq!(tos, 0, "{name}");
        }
    }

    #[test]
    fn latch_fires_once() {
        let latch = AtomicBool::new(false);
        assert!(first_time(&latch));
        assert!(!first_time(&latch));
        assert!(!first_time(&latch));
    }

    #[test]
    fn combine_and_labels() {
        assert_eq!(Dscp::On.and(Dscp::Failed), Dscp::Failed);
        assert_eq!(Dscp::Off.and(Dscp::On), Dscp::On);
        assert_eq!(Dscp::Off.and(Dscp::Off), Dscp::Off);
        assert_eq!(Dscp::Failed.label(), "failed");
        assert_eq!(Dscp::On.label(), "on");
        assert_eq!(Dscp::Off.label(), "off");
    }
}
