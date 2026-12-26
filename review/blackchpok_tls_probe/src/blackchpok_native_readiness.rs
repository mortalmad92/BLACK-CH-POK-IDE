//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-READINESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: isolated level-triggered socket wait with native OS APIs.
//! INVARIANT: borrowed live TCP streams, bounded snapshot and finite wait;
//! no socket ownership transfer, no registration cache or user-supplied descriptors.
//! BOUNDARY: test-only sibling of the TLS module; only the ABI module may use unsafe.
//! No production listener, TLS authority, cross-thread wakeup or scaling claim.
//! HANDOFF: docs/blackchpok_handoff.md
#![deny(unsafe_code)]

use std::{io, net::TcpStream, time::{Duration, Instant}};

const BLACKCHPOK_MAX_INTERESTS: usize = 16;
const BLACKCHPOK_MAX_WAIT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
pub(super) struct BlackChpokSocketInterest<'a> {
    pub(super) stream: &'a TcpStream,
    pub(super) readable: bool,
    pub(super) writable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BlackChpokSocketReady {
    pub(super) index: usize,
    pub(super) readable: bool,
    pub(super) writable: bool,
    pub(super) terminal: bool,
}

// The caller owns the matching session snapshot throughout the wait. Index
// identities are valid only for that snapshot, never persisted or reused as
// network identities. A caller must rebuild interests after every dispatch.
pub(super) fn blackchpok_wait(
    interests: &[BlackChpokSocketInterest<'_>],
    deadline: Instant,
) -> io::Result<Vec<BlackChpokSocketReady>> {
    if interests.len() > BLACKCHPOK_MAX_INTERESTS
        || interests.iter().any(|interest| !(interest.readable || interest.writable))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let remaining = deadline.saturating_duration_since(Instant::now())
        .min(BLACKCHPOK_MAX_WAIT);
    // A zero-duration wait still queries current readiness. Never pass a
    // negative/infinite native timeout. Ceil avoids early sub-ms busy loops.
    if interests.is_empty() {
        if !remaining.is_zero() {
            std::thread::sleep(remaining);
        }
        return Ok(Vec::new());
    }
    let millis = i32::try_from(remaining.as_nanos().div_ceil(1_000_000))
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    blackchpok_native_abi::blackchpok_poll(interests, millis)
}

// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-NATIVE-READINESS; STATE=IMPLEMENTED_UNVERIFIED
// ABI references: Linux glibc sys/poll.h and bits/poll.h; Apple XNU
// bsd/sys/poll.h; Microsoft WinSock2.h and WSAPoll/WSAPOLLFD documentation.
// Only the six mandatory native 64-bit OS/architecture combinations are
// supported here. All raw values are extracted from borrowed live sockets.
#[cfg(all(any(target_os = "linux", target_os = "macos", target_os = "windows"),
    any(target_arch = "x86_64", target_arch = "aarch64")))]
#[allow(unsafe_code)]
mod blackchpok_native_abi {
    use super::{BlackChpokSocketInterest, BlackChpokSocketReady};
    use std::{ffi::{c_int, c_short}, io};

    #[cfg(target_os = "windows")]
    use std::os::windows::io::AsRawSocket;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    use std::os::fd::AsRawFd;

    #[cfg(target_os = "windows")]
    type BlackChpokRawSocket = usize;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    type BlackChpokRawSocket = c_int;
    #[cfg(target_os = "linux")]
    type BlackChpokPollCount = std::ffi::c_ulong;
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    type BlackChpokPollCount = u32;

    #[repr(C)]
    struct BlackChpokPollFd {
        fd: BlackChpokRawSocket,
        events: c_short,
        revents: c_short,
    }

