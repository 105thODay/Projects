//! Linux 64-bit benchmark I/O. No unsafe code crosses into ar_net.
use libc::{self as c, iovec, mmsghdr, timespec};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    io,
    mem::{size_of, zeroed},
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    os::fd::AsRawFd,
    ptr,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub const BATCH: usize = 16;
pub const SIZE: usize = 2048;
pub fn group(port: u16, cell: usize) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::new(239, 251, 49, 1 + cell as u8), port)
}
pub fn open(port: u16, cell: usize) -> UdpSocket {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).unwrap();
    s.set_reuse_address(true).unwrap();
    s.set_multicast_all_v4(false).unwrap();
    s.set_recv_buffer_size(1 << 20).unwrap();
    s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())
        .unwrap();
    for g in [0, cell] {
        s.join_multicast_v4(group(port, g).ip(), &Ipv4Addr::LOCALHOST)
            .unwrap();
    }
    s.set_multicast_if_v4(&Ipv4Addr::LOCALHOST).unwrap();
    s.set_multicast_loop_v4(true).unwrap();
    s.set_multicast_ttl_v4(0).unwrap();
    // SAFETY: valid descriptor and pointer to an int for the duration of setsockopt.
    let on: c::c_int = 1;
    assert_eq!(
        unsafe {
            c::setsockopt(
                s.as_raw_fd(),
                c::SOL_SOCKET,
                c::SO_TIMESTAMPNS,
                ptr::from_ref(&on).cast(),
                size_of::<i32>() as _,
            )
        },
        0
    );
    s.into()
}
pub fn readable(s: &UdpSocket, until: Instant) -> bool {
    let mut p = c::pollfd {
        fd: s.as_raw_fd(),
        events: c::POLLIN,
        revents: 0,
    };
    loop {
        let d = until.saturating_duration_since(Instant::now());
        if d.is_zero() {
            return false;
        }
        let ts = timespec {
            tv_sec: d.as_secs() as _,
            tv_nsec: d.subsec_nanos() as _,
        };
        // SAFETY: one live descriptor, valid relative timeout and no signal mask.
        let n = unsafe { c::ppoll(&mut p, 1, &ts, ptr::null()) };
        if n >= 0 {
            assert!(n == 0 || p.revents == c::POLLIN);
            return n > 0;
        }
        assert_eq!(
            io::Error::last_os_error().kind(),
            io::ErrorKind::Interrupted
        );
    }
}
pub struct Batch {
    data: [[u8; SIZE]; BATCH],
    control: [[u64; 8]; BATCH],
}
impl Batch {
    pub fn new() -> Self {
        Self {
            data: [[0; SIZE]; BATCH],
            control: [[0; 8]; BATCH],
        }
    }
    // Use the same timestamped receive API for both arms. R0 reads exactly one.
    pub fn read(
        &mut self,
        s: &UdpSocket,
        one: bool,
        start: Instant,
        mut consume: impl FnMut(&[u8], u64, u64),
    ) -> usize {
        let cap = if one { 1 } else { BATCH };
        // SAFETY: zeroed C structs contain only integers and nullable raw pointers.
        let mut headers: [mmsghdr; BATCH] = unsafe { zeroed() };
        let mut iov: [iovec; BATCH] = unsafe { zeroed() };
        for i in 0..cap {
            iov[i] = iovec {
                iov_base: self.data[i].as_mut_ptr().cast(),
                iov_len: SIZE,
            };
            let h = &mut headers[i].msg_hdr;
            h.msg_iov = &mut iov[i];
            h.msg_iovlen = 1;
            h.msg_control = self.control[i].as_mut_ptr().cast();
            h.msg_controllen = 64;
        }
        // SAFETY: each iovec and control region is disjoint, aligned, and alive through the call.
        let n = unsafe {
            c::recvmmsg(
                s.as_raw_fd(),
                headers.as_mut_ptr(),
                cap as _,
                c::MSG_DONTWAIT,
                ptr::null_mut(),
            )
        };
        if n < 0 {
            let e = io::Error::last_os_error();
            assert!(
                matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ),
                "{e}"
            );
            return 0;
        }
        let at = start.elapsed().as_nanos() as u64;
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64;
        for (i, m) in headers.iter().enumerate().take(n as usize) {
            let h = &m.msg_hdr;
            assert_eq!(h.msg_flags & (c::MSG_TRUNC | c::MSG_CTRUNC), 0);
            // SAFETY: only SO_TIMESTAMPNS enabled. Check type and bounds before copying.
            let stamp = unsafe {
                let p = c::CMSG_FIRSTHDR(h);
                assert!(
                    !p.is_null()
                        && (*p).cmsg_level == c::SOL_SOCKET
                        && (*p).cmsg_type == c::SCM_TIMESTAMPNS
                );
                assert!(
                    (*p).cmsg_len >= c::CMSG_LEN(size_of::<timespec>() as _) as usize
                        && (*p).cmsg_len <= h.msg_controllen
                );
                ptr::read_unaligned(c::CMSG_DATA(p).cast::<timespec>())
            };
            let kernel = stamp.tv_sec as u64 * 1_000_000_000 + stamp.tv_nsec as u64;
            let age = wall
                .checked_sub(kernel)
                .expect("realtime clock moved backwards");
            consume(&self.data[i][..m.msg_len as usize], at, age);
        }
        n as usize
    }
}
pub type Packet = (Arc<Vec<u8>>, bool);
pub fn send(s: &UdpSocket, targets: &[SocketAddrV4; 2], frames: &[Packet], one: bool) -> usize {
    if one {
        for (data, cell) in frames {
            assert_eq!(
                s.send_to(data, targets[*cell as usize]).unwrap(),
                data.len()
            )
        }
        return frames.len();
    }
    let addrs = targets.map(socket2::SockAddr::from);
    let mut calls = 0;
    for chunk in frames.chunks(BATCH) {
        // SAFETY: plain C representations, all fields initialized before use.
        let mut headers: [mmsghdr; BATCH] = unsafe { zeroed() };
        let mut iov: [iovec; BATCH] = unsafe { zeroed() };
        for (i, (data, cell)) in chunk.iter().enumerate() {
            let dest = &addrs[*cell as usize];
            let h = &mut headers[i].msg_hdr;
            h.msg_name = dest.as_ptr().cast_mut().cast();
            h.msg_namelen = dest.len();
            iov[i] = iovec {
                iov_base: data.as_ptr().cast_mut().cast(),
                iov_len: data.len(),
            };
            h.msg_iov = &mut iov[i];
            h.msg_iovlen = 1;
        }
        let mut offset = 0;
        while offset < chunk.len() {
            // SAFETY: the kernel reads live payloads and addresses and writes only to headers.
            let n = unsafe {
                c::sendmmsg(
                    s.as_raw_fd(),
                    headers[offset..].as_mut_ptr(),
                    (chunk.len() - offset) as _,
                    c::MSG_DONTWAIT,
                )
            };
            calls += 1;
            assert!(n > 0, "sendmmsg: {}", io::Error::last_os_error());
            offset += n as usize;
        }
    }
    calls
}
pub fn usage() -> [i64; 3] {
    // SAFETY: getrusage fills this C structure before use.
    unsafe {
        let mut r: c::rusage = zeroed();
        assert_eq!(c::getrusage(c::RUSAGE_SELF, &mut r), 0);
        let us = |t: c::timeval| t.tv_sec * 1_000_000 + t.tv_usec;
        [us(r.ru_utime) + us(r.ru_stime), r.ru_nvcsw, r.ru_nivcsw]
    }
}
pub fn pause(until: Instant) {
    let d = until.saturating_duration_since(Instant::now());
    if d > Duration::ZERO {
        std::thread::sleep(d)
    }
}
