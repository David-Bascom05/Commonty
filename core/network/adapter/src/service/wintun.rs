//! WireGuard's Wintun, by the functions of its `wintun.h` and nothing else:
//! an adapter whose packets this program takes and gives
use super::{ip, setup};
use commonty_adapter::pipe::wide;
use commonty_adapter::{Plan, MTU};
use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::mem::transmute;
use std::sync::OnceLock;
use tokio::sync::mpsc;
use windows::core::{s, BOOL, GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, GetLastError, ERROR_NO_MORE_ITEMS, HANDLE, HMODULE, WAIT_OBJECT_0};
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};

/// wintun.dll of 0.14.1 for x86_64, as it lies in the zip that
/// `core/network/adapter/wintun.sh` fetches
pub const DLL_SHA256: &str = "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce";
pub const DLL: &str = "wintun.dll";
const RING: u32 = 8 << 20;

type Handle = *mut c_void;

// as wintun.h has them
type Create = unsafe extern "system" fn(PCWSTR, PCWSTR, *const GUID) -> Handle;
type Close = unsafe extern "system" fn(Handle);
type Luid = unsafe extern "system" fn(Handle, *mut NET_LUID_LH);
type DeleteDriver = unsafe extern "system" fn() -> BOOL;
type Start = unsafe extern "system" fn(Handle, u32) -> Handle;
type End = unsafe extern "system" fn(Handle);
type Wait = unsafe extern "system" fn(Handle) -> HANDLE;
type Receive = unsafe extern "system" fn(Handle, *mut u32) -> *mut u8;
type Release = unsafe extern "system" fn(Handle, *const u8);
type Allocate = unsafe extern "system" fn(Handle, u32) -> *mut u8;
type SendPacket = unsafe extern "system" fn(Handle, *const u8);

struct Dll {
    module: isize,
    create: Create,
    close: Close,
    luid: Luid,
    delete_driver: DeleteDriver,
    start: Start,
    end: End,
    wait: Wait,
    receive: Receive,
    release: Release,
    allocate: Allocate,
    send: SendPacket,
}

pub fn is_the_one(b: &[u8]) -> bool {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect::<String>() == DLL_SHA256
}

