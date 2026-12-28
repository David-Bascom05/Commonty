//! A box on an ordinary machine, for tests only (tests/android/photos.sh): the
//! piece server on a folder, for the members of a made-up fleet's users
//! service, reached over http on the same network.
//!
//!   commonty-box-local <listen> <folder> <users url> <fleet owner> <admin key> <reached at>
//!       prints the box as an app's test-fleet.json names it, then serves
use commonty_storage::boxes::DirStore;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::removed::{RootGate, UsersLog};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::direct;
use ed25519_dalek::SigningKey;
use std::path::Path;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [listen, folder, users, owner, admin, reached] = args.as_slice() else {
        return Err("commonty-box-local <listen> <folder> <users url> <fleet owner> <admin key> <reached at>".into());
    };
    let owner: [u8; 32] = hex::decode(owner).ok().and_then(|b| b.try_into().ok()).ok_or("a fleet owner is 64 hex digits")?;
    // no box's key: a test's
    let key = SigningKey::from_bytes(&[77; 32]);
    let me = key.verifying_key().to_bytes();
    let disk = Arc::new(DirStore::create(Path::new(folder)).map_err(|e| e.to_string())?);
    let log = UsersLog::new(users, owner, vec![admin.clone()]);
    let server = PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30)
        .with_roots(Arc::new(RootGate::new(Box::new(log), 1)))
        .uploads_on_a_disk_of(500 << 20, 1000 << 20);
    let listener = tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("{listen}: {e}"))?;
    let path = spec(&me, &[Route::Direct(format!("http://{reached}"))]);
    println!("{}", serde_json::json!({ "place": place_id(&me).to_string(), "path": path, "name": "test box" }));
    direct(listener, Arc::new(server), key).await.map_err(|e| e.to_string())
}
