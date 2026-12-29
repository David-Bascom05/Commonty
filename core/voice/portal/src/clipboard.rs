//! The text selected in another app, and pasting one in one go, in KDE (docs/design/dictation.md, Commands on selected text). KWin
//! shows both to X programs only while an X window is in front, so they are asked of it as a clipboard manager does: by
//! `ext_data_control_v1`, over the session's Wayland socket, on a connection of its own that has no window and hears nothing else.
//! What was on the clipboard, in every form it was there, is put back after.
use commonty_voice::select::{self, Unread, LARGE, UNREAD, UNTAKEN};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long KWin, or an app, has to answer
const ANSWER: Duration = Duration::from_millis(700);
/// How long an app has to ask for the text once Ctrl+V was pressed. One that is slower gets what the person had copied, and `UNTAKEN` says so
const ASKS: Duration = Duration::from_secs(3);
/// No more questions for so long: it has what it wanted
const QUIET: Duration = Duration::from_millis(150);
/// The most that is kept of what is on the clipboard, and how long reading it may take
const MOST: usize = 32 << 20;
const READS: Duration = Duration::from_secs(3);

const TEXT: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
const MANAGER: &str = "ext_data_control_manager_v1";
const SEAT: &str = "wl_seat";

// The objects each connection has, in the order it makes them: KWin takes no number that does not follow the last. The third is what
// the first `settle` waits for
const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;
const SEAT_ID: u32 = 4;
const MANAGER_ID: u32 = 5;
const DEVICE: u32 = 6;

/// A form of what is on the clipboard, and its bytes
type Item = (String, Vec<u8>);

/// One number, or a text, as Wayland writes it
fn number(n: u32) -> [u8; 4] {
    n.to_ne_bytes()
}

fn text(s: &str) -> Vec<u8> {
    let mut b = number(s.len() as u32 + 1).to_vec();
    b.extend(s.as_bytes());
    b.push(0);
    b.resize(b.len().next_multiple_of(4), 0);
    b
}

