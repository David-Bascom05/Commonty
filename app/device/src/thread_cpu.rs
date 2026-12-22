//! This thread's time on a CPU, for tests that bound how long work takes: a
//! busy machine does not stretch it, where the wall clock also counts every
//! moment the thread waited for a CPU (the device's tests, Photos' end to end)
#[cfg(unix)]
pub fn now() -> std::time::Duration {
    use std::ffi::{c_int, c_long};
    #[repr(C)]
    struct Timespec {
        sec: c_long,
        nsec: c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: c_int, at: *mut Timespec) -> c_int;
    }
    // CLOCK_THREAD_CPUTIME_ID
    #[cfg(target_os = "macos")]
    const CLOCK: c_int = 16;
    #[cfg(not(target_os = "macos"))]
    const CLOCK: c_int = 3;
    let mut at = Timespec { sec: 0, nsec: 0 };
    // fills `at` and nothing else
    assert_eq!(unsafe { clock_gettime(CLOCK, &mut at) }, 0, "no thread CPU clock");
    std::time::Duration::new(at.sec as u64, at.nsec as u32)
}

#[cfg(windows)]
pub fn now() -> std::time::Duration {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn GetThreadTimes(thread: *mut c_void, created: *mut FileTime, exited: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
    // fills the four times and nothing else; the pseudo-handle needs no closing
    assert_ne!(unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) }, 0, "no thread times");
    let ticks = |t: &FileTime| (u64::from(t.high) << 32) | u64::from(t.low);
    // in 100 ns ticks
    std::time::Duration::from_nanos((ticks(&k) + ticks(&u)) * 100)
}
