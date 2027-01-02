//! Client of the root-owned snapshot and receipt-signing custodian.
use serde::{Deserialize,Serialize};
use std::{io::{self,Read,Write},path::{Path,PathBuf}};
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Operation { Identity, Receipt{ name:String, epoch:u64 }, Expiry{ name:String }, Latch{namespace:String}, Protection{namespace:String} }
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {pub root:PathBuf,pub operation:Operation}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {pub error:Option<String>,pub body:Vec<u8>}
pub const MAX_FRAME:usize=16*1024*1024;
pub fn read_frame(input:&mut impl Read)->io::Result<Vec<u8>> {
    let mut n=[0;8];input.read_exact(&mut n)?;
    let n=usize::try_from(u64::from_le_bytes(n)).map_err(io::Error::other)?;
    if n>MAX_FRAME{return Err(io::Error::new(io::ErrorKind::InvalidData,"custodian frame too large"));}
    let mut bytes=vec![0;n];input.read_exact(&mut bytes)?;Ok(bytes)
}
pub fn write_frame(output:&mut impl Write,bytes:&[u8])->io::Result<()> {
    if bytes.len()>MAX_FRAME{return Err(io::Error::new(io::ErrorKind::InvalidInput,"custodian frame too large"));}
    output.write_all(&(bytes.len() as u64).to_le_bytes())?;output.write_all(bytes)
}
#[cfg(unix)]
pub fn call(socket:&Path,root:&Path,operation:Operation)->io::Result<Vec<u8>> {
    let mut stream=DeadlineStream::connect(socket,std::time::Duration::from_secs(120))?;
    write_frame(&mut stream,&encode_frame(&Request{root:root.into(),operation})?)?;
    let response:Response=serde_json::from_slice(&read_frame(&mut stream)?).map_err(io::Error::other)?;
    match response.error {Some(error)=>Err(io::Error::other(error)),None=>Ok(response.body)}
}
#[cfg(not(unix))]
pub fn call(_socket:&Path,_root:&Path,_operation:Operation)->io::Result<Vec<u8>> {Err(io::Error::new(io::ErrorKind::Unsupported,"snapshot custodian requires Unix"))}

/// Socket I/O consumes one total deadline; partial progress cannot extend it.
#[cfg(unix)]
pub struct DeadlineStream {stream:std::os::unix::net::UnixStream,deadline:std::time::Instant}
#[cfg(unix)]
impl DeadlineStream {
    pub fn new(stream:std::os::unix::net::UnixStream,duration:std::time::Duration)->Self{Self{stream,deadline:std::time::Instant::now()+duration}}
    /// A full Unix accept backlog must not block before the I/O deadline even
    /// starts. Refuse saturation immediately; callers retain unacknowledged work.
    pub fn connect(path:&Path,duration:std::time::Duration)->io::Result<Self> {
        use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketType};
        let deadline = std::time::Instant::now() + duration;
        #[cfg(target_os = "linux")]
        let socket = net::socket_with(AddressFamily::UNIX,SocketType::STREAM,net::SocketFlags::NONBLOCK | net::SocketFlags::CLOEXEC,None)?;
        // socket flags at creation are Linux's: elsewhere set right after
        #[cfg(not(target_os = "linux"))]
        let socket = {
            let socket = net::socket(AddressFamily::UNIX,SocketType::STREAM,None)?;
            rustix::io::fcntl_setfd(&socket,rustix::io::FdFlags::CLOEXEC)?;
            rustix::fs::fcntl_setfl(&socket,rustix::fs::OFlags::NONBLOCK)?;
            socket
        };
        let address = SocketAddrUnix::new(path)?;
        if let Err(error) = net::connect(&socket,&address) {
            if error == rustix::io::Errno::AGAIN || error == rustix::io::Errno::INPROGRESS {
                return Err(io::Error::new(io::ErrorKind::WouldBlock,"authority accept backlog is full"));
            }
            return Err(error.into());
        }
        let stream = std::os::unix::net::UnixStream::from(socket);
        stream.set_nonblocking(false)?;
        Ok(Self{stream,deadline})
    }

    pub(crate) fn deadline(&self)->std::time::Instant{self.deadline}
    /// No longer than this from now, if that is sooner.
    pub(crate) fn within(&mut self,duration:std::time::Duration){self.deadline=self.deadline.min(std::time::Instant::now()+duration);}
    fn remaining(&self)->io::Result<std::time::Duration>{self.deadline.checked_duration_since(std::time::Instant::now()).filter(|d|!d.is_zero()).ok_or_else(||io::Error::new(io::ErrorKind::TimedOut,"custody request deadline elapsed"))}
}
// macOS refuses to set a socket's timeout (EINVAL) once its peer has shut
// it: the peer answered and closed. Nothing can block then (the answer is
// buffered, or the read ends), so the read or write goes on without one.
#[cfg(unix)]
fn timed(set: io::Result<()>) -> io::Result<()> {
    match set {
        Err(e) if e.raw_os_error() == Some(rustix::io::Errno::INVAL.raw_os_error()) => Ok(()),
        other => other,
    }
}
#[cfg(unix)]
impl Read for DeadlineStream {fn read(&mut self,b:&mut[u8])->io::Result<usize>{timed(self.stream.set_read_timeout(Some(self.remaining()?)))?;self.stream.read(b)}}
#[cfg(unix)]
impl Write for DeadlineStream {fn write(&mut self,b:&[u8])->io::Result<usize>{timed(self.stream.set_write_timeout(Some(self.remaining()?)))?;self.stream.write(b)}fn flush(&mut self)->io::Result<()>{self.stream.flush()}}

