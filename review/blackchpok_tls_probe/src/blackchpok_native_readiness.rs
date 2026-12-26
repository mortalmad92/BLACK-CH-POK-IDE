//! First-party material under BCCL-1.0; see LICENSE. Third-party rights are preserved.
//! BLACKCHPOK_AI: MODULE=BLACKCHPOK-NATIVE-READINESS; STATE=IMPLEMENTED_UNVERIFIED
//! PURPOSE: isolated level-triggered socket wait with native OS APIs.
//! INVARIANT: borrowed live TCP streams, bounded snapshot and finite wait;
//! no socket ownership transfer, no registration cache or user-supplied descriptors.
//! BOUNDARY: test-only sibling of the TLS module; only the ABI module may use unsafe.
//! No production listener, TLS authority, command queue or scaling claim.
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
    const BLACKCHPOK_TERMINAL: c_short = 0x0001 | 0x0002; // POLLERR | POLLHUP
    #[cfg(target_os = "windows")]
    const BLACKCHPOK_INVALID: c_short = 0x0004; // POLLNVAL

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const BLACKCHPOK_READ: c_short = 0x0001; // POLLIN
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const BLACKCHPOK_WRITE: c_short = 0x0004; // POLLOUT
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const BLACKCHPOK_TERMINAL: c_short = 0x0008 | 0x0010; // POLLERR | POLLHUP
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    const BLACKCHPOK_INVALID: c_short = 0x0020; // POLLNVAL

    // The CI-only blackchpok_native_abi C witness independently checks these
    // assumptions against the installed native SDK headers and linked APIs.
    // Assert the C layouts on every supported build, not just the host.
    const _: () = {
        assert!(std::mem::size_of::<c_int>() == 4);
        assert!(std::mem::size_of::<c_short>() == 2);
        assert!(std::mem::offset_of!(BlackChpokPollFd, fd) == 0);
    };
    #[cfg(target_os = "linux")]
    const _: () = assert!(std::mem::size_of::<BlackChpokPollCount>() == 8);
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    const _: () = assert!(std::mem::size_of::<BlackChpokPollCount>() == 4);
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
        blackchpok_decode_poll(fds, result)
    }

    // Decode only a complete successful native snapshot. Ordinary peer
    // disconnects are session-local; POLLNVAL contradicts our live borrowed
    // socket invariant and is a fatal backend error, not a peer event.
    // Do not mask unrequested bits, even alongside a valid readiness flag.
    fn blackchpok_decode_poll(fds: Vec<BlackChpokPollFd>, result: c_int)
        -> io::Result<Vec<BlackChpokSocketReady>> {
        let count = usize::try_from(result).map_err(|_| io::ErrorKind::InvalidData)?;
        if count != fds.iter().filter(|entry| entry.revents != 0).count() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut ready = Vec::with_capacity(count);
        for (index, entry) in fds.into_iter().enumerate() {
            if entry.revents == 0 { continue; }
            let requested = entry.events & (BLACKCHPOK_READ | BLACKCHPOK_WRITE);
            if entry.revents & BLACKCHPOK_INVALID != 0
                || entry.revents & !(requested | BLACKCHPOK_TERMINAL) != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            ready.push(BlackChpokSocketReady {
                index,
                readable: entry.revents & BLACKCHPOK_READ != 0,
                writable: entry.revents & BLACKCHPOK_WRITE != 0,
                terminal: entry.revents & BLACKCHPOK_TERMINAL != 0,
            });
        }
        Ok(ready)
    }

    #[test]
    fn blackchpok_native_decode_preserves_requested_and_terminal_flags() {
        // Synthetic descriptor values are used only in this pure decoder.
        // No OS call, ownership conversion or invalid raw socket is created.
        let ready = blackchpok_decode_poll(vec![
            BlackChpokPollFd { fd: 0, events: BLACKCHPOK_READ, revents: 0 },
            BlackChpokPollFd { fd: 1, events: BLACKCHPOK_WRITE, revents: BLACKCHPOK_WRITE },
            BlackChpokPollFd { fd: 2, events: BLACKCHPOK_READ, revents: BLACKCHPOK_TERMINAL },
            BlackChpokPollFd { fd: 3, events: BLACKCHPOK_READ | BLACKCHPOK_WRITE,
                revents: BLACKCHPOK_READ | BLACKCHPOK_WRITE | BLACKCHPOK_TERMINAL },
        ], 3).unwrap();
        assert_eq!(ready, vec![
            BlackChpokSocketReady { index: 1, readable: false, writable: true, terminal: false },
            BlackChpokSocketReady { index: 2, readable: false, writable: false, terminal: true },
            BlackChpokSocketReady { index: 3, readable: true, writable: true, terminal: true },
        ]);
        assert!(blackchpok_decode_poll(vec![], 0).unwrap().is_empty());
    }

    #[test]
    fn blackchpok_native_decode_rejects_entire_invalid_snapshot() {
        for invalid in [
            BLACKCHPOK_INVALID,
            BLACKCHPOK_READ | BLACKCHPOK_INVALID,
            BLACKCHPOK_TERMINAL | BLACKCHPOK_INVALID,
            BLACKCHPOK_WRITE,
            BLACKCHPOK_READ | BLACKCHPOK_WRITE,
            BLACKCHPOK_TERMINAL | BLACKCHPOK_WRITE,
            0x4000,
            BLACKCHPOK_READ | 0x4000,
        ] {
            let result = blackchpok_decode_poll(vec![
                BlackChpokPollFd { fd: 0, events: BLACKCHPOK_READ, revents: BLACKCHPOK_READ },
                BlackChpokPollFd { fd: 1, events: BLACKCHPOK_READ, revents: invalid },
            ], 2);
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
        for count in [-1, 0, 2, i32::MAX] {
            let result = blackchpok_decode_poll(vec![
                BlackChpokPollFd { fd: 0, events: BLACKCHPOK_READ, revents: BLACKCHPOK_READ },
            ], count);
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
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


// BLACKCHPOK_AI: BOUNDARY=BLACKCHPOK-NATIVE-READINESS; STATE=IMPLEMENTED_UNVERIFIED
// One private, coalescing notification bit. No network identity or command
// is accepted here. Only trusted in-process producers get the sender.
// The shared lock covers both setting and consuming the bit, preventing
// a notification from being lost between reading and clearing it.
struct BlackChpokWakeState {
    // The sole receiver owns the lifetime of the notification channel.
    // Sender clones cannot keep its writer open after the receiver drops.
    writer: Option<TcpStream>,
    pending: bool,
    stop_requested: bool,
}

#[derive(Clone)]
pub(super) struct BlackChpokWakeSender(
    std::sync::Arc<std::sync::Mutex<BlackChpokWakeState>>,
);

pub(super) struct BlackChpokWakeReceiver {
    reader: TcpStream,
    state: std::sync::Arc<std::sync::Mutex<BlackChpokWakeState>>,
}

impl BlackChpokWakeSender {
    pub(super) fn blackchpok_notify(&self) -> io::Result<bool> {
        let mut state = self.0.lock().map_err(|_| io::ErrorKind::Other)?;
        if state.stop_requested { return Err(io::ErrorKind::BrokenPipe.into()); }
        Self::blackchpok_signal(&mut state)
    }

    // A stop request is sticky, even if writing its notification fails.
    // Shutdown the writer on failure to interrupt the native wait through
    // terminal readiness. The owner checks the latch before dispatch.
    pub(super) fn blackchpok_request_stop(&self) -> io::Result<bool> {
        let mut state = self.0.lock().map_err(|_| io::ErrorKind::Other)?;
        if state.writer.is_none() { return Err(io::ErrorKind::BrokenPipe.into()); }
        if state.stop_requested { return Ok(false); }
        state.stop_requested = true;
        match Self::blackchpok_signal(&mut state) {
            Ok(_) => Ok(true),
            Err(error) => {
                if let Some(writer) = state.writer.as_ref() {
                    let _ = writer.shutdown(std::net::Shutdown::Both);
                }
                Err(error)
            }
        }
    }

    fn blackchpok_signal(state: &mut BlackChpokWakeState) -> io::Result<bool> {
        use std::io::Write;
        let writer = state.writer.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        if state.pending { return Ok(false); }
        // Exactly one nonblocking byte; a failed write is not a wake.
        match writer.write(&[1])? {
            1 => { state.pending = true; Ok(true) }
            0 => Err(io::ErrorKind::WriteZero.into()),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

impl BlackChpokWakeReceiver {
    pub(super) fn blackchpok_stream(&self) -> &TcpStream { &self.reader }

    pub(super) fn blackchpok_stop_requested(&self) -> io::Result<bool> {
        Ok(self.state.lock().map_err(|_| io::ErrorKind::Other)?.stop_requested)
    }

    pub(super) fn blackchpok_consume(&mut self) -> io::Result<bool> {
        use std::io::Read;
        let mut state = self.state.lock().map_err(|_| io::ErrorKind::Other)?;
        let mut token = [0];
        // At most one byte. A stale readiness notification may produce
        // WouldBlock, in which case the pending bit is not cleared.
        match self.reader.read(&mut token) {
            Ok(1) if state.pending && token[0] == 1 => {
                state.pending = false;
                Ok(true)
            }
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(error) => Err(error),
        }
    }
}

impl Drop for BlackChpokWakeReceiver {
    fn drop(&mut self) {
        // No further notification can succeed after the receiver closes,
        // even with an unconsumed token or surviving sender clones.
        // Recover a poisoned guard only to release resources.
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.writer.take();
        state.pending = false;
    }
}

pub(super) fn blackchpok_wake_pair() -> io::Result<(BlackChpokWakeSender, BlackChpokWakeReceiver)> {
    use std::net::{Ipv4Addr, TcpListener};
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let writer = TcpStream::connect_timeout(&listener.local_addr()?, Duration::from_secs(3))?;
    let (reader, peer) = listener.accept()?;
    // Reject a raced local connection rather than treating it as an
    // in-process notification source. The listener is never retained.
    if peer != writer.local_addr()? || reader.local_addr()? != writer.peer_addr()? {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    drop(listener);
    for stream in [&reader, &writer] {
        stream.set_nonblocking(true)?;
        stream.set_nodelay(true)?;
    }
    let state = std::sync::Arc::new(std::sync::Mutex::new(BlackChpokWakeState {
        writer: Some(writer), pending: false, stop_requested: false,
    }));
    Ok((BlackChpokWakeSender(state.clone()), BlackChpokWakeReceiver { reader, state }))
}

#[test]
fn blackchpok_native_wake_coalesces_and_rearms() {
    let (sender, mut receiver) = blackchpok_wake_pair().unwrap();
    let producers: Vec<_> = (0..4).map(|_| {
        let sender = sender.clone();
        std::thread::spawn(move || {
            (0..1000).filter(|_| sender.blackchpok_notify().unwrap()).count()
        })
    }).collect();
    assert_eq!(producers.into_iter().map(|worker| worker.join().unwrap()).sum::<usize>(), 1);
    for turn in 0..2 {
        let interest = BlackChpokSocketInterest { stream: receiver.blackchpok_stream(),
            readable: true, writable: false };
        let observed = blackchpok_wait(&[interest], Instant::now() + Duration::from_secs(3)).unwrap();
        assert_eq!(observed, vec![BlackChpokSocketReady {
            index: 0, readable: true, writable: false, terminal: false,
        }]);
        assert!(receiver.blackchpok_consume().unwrap());
        assert!(!receiver.blackchpok_consume().unwrap());
        if turn == 0 { assert!(sender.blackchpok_notify().unwrap()); }
    }
}

#[test]
fn blackchpok_native_stop_is_sticky_and_reuses_pending_notification() {
    let (sender, mut receiver) = blackchpok_wake_pair().unwrap();
    assert!(sender.blackchpok_notify().unwrap());
    assert!(sender.blackchpok_request_stop().unwrap());
    assert!(!sender.blackchpok_request_stop().unwrap());
    assert!(receiver.blackchpok_stop_requested().unwrap());
    // TCP write completion does not imply immediate peer readability.
    // Wait for actual native readiness with one absolute deadline.
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        assert!(Instant::now() < deadline, "Stop notification deadline");
        let interest = BlackChpokSocketInterest { stream: receiver.blackchpok_stream(),
            readable: true, writable: false };
        match blackchpok_wait(&[interest], deadline) {
            Ok(ready) => {
                assert!(!ready.iter().any(|event| event.terminal));
                if ready.iter().any(|event| event.readable) && receiver.blackchpok_consume().unwrap() {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => panic!("Unexpected stop notification wait error: {error:?}"),
        }
    }
    assert!(!receiver.blackchpok_consume().unwrap());
    assert!(receiver.blackchpok_stop_requested().unwrap());
    assert_eq!(sender.blackchpok_notify().unwrap_err().kind(), io::ErrorKind::BrokenPipe);
}

#[test]
fn blackchpok_native_wake_receiver_drop_revokes_all_senders() {
    for with_pending in [false, true] {
        let (sender, receiver) = blackchpok_wake_pair().unwrap();
        let clone = sender.clone();
        if with_pending { assert!(sender.blackchpok_notify().unwrap()); }
        drop(receiver);
        assert_eq!(sender.blackchpok_notify().unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(clone.blackchpok_request_stop().unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        let state = clone.0.lock().unwrap();
        assert!(state.writer.is_none());
        assert!(!state.pending);
    }
}
