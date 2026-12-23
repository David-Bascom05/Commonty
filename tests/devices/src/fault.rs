//! A door in front of a service, for what a bad network does to a device: the
//! next `refuse` requests for a path answered 503 and dropped, all others
//! passed through

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct Door {
    pub url: String,
    refuse: Arc<Mutex<(String, usize)>>,
    refused: Arc<AtomicUsize>,
}

impl Door {
    pub fn to(service: String) -> Door {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the door");
        let url = format!("http://{}", listener.local_addr().unwrap());
        let refuse = Arc::new(Mutex::new((String::new(), 0)));
        let refused = Arc::new(AtomicUsize::new(0));
        let (left, count) = (refuse.clone(), refused.clone());
        std::thread::spawn(move || {
            for mut client in listener.incoming().flatten() {
                let mut head = [0; 4096];
                let Ok(n) = client.peek(&mut head) else { continue };
                let refusing = {
                    let mut left = left.lock().unwrap();
                    let line = String::from_utf8_lossy(&head[..n]);
                    let hit = left.1 > 0 && line.split_whitespace().nth(1).is_some_and(|path| path.starts_with(&left.0));
                    left.1 -= usize::from(hit);
                    hit
                };
                if refusing {
                    count.fetch_add(1, Ordering::SeqCst);
                    let _ = client.read(&mut head);
                    let _ = client.write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                    continue;
                }
                let service = service.clone();
                std::thread::spawn(move || {
                    let Ok(server) = TcpStream::connect(service) else { return };
                    let (Ok(mut from_client), Ok(mut to_server)) = (client.try_clone(), server.try_clone()) else { return };
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from_client, &mut to_server);
                        let _ = to_server.shutdown(std::net::Shutdown::Write);
                    });
                    let (mut server, mut client) = (server, client);
                    let _ = std::io::copy(&mut server, &mut client);
                    let _ = client.shutdown(std::net::Shutdown::Write);
                });
            }
        });
        Door { url, refuse, refused }
    }

    pub fn refuse_next(&self, path: &str, n: usize) {
        *self.refuse.lock().unwrap() = (path.to_string(), n);
    }

    pub fn refused(&self) -> usize {
        self.refused.load(Ordering::SeqCst)
    }
}
