//! The container's program: waits to be let in, then serves.
//! COMMONTY_JOIN the text, COMMONTY_NAME what it is called,
//! /data what it keeps, /folders the folders it was given.
#[cfg(not(unix))]
fn main() {
    eprintln!("Commonty for NAS runs on Linux");
}

#[cfg(unix)]
#[tokio::main]
async fn main() {
    use commonty_nas::folders::Folders;
    use commonty_nas::run;
    use commonty_nas::serve::{start, Next};
    let at = |name: &str, or: &str| std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or(or.into());
    let (data, folders) = (at("COMMONTY_DATA", "/data"), at("COMMONTY_FOLDERS", "/folders"));
    let (text, name) = (std::env::var("COMMONTY_JOIN").ok(), at("COMMONTY_NAME", "NAS"));
    let run = async {
        loop {
            match start(data.as_ref(), Folders::new(&folders), text.as_deref()) {
                Ok(Next::Join(mut c)) => run::join(&mut c, &Folders::new(&folders), &name).await,
                Ok(Next::Serve(n)) => run::serve(n).await,
                Ok(Next::Wait(why)) => {
                    println!("{why}");
                    std::future::pending::<()>().await;
                }
                Err(e) => eprintln!("{e}"),
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
    };
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signals");
    tokio::select! {
        _ = run => {}
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}