pub fn encode_frame<T:Serialize>(value:&T)->io::Result<Vec<u8>> {
    struct Bounded(Vec<u8>);
    impl Write for Bounded {fn write(&mut self,bytes:&[u8])->io::Result<usize>{if bytes.len()>MAX_FRAME.saturating_sub(self.0.len()){return Err(io::Error::new(io::ErrorKind::InvalidInput,"custodian JSON exceeds frame budget"));}self.0.extend_from_slice(bytes);Ok(bytes.len())}fn flush(&mut self)->io::Result<()>{Ok(())}}
    let mut output=Bounded(Vec::new());serde_json::to_writer(&mut output,value).map_err(io::Error::other)?;Ok(output.0)
}

#[cfg(all(test,unix))]
mod resource_tests {
    use super::*;
    #[test]
    fn oversized_custodian_frame_is_rejected_before_body_reads() {
        let mut input=io::Cursor::new(((MAX_FRAME+1) as u64).to_le_bytes());
        assert!(read_frame(&mut input).is_err());
        assert_eq!(input.position(),8);
    }
    #[test]
    fn a_peer_that_answered_and_closed_is_still_read() {
        // the answer is read whole after the peer shut the socket (macOS then
        // refuses a timeout with EINVAL; the read goes on without one)
        let (stream,mut peer)=std::os::unix::net::UnixStream::pair().unwrap();
        let mut stream=DeadlineStream::new(stream,std::time::Duration::from_secs(60));
        peer.write_all(b"answer").unwrap();
        drop(peer);
        let mut got=Vec::new();
        stream.read_to_end(&mut got).unwrap();
        assert_eq!(got,b"answer");
        assert!(timed(Err(io::Error::from_raw_os_error(rustix::io::Errno::INVAL.raw_os_error()))).is_ok());
        assert!(timed(Err(io::Error::from_raw_os_error(rustix::io::Errno::BADF.raw_os_error()))).is_err());
    }
    #[test]
    fn progress_does_not_extend_the_request_deadline() {
        let (stream,mut peer)=std::os::unix::net::UnixStream::pair().unwrap();
        let mut stream=DeadlineStream::new(stream,std::time::Duration::from_secs(60));
        peer.write_all(b"ab").unwrap();
        stream.read_exact(&mut[0;1]).unwrap();
        stream.deadline=std::time::Instant::now();
        assert_eq!(stream.read(&mut[0;1]).unwrap_err().kind(),io::ErrorKind::TimedOut);
        assert_eq!(stream.write(b"c").unwrap_err().kind(),io::ErrorKind::TimedOut);
    }
    #[cfg(target_os="linux")]
    #[test]
    fn a_full_accept_backlog_is_refused_without_a_blocking_connect() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("custodian.sock");
        let listener=std::os::unix::net::UnixListener::bind(&path).unwrap();
        rustix::net::listen(&listener,1).unwrap();
        let mut held=Vec::new();let mut refused=false;
        for _ in 0..16 {
            match DeadlineStream::connect(&path,std::time::Duration::from_secs(60)) {
                Ok(stream)=>held.push(stream),
                Err(error)=>{assert_eq!(error.kind(),io::ErrorKind::WouldBlock);refused=true;break;}
            }
        }
        assert!(refused,"a saturated listener must not block outside the deadline");
    }
}
