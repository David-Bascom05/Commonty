//! Against a stand-in for KWin on a socket of its own, which keeps a clipboard and a selected text as it does. The real one is asked in
//! tests/dictation/plasma.sh.
use super::*;
use std::os::unix::net::UnixListener;
use std::sync::mpsc::{channel, Receiver, Sender};

/// What is on it: from another app, or from the program under test
enum On {
    Items(Vec<Item>),
    Source(u32, Vec<String>),
}

enum Ask {
    /// an app pastes: this form of what is on the clipboard now
    Paste(&'static str, Sender<Option<Vec<u8>>>),
    /// what forms are there
    Forms(Sender<Vec<String>>),
}

struct Desktop {
    at: PathBuf,
    ask: Sender<Ask>,
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.at);
    }
}

impl Desktop {
    fn forms(&self) -> Vec<String> {
        let (tx, rx) = channel();
        self.ask.send(Ask::Forms(tx)).unwrap();
        rx.recv().unwrap()
    }

    fn paste(&self, form: &'static str) -> Receiver<Option<Vec<u8>>> {
        let (tx, rx) = channel();
        self.ask.send(Ask::Paste(form, tx)).unwrap();
        rx
    }
}

fn items(all: &[(&str, &[u8])]) -> Vec<Item> {
    all.iter().map(|(f, d)| (f.to_string(), d.to_vec())).collect()
}

const OFFER: u32 = 0xff00_0000;

