//! Single owner UDP endpoint. No renderer callbacks or clock conversion here.
use crate::{Config, Metrics};
use socket2::{Domain, Protocol, Socket, Type};
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::os::fd::AsRawFd;
use std::{
    io,
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    time::Instant,
};

pub(crate) const MAX_BATCH: usize = 16;
const SIZE: usize = 65536;
pub(crate) struct Endpoint {
    socket: UdpSocket,
    destinations: [SocketAddrV4; 2],
    data: Vec<Box<[u8]>>,
    lengths: [usize; MAX_BATCH],
}

impl Endpoint {
    pub fn open(c: &Config) -> io::Result<Self> {
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_reuse_address(true)?;
        s.set_recv_buffer_size(1 << 20)?;
        #[cfg(target_os = "linux")]
        s.set_multicast_all_v4(false)?;
        #[cfg(target_os = "android")]
        {
            let off: libc::c_int = 0;
            // SAFETY: the descriptor and integer remain valid for the entire call.
            if unsafe {
                libc::setsockopt(
                    s.as_raw_fd(),
                    libc::IPPROTO_IP,
                    libc::IP_MULTICAST_ALL,
                    std::ptr::from_ref(&off).cast(),
                    std::mem::size_of_val(&off) as _,
                )
            } < 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        let port = c.group.port();
        s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())?;
        s.join_multicast_v4(c.group.ip(), &c.interface)?;
        if let Some(cell) = c.cell {
            s.join_multicast_v4(&cell, &c.interface)?;
        }
        s.set_multicast_if_v4(&c.interface)?;
        s.set_multicast_loop_v4(c.multicast_loop)?;
        s.set_multicast_ttl_v4(if c.interface.is_loopback() { 0 } else { 1 })?;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        s.set_nonblocking(true)?;
        Ok(Self {
            socket: s.into(),
            destinations: [
                c.group,
                SocketAddrV4::new(c.cell.unwrap_or(*c.group.ip()), port),
            ],
            data: (0..c.batch)
                .map(|_| vec![0; SIZE].into_boxed_slice())
                .collect(),
            lengths: [0; MAX_BATCH],
        })
    }
    pub fn packet(&self, index: usize) -> &[u8] {
        &self.data[index][..self.lengths[index]]
    }
    pub fn send(&self, wire: &[u8], cell: bool, m: &mut Metrics) -> io::Result<()> {
        let dest = self.destinations[usize::from(cell)];
        loop {
            match self.socket.send_to(wire, dest) {
                Ok(n) if n == wire.len() => {
                    m.sent += 1;
                    m.payload_bytes += n as u64;
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
                _ => return Err(io::Error::new(io::ErrorKind::WriteZero, "short UDP send")),
            }
        }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn receive(&mut self, until: Instant) -> io::Result<usize> {
        let mut fd = libc::pollfd {
            fd: self.socket.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(0);
        }
        let timeout = libc::timespec {
            tv_sec: remaining.as_secs() as _,
            tv_nsec: remaining.subsec_nanos() as _,
        };
        // SAFETY: one live pollfd, a valid timeout, no signal mask.
        let n = unsafe { libc::ppoll(&mut fd, 1, &timeout, std::ptr::null()) };
        if n < 0 {
            return transient(io::Error::last_os_error());
        }
        if n == 0 {
            return Ok(0);
        }
        if fd.revents & libc::POLLIN == 0 {
            return Err(self
                .socket
                .take_error()?
                .unwrap_or_else(|| io::Error::other("UDP poll failure")));
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if self.data.len() > 1 {
            return self.read_batch();
        }
        let mut count = 0;
        for (i, buffer) in self.data.iter_mut().enumerate() {
            match self.socket.recv_from(buffer) {
                Ok((len, _)) => {
                    self.lengths[i] = len;
                    count += 1;
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    break
                }
                Err(e) => return Err(e),
            }
            if Instant::now() >= until {
                break;
            }
        }
        Ok(count)
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    fn read_batch(&mut self) -> io::Result<usize> {
        use std::{mem::zeroed, ptr};
        // SAFETY: zero initializes the nullable pointers and integer fields of the C structs.
        let (mut headers, mut vectors): ([libc::mmsghdr; MAX_BATCH], [libc::iovec; MAX_BATCH]) =
            unsafe { zeroed() };
        for (i, buf) in self.data.iter_mut().enumerate() {
            vectors[i] = libc::iovec {
                iov_base: buf.as_mut_ptr().cast(),
                iov_len: buf.len(),
            };
            headers[i].msg_hdr.msg_iov = &mut vectors[i];
            headers[i].msg_hdr.msg_iovlen = 1;
        }
        // SAFETY: each vector references one disjoint, live allocation for the synchronous
        // syscall. Config validation enforces the array bound. No address/control buffers.
        let n = unsafe {
            libc::recvmmsg(
                self.socket.as_raw_fd(),
                headers.as_mut_ptr(),
                self.data.len() as _,
                libc::MSG_DONTWAIT,
                ptr::null_mut(),
            )
        };
        if n < 0 {
            return transient(io::Error::last_os_error());
        }
        for (i, h) in headers.iter().take(n as usize).enumerate() {
            self.lengths[i] = h.msg_len as usize;
        }
        Ok(n as usize)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    pub fn receive(&mut self, until: Instant) -> io::Result<usize> {
        let timeout = until.saturating_duration_since(Instant::now());
        if timeout.is_zero() {
            return Ok(0);
        }
        self.socket.set_read_timeout(Some(timeout))?;
        match self.socket.recv_from(&mut self.data[0]) {
            Ok((len, _)) => {
                self.lengths[0] = len;
                Ok(1)
            }
            Err(e) => transient(e),
        }
    }
}
fn transient(e: io::Error) -> io::Result<usize> {
    match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted => Ok(0),
        _ => Err(e),
    }
}
