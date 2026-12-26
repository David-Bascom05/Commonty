// AI on a member's own box (docs/design/ai.md, A box of your own): a device
// dials its box with this ALPN, opens a stream and writes one ask; the box
// answers with lines of JSON as they come. Only a device of the box's owner
// is answered: the space the owner's device sealed to this box when it was
// added (the control agent keeps it in `owner`), and the connection's proven
// key a device that may read that space by the account's own records. The
// asks go to two services over their sockets: a chat to the one that has no
// network, the model's download to the one that is never given a chat. What
// passes through here is not looked at beyond which of the two it is for,
// not logged and not kept.
//
// Off until the owner turns it on from the app: a mark names the space that
// did (`on`), so no release turns it on, and a box given away is off again.
// The two services run only while the mark is there (os/services/ai).
use crate::wire::Key;
use commonty_transport::{Conn, Kind, Stream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const ALPN: &[u8] = b"commonty/ai-box/1";
/// The longest ask (core/ai/box, ask.rs)
const ASK_MAX: u64 = 2 << 20;
const ASK_TIME: Duration = Duration::from_secs(60);
/// a connection's asks at once
const PER_CONN: usize = 4;
/// asks at once on this box
const AT_ONCE: usize = 8;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paths {
    /// the socket chats are answered on
    pub answer: PathBuf,
    /// the socket the model is fetched through
    pub files: PathBuf,
    /// the owner's space, 64 hex, as the control agent wrote it; none: no owner yet
    pub owner: PathBuf,
    /// there while the owner has it turned on, and names their space
    pub on: PathBuf,
}

/// How long the services may take to be there once it is turned on
const STARTS: Duration = Duration::from_secs(20);

enum What {
    Answer,
    Files,
    State,
    On,
    Off,
}

fn what(ask: &[u8]) -> Result<What, &'static str> {
    #[derive(serde::Deserialize)]
    struct Do {
        #[serde(rename = "do")]
        what: String,
    }
    let d: Do = serde_json::from_slice(ask).map_err(|_| "not something a box is asked")?;
    Ok(match d.what.as_str() {
        "answer" => What::Answer,
        "state" => What::State,
        "on" => What::On,
        "off" => What::Off,
        _ => What::Files,
    })
}

/// Whether a device may read a space (PieceServer::may_read)
pub type May = Arc<dyn Fn(&Key, &Key) -> bool + Send + Sync>;

pub struct Ai {
    paths: Paths,
    may: May,
    now: Arc<tokio::sync::Semaphore>,
}

impl Ai {
    pub fn new(paths: Paths, may: May) -> Arc<Ai> {
        Arc::new(Ai { paths, may, now: Arc::new(tokio::sync::Semaphore::new(AT_ONCE)) })
    }

