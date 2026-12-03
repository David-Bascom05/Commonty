use commonty_storage::boxes::PieceStore;
use commonty_storage::cli::main_with;
use commonty_storage::keys::Keys;
use commonty_storage_net::config::{owner_signer, place_id};
use commonty_storage_net::remote::{parse_spec, RemoteStore};
use std::process::ExitCode;
use std::sync::Arc;

// The owner's command: boxes may be directories or, written
// "net:<box key>?direct=<url>&relay=<url>", boxes on the network.
fn main() -> ExitCode {
    let _ = rustls::crypto::ring::default_provider().install_default();
    main_with(&|spec: &str, keys: &Keys| {
        let (key, routes) = parse_spec(spec)?;
        let store: Arc<dyn PieceStore> =
            Arc::new(RemoteStore::new(key, owner_signer(keys), routes));
        Some(Ok((place_id(&key), store)))
    })
}
