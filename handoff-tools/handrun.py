# handrun.py <tree>: a throwaway way into the real app with a real local library (never committed)
import sys
p=sys.argv[1]+'/app/tauri/src/doortest.rs'; t=open(p).read()
def r(a,b):
    global t
    assert t.count(a)==1,a; t=t.replace(a,b)
r('''pub fn start() {
''','''pub fn start() {
    if std::env::var_os("HANDRUN_DIR").is_some() {
        ON.store(true, Ordering::SeqCst);
        commonty_git::local_only();
        commonty_app_device::signin::stand_in("controlUrl", "http://127.0.0.1:9");
        return;
    }
''')
r('''    let storage = dir.join(commonty_app_device::device::STORAGE);
    let keys''','''    let hand = std::env::var_os("HANDRUN_DIR").map(std::path::PathBuf::from);
    let dir = hand.as_deref().unwrap_or(dir);
    let storage = dir.join(commonty_app_device::device::STORAGE);
    if hand.is_none() || !storage.exists() {
    let keys''')
r('''    commonty_app_device::signin::write_bound(dir, &bound).unwrap_or_else(|e| fail(e));
''','''    commonty_app_device::signin::write_bound(dir, &bound).unwrap_or_else(|e| fail(e));
    }
''')
r('''    let first = open();
    first.unlock_now(Some(PIN), &|_| Ok(())).unwrap_or_else(|e| fail(format!("the first unlock: {e}")));
''','''    let first = open();
    first.unlock_now(Some(PIN), &|_| Ok(())).unwrap_or_else(|e| fail(format!("the first unlock: {e}")));
    if hand.is_some() {
        use commonty_app_movies::movies::MoviesExt;
        if let Some(f) = std::env::var_os("HANDRUN_FILES") {
            let files = std::env::split_paths(&f).collect();
            let plan = first.movies_import_picked(files, false).unwrap_or_else(|e| fail(e));
            let titles: Vec<Value> = plan["plan"].as_array().cloned().unwrap_or_default();
            first.movies_import_run(&json!({ "titles": titles })).unwrap_or_else(|e| fail(e));
            eprintln!("handrun: {}", first.movies_import_state());
        }
        return first;
    }
''')
r('''    if !on() {
        return;
    }
''','''    if !on() || std::env::var_os("HANDRUN_DIR").is_some() {
        return;
    }
''')
open(p,'w').write(t)