    /// Asked for each ask: a box given away, or a device taken off the
    /// account, is refused from then on
    fn check(&self, device: &Key) -> Result<Key, &'static str> {
        let unknown = "The box does not know its owner yet";
        let text = std::fs::read_to_string(&self.paths.owner).map_err(|_| unknown)?;
        let space: Key = hex::decode(text.trim()).ok().and_then(|k| k.try_into().ok()).ok_or(unknown)?;
        if (self.may)(&space, device) { Ok(space) } else { Err("The box is not this account's") }
    }

    /// Whether this owner turned it on. The mark of one before them is taken away
    fn is_on(&self, space: &Key) -> std::io::Result<bool> {
        let Some(mark) = commonty_storage::kept::read(&self.paths.on)? else { return Ok(false) };
        let mine = mark.trim_ascii() == hex::encode(space).as_bytes();
        if !mine {
            if let Err(e) = std::fs::remove_file(&self.paths.on) {
                eprintln!("AI: an earlier owner's mark stays: {e}");
            }
        }
        Ok(mine)
    }

    fn turn(&self, space: &Key, on: bool) -> std::io::Result<()> {
        if !on {
            return match std::fs::remove_file(&self.paths.on) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let new = self.paths.on.with_extension("new");
        std::fs::write(&new, hex::encode(space))?;
        std::fs::File::open(&new)?.sync_all()?;
        std::fs::rename(&new, &self.paths.on)
    }

    pub async fn answer(self: Arc<Self>, conn: Conn) {
        if conn.peer().kind != Kind::Device {
            conn.close("devices only");
            return;
        }
        let device = conn.key().0;
        let here = Arc::new(tokio::sync::Semaphore::new(PER_CONN));
        while let Ok(s) = conn.accept().await {
            // a stream past the limits is dropped unread
            let Ok(mine) = here.clone().try_acquire_owned() else { continue };
            let Ok(all) = self.now.clone().try_acquire_owned() else { continue };
            let me = self.clone();
            tokio::spawn(async move {
                me.one(s, device).await;
                drop((mine, all));
            });
        }
    }

    async fn one(self: Arc<Self>, mut s: Stream, device: Key) {
        // who asks is looked at before a word is read
        let me = self.clone();
        let may = tokio::task::spawn_blocking(move || me.check(&device)).await.unwrap_or(Err("The box could not look"));
        let failed = match may {
            Ok(space) => {
                let mut ask = Vec::new();
                match tokio::time::timeout(ASK_TIME, (&mut s.recv).take(ASK_MAX + 1).read_to_end(&mut ask)).await {
                    Ok(Ok(n)) if n as u64 <= ASK_MAX => self.clone().turned(&ask, space, &mut s).await.err(),
                    Ok(Ok(_)) => Some("The chat is too long"),
                    _ => return,
                }
            }
            Err(e) => Some(e),
        };
        if let Some(e) = failed {
            let line = format!("{}\n", serde_json::json!({ "type": "error", "error": e }));
            let _ = s.send.write_all(line.as_bytes()).await;
        }
        let _ = s.send.shutdown().await;
    }

    /// The switch, answered here; the rest is passed on while it is on
    async fn turned(self: Arc<Self>, ask: &[u8], space: Key, s: &mut Stream) -> Result<(), &'static str> {
        let what = what(ask)?;
        let me = self.clone();
        let turns = matches!(what, What::On);
        let on = tokio::task::spawn_blocking(move || match what {
            What::On => me.turn(&space, true).map(|()| (What::State, true)),
            What::Off => me.turn(&space, false).map(|()| (What::State, false)),
            other => me.is_on(&space).map(|on| (other, on)),
        })
        .await;
        let (what, on) = on.ok().and_then(Result::ok).ok_or("The box cannot read or keep that now")?;
        match (what, on) {
            (What::State, false) => {
                let _ = s.send.write_all(b"{\"type\":\"state\",\"on\":false}\n").await;
                Ok(())
            }
            (_, false) => Err("AI is off on this box"),
            (What::State, true) => {
                // the services start at the mark
                let until = tokio::time::Instant::now() + STARTS;
                while turns && !self.there().await && tokio::time::Instant::now() < until {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                self.pass(&self.paths.files, br#"{"do":"state"}"#, s).await
            }
            (What::Answer, true) => self.pass(&self.paths.answer, ask, s).await,
            (_, true) => self.pass(&self.paths.files, ask, s).await,
        }
    }

    #[cfg(not(unix))]
    async fn there(&self) -> bool {
        true
    }

    #[cfg(unix)]
    async fn there(&self) -> bool {
        tokio::net::UnixStream::connect(&self.paths.files).await.is_ok() && tokio::net::UnixStream::connect(&self.paths.answer).await.is_ok()
    }

    #[cfg(not(unix))]
    async fn pass(&self, _: &std::path::Path, _: &[u8], _: &mut Stream) -> Result<(), &'static str> {
        Err("no AI on this box")
    }

    // the ask to its service, and every byte it answers back as it comes; a
    // device that went away closes the service's side, which stops
    #[cfg(unix)]
    async fn pass(&self, to: &std::path::Path, ask: &[u8], s: &mut Stream) -> Result<(), &'static str> {
        let mut c = tokio::net::UnixStream::connect(to).await.map_err(|_| "The box's AI is not answering")?;
        c.write_all(ask).await.map_err(|_| "The box's AI is not answering")?;
        c.shutdown().await.map_err(|_| "The box's AI is not answering")?;
        let mut buf = vec![0u8; 16 << 10];
        loop {
            match c.read(&mut buf).await {
                Ok(0) | Err(_) => return Ok(()),
                Ok(n) => {
                    if s.send.write_all(&buf[..n]).await.is_err() {
                        return Ok(());
                    }
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_transport::mem::Hub;
    use commonty_transport::{NodeAddr, NodeKey, Peer, Roster, Transport};

    const MINE: Key = [7; 32];

    fn say(path: &std::path::Path, who: &'static str) {
        let l = tokio::net::UnixListener::bind(path).unwrap();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let mut ask = String::new();
                c.read_to_string(&mut ask).await.unwrap();
                // only looked whether it is there, and gone again
                if ask.is_empty() {
                    continue;
                }
                c.write_all(format!("{who} {ask}\n").as_bytes()).await.unwrap();
            }
        });
    }

    async fn ask(t: &Arc<dyn Transport>, to: NodeKey, what: &str) -> String {
        let conn = t.dial(&NodeAddr::new(to), ALPN).await.unwrap();
        let Ok(mut s) = conn.open().await else { return "closed".into() };
        let _ = s.send.write_all(what.as_bytes()).await;
        let _ = s.send.shutdown().await;
        let mut out = String::new();
        let _ = s.recv.read_to_string(&mut out).await;
        out.trim().to_string()
    }

    #[tokio::test]
    async fn only_the_owners_devices_are_answered_and_a_chat_goes_only_to_the_service_without_a_network() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        say(&p("answer"), "answer");
        say(&p("files"), "files");
        let (hub, roster) = (Hub::new(), Roster::new());
        let key = |n: u8| NodeKey([n; 32]);
        for (n, kind) in [(1, Kind::Box), (2, Kind::Device), (3, Kind::Device), (4, Kind::Box)] {
            roster.set(key(n), Peer { kind, name: String::new(), owner: String::new() });
        }
        let node = |n: u8| -> Arc<dyn Transport> { hub.node(key(n), roster.clone(), vec![ALPN.to_vec()]) };
        let the_box = node(1);
        let ai = Ai::new(Paths { answer: p("answer"), files: p("files"), owner: p("owner"), on: p("on") }, Arc::new(|space, device| *space == MINE && *device == [2; 32]));
        tokio::spawn(async move {
            while let Some(c) = the_box.accept().await {
                tokio::spawn(ai.clone().answer(c));
            }
        });
        let (mine, other, fleet) = (node(2), node(3), node(4));
        let chat = r#"{"do":"answer","messages":[]}"#;
        assert!(ask(&mine, key(1), chat).await.contains("does not know its owner"));
        std::fs::write(p("owner"), hex::encode(MINE)).unwrap();
        // off until its owner turns it on, and nothing reaches the services before
        let off = r#"{"type":"state","on":false}"#;
        assert_eq!(ask(&mine, key(1), r#"{"do":"state"}"#).await, off);
        for what in [chat, r#"{"do":"get"}"#, r#"{"do":"remove"}"#] {
            assert!(ask(&mine, key(1), what).await.contains("AI is off"), "{what}");
        }
        assert!(ask(&other, key(1), r#"{"do":"on"}"#).await.contains("not this account's"));
        assert!(!p("on").exists());
        assert_eq!(ask(&mine, key(1), r#"{"do":"on"}"#).await, r#"files {"do":"state"}"#);
        assert_eq!(ask(&mine, key(1), chat).await, format!("answer {chat}"));
        assert_eq!(ask(&mine, key(1), r#"{"do":"off"}"#).await, off);
        assert!(ask(&mine, key(1), chat).await.contains("AI is off"));
        ask(&mine, key(1), r#"{"do":"on"}"#).await;
        for what in ["state", "get", "stop", "remove"] {
            let a = format!(r#"{{"do":"{what}"}}"#);
            assert_eq!(ask(&mine, key(1), &a).await, format!("files {a}"));
        }
        assert!(ask(&mine, key(1), "hello").await.contains("not something"));
        assert!(ask(&mine, key(1), &" ".repeat(ASK_MAX as usize + 1)).await.contains("too long"));
        assert!(ask(&other, key(1), chat).await.contains("not this account's"), "another member's device");
        assert!(!ask(&fleet, key(1), chat).await.contains("answer {"), "another box");
        // what the owner before turned on is off for the next one
        std::fs::write(p("on"), hex::encode([8; 32])).unwrap();
        assert_eq!(ask(&mine, key(1), r#"{"do":"state"}"#).await, off);
        assert!(!p("on").exists());
        // what cannot be read is not off: it is said, and nothing is taken away
        std::fs::create_dir(p("on")).unwrap();
        assert!(ask(&mine, key(1), r#"{"do":"state"}"#).await.contains("cannot read"));
        assert!(p("on").exists());
        std::fs::remove_dir(p("on")).unwrap();
        // the box is someone else's now
        std::fs::write(p("owner"), hex::encode([8; 32])).unwrap();
        assert!(ask(&mine, key(1), chat).await.contains("not this account's"));
        std::fs::remove_file(p("owner")).unwrap();
        assert!(ask(&mine, key(1), chat).await.contains("does not know its owner"));
    }
}