fn desktop(clipboard: Vec<Item>, selected: Vec<Item>, manager: bool) -> Desktop {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let at = std::env::temp_dir().join(format!("wayland-test-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    let _ = std::fs::remove_file(&at);
    let listener = UnixListener::bind(&at).unwrap();
    let (ask, asked) = channel();
    std::thread::spawn(move || {
        let mut on = On::Items(clipboard);
        listener.set_nonblocking(true).unwrap();
        loop {
            let Ok((socket, _)) = listener.accept() else {
                match asked.recv_timeout(Duration::from_millis(5)) {
                    Ok(a) => answer(a, &on, None),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
                continue;
            };
            socket.set_nonblocking(false).unwrap();
            serve(Wire { socket, came: vec![], pipes: VecDeque::new() }, &mut on, &selected, manager, &asked);
            // a program that is gone hands out nothing
            if matches!(on, On::Source(..)) {
                on = On::Items(vec![]);
            }
        }
    });
    Desktop { at, ask }
}

fn answer(a: Ask, on: &On, w: Option<&Wire>) {
    match (a, on) {
        (Ask::Forms(tx), On::Items(i)) => tx.send(i.iter().map(|i| i.0.clone()).collect()).unwrap(),
        (Ask::Forms(tx), On::Source(_, f)) => tx.send(f.clone()).unwrap(),
        (Ask::Paste(form, tx), On::Items(i)) => drop(tx.send(i.iter().find(|i| i.0 == form).map(|i| i.1.clone()))),
        (Ask::Paste(form, tx), On::Source(id, _)) => {
            let (mut from, to) = std::io::pipe().unwrap();
            w.unwrap().send(*id, 0, &text(form), Some(to.as_raw_fd())).unwrap();
            drop(to);
            std::thread::spawn(move || {
                let mut all = vec![];
                from.read_to_end(&mut all).unwrap();
                let _ = tx.send(Some(all));
            });
        }
    }
}

fn serve(mut w: Wire, on: &mut On, selected: &[Item], manager: bool, asked: &Receiver<Ask>) {
    let (mut forms, mut made): (HashMap<u32, Vec<String>>, _) = (HashMap::new(), DISPLAY);
    loop {
        let m = match w.next(Instant::now() + Duration::from_millis(5)) {
            Ok(Some(m)) => m,
            // what the program sent comes first
            Ok(None) => {
                if let Ok(a) = asked.try_recv() {
                    answer(a, on, Some(&w));
                }
                continue;
            }
            Err(_) => return,
        };
        let id = read_number(&m.body, 0).unwrap_or(0);
        // KWin ends the connection where a new object's number does not follow the last one's
        let new = match (m.of, m.what) {
            (DISPLAY, _) | (MANAGER_ID, 0 | 1) => Some(id),
            (REGISTRY, 0) => read_text(&m.body, 4).and_then(|(_, next)| read_number(&m.body, next + 4)),
            _ => None,
        };
        if let Some(new) = new {
            assert_eq!(new, made + 1, "a number out of turn");
            made = new;
        }
        match (m.of, m.what) {
            (DISPLAY, 0) => w.send(id, 0, &number(0), None).unwrap(),
            (DISPLAY, 1) => for (n, what) in [(7, "wl_compositor"), (8, SEAT), (9, MANAGER)].into_iter().filter(|w| manager || w.1 != MANAGER) {
                w.send(REGISTRY, 0, &[number(n).to_vec(), text(what), number(1).to_vec()].concat(), None).unwrap();
            },
            (REGISTRY, 0) => {
                let (what, next) = read_text(&m.body, 4).unwrap();
                assert_eq!((id, read_number(&m.body, next + 4).unwrap()), if what == SEAT { (8, SEAT_ID) } else { (9, MANAGER_ID) });
                if what == SEAT {
                    // it says what it can, and its name
                    w.send(SEAT_ID, 0, &number(3), None).unwrap();
                }
            }
            (MANAGER_ID, 1) => {
                assert_eq!((id, read_number(&m.body, 4).unwrap()), (DEVICE, SEAT_ID));
                let clipboard = if let On::Items(i) = &*on { i.as_slice() } else { &[] };
                for (offer, what, all) in [(OFFER, 1, clipboard), (OFFER + 1, 3, selected)] {
                    if all.is_empty() {
                        w.send(DEVICE, what, &number(0), None).unwrap();
                        continue;
                    }
                    w.send(DEVICE, 0, &number(offer), None).unwrap();
                    for (f, _) in all {
                        w.send(offer, 0, &text(f), None).unwrap();
                    }
                    w.send(DEVICE, what, &number(offer), None).unwrap();
                }
            }
            (MANAGER_ID, 0) => drop(forms.insert(id, vec![])),
            (DEVICE, 0) => {
                if let On::Source(before, _) = on {
                    w.send(*before, 1, &[], None).unwrap();
                }
                *on = if id == 0 { On::Items(vec![]) } else { On::Source(id, forms[&id].clone()) };
            }
            (OFFER.., 0) => {
                let all = if m.of == OFFER { if let On::Items(i) = &*on { i.as_slice() } else { &[] } } else { selected };
                let form = read_text(&m.body, 0).unwrap().0;
                let data = all.iter().find(|i| i.0 == form).unwrap().1.clone();
                let pipe = w.pipes.pop_front().unwrap();
                std::thread::spawn(move || hand(pipe, &data));
            }
            (source, 0) => forms.get_mut(&source).unwrap().push(read_text(&m.body, 0).unwrap().0),
            other => panic!("not a question KWin knows: {other:?}"),
        }
    }
}

#[test]
fn the_selected_text_is_read_and_nothing_where_there_is_none() {
    let d = desktop(vec![], items(&[("text/html", b"<b>x</b>"), (TEXT[0], "it are late, 会".as_bytes())]), true);
    assert_eq!(selected(Some(&d.at)).unwrap(), "it are late, 会");
    let long = "a".repeat(select::MOST * 4 + 1);
    assert_eq!(selected(Some(&desktop(vec![], items(&[(TEXT[2], long.as_bytes())]), true).at)), Err(Unread::TooLong));
    assert_eq!(selected(Some(&desktop(items(&[(TEXT[0], b"copied")]), vec![], true).at)), Err(Unread::Nothing));
    assert_eq!(selected(Some(&desktop(vec![], items(&[("image/png", b"x")]), true).at)), Err(Unread::Nothing));
    assert!(matches!(selected(Some(&desktop(vec![], items(&[(TEXT[0], b"x")]), false).at)), Err(Unread::Failed(_))));
    assert!(matches!(selected(Some(Path::new("/nowhere"))), Err(Unread::Failed(_))));
}

#[test]
fn a_text_is_pasted_and_what_was_there_comes_back_in_every_form() {
    // the picture is larger than a pipe holds
    let picture: Vec<u8> = (0..3_000_000u32).map(|n| n as u8).collect();
    let d = desktop(items(&[(TEXT[0], b"mine"), ("text/html", b"<b>mine</b>"), ("image/png", &picture)]), vec![], true);
    let mut got = None;
    paste(Some(&d.at), "It is late, 会", &mut || {
        assert!(d.forms().contains(&"x-kde-passwordManagerHint".to_string()));
        got = Some(d.paste(TEXT[0]));
        Ok(())
    })
    .unwrap();
    assert_eq!(got.unwrap().recv().unwrap().unwrap(), "It is late, 会".as_bytes());
    assert_eq!(d.forms(), [TEXT[0], "text/html", "image/png"]);
    assert_eq!(d.paste(TEXT[0]).recv().unwrap().unwrap(), b"mine");
    assert_eq!(d.paste("text/html").recv().unwrap().unwrap(), b"<b>mine</b>");
    assert!(d.paste("image/png").recv().unwrap().unwrap() == picture);
}

#[test]
fn where_nothing_asks_for_it_nothing_was_written_and_an_empty_clipboard_is_empty_again() {
    let d = desktop(vec![], vec![], true);
    assert_eq!(paste(Some(&d.at), "It is late", &mut || Ok(())), Err(UNTAKEN.into()));
    assert!(d.forms().is_empty());
    let d = desktop(items(&[(TEXT[0], b"mine")]), vec![], true);
    assert_eq!(paste(Some(&d.at), "It is late", &mut || Err("locked".into())), Err("locked".into()));
    assert_eq!(d.paste(TEXT[0]).recv().unwrap().unwrap(), b"mine");
}

#[test]
fn what_is_too_large_to_be_put_back_is_left_where_it_is() {
    let d = desktop(items(&[("image/png", &vec![7; MOST + 1])]), vec![], true);
    assert_eq!(paste(Some(&d.at), "It is late", &mut || panic!("pasted")), Err(LARGE.into()));
}
