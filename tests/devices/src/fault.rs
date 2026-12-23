//! A door in front of a service, for what a bad network does to a device: the
//! next `refuse` requests for a path answered 503 and dropped, all others
//! passed through, and those for that path the service accepted counted

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct Door {
    pub url: String,
    refuse: Arc<Mutex<(String, usize)>>,
    refused: Arc<AtomicUsize>,
    taken: Arc<AtomicUsize>,
}

impl Door {
    pub fn to(service: String) -> Door {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the door");
        let url = format!("http://{}", listener.local_addr().unwrap());
        let refuse = Arc::new(Mutex::new((String::new(), 0)));
        let refused = Arc::new(AtomicUsize::new(0));
        let taken = Arc::new(AtomicUsize::new(0));
        let shared = (refuse.clone(), refused.clone(), taken.clone());
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let (service, shared) = (service.clone(), shared.clone());
                std::thread::spawn(move || pass(client, &service, shared));
            }
        });
        Door { url, refuse, refused, taken }
    }

    pub fn refuse_next(&self, path: &str, n: usize) {
        *self.refuse.lock().unwrap() = (path.to_string(), n);
    }

    pub fn refused(&self) -> usize {
        self.refused.load(Ordering::SeqCst)
    }

    /// How many requests for the watched path the service answered 200
    pub fn taken(&self) -> usize {
        self.taken.load(Ordering::SeqCst)
    }
}

type Counts = (Arc<Mutex<(String, usize)>>, Arc<AtomicUsize>, Arc<AtomicUsize>);

// one connection, request by request (a client keeps it for several)
fn pass(mut client: TcpStream, service: &str, (refuse, refused, taken): Counts) {
    let Ok(mut server) = TcpStream::connect(service) else { return };
    let (Ok(mut to_client), Ok(mut from_server)) = (client.try_clone(), server.try_clone()) else { return };
    let watched = Arc::new(AtomicBool::new(false));
    let answering = watched.clone();
    std::thread::spawn(move || {
        let mut chunk = [0; 16 * 1024];
        while let Ok(n @ 1..) = from_server.read(&mut chunk) {
            if chunk.starts_with(b"HTTP/1.") && answering.swap(false, Ordering::SeqCst) && chunk[..n].get(9..12) == Some(b"200") {
                taken.fetch_add(1, Ordering::SeqCst);
            }
            if to_client.write_all(&chunk[..n]).is_err() {
                break;
            }
        }
        let _ = to_client.shutdown(std::net::Shutdown::Write);
    });
    let mut chunk = [0; 16 * 1024];
    while let Ok(n @ 1..) = client.read(&mut chunk) {
        let line = String::from_utf8_lossy(&chunk[..n.min(512)]);
        let mut words = line.split_whitespace();
        if matches!(words.next(), Some("GET" | "POST" | "PUT")) {
            let mut left = refuse.lock().unwrap();
            if !left.0.is_empty() && words.next().is_some_and(|path| path.starts_with(&left.0)) {
                if left.1 > 0 {
                    left.1 -= 1;
                    refused.fetch_add(1, Ordering::SeqCst);
                    let _ = client.write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                    let _ = client.shutdown(std::net::Shutdown::Both);
                    break;
                }
                watched.store(true, Ordering::SeqCst);
            }
        }
        if server.write_all(&chunk[..n]).is_err() {
            break;
        }
    }
    let _ = server.shutdown(std::net::Shutdown::Write);
}

