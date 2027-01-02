//! For the apps' tests (feature `testing`): a model made up by hand, a few
//! kilobytes that know red, green and blue, run in the engine's own process.
use commonty_ai_device::worker;
use commonty_ai_runtime::list::ModelFile;
use commonty_ai_runtime::store::Store;
use commonty_looks::models::Files;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

const ENGINE: &str = "COMMONTY_TEST_LOOKS";

/// All that a test called `the_engine` has in it: the process of the others. Run with the rest it does nothing
pub fn engine() {
    if std::env::var_os(ENGINE).is_some() {
        let mut out = std::fs::OpenOptions::new().write(true).open("/dev/fd/3").expect("the way out");
        std::process::exit(worker::serve_to(&mut out));
    }
}

/// From here on the model's processes are this test program, at its test `engine`
pub fn runs_as(engine: &'static str) {
    let _ = worker::INSTEAD.set(Arc::new(move || {
        let mut c = Command::new("sh");
        c.args(["-c", "exec \"$0\" \"$@\" 3>&1 1>&2"]).arg(std::env::current_exe().expect("this program"));
        c.args(["--exact", engine, "--nocapture"]).env(ENGINE, "1");
        c
    }));
}

/// The made-up model is the one there is, and is on the device at `dir`
pub fn made_up(dir: &Path, engine: &'static str) {
    runs_as(engine);
    let at = dir.join("made-up");
    std::fs::create_dir_all(&at).expect("a folder");
    let (p, w) = commonty_looks::made_up::model(&at);
    let file = |p: &Path| {
        let b = std::fs::read(p).expect("the model");
        ModelFile { quant: "t".into(), url: p.display().to_string(), sha256: commonty_ai_runtime::sha256_hex(&b), size: b.len() as u64, projector: None }
    };
    let (pictures, words) = (file(&p), file(&w));
    let store = Store::new(&dir.join("models")).expect("a place for models");
    for (f, at) in [(&pictures, &p), (&words, &w)] {
        store.receive(f, &mut std::fs::File::open(at).expect("the model"), &mut |_| ()).expect("kept");
    }
    let _ = crate::INSTEAD.set(Files { pictures, words, wide: 32 });
}
