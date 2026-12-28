//! The NAS on the network
use crate::folders::Folders;
use crate::join::Relays;
use crate::serve::{Candidate, Nas};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{Transport, Trust};
use std::sync::Arc;
use std::time::Duration;

async fn bind(secret: [u8; 32], trust: Arc<dyn Trust>, alpn: &[u8], relays: &Relays, token: Option<String>) -> Option<Arc<IrohTransport>> {
    let mut c = Config::new(secret, trust);
    c.alpns = vec![alpn.to_vec()];
    c.relays = relays.urls.clone();
    c.pinned = relays.specs();
    c.relay_token = token;
    IrohTransport::bind(c).await.map_err(|e| eprintln!("The network did not start: {e}")).ok()
}

/// Waits on our relays with the joining key until it is let in, or the text
/// has run out
pub async fn join(c: &mut Candidate, folders: &Folders, name: &str) {
    let Some(t) = bind(c.secret(), c.owners.clone(), crate::join::ALPN, c.relays(), Some(c.token())).await else { return };
    println!("Waiting for Commonty. This NAS's code: {}", c.code());
    let left = Duration::from_secs(c.until().saturating_sub(crate::now()));
    match tokio::time::timeout(left, c.serve(&*t, folders, name)).await {
        Ok(Ok(())) => println!("This NAS is let in."),
        Ok(Err(e)) => eprintln!("{e}"),
        Err(_) => {}
    }
    t.close().await;
}

/// Serves until it is taken away
pub async fn serve(n: Arc<Nas>) {
    let Some(secret) = n.secret() else { return };
    let mut shown = (n.token(), n.relays());
    let Some(t) = bind(secret, n.owners.clone(), crate::proto::ALPN, &shown.1, shown.0.clone()).await else { return };
    println!("Commonty is running.");
    let serving = n.serve(&*t);
    tokio::pin!(serving);
    loop {
        tokio::select! {
            _ = &mut serving => break,
            _ = n.changed.notified() => {}
            // a word that ran out is not shown
            _ = tokio::time::sleep(Duration::from_secs(3600)) => {}
        }
        if n.secret().is_none() {
            println!("This NAS was taken away.");
            // the answer on its way
            tokio::time::sleep(Duration::from_secs(2)).await;
            break;
        }
        let now = (n.token(), n.relays());
        if now.0 != shown.0 {
            t.set_token(now.0.clone()).await;
        }
        if now.1 != shown.1 {
            let _ = t.set_relays(&now.1.urls).await;
            let _ = t.set_pinned(&now.1.specs()).await;
        }
        shown = now;
    }
    t.close().await;
}