    #[cfg(target_os = "windows")]
    const BLACKCHPOK_READ: c_short = 0x0100; // POLLRDNORM
    #[cfg(target_os = "windows")]
    const BLACKCHPOK_WRITE: c_short = 0x0010; // POLLWRNORM
    #[cfg(target_os = "windows")]
    const BLACKCHPOK_TERMINAL: c_short = 0x0001 | 0x0002 | 0x0004;

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const BLACKCHPOK_READ: c_short = 0x0001; // POLLIN
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const BLACKCHPOK_WRITE: c_short = 0x0004; // POLLOUT
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const BLACKCHPOK_TERMINAL: c_short = 0x0008 | 0x0010 | 0x0020;

    // Assert the C layouts on every supported build, not just the host.
    #[cfg(target_os = "windows")]
    const _: () = {
        assert!(std::mem::size_of::<BlackChpokPollFd>() == 16);
        assert!(std::mem::align_of::<BlackChpokPollFd>() == 8);
        assert!(std::mem::offset_of!(BlackChpokPollFd, events) == 8);
        assert!(std::mem::offset_of!(BlackChpokPollFd, revents) == 10);
    };
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const _: () = {
        assert!(std::mem::size_of::<BlackChpokPollFd>() == 8);
        assert!(std::mem::align_of::<BlackChpokPollFd>() == 4);
        assert!(std::mem::offset_of!(BlackChpokPollFd, events) == 4);
        assert!(std::mem::offset_of!(BlackChpokPollFd, revents) == 6);
    };

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    unsafe extern "C" {
        #[link_name = "poll"]
        fn blackchpok_os_poll(fds: *mut BlackChpokPollFd, count: BlackChpokPollCount,
            timeout: c_int) -> c_int;
    }
    #[cfg(target_os = "windows")]
    #[link(name = "Ws2_32")]
    unsafe extern "system" {
        #[link_name = "WSAPoll"]
        fn blackchpok_os_poll(fds: *mut BlackChpokPollFd, count: BlackChpokPollCount,
            timeout: c_int) -> c_int;
        #[link_name = "WSAGetLastError"]
        fn blackchpok_os_last_error() -> c_int;
    }

    pub(super) fn blackchpok_poll(
        interests: &[BlackChpokSocketInterest<'_>], millis: c_int,
    ) -> io::Result<Vec<BlackChpokSocketReady>> {
        let mut fds = Vec::<BlackChpokPollFd>::with_capacity(interests.len());
        for interest in interests {
            #[cfg(target_os = "windows")]
            let fd = interest.stream.as_raw_socket() as usize;
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let fd = interest.stream.as_raw_fd();
            if fds.iter().any(|entry| entry.fd == fd) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let events = (if interest.readable { BLACKCHPOK_READ } else { 0 })
                | (if interest.writable { BLACKCHPOK_WRITE } else { 0 });
            fds.push(BlackChpokPollFd { fd, events, revents: 0 });
        }
        let count = BlackChpokPollCount::try_from(fds.len())
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        // SAFETY: repr(C) layout and count ABI match the selected native
        // header. The nonempty, initialized Vec owns writable entries until
        // the synchronous call returns. All sockets remain borrowed and live;
        // no raw ownership or pointers escape. The timeout is finite.
        let result = unsafe { blackchpok_os_poll(fds.as_mut_ptr(), count, millis) };
        if result < 0 {
            #[cfg(target_os = "windows")]
            {
                // SAFETY: Winsock's thread-local error accessor has no args.
                return Err(io::Error::from_raw_os_error(unsafe { blackchpok_os_last_error() }));
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            return Err(io::Error::last_os_error());
        }
        // Interrupted waits are returned to the owner; no hidden retries.
        if usize::try_from(result).ok() != Some(fds.iter().filter(|entry| entry.revents != 0).count()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut ready = Vec::with_capacity(result as usize);
        for (index, entry) in fds.into_iter().enumerate() {
            if entry.revents == 0 { continue; }
            if entry.revents & !(BLACKCHPOK_READ | BLACKCHPOK_WRITE | BLACKCHPOK_TERMINAL) != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            ready.push(BlackChpokSocketReady {
                index,
                readable: entry.revents & entry.events & BLACKCHPOK_READ != 0,
                writable: entry.revents & entry.events & BLACKCHPOK_WRITE != 0,
                terminal: entry.revents & BLACKCHPOK_TERMINAL != 0,
            });
        }
        Ok(ready)
    }
}

#[cfg(not(all(any(target_os = "linux", target_os = "macos", target_os = "windows"),
    any(target_arch = "x86_64", target_arch = "aarch64"))))]
