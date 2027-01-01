//! What runs as the system: it waits at its pipe for the person it was set up
//! for, and gives each connection one adapter. It reads no file but its
//! driver, opens no connection, and ends when nobody has asked for a while.
mod ip;
mod names;
mod wintun;

use commonty_adapter::pipe::{hear, wide, Door, NAME};
use commonty_adapter::place::{folder, whose, SERVICE};
use commonty_adapter::{carry, Plan, READY, REFUSED};
use std::io::Write;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinSet;
use windows::core::PWSTR;
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
use windows::Win32::System::Services::*;

/// networks at once
const MOST: usize = 32;
const IDLE: Duration = Duration::from_secs(60);

static STOP: OnceLock<Arc<Notify>> = OnceLock::new();

fn stop() -> Arc<Notify> {
    STOP.get_or_init(Default::default).clone()
}

/// A line in the service's own log, begun anew at each start
fn log(what: &str) {
    static LOG: OnceLock<Option<std::fs::File>> = OnceLock::new();
    let f = LOG.get_or_init(|| std::fs::File::create(folder().ok()?.join("log.txt")).ok());
    if let Some(mut f) = f.as_ref() {
        let _ = writeln!(f, "{what}");
    }
}

pub fn run() -> Result<(), String> {
    let mut name = wide(SERVICE);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(main) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: a table that ends in an empty entry, and outlives the call
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.map_err(|e| e.message())
}

unsafe extern "system" fn asked(control: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            stop().notify_one();
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

unsafe extern "system" fn main(_: u32, _: *mut PWSTR) {
    let name = wide(SERVICE);
    // SAFETY: a name that ends in 0, and a handler that is never taken away
    let Ok(h) = (unsafe { RegisterServiceCtrlHandlerExW(windows::core::PCWSTR(name.as_ptr()), Some(asked), None) }) else { return };
    let say = |state, code| {
        let s = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
            dwWin32ExitCode: code,
            ..Default::default()
        };
        // SAFETY: the handle lasts as long as the program
        let _ = unsafe { SetServiceStatus(h, &s) };
    };
    say(SERVICE_RUNNING, 0);
    let done = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string()).and_then(|rt| rt.block_on(serve()));
    if let Err(e) = &done {
        log(e);
    }
    say(SERVICE_STOPPED, if done.is_ok() { 0 } else { 1 });
}

/// The rule for names and the driver taken away, with the service stopped
pub fn clean() -> Result<(), String> {
    names::set(&[]);
    if folder()?.join(commonty_adapter::place::DLL).exists() {
        wintun::delete_driver();
    }
    Ok(())
}

async fn serve() -> Result<(), String> {
    // left by one that was killed
    names::set(&[]);
    let who = whose().map_err(|e| e.to_string())?.ok_or("it is set up for nobody")?;
    let mut door = Door::open(NAME, &who).map_err(|e| format!("the pipe: {e}"))?;
    let ends = stop();
    let (room, mut all) = (Arc::new(Semaphore::new(MOST)), JoinSet::new());
    loop {
        tokio::select! {
            s = door.accept() => match s {
                Ok(s) => match room.clone().try_acquire_owned() {
                    Ok(one) => {
                        all.spawn(async move {
                            let _one = one;
                            if let Err(e) = session(s).await {
                                log(&e);
                            }
                        });
                    }
                    Err(_) => log("too many networks at once"),
                },
                Err(e) => {
                    log(&format!("the pipe: {e}"));
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            },
            Some(_) = all.join_next() => {}
            _ = ends.notified() => break,
            _ = tokio::time::sleep(IDLE), if all.is_empty() => break,
        }
    }
    drop(door);
    // each one's adapter goes with it
    all.shutdown().await;
    names::set(&[]);
    Ok(())
}

async fn session(mut s: NamedPipeServer) -> Result<(), String> {
    let asked = Plan::asked(&hear(&mut s).await.map_err(|e| format!("a hello: {e}"))?);
    let made = match asked {
        Ok(p) => tokio::task::spawn_blocking(move || wintun::Adapter::make(p)).await.map_err(|e| e.to_string())?.map_err(|e| (REFUSED, e)),
        Err(code) => Err((code, "a hello that asks for something else".into())),
    };
    let (a, from) = match made {
        Ok(a) => a,
        Err((code, e)) => {
            let _ = s.write_u8(code).await;
            let _ = s.flush().await;
            // taken before the pipe is closed
            let _ = tokio::time::timeout(Duration::from_secs(2), s.readable()).await;
            return Err(e);
        }
    };
    let _names = names::Answered::by(a.plan.dns());
    s.write_u8(READY).await.map_err(|e| e.to_string())?;
    match carry(s, from, |p| a.send(&p)).await {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(format!("a connection ended: {e}")),
        _ => Ok(()),
    }
}
