//! The app's side: a network's packets by the service, set up once with an
//! administrator's word, which Windows asks for
use crate::pipe::{self, connect, os, wide};
use crate::place::{anothers, SERVICE};
use crate::{Plan, OTHER_VERSION, READY};
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::NamedPipeClient;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, StartServiceW, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_START,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// What Windows asks an administrator about, beside the app
pub const SETUP: &str = "commonty-network-setup.exe";

#[derive(Debug)]
pub enum Why {
    /// not set up for this person, or by another version of the app
    NotSetUp,
    Failed(String),
}

impl From<io::Error> for Why {
    fn from(e: io::Error) -> Why {
        Why::Failed(e.to_string())
    }
}

/// A handle to the service manager or a service, closed when it goes
pub struct Service(pub SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: opened by the system for this one owner
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn start() -> Result<(), Why> {
    const DENIED: i32 = 5;
    const RUNNING: i32 = 1056;
    const NONE: i32 = 1060;
    // SAFETY: strings that end in 0; each handle is closed by its owner
    let r = unsafe {
        (|| {
            let m = Service(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)?);
            let s = Service(OpenServiceW(m.0, PCWSTR(wide(SERVICE).as_ptr()), SERVICE_START | SERVICE_QUERY_STATUS)?);
            StartServiceW(s.0, None)
        })()
    };
    match r.map_err(os) {
        Ok(()) => Ok(()),
        Err(e) => match e.raw_os_error() {
            Some(RUNNING) => Ok(()),
            Some(NONE | DENIED) => Err(Why::NotSetUp),
            _ => Err(e.into()),
        },
    }
}

/// The connection that is this network on this computer: it lasts as long as
/// the connection does. Packets by `crate::carry`
pub async fn join(plan: &Plan) -> Result<NamedPipeClient, Why> {
    let mut why = Why::Failed("the network service does not answer".into());
    // the service ends when it has nothing to do, perhaps just now
    for _ in 0..3 {
        start()?;
        let r = tokio::time::timeout(Duration::from_secs(20), ask(plan)).await;
        match r {
            Ok(Ok((s, READY))) => return Ok(s),
            Ok(Ok((_, OTHER_VERSION))) => return Err(Why::NotSetUp),
            Ok(Ok(_)) => return Err(Why::Failed("the network service refused".into())),
            Ok(Err(e)) if e.kind() == io::ErrorKind::PermissionDenied => return Err(e.into()),
            Ok(Err(e)) => why = e.into(),
            Err(_) => {}
        }
    }
    Err(why)
}

async fn ask(plan: &Plan) -> io::Result<(NamedPipeClient, u8)> {
    let mut s = loop {
        match connect(pipe::NAME, pipe::SYSTEM).await {
            // it is starting
            Err(e) if e.kind() == io::ErrorKind::NotFound => tokio::time::sleep(Duration::from_millis(100)).await,
            r => break r?,
        }
    };
    s.write_all(&plan.hello()).await?;
    let said = s.read_u8().await?;
    Ok((s, said))
}

/// Why it was not set up
#[derive(Debug, PartialEq, Eq)]
pub enum Not {
    /// it is another person's of this computer; no administrator was asked
    Anothers,
    /// the administrator said no, or it failed
    Done(String),
}

/// Sets the service up for this person: Windows asks for an administrator
pub fn set_up() -> Result<(), Not> {
    let who = pipe::me().map_err(|e| Not::Done(e.to_string()))?;
    match anothers(&who) {
        Ok(false) => elevated(&format!("install {who}")).map_err(Not::Done),
        Ok(true) => Err(Not::Anothers),
        Err(e) => Err(Not::Done(e.to_string())),
    }
}

/// Takes it away again, if it is there
pub fn remove() -> Result<(), String> {
    match start() {
        Err(Why::NotSetUp) => Ok(()),
        _ => elevated(&format!("remove {}", pipe::me().map_err(|e| e.to_string())?)),
    }
}

// the program that lies beside this one
fn program() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(SETUP))
}

fn elevated(args: &str) -> Result<(), String> {
    let (exe, args) = (wide(program().map_err(|e| e.to_string())?), wide(args));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call; the process handle is closed once
    unsafe {
        ShellExecuteExW(&mut i).map_err(|e| e.message())?;
        let mut code = 1;
        let ended = WaitForSingleObject(i.hProcess, INFINITE) == WAIT_OBJECT_0 && GetExitCodeProcess(i.hProcess, &mut code).is_ok();
        let _ = CloseHandle(i.hProcess);
        if ended && code == 0 { Ok(()) } else { Err("an administrator did not allow it, or it failed".into()) }
    }
}