fn dll() -> Result<&'static Dll, String> {
    static D: OnceLock<Result<Dll, String>> = OnceLock::new();
    D.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn load() -> Result<Dll, String> {
    let at = setup::folder()?.join(DLL);
    if !std::fs::read(&at).is_ok_and(|b| is_the_one(&b)) {
        return Err("wintun.dll is not the one it should be".into());
    }
    let n = wide(&at);
    // SAFETY: the very file checked, in a folder only administrators change;
    // it is unloaded by `delete_driver` alone, and each function has the type wintun.h gives it
    unsafe {
        let m = LoadLibraryExW(PCWSTR(n.as_ptr()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| e.message())?;
        let f = |name: PCSTR| of(m, name);
        Ok(Dll {
            module: m.0 as isize,
            create: transmute::<Function, Create>(f(s!("WintunCreateAdapter"))?),
            close: transmute::<Function, Close>(f(s!("WintunCloseAdapter"))?),
            luid: transmute::<Function, Luid>(f(s!("WintunGetAdapterLUID"))?),
            delete_driver: transmute::<Function, DeleteDriver>(f(s!("WintunDeleteDriver"))?),
            start: transmute::<Function, Start>(f(s!("WintunStartSession"))?),
            end: transmute::<Function, End>(f(s!("WintunEndSession"))?),
            wait: transmute::<Function, Wait>(f(s!("WintunGetReadWaitEvent"))?),
            receive: transmute::<Function, Receive>(f(s!("WintunReceivePacket"))?),
            release: transmute::<Function, Release>(f(s!("WintunReleaseReceivePacket"))?),
            allocate: transmute::<Function, Allocate>(f(s!("WintunAllocateSendPacket"))?),
            send: transmute::<Function, SendPacket>(f(s!("WintunSendPacket"))?),
        })
    }
}

type Function = unsafe extern "system" fn() -> isize;

fn of(m: HMODULE, name: PCSTR) -> Result<Function, String> {
    // SAFETY: a loaded library, and a name that ends in 0
    unsafe { GetProcAddress(m, name) }.ok_or_else(|| "wintun.dll lacks a function".into())
}

/// The driver taken out, unless another program has an adapter of it, and
/// the file let go. For the removal, which makes no adapter
pub fn delete_driver() {
    if let Ok(d) = load() {
        // SAFETY: loaded here, and nothing of it is used after
        unsafe {
            let _ = (d.delete_driver)();
            let _ = FreeLibrary(HMODULE(d.module as *mut _));
        }
    }
}

// wintun.h: a session and its event may be used from several threads
#[derive(Clone, Copy)]
struct Session(Handle);
unsafe impl Send for Session {}
unsafe impl Sync for Session {}

#[derive(Clone, Copy)]
struct Event(HANDLE);
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

/// One network's adapter, with its addresses and routes; gone when dropped
pub struct Adapter {
    pub plan: Plan,
    dll: &'static Dll,
    adapter: Session,
    session: Option<Session>,
    ends: Event,
    reader: Option<std::thread::JoinHandle<()>>,
}

fn why(what: &str) -> String {
    // SAFETY: reads this thread's last error
    format!("{what}: {}", windows::core::Error::from_hresult(unsafe { GetLastError() }.to_hresult()).message())
}

// the same for a network each time, so that Windows knows it again
fn guid(p: &Plan) -> GUID {
    let mut h = Sha256::new();
    h.update(b"commonty network adapter v1\0");
    h.update(p.range6().octets());
    let mut b = [0; 16];
    b.copy_from_slice(&h.finalize()[..16]);
    GUID::from_u128(u128::from_be_bytes(b))
}

impl Adapter {
    /// The adapter, and the packets Windows gives it
    pub fn make(plan: Plan) -> Result<(Adapter, mpsc::Receiver<Vec<u8>>), String> {
        let dll = dll()?;
        let (name, kind) = (wide(plan.name()), wide("Commonty"));
        // SAFETY: strings that end in 0; what is made is closed by `Drop`
        let mut a = unsafe {
            let adapter = (dll.create)(PCWSTR(name.as_ptr()), PCWSTR(kind.as_ptr()), &guid(&plan));
            if adapter.is_null() {
                return Err(why("no adapter"));
            }
            let ends = CreateEventW(None, true, false, None);
            let Ok(ends) = ends else {
                (dll.close)(adapter);
                return Err(why("no event"));
            };
            Adapter { plan, dll, adapter: Session(adapter), session: None, ends: Event(ends), reader: None }
        };
        let mut luid = NET_LUID_LH::default();
        // SAFETY: an open adapter, and room for its number
        unsafe { (dll.luid)(adapter_of(&a), &mut luid) };
        ip::set(luid, &plan)?;
        // SAFETY: an open adapter
        let session = Session(unsafe { (dll.start)(adapter_of(&a), RING) });
        if session.0.is_null() {
            return Err(why("no session"));
        }
        a.session = Some(session);
        let (tx, rx) = mpsc::channel(1024);
        let ends = a.ends;
        a.reader = Some(std::thread::spawn(move || read(dll, session, ends, plan, tx)));
        Ok((a, rx))
    }

    /// A packet for this computer. One that is not from its network is
    /// dropped, as is one that finds the adapter's ring full
    pub fn send(&self, p: &[u8]) {
        let Some(s) = self.session else { return };
        if p.len() > MTU || !self.plan.may_arrive(p) {
            return;
        }
        // SAFETY: an open session gives room for exactly this many bytes
        unsafe {
            let to = (self.dll.allocate)(s.0, p.len() as u32);
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(p.as_ptr(), to, p.len());
                (self.dll.send)(s.0, to);
            }
        }
    }
}

fn adapter_of(a: &Adapter) -> Handle {
    a.adapter.0
}

fn read(dll: &Dll, s: Session, ends: Event, plan: Plan, tx: mpsc::Sender<Vec<u8>>) {
    // SAFETY: the session is open until this thread has ended (`Drop`); each
    // packet is read before it is given back
    unsafe {
        let wait = [ends.0, (dll.wait)(s.0)];
        loop {
            let mut n = 0;
            let p = (dll.receive)(s.0, &mut n);
            if p.is_null() {
                if GetLastError() != ERROR_NO_MORE_ITEMS || WaitForMultipleObjects(&wait, false, INFINITE) == WAIT_OBJECT_0 {
                    return;
                }
                continue;
            }
            let b = std::slice::from_raw_parts(p, n as usize);
            let took = (b.len() <= MTU && plan.may_leave(b)).then(|| b.to_vec());
            (dll.release)(s.0, p);
            // a full queue drops, as a network does
            if took.is_some_and(|b| matches!(tx.try_send(b), Err(mpsc::error::TrySendError::Closed(_)))) {
                return;
            }
        }
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        // SAFETY: each once, the reader ended before its session, that before
        // its adapter
        unsafe {
            let _ = SetEvent(self.ends.0);
            if let Some(t) = self.reader.take() {
                let _ = t.join();
            }
            if let Some(s) = self.session.take() {
                (self.dll.end)(s.0);
            }
            (self.dll.close)(self.adapter.0);
            let _ = CloseHandle(self.ends.0);
        }
    }
}