fn read_number(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The text at `at`, and where what follows begins
fn read_text(b: &[u8], at: usize) -> Option<(String, usize)> {
    let n = read_number(b, at)? as usize;
    let s = b.get(at + 4..(at + 4).checked_add(n)?)?.strip_suffix(&[0])?;
    Some((String::from_utf8_lossy(s).into_owned(), at + 4 + n.next_multiple_of(4)))
}

/// Messages over the socket, and the pipes that go with them
struct Wire {
    socket: UnixStream,
    came: Vec<u8>,
    pipes: VecDeque<OwnedFd>,
}

struct Message {
    of: u32,
    what: u16,
    body: Vec<u8>,
}

/// Room for the descriptors of one read, as `cmsghdr` needs it: aligned
type Beside = [u64; 32];

impl Wire {
    fn send(&self, to: u32, what: u16, body: &[u8], pipe: Option<RawFd>) -> std::io::Result<()> {
        let mut m = number(to).to_vec();
        m.extend(number(((8 + body.len() as u32) << 16) | u32::from(what)));
        m.extend(body);
        let Some(fd) = pipe else { return (&self.socket).write_all(&m) };
        // SAFETY: every pointer is to a value that lives until the call is over, and says its own length; `Beside` is aligned as
        // `cmsghdr` and has room for one descriptor.
        let sent = unsafe {
            let (mut beside, mut part) = (Beside::default(), libc::iovec { iov_base: m.as_mut_ptr().cast(), iov_len: m.len() });
            let mut msg: libc::msghdr = std::mem::zeroed();
            (msg.msg_iov, msg.msg_iovlen, msg.msg_control) = (&mut part, 1, beside.as_mut_ptr().cast());
            msg.msg_controllen = libc::CMSG_SPACE(size_of::<RawFd>() as u32) as _;
            let c = libc::CMSG_FIRSTHDR(&msg);
            ((*c).cmsg_level, (*c).cmsg_type, (*c).cmsg_len) = (libc::SOL_SOCKET, libc::SCM_RIGHTS, libc::CMSG_LEN(size_of::<RawFd>() as u32) as _);
            libc::CMSG_DATA(c).cast::<RawFd>().write_unaligned(fd);
            libc::sendmsg(self.socket.as_raw_fd(), &msg, libc::MSG_NOSIGNAL)
        };
        // these are far smaller than what a socket takes at once
        if sent == m.len() as isize { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    }

    /// The next message, if one comes before `end`. An error: the connection is over
    fn next(&mut self, end: Instant) -> std::io::Result<Option<Message>> {
        loop {
            if let (Some(of), Some(head)) = (read_number(&self.came, 0), read_number(&self.came, 4)) {
                let n = (head >> 16) as usize;
                if n < 8 {
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                if self.came.len() >= n {
                    let body = self.came[8..n].to_vec();
                    self.came.drain(..n);
                    return Ok(Some(Message { of, what: head as u16, body }));
                }
            }
            if !ready(self.socket.as_raw_fd(), libc::POLLIN, end)? {
                return Ok(None);
            }
            let mut b = [0u8; 4096];
            // SAFETY: as in `send`; the descriptors that came are this program's own from here on, and each is owned once.
            let n = unsafe {
                let (mut beside, mut part) = (Beside::default(), libc::iovec { iov_base: b.as_mut_ptr().cast(), iov_len: b.len() });
                let mut msg: libc::msghdr = std::mem::zeroed();
                (msg.msg_iov, msg.msg_iovlen, msg.msg_control, msg.msg_controllen) = (&mut part, 1, beside.as_mut_ptr().cast(), size_of::<Beside>() as _);
                let n = libc::recvmsg(self.socket.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC);
                let mut c = if n > 0 { libc::CMSG_FIRSTHDR(&msg) } else { std::ptr::null_mut() };
                while !c.is_null() {
                    if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                        let many = ((*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / size_of::<RawFd>();
                        let all = libc::CMSG_DATA(c).cast::<RawFd>();
                        self.pipes.extend((0..many).map(|i| OwnedFd::from_raw_fd(all.add(i).read_unaligned())));
                    }
                    c = libc::CMSG_NXTHDR(&msg, c);
                }
                n
            };
            match n {
                0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
                n if n < 0 => return Err(std::io::Error::last_os_error()),
                n => self.came.extend(&b[..n as usize]),
            }
        }
    }
}

/// Waits until `fd` can be read or written, or is closed. Whether before `end`
fn ready(fd: RawFd, events: libc::c_short, end: Instant) -> std::io::Result<bool> {
    loop {
        let left = end.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000).min(60_000) as i32;
        let mut p = libc::pollfd { fd, events, revents: 0 };
        // SAFETY: one pollfd, and it is this function's.
        match unsafe { libc::poll(&mut p, 1, left) } {
            0 if Instant::now() >= end => return Ok(false),
            n if n > 0 => return Ok(true),
            n if n < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted => return Err(std::io::Error::last_os_error()),
            _ => {}
        }
    }
}

struct Clip {
    wire: Wire,
    /// the last object this side made
    made: u32,
    /// the forms of each thing that was offered
    offers: HashMap<u32, Vec<String>>,
    /// what is on the clipboard now, and what is selected; 0: nothing
    clipboard: u32,
    selected: u32,
    /// what this side has on the clipboard, until somebody copies something
    source: u32,
}

impl Clip {
    fn open(socket: Option<&Path>) -> Option<Clip> {
        let at = match socket {
            Some(p) => p.to_path_buf(),
            None => PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(std::env::var_os("WAYLAND_DISPLAY").unwrap_or("wayland-0".into())),
        };
        let wire = Wire { socket: UnixStream::connect(at).ok()?, came: vec![], pipes: VecDeque::new() };
        let mut c = Clip { wire, made: REGISTRY, offers: HashMap::new(), clipboard: 0, selected: 0, source: 0 };
        c.wire.send(DISPLAY, 1, &number(REGISTRY), None).ok()?;
        let mut there = HashMap::new();
        c.settle(&mut |m| if m.of == REGISTRY && m.what == 0 {
            if let (Some(name), Some((what, _))) = (read_number(&m.body, 0), read_text(&m.body, 4)) {
                there.entry(what).or_insert(name);
            }
        })?;
        for (what, id) in [(SEAT, SEAT_ID), (MANAGER, MANAGER_ID)] {
            let body = [number(*there.get(what)?).to_vec(), text(what), number(1).to_vec(), number(id).to_vec()].concat();
            c.wire.send(REGISTRY, 0, &body, None).ok()?;
        }
        c.wire.send(MANAGER_ID, 1, &[number(DEVICE), number(SEAT_ID)].concat(), None).ok()?;
        c.made = DEVICE;
        c.settle(&mut |_| ())?;
        Some(c)
    }

    /// Waits until KWin has answered all that was asked so far
    fn settle(&mut self, also: &mut dyn FnMut(&Message)) -> Option<()> {
        self.made += 1;
        let done = self.made;
        self.wire.send(DISPLAY, 0, &number(done), None).ok()?;
        let end = Instant::now() + ANSWER;
        loop {
            let m = self.wire.next(end).ok()??;
            if m.of == done {
                return Some(());
            }
            also(&m);
            self.heard(&m)?;
        }
    }

    /// Keeps what a message says. None: KWin refused something, and the connection is over
    fn heard(&mut self, m: &Message) -> Option<()> {
        let id = read_number(&m.body, 0).unwrap_or(0);
        match (m.of, m.what) {
            (DISPLAY, 0) => return None,
            (DEVICE, 0) => drop(self.offers.insert(id, vec![])),
            (DEVICE, 1) => self.clipboard = id,
            (DEVICE, 3) => self.selected = id,
            // the first that has the number was made here
            (of, 1) if of == self.source => self.source = 0,
            (of, 0) => if let (Some(forms), Some((form, _))) = (self.offers.get_mut(&of), read_text(&m.body, 0)) {
                forms.push(form);
            },
            _ => {}
        }
        Some(())
    }

    /// One form of what was offered, no more than `most` bytes. None: longer, or not given in time
    fn read(&self, offer: u32, form: &str, most: usize, end: Instant) -> Option<Vec<u8>> {
        let (mut from, to) = std::io::pipe().ok()?;
        self.wire.send(offer, 0, &text(form), Some(to.as_raw_fd())).ok()?;
        // the app has the other end alone now: when it is done the pipe is over
        drop(to);
        let (mut all, mut b) = (vec![], [0u8; 65536]);
        loop {
            if !ready(from.as_raw_fd(), libc::POLLIN, end).ok()? {
                return None;
            }
            match from.read(&mut b).ok()? {
                0 => return Some(all),
                n => all.extend(&b[..n]),
            }
            if all.len() > most {
                return None;
            }
        }
    }

    /// All that is on the clipboard
    fn all(&self) -> Result<Vec<Item>, String> {
        let (mut all, mut left, end): (Vec<Item>, _, _) = (vec![], MOST, Instant::now() + READS);
        for form in self.offers.get(&self.clipboard).into_iter().flatten() {
            if all.iter().any(|(f, _)| f == form) {
                continue;
            }
            let data = self.read(self.clipboard, form, left, end).ok_or(if Instant::now() < end { LARGE } else { UNREAD })?;
            left -= data.len();
            all.push((form.clone(), data));
        }
        Ok(all)
    }

    /// Puts these on the clipboard; none: empties it
    fn put(&mut self, items: &[Item]) -> Option<()> {
        self.source = 0;
        if !items.is_empty() {
            self.made += 1;
            self.source = self.made;
            self.wire.send(MANAGER_ID, 0, &number(self.source), None).ok()?;
            for (form, _) in items {
                self.wire.send(self.source, 0, &text(form), None).ok()?;
            }
        }
        self.wire.send(DEVICE, 0, &number(self.source), None).ok()
    }

    /// Answers whoever asks, for `first` until one asks for a text, and from then until `quiet` passes with no question. Whether one did
    fn answer(&mut self, items: &[Item], first: Duration, quiet: Duration) -> bool {
        let (mut end, mut asked) = (Instant::now() + first, false);
        while self.source != 0 {
            let Ok(Some(m)) = self.wire.next(end) else { break };
            if let Some(form) = self.give(items, &m) {
                asked |= TEXT.contains(&form.as_str());
                if asked {
                    end = Instant::now() + quiet;
                }
            }
        }
        asked
    }

    /// Answers, if this is a question; what was asked for
    fn give(&mut self, items: &[Item], m: &Message) -> Option<String> {
        // a source's `send`: also one that was just replaced, whose pipe is closed unanswered
        if m.what != 0 || m.of <= DEVICE || self.offers.contains_key(&m.of) {
            if self.heard(m).is_none() {
                self.source = 0;
            }
            return None;
        }
        let pipe = self.wire.pipes.pop_front()?;
        let (form, _) = read_text(&m.body, 0)?;
        if m.of != self.source {
            return None;
        }
        if let Some((_, data)) = items.iter().find(|(f, _)| *f == form) {
            hand(pipe, data);
        }
        Some(form)
    }

    /// Puts back what was there. Who puts something on the clipboard hands it out itself for as long as it is there
    fn give_back(mut self, was: Vec<Item>) {
        // copied by somebody meanwhile: that stays
        if self.source == 0 || self.put(&was).is_none() {
            return;
        }
        if was.is_empty() {
            // the connection ends here: not before KWin has read this
            self.settle(&mut |_| ());
            return;
        }
        std::thread::spawn(move || while self.source != 0 {
            match self.wire.next(Instant::now() + Duration::from_secs(60)) {
                Ok(Some(m)) => drop(self.give(&was, &m)),
                Ok(None) => {}
                Err(_) => return,
            }
        });
    }
}

/// Writes it to the app that asked, which may read no more of it: then it is left
fn hand(pipe: OwnedFd, data: &[u8]) {
    // SAFETY: the descriptor is open, and this one's own.
    unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let (mut f, mut left) = (std::fs::File::from(pipe), data);
    while !left.is_empty() && ready(f.as_raw_fd(), libc::POLLOUT, Instant::now() + ANSWER).unwrap_or(false) {
        match f.write(left) {
            Ok(n) => left = &left[n..],
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => return,
        }
    }
}

/// The text selected last in any app: KWin does not say whose it is. A password field gives nothing. `socket`: another than the session's
pub fn selected(socket: Option<&Path>) -> Result<String, Unread> {
    let c = Clip::open(socket).ok_or_else(|| Unread::Failed("your desktop does not give it".into()))?;
    let forms = c.offers.get(&c.selected).ok_or(Unread::Nothing)?;
    let form = TEXT.into_iter().find(|t| forms.iter().any(|f| f == t)).ok_or(Unread::Nothing)?;
    let (end, most) = (Instant::now() + ANSWER, select::MOST * 4);
    let read = c.read(c.selected, form, most, end).ok_or_else(|| if Instant::now() < end { Unread::TooLong } else { Unread::Silent })?;
    select::text(String::from_utf8(read).map_err(|_| Unread::Failed("it is not text".into()))?)
}

/// Puts `text` on the clipboard, has it pasted by `press`, and puts back what was there. An error: the text was not written; after `UNTAKEN`
/// a slow app may still paste what was there.
pub fn paste(socket: Option<&Path>, text: &str, press: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
    let mut clip = Clip::open(socket).ok_or("The clipboard could not be reached, so nothing was written")?;
    let was = clip.all()?;
    let mut ours: Vec<Item> = TEXT.map(|f| (f.to_string(), text.into())).into();
    // so that no clipboard manager keeps it
    ours.push(("x-kde-passwordManagerHint".into(), b"secret".into()));
    clip.put(&ours).ok_or(UNREAD)?;
    // a desktop that reads whatever is new there does so now
    let _ = clip.answer(&ours, QUIET, QUIET);
    // somebody copied something this moment: that would be pasted
    if clip.source == 0 {
        return Err(UNREAD.into());
    }
    let done = press().and_then(|()| match clip.answer(&ours, ASKS, QUIET) {
        true => Ok(()),
        false => Err(UNTAKEN.into()),
    });
    clip.give_back(was);
    done
}

#[cfg(test)]
#[path = "clipboard_test.rs"]
mod tests;
