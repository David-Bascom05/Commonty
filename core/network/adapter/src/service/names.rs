//! Names under `.internal` go to the networks' own answerers, and no other
//! name does: one rule in Windows' name resolution policy, there while a
//! network is
use commonty_adapter::pipe::wide;
use std::net::Ipv6Addr;
use std::sync::{Mutex, MutexGuard};
use windows::core::{s, w, PCWSTR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Registry::{RegDeleteTreeW, RegSetKeyValueW, HKEY_LOCAL_MACHINE, REG_DWORD, REG_MULTI_SZ, REG_SZ, REG_VALUE_TYPE};

/// The one key this program writes there
pub const RULE: &str = r"SYSTEM\CurrentControlSet\Services\Dnscache\Parameters\DnsPolicyConfig\{6b1f0c52-5f0e-4b0c-9a4e-c0330a7e5c01}";

static NOW: Mutex<Vec<Ipv6Addr>> = Mutex::new(vec![]);

fn now() -> MutexGuard<'static, Vec<Ipv6Addr>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// A network's answerer among those asked, until this goes
pub struct Answered(Ipv6Addr);

impl Answered {
    pub fn by(a: Ipv6Addr) -> Answered {
        let mut n = now();
        n.push(a);
        set(&n);
        Answered(a)
    }
}

impl Drop for Answered {
    fn drop(&mut self) {
        let mut n = now();
        if let Some(i) = n.iter().position(|a| *a == self.0) {
            n.remove(i);
        }
        set(&n);
    }
}

/// `.internal` asked of these alone; no rule when there are none
pub fn set(by: &[Ipv6Addr]) {
    let key = wide(RULE);
    // SAFETY: strings that end in 0, and lengths in bytes that are theirs
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()));
        if !by.is_empty() {
            let put = |name: PCWSTR, kind: REG_VALUE_TYPE, b: &[u8]| {
                let _ = RegSetKeyValueW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), name, kind.0, Some(b.as_ptr() as *const _), b.len() as u32);
            };
            let bytes = |s: &[u16]| s.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>();
            let all: Vec<String> = by.iter().map(|a| a.to_string()).collect();
            // a list of one name ends in two zeros
            put(w!("Name"), REG_MULTI_SZ, &bytes(&[wide(".internal"), vec![0]].concat()));
            put(w!("GenericDNSServers"), REG_SZ, &bytes(&wide(all.join(";"))));
            // "ask these servers", in the second form of the rule
            put(w!("ConfigOptions"), REG_DWORD, &8u32.to_le_bytes());
            put(w!("Version"), REG_DWORD, &2u32.to_le_bytes());
        }
        // a name asked a moment ago, when nobody knew it
        if let Ok(m) = LoadLibraryExW(w!("dnsapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) {
            if let Some(f) = GetProcAddress(m, s!("DnsFlushResolverCache")) {
                f();
            }
        }
    }
}
