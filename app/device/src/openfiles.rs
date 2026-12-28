//! How many files this process and those it starts may have open. A service of
//! systemd's may have 1024 unless it asks for more, and a page's threads take
//! one each: at the limit the page's process ends itself

/// Enough for any page; not all a system may allow (a million), which some
/// programs count through as they start
#[cfg(target_os = "linux")]
const ENOUGH: libc::rlim_t = 65_536;

/// Raised to what the system lets this process ask for, once, before the
/// window's processes begin: they take it over
#[cfg(target_os = "linux")]
pub fn raise() {
    let mut l = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // both calls only read or write `l`
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) } != 0 {
        return;
    }
    let most = l.rlim_max.min(ENOUGH);
    if l.rlim_cur < most {
        l.rlim_cur = most;
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &l) } != 0 {
            eprintln!("open files stay limited: {}", std::io::Error::last_os_error());
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn raise() {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn a_process_started_after_it_may_open_as_many() {
        super::raise();
        let said = std::process::Command::new("sh").args(["-c", "ulimit -Sn; ulimit -Hn"]).output().unwrap();
        let n: Vec<u64> = String::from_utf8(said.stdout).unwrap().lines().map(|l| l.parse().unwrap_or(u64::MAX)).collect();
        assert!(n[0] >= n[1].min(super::ENOUGH), "{n:?}");
    }
}