compile_error!("BlackChpok native readiness review requires a supported 64-bit platform");

fn blackchpok_pair() -> (TcpStream, TcpStream) {
    use std::net::{Ipv4Addr, TcpListener};
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let client = TcpStream::connect_timeout(&listener.local_addr().unwrap(), Duration::from_secs(3)).unwrap();
    let (server, addr) = listener.accept().unwrap();
    assert!(addr.ip().is_loopback());
    for stream in [&client, &server] {
        stream.set_nonblocking(true).unwrap();
        stream.set_nodelay(true).unwrap();
    }
    (client, server)
}

#[test]
fn blackchpok_native_readiness_waits_for_data_and_reports_only_matching_socket() {
    use std::io::{Read, Write};
    let (mut sender, mut receiver) = blackchpok_pair();
    let (_quiet_peer, quiet) = blackchpok_pair();
    let interests = [
        BlackChpokSocketInterest { stream: &quiet, readable: true, writable: false },
        BlackChpokSocketInterest { stream: &receiver, readable: true, writable: false },
    ];
    let start = Instant::now();
    let deadline = start + Duration::from_millis(30);
    assert!(blackchpok_wait(&interests, deadline).unwrap().is_empty());
    assert!(start.elapsed() >= Duration::from_millis(1));
    sender.write_all(b"B").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let ready = blackchpok_wait(&interests, deadline).unwrap();
    assert_eq!(ready, vec![BlackChpokSocketReady {
        index: 1, readable: true, writable: false, terminal: false,
    }]);
    let mut byte = [0u8; 1];
    receiver.read_exact(&mut byte).unwrap();
    assert_eq!(byte, *b"B");
}

#[test]
fn blackchpok_native_readiness_handles_writes_peer_close_and_empty_timer() {
    use std::io::Read;
    let (peer, mut socket) = blackchpok_pair();
    let write = BlackChpokSocketInterest { stream: &socket, readable: false, writable: true };
    assert_eq!(blackchpok_wait(&[write], Instant::now() + Duration::from_secs(3)).unwrap(),
        vec![BlackChpokSocketReady { index: 0, readable: false, writable: true, terminal: false }]);
    drop(peer);
    let read = BlackChpokSocketInterest { stream: &socket, readable: true, writable: false };
    let ready = blackchpok_wait(&[read], Instant::now() + Duration::from_secs(3)).unwrap();
    assert_eq!(ready.len(), 1);
    assert!(ready[0].readable || ready[0].terminal);
    match socket.read(&mut [0u8; 1]) {
        Ok(0) => {}
        Err(error) if matches!(error.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted) => {}
        result => panic!("Unexpected peer closure result: {result:?}"),
    }
    let deadline = Instant::now() + Duration::from_millis(20);
    assert!(blackchpok_wait(&[], deadline).unwrap().is_empty());
    assert!(Instant::now() >= deadline);
}

#[test]
fn blackchpok_native_readiness_rejects_invalid_snapshots() {
    let (_peer, socket) = blackchpok_pair();
    let valid = BlackChpokSocketInterest { stream: &socket, readable: true, writable: false };
    let now = Instant::now();
    assert_eq!(blackchpok_wait(&[valid; BLACKCHPOK_MAX_INTERESTS + 1], now)
        .unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(blackchpok_wait(&[valid, valid], now)
        .unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(blackchpok_wait(&[BlackChpokSocketInterest { readable: false, ..valid }], now)
        .unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert!(blackchpok_wait(&[valid], now).unwrap().is_empty());
}
