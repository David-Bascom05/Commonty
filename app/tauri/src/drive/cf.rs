//! The Cloud Files calls (files-drive.md, Who serves it: Windows): the sync
//! root registered with Explorer and kept to the user alone, the callbacks
//! the filter makes on its own threads, placeholders made, updated,
//! dehydrated and pinned, and the folder watched for changes. Nothing here
//! decides anything: `win.rs` and `windows.rs` do.
use super::win::{filetime, under_root, Give, Identity};
use commonty_drive::tree::{Kind, Node};
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::{HSTRING, PCWSTR};
use windows::Storage::Provider::{
    StorageProviderHardlinkPolicy, StorageProviderHydrationPolicy, StorageProviderHydrationPolicyModifier, StorageProviderInSyncPolicy,
    StorageProviderPopulationPolicy, StorageProviderSyncRootInfo, StorageProviderSyncRootManager,
};
use windows::Storage::StorageFolder;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_INCOMPLETE, HANDLE, NTSTATUS, STATUS_CLOUD_FILE_ACCESS_DENIED, STATUS_CLOUD_FILE_AUTHENTICATION_FAILED,
    STATUS_CLOUD_FILE_NETWORK_UNAVAILABLE, STATUS_CLOUD_FILE_REQUEST_TIMEOUT, STATUS_CLOUD_FILE_UNSUCCESSFUL, STATUS_SUCCESS, WAIT_TIMEOUT,
};
use windows::Win32::Security::{
    AddAccessAllowedAceEx, GetLengthSid, GetSidIdentifierAuthority, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, InitializeAcl,
    InitializeSecurityDescriptor, SetFileSecurityW, SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TokenUser, ACE_FLAGS, ACL, ACL_REVISION,
    CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, OBJECT_INHERIT_ACE, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_DESCRIPTOR, SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::Storage::CloudFilters::*;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, DeleteFileW, FileAttributeTagInfo, FileBasicInfo, GetFileAttributesW, GetFileInformationByHandleEx, ReadDirectoryChangesW,
    RemoveDirectoryW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME,
    FILE_ALL_ACCESS, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_PINNED, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_ATTRIBUTE_UNPINNED, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_READ_DATA, FILE_SHARE_MODE, FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING,
};
use windows::Win32::System::CorrelationVector::CORRELATION_VECTOR;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResultEx, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};

/// What the drive answers the filter with, on the filter's threads
pub(crate) trait Callbacks: Send + Sync {
    /// The bytes of `rel` from `offset` for at least `len`, handed out with
    /// `give` (whole blocks, at their offset) as they arrive
    fn fetch(&self, ident: Option<Identity>, rel: &str, offset: u64, len: u64, give: &mut Give<'_>) -> Result<(), Fail>;
    /// A placeholder about to be deleted: refused, or let go (and who did it)
    fn delete(&self, rel: &str, folder: bool, program: &str) -> bool;
    /// About to be renamed or moved (`to` None: out of the folder)
    fn rename(&self, from: &str, to: Option<&str>, folder: bool, program: &str) -> bool;
    /// A handle on a placeholder closed
    fn closed(&self, rel: &str);
}

/// Why a fetch got no bytes, as the filter shows it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fail {
    Locked,
    Offline,
    Late,
    Failed,
}

impl Fail {
    fn status(self) -> NTSTATUS {
        match self {
            Fail::Locked => STATUS_CLOUD_FILE_AUTHENTICATION_FAILED,
            Fail::Offline => STATUS_CLOUD_FILE_NETWORK_UNAVAILABLE,
            Fail::Late => STATUS_CLOUD_FILE_REQUEST_TIMEOUT,
            Fail::Failed => STATUS_CLOUD_FILE_UNSUCCESSFUL,
        }
    }
}

fn wide(p: &Path) -> HSTRING {
    HSTRING::from(p.as_os_str())
}

fn text(p: PCWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { p.to_string().unwrap_or_default() }
}

// a SID as Windows writes it ("S-1-5-21-..."), from its parts
fn sid_string(sid: PSID) -> Option<String> {
    unsafe {
        let auth = GetSidIdentifierAuthority(sid).as_ref()?.Value;
        let auth = auth.iter().fold(0u64, |a, b| (a << 8) | *b as u64);
        let n = *GetSidSubAuthorityCount(sid).as_ref()?;
        let mut s = format!("S-1-{auth}");
        for i in 0..n as u32 {
            s.push_str(&format!("-{}", *GetSidSubAuthority(sid, i)));
        }
        Some(s)
    }
}

// the token's user, as a SID copied out
fn token_user(token: HANDLE) -> Option<Vec<u8>> {
    let mut buf = vec![0u64; 64];
    let mut n = 0u32;
    unsafe { GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut c_void), (buf.len() * 8) as u32, &mut n).ok()? };
    let tu = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let len = unsafe { GetLengthSid(tu.User.Sid) } as usize;
    Some(unsafe { std::slice::from_raw_parts(tu.User.Sid.0 as *const u8, len) }.to_vec())
}

fn psid(sid: &mut [u8]) -> PSID {
    PSID(sid.as_mut_ptr() as *mut c_void)
}

/// This process's user, "S-1-5-21-..."
pub(crate) fn user_sid() -> Option<String> {
    // GetCurrentProcessToken(): the pseudo handle of this process's token
    let mut sid = token_user(HANDLE(-4isize as *mut c_void))?;
    sid_string(psid(&mut sid))
}

/// The user a process runs as, by its id: None when it is gone or hidden
pub(crate) fn process_sid(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut tok = HANDLE::default();
        let ok = OpenProcessToken(p, TOKEN_QUERY, &mut tok).is_ok();
        let _ = CloseHandle(p);
        if !ok {
            return None;
        }
        let sid = token_user(tok);
        let _ = CloseHandle(tok);
        let mut sid = sid?;
        sid_string(psid(&mut sid))
    }
}

/// The folder kept to this user alone: one ACE, full control, inherited by
/// everything in it, nothing inherited from above (Threats: other users)
pub(crate) fn restrict_to_user(dir: &Path) -> Result<(), String> {
    let mut sid = token_user(HANDLE(-4isize as *mut c_void)).ok_or("no user")?;
    let acl_len = size_of::<ACL>() + 16 + sid.len();
    let mut acl = vec![0u64; acl_len.div_ceil(8)];
    let mut sd = SECURITY_DESCRIPTOR::default();
    unsafe {
        let pacl = acl.as_mut_ptr() as *mut ACL;
        InitializeAcl(pacl, (acl.len() * 8) as u32, ACL_REVISION).map_err(|e| e.to_string())?;
        AddAccessAllowedAceEx(pacl, ACL_REVISION, ACE_FLAGS(CONTAINER_INHERIT_ACE.0 | OBJECT_INHERIT_ACE.0), FILE_ALL_ACCESS.0, psid(&mut sid)).map_err(|e| e.to_string())?;
        let psd = PSECURITY_DESCRIPTOR(&mut sd as *mut _ as *mut c_void);
        InitializeSecurityDescriptor(psd, 1).map_err(|e| e.to_string())?;
        SetSecurityDescriptorDacl(psd, true, Some(pacl), false).map_err(|e| e.to_string())?;
        SetSecurityDescriptorControl(psd, SE_DACL_PROTECTED, SE_DACL_PROTECTED).map_err(|e| e.to_string())?;
        if !SetFileSecurityW(&wide(dir), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, psd).as_bool() {
            return Err(windows::core::Error::from_thread().to_string());
        }
    }
    Ok(())
}

/// The sync root's id as Explorer keeps it: provider, user, account
pub(crate) fn root_id(account: &str) -> String {
    format!("Commonty!{}!{account}", user_sid().unwrap_or_default())
}

/// The folder registered with Explorer: in its navigation pane with the
/// app's icon, files on demand (partial hydration), every placeholder made
/// by the app (full population), pins allowed
pub(crate) fn register(root: &Path, id: &str, name: &str, icon: &str) -> Result<(), String> {
    // one registration at a time: Explorer's list of sync roots is one
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let e = |e: windows::core::Error| e.to_string();
    let folder = StorageFolder::GetFolderFromPathAsync(&wide(root)).map_err(e)?.join().map_err(e)?;
    let info = StorageProviderSyncRootInfo::new().map_err(e)?;
    info.SetId(&HSTRING::from(id)).map_err(e)?;
    info.SetPath(&folder).map_err(e)?;
    info.SetDisplayNameResource(&HSTRING::from(name)).map_err(e)?;
    info.SetIconResource(&HSTRING::from(icon)).map_err(e)?;
    info.SetHydrationPolicy(StorageProviderHydrationPolicy::Partial).map_err(e)?;
    info.SetHydrationPolicyModifier(StorageProviderHydrationPolicyModifier::None).map_err(e)?;
    info.SetPopulationPolicy(StorageProviderPopulationPolicy::AlwaysFull).map_err(e)?;
    info.SetInSyncPolicy(StorageProviderInSyncPolicy::Default).map_err(e)?;
    info.SetHardlinkPolicy(StorageProviderHardlinkPolicy::None).map_err(e)?;
    info.SetVersion(&HSTRING::from(env!("CARGO_PKG_VERSION"))).map_err(e)?;
    info.SetAllowPinning(true).map_err(e)?;
    let ctx = windows::Storage::Streams::Buffer::Create(1).map_err(e)?;
    ctx.SetLength(1).map_err(e)?;
    info.SetContext(&ctx).map_err(e)?;
    StorageProviderSyncRootManager::Register(&info).map_err(e)
}

pub(crate) fn unregister(id: &str) {
    let _ = StorageProviderSyncRootManager::Unregister(&HSTRING::from(id));
}

// what each connection's callbacks reach, by the context the filter hands back
struct Ctx {
    cb: Arc<dyn Callbacks>,
    root: String,
}

/// The app connected to the filter for one sync root: disconnected when dropped
pub(crate) struct Connection {
    key: CF_CONNECTION_KEY,
    ctx: *mut Ctx,
}

// the key and the context are only used by the filter and dropped once
unsafe impl Send for Connection {}
unsafe impl Sync for Connection {}

impl Drop for Connection {
    fn drop(&mut self) {
        unsafe {
            let _ = CfDisconnectSyncRoot(self.key);
            // the filter calls no callback after the disconnect returns
            drop(Box::from_raw(self.ctx));
        }
    }
}

static CALLBACKS: [CF_CALLBACK_REGISTRATION; 6] = [
    CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_FETCH_DATA, Callback: Some(on_fetch) },
    CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_CANCEL_FETCH_DATA, Callback: Some(on_cancel) },
    CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NOTIFY_DELETE, Callback: Some(on_delete) },
    CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NOTIFY_RENAME, Callback: Some(on_rename) },
    CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NOTIFY_FILE_CLOSE_COMPLETION, Callback: Some(on_closed) },
    CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NONE, Callback: None },
];

/// The callbacks connected for a registered sync root
pub(crate) fn connect(root: &Path, cb: Arc<dyn Callbacks>) -> Result<Connection, String> {
    // the filter names paths in full, never by a short (8.3) name: the root
    // is compared in the same form
    let long = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
    let long = long.to_string_lossy();
    let long = long.strip_prefix(r"\\?\").unwrap_or(&long).to_string();
    let ctx = Box::into_raw(Box::new(Ctx { cb, root: long }));
    let flags = CF_CONNECT_FLAG_REQUIRE_PROCESS_INFO | CF_CONNECT_FLAG_REQUIRE_FULL_FILE_PATH;
    match unsafe { CfConnectSyncRoot(&wide(root), CALLBACKS.as_ptr(), Some(ctx as *const c_void), flags) } {
        Ok(key) => Ok(Connection { key, ctx }),
        Err(e) => {
            unsafe { drop(Box::from_raw(ctx)) };
            Err(e.to_string())
        }
    }
}

unsafe fn ctx<'a>(info: &CF_CALLBACK_INFO) -> &'a Ctx {
    &*(info.CallbackContext as *const Ctx)
}

// a path not under the root is "", which nothing may change
unsafe fn rel_of(info: &CF_CALLBACK_INFO, c: &Ctx) -> String {
    under_root(&c.root, &text(info.NormalizedPath)).unwrap_or_default()
}

unsafe fn identity(info: &CF_CALLBACK_INFO) -> Option<Identity> {
    if info.FileIdentity.is_null() || info.FileIdentityLength == 0 {
        return None;
    }
    Identity::decode(std::slice::from_raw_parts(info.FileIdentity as *const u8, info.FileIdentityLength as usize))
}

// who made the call: the image the kernel started it from and its user
unsafe fn caller(info: &CF_CALLBACK_INFO) -> String {
    let p = info.ProcessInfo.as_ref();
    let image = p.map(|p| text(p.ImagePath));
    let sid = p.and_then(|p| process_sid(p.ProcessId));
    super::win::program(image.as_deref(), sid.as_deref())
}

fn op_info(info: &CF_CALLBACK_INFO, ty: CF_OPERATION_TYPE) -> CF_OPERATION_INFO {
    CF_OPERATION_INFO {
        StructSize: size_of::<CF_OPERATION_INFO>() as u32,
        Type: ty,
        ConnectionKey: info.ConnectionKey,
        TransferKey: info.TransferKey,
        CorrelationVector: info.CorrelationVector as *const CORRELATION_VECTOR,
        SyncStatus: std::ptr::null(),
        RequestKey: info.RequestKey,
    }
}

fn transfer(info: &CF_CALLBACK_INFO, offset: u64, bytes: &[u8], status: NTSTATUS) -> windows::core::Result<()> {
    let op = op_info(info, CF_OPERATION_TYPE_TRANSFER_DATA);
    let mut p = CF_OPERATION_PARAMETERS {
        ParamSize: size_of::<CF_OPERATION_PARAMETERS>() as u32,
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            TransferData: CF_OPERATION_PARAMETERS_0_0 {
                Flags: CF_OPERATION_TRANSFER_DATA_FLAG_NONE,
                CompletionStatus: status,
                Buffer: if bytes.is_empty() { std::ptr::null() } else { bytes.as_ptr() as *const c_void },
                Offset: offset as i64,
                Length: bytes.len() as i64,
            },
        },
    };
    unsafe { CfExecute(&op, &mut p) }
}

// a panic never crosses into the filter (it would end the app): the call is
// answered as failed instead
fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

unsafe extern "system" fn on_fetch(info: *const CF_CALLBACK_INFO, params: *const CF_CALLBACK_PARAMETERS) {
    let info = &*info;
    let p = (*params).Anonymous.FetchData;
    let r = guarded(|| {
        let c = ctx(info);
        let rel = rel_of(info, c);
        let (offset, len) = (p.RequiredFileOffset as u64, p.RequiredLength as u64);
        let mut give = |at: u64, b: &[u8]| transfer(info, at, b, STATUS_SUCCESS).map_err(|e| e.to_string());
        c.cb.fetch(identity(info), &rel, offset, len, &mut give)
    });
    if let Err(f) = r.unwrap_or(Err(Fail::Failed)) {
        let op = op_info(info, CF_OPERATION_TYPE_TRANSFER_DATA);
        let mut p = CF_OPERATION_PARAMETERS {
            ParamSize: size_of::<CF_OPERATION_PARAMETERS>() as u32,
            Anonymous: CF_OPERATION_PARAMETERS_0 {
                TransferData: CF_OPERATION_PARAMETERS_0_0 {
                    Flags: CF_OPERATION_TRANSFER_DATA_FLAG_NONE,
                    CompletionStatus: f.status(),
                    Buffer: std::ptr::null(),
                    Offset: p.RequiredFileOffset,
                    Length: p.RequiredLength,
                },
            },
        };
        let _ = CfExecute(&op, &mut p);
    }
}

// a fetch the filter gave up on: each read has its own deadline already
unsafe extern "system" fn on_cancel(_: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {}

unsafe extern "system" fn on_delete(info: *const CF_CALLBACK_INFO, params: *const CF_CALLBACK_PARAMETERS) {
    let info = &*info;
    let flags = (*params).Anonymous.Delete.Flags;
    let ok = guarded(|| {
        let c = ctx(info);
        c.cb.delete(&rel_of(info, c), flags.0 & CF_CALLBACK_DELETE_FLAG_IS_DIRECTORY.0 != 0, &caller(info))
    })
    .unwrap_or(false);
    let op = op_info(info, CF_OPERATION_TYPE_ACK_DELETE);
    let mut p = CF_OPERATION_PARAMETERS {
        ParamSize: size_of::<CF_OPERATION_PARAMETERS>() as u32,
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            AckDelete: CF_OPERATION_PARAMETERS_0_7 { Flags: CF_OPERATION_ACK_DELETE_FLAG_NONE, CompletionStatus: if ok { STATUS_SUCCESS } else { STATUS_CLOUD_FILE_ACCESS_DENIED } },
        },
    };
    let _ = CfExecute(&op, &mut p);
}

unsafe extern "system" fn on_rename(info: *const CF_CALLBACK_INFO, params: *const CF_CALLBACK_PARAMETERS) {
    let info = &*info;
    let r = (*params).Anonymous.Rename;
    let ok = guarded(|| {
        let c = ctx(info);
        let to = under_root(&c.root, &text(r.TargetPath));
        c.cb.rename(&rel_of(info, c), to.as_deref(), r.Flags.0 & CF_CALLBACK_RENAME_FLAG_IS_DIRECTORY.0 != 0, &caller(info))
    })
    .unwrap_or(false);
    let op = op_info(info, CF_OPERATION_TYPE_ACK_RENAME);
    let mut p = CF_OPERATION_PARAMETERS {
        ParamSize: size_of::<CF_OPERATION_PARAMETERS>() as u32,
        Anonymous: CF_OPERATION_PARAMETERS_0 {
            AckRename: CF_OPERATION_PARAMETERS_0_6 { Flags: CF_OPERATION_ACK_RENAME_FLAG_NONE, CompletionStatus: if ok { STATUS_SUCCESS } else { STATUS_CLOUD_FILE_ACCESS_DENIED } },
        },
    };
    let _ = CfExecute(&op, &mut p);
}

unsafe extern "system" fn on_closed(info: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    let info = &*info;
    guarded(|| {
        let c = ctx(info);
        c.cb.closed(&rel_of(info, c));
    });
}

/// A file or folder in the folder, as the system holds it
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    pub attrs: u32,
    pub folder: bool,
    /// one of ours, with its identity
    pub placeholder: bool,
    pub identity: Option<Identity>,
    pub in_sync: bool,
    /// bytes of it on the disk (0: dehydrated)
    pub on_disk: i64,
    /// a link or another program's reparse point: never synced
    pub link: bool,
    pub changed: i64,
}

impl State {
    pub fn pinned(&self) -> bool {
        self.attrs & FILE_ATTRIBUTE_PINNED.0 != 0
    }
    pub fn unpinned(&self) -> bool {
        self.attrs & FILE_ATTRIBUTE_UNPINNED.0 != 0
    }
    pub fn hydrated(&self) -> bool {
        self.on_disk > 0 || (self.attrs & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 == 0 && !self.folder && !self.placeholder)
    }
}

fn open(path: &Path, access: u32, share: FILE_SHARE_MODE) -> windows::core::Result<HANDLE> {
    unsafe { CreateFileW(&wide(path), access, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, None) }
}

struct Handle(HANDLE);
// a handle is owned by one thread at a time: the watch's moves to its thread
unsafe impl Send for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

const ALL: FILE_SHARE_MODE = FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0);

// IO_REPARSE_TAG_CLOUD and its sixteen kinds are the filter's own
fn cloud_tag(tag: u32) -> bool {
    tag & 0xFFFF_0FFF == 0x9000_001A
}

/// What is at `path` now, read without hydrating it; None when nothing is
pub(crate) fn state(path: &Path) -> Option<State> {
    let attrs = unsafe { GetFileAttributesW(&wide(path)) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return None;
    }
    let h = Handle(open(path, FILE_READ_ATTRIBUTES.0, ALL).ok()?);
    let mut s = State { attrs, folder: attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0, ..Default::default() };
    let mut basic = FILE_BASIC_INFO::default();
    if unsafe { GetFileInformationByHandleEx(h.0, FileBasicInfo, &mut basic as *mut _ as *mut c_void, size_of::<FILE_BASIC_INFO>() as u32) }.is_ok() {
        s.changed = basic.ChangeTime;
    }
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
        if unsafe { GetFileInformationByHandleEx(h.0, FileAttributeTagInfo, &mut tag as *mut _ as *mut c_void, size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32) }.is_ok() {
            s.link = !cloud_tag(tag.ReparseTag);
        }
    }
    let mut buf = [0u64; 600];
    let mut n = 0u32;
    if unsafe { CfGetPlaceholderInfo(h.0, CF_PLACEHOLDER_INFO_STANDARD, buf.as_mut_ptr() as *mut c_void, (buf.len() * 8) as u32, Some(&mut n)) }.is_ok() {
        let i = unsafe { &*(buf.as_ptr() as *const CF_PLACEHOLDER_STANDARD_INFO) };
        s.placeholder = true;
        s.link = false;
        s.in_sync = i.InSyncState == CF_IN_SYNC_STATE_IN_SYNC;
        s.on_disk = i.OnDiskDataSize;
        let len = (i.FileIdentityLength as usize).min(buf.len() * 8 - std::mem::offset_of!(CF_PLACEHOLDER_STANDARD_INFO, FileIdentity));
        let ident = unsafe { std::slice::from_raw_parts(i.FileIdentity.as_ptr(), len) };
        s.identity = Identity::decode(ident);
    }
    Some(s)
}

fn metadata(n: &Node) -> CF_FS_METADATA {
    let mut attrs = if n.kind == Kind::Folder { FILE_ATTRIBUTE_DIRECTORY.0 } else { FILE_ATTRIBUTE_NORMAL.0 };
    if n.read_only {
        attrs |= FILE_ATTRIBUTE_READONLY.0;
    }
    CF_FS_METADATA {
        BasicInfo: FILE_BASIC_INFO {
            CreationTime: filetime(n.created),
            LastAccessTime: filetime(n.modified),
            LastWriteTime: filetime(n.modified),
            ChangeTime: filetime(n.modified),
            FileAttributes: attrs,
        },
        FileSize: if n.kind == Kind::File { n.size as i64 } else { 0 },
    }
}

/// Placeholders made in `dir`, in sync, one result for each node: an
/// error, or None when made (or already there)
pub(crate) fn create(dir: &Path, nodes: &[Node]) -> Vec<Option<String>> {
    let names: Vec<HSTRING> = nodes.iter().map(|n| HSTRING::from(n.name.as_str())).collect();
    let idents: Vec<Vec<u8>> = nodes.iter().map(|n| Identity::of(n).encode()).collect();
    let mut infos: Vec<CF_PLACEHOLDER_CREATE_INFO> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| CF_PLACEHOLDER_CREATE_INFO {
            RelativeFileName: PCWSTR(names[i].as_ptr()),
            FsMetadata: metadata(n),
            FileIdentity: idents[i].as_ptr() as *const c_void,
            FileIdentityLength: idents[i].len() as u32,
            Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC
                | if n.kind == Kind::Folder { CF_PLACEHOLDER_CREATE_FLAG_DISABLE_ON_DEMAND_POPULATION } else { CF_PLACEHOLDER_CREATE_FLAGS(0) },
            Result: Default::default(),
            CreateUsn: 0,
        })
        .collect();
    if infos.is_empty() {
        return vec![];
    }
    let _ = unsafe { CfCreatePlaceholders(&wide(dir), &mut infos, CF_CREATE_FLAG_NONE, None) };
    // ERROR_FILE_EXISTS / ERROR_ALREADY_EXISTS: there already
    infos.iter().map(|i| if i.Result.is_ok() || matches!(i.Result.0 as u32, 0x8007_0050 | 0x8007_00B7) { None } else { Some(i.Result.message()) }).collect()
}

/// A placeholder's times, size, identity and read-only mark set to the
/// node's; `dehydrate` takes its bytes off the disk too, `mark` marks it in
/// sync (its bytes are the node's version)
pub(crate) fn update(path: &Path, n: &Node, dehydrate: bool, mark: bool) -> windows::core::Result<()> {
    let pinned = dehydrate && state(path).is_some_and(|s| s.pinned());
    let h = Handle(open(path, FILE_WRITE_ATTRIBUTES.0, ALL)?);
    let meta = metadata(n);
    let ident = Identity::of(n).encode();
    let mut flags = CF_UPDATE_FLAG_NONE;
    if dehydrate {
        flags |= CF_UPDATE_FLAG_DEHYDRATE;
    }
    if mark {
        flags |= CF_UPDATE_FLAG_MARK_IN_SYNC;
    }
    // a pinned placeholder is not dehydrated: its pin is set aside for it and put back
    if pinned {
        unsafe { CfSetPinState(h.0, CF_PIN_STATE_UNSPECIFIED, CF_SET_PIN_FLAG_NONE, None) }?;
    }
    let r = unsafe { CfUpdatePlaceholder(h.0, Some(&meta), Some(ident.as_ptr() as *const c_void), ident.len() as u32, None, flags, None, None) };
    if pinned {
        unsafe { CfSetPinState(h.0, CF_PIN_STATE_PINNED, CF_SET_PIN_FLAG_NONE, None) }?;
    }
    r
}

/// A file made here turned into a placeholder of `n`, in sync
pub(crate) fn convert(path: &Path, n: &Node, dehydrate: bool) -> windows::core::Result<()> {
    let h = Handle(open(path, FILE_WRITE_ATTRIBUTES.0, ALL)?);
    let ident = Identity::of(n).encode();
    let mut flags = CF_CONVERT_FLAG_MARK_IN_SYNC;
    if dehydrate && n.kind == Kind::File {
        flags |= CF_CONVERT_FLAG_DEHYDRATE;
    }
    // every folder's placeholders are made by the app (full population)
    if n.kind == Kind::Folder {
        flags |= CF_CONVERT_FLAG_ALWAYS_FULL;
    }
    unsafe { CfConvertToPlaceholder(h.0, Some(ident.as_ptr() as *const c_void), ident.len() as u32, flags, None, None) }
}

/// Why taking bytes off the disk did not happen
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Busy {
    /// open in a program: tried again once it closes
    Open,
    Other(String),
}

pub(crate) fn busy(e: windows::core::Error) -> Busy {
    // ERROR_SHARING_VIOLATION, ERROR_CLOUD_FILE_IN_USE
    if matches!(e.code().0 as u32, 0x8007_0020 | 0x8007_018C) {
        Busy::Open
    } else {
        Busy::Other(e.message())
    }
}

/// The bytes of a placeholder taken off the disk, its pin left as it was
pub(crate) fn dehydrate(path: &Path) -> Result<(), Busy> {
    let s = state(path).ok_or_else(|| Busy::Other("gone".into()))?;
    let pin = if s.pinned() { Some(CF_PIN_STATE_PINNED) } else { None };
    // no other handle may be open on it: a program reading or writing it keeps its bytes
    let access = FILE_READ_DATA.0 | FILE_WRITE_ATTRIBUTES.0;
    let h = Handle(unsafe { CreateFileW(&wide(path), access, FILE_SHARE_MODE(0), None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }.map_err(busy)?);
    // a pinned placeholder is not dehydrated: its pin is set aside for it and put back
    if pin.is_some() {
        unsafe { CfSetPinState(h.0, CF_PIN_STATE_UNSPECIFIED, CF_SET_PIN_FLAG_NONE, None) }.map_err(busy)?;
    }
    let r = unsafe { CfDehydratePlaceholder(h.0, 0, -1, CF_DEHYDRATE_FLAG_NONE, None) }.map_err(busy);
    if let Some(p) = pin {
        unsafe { CfSetPinState(h.0, p, CF_SET_PIN_FLAG_NONE, None) }.map_err(busy)?;
    }
    r
}

/// A placeholder's bytes put back on the disk (through the fetch callback)
pub(crate) fn hydrate(path: &Path) -> Result<(), String> {
    let h = Handle(open(path, FILE_READ_ATTRIBUTES.0, ALL).map_err(|e| e.message())?);
    unsafe { CfHydratePlaceholder(h.0, 0, -1, CF_HYDRATE_FLAG_NONE, None) }.map_err(|e| e.message())
}

/// "Always keep on this device" on (pinned) or off (unspecified)
pub(crate) fn set_pin(path: &Path, on: bool) -> Result<(), String> {
    let h = Handle(open(path, FILE_WRITE_ATTRIBUTES.0, ALL).map_err(|e| e.message())?);
    let p = if on { CF_PIN_STATE_PINNED } else { CF_PIN_STATE_UNSPECIFIED };
    unsafe { CfSetPinState(h.0, p, CF_SET_PIN_FLAG_NONE, None) }.map_err(|e| e.message())
}

/// A placeholder marked out of sync (its bytes are not the version it carries)
pub(crate) fn not_in_sync(path: &Path) -> Result<(), String> {
    let h = Handle(open(path, FILE_WRITE_ATTRIBUTES.0, ALL).map_err(|e| e.message())?);
    unsafe { CfSetInSyncState(h.0, CF_IN_SYNC_STATE_NOT_IN_SYNC, CF_SET_IN_SYNC_FLAG_NONE, None) }.map_err(|e| e.message())
}

/// A placeholder gone from the folder (an empty folder for a folder)
pub(crate) fn remove(path: &Path, folder: bool) -> Result<(), String> {
    let r = unsafe { if folder { RemoveDirectoryW(&wide(path)) } else { DeleteFileW(&wide(path)) } };
    match r {
        Ok(()) => Ok(()),
        // already gone
        Err(e) if matches!(e.code().0 as u32, 0x8007_0002 | 0x8007_0003) => Ok(()),
        Err(e) => Err(e.message()),
    }
}

/// A file's bytes read with no other writer allowed meanwhile: None while
/// a program has it open for writing. The change time read with it
pub(crate) fn read_closed(path: &Path, into: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<Option<i64>, String> {
    use std::io::Read;
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut o, FILE_SHARE_READ.0);
    // a link is opened as itself, never followed, and refused: what was
    // checked before the open may have been swapped since
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut o, FILE_FLAG_OPEN_REPARSE_POINT.0);
    let mut f = match o.open(path) {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(32) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let h = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&f));
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    unsafe { GetFileInformationByHandleEx(h, FileAttributeTagInfo, &mut tag as *mut _ as *mut c_void, size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32) }.map_err(|e| e.message())?;
    if tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && !cloud_tag(tag.ReparseTag) {
        return Err("a link: not followed".into());
    }
    let mut basic = FILE_BASIC_INFO::default();
    unsafe { GetFileInformationByHandleEx(h, FileBasicInfo, &mut basic as *mut _ as *mut c_void, size_of::<FILE_BASIC_INFO>() as u32) }.map_err(|e| e.message())?;
    let changed = basic.ChangeTime;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        into(&buf[..n])?;
    }
    Ok(Some(changed))
}

/// What the folder's watch saw, by place under the root
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Raw {
    Added(String),
    Removed(String),
    Modified(String),
    Renamed(String, String),
    /// more happened than the watch could hold: the folder is read again
    Overflow,
}

/// The folder watched on a thread of its own until dropped
pub(crate) struct Watcher {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// `root` watched: each batch of what changed handed to `got`
pub(crate) fn watch(root: &Path, got: impl Fn(Vec<Raw>) + Send + 'static) -> Result<Watcher, String> {
    let h = unsafe { CreateFileW(&wide(root), FILE_LIST_DIRECTORY.0, ALL, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None) }.map_err(|e| e.message())?;
    let h = Handle(h);
    let ev = Handle(unsafe { CreateEventW(None, true, false, None) }.map_err(|e| e.message())?);
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let thread = std::thread::spawn(move || {
        let (h, ev) = (h, ev);
        let mut buf = vec![0u32; 16 << 10];
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_ATTRIBUTES;
        let mut old: Option<String> = None;
        while !s.load(Ordering::SeqCst) {
            let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
            if unsafe { ReadDirectoryChangesW(h.0, buf.as_mut_ptr() as *mut c_void, (buf.len() * 4) as u32, true, filter, None, Some(&mut ov), None) }.is_err() {
                got(vec![Raw::Overflow]);
                std::thread::sleep(std::time::Duration::from_secs(1));
                continue;
            }
            let mut n = 0u32;
            loop {
                match unsafe { GetOverlappedResultEx(h.0, &ov, &mut n, 250, false) } {
                    Ok(()) => break,
                    Err(e) if e.code() == windows::core::HRESULT::from_win32(WAIT_TIMEOUT.0) || e.code() == ERROR_IO_INCOMPLETE.to_hresult() => {
                        if s.load(Ordering::SeqCst) {
                            unsafe {
                                let _ = CancelIoEx(h.0, Some(&ov));
                                let _ = GetOverlappedResultEx(h.0, &ov, &mut n, u32::MAX, false);
                            }
                            return;
                        }
                    }
                    Err(_) => {
                        n = 0;
                        break;
                    }
                }
            }
            if n == 0 {
                got(vec![Raw::Overflow]);
                continue;
            }
            got(parse(&buf, n as usize, &mut old));
        }
    });
    Ok(Watcher { stop, thread: Some(thread) })
}

fn parse(buf: &[u32], len: usize, old: &mut Option<String>) -> Vec<Raw> {
    let base = buf.as_ptr() as *const u8;
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + size_of::<FILE_NOTIFY_INFORMATION>() <= len {
        let fi = unsafe { &*(base.add(at) as *const FILE_NOTIFY_INFORMATION) };
        let name = unsafe { std::slice::from_raw_parts(fi.FileName.as_ptr(), fi.FileNameLength as usize / 2) };
        let name = String::from_utf16_lossy(name);
        match fi.Action {
            FILE_ACTION_ADDED => out.push(Raw::Added(name)),
            FILE_ACTION_REMOVED => out.push(Raw::Removed(name)),
            FILE_ACTION_MODIFIED => out.push(Raw::Modified(name)),
            FILE_ACTION_RENAMED_OLD_NAME => *old = Some(name),
            FILE_ACTION_RENAMED_NEW_NAME => match old.take() {
                Some(o) => out.push(Raw::Renamed(o, name)),
                None => out.push(Raw::Added(name)),
            },
            _ => {}
        }
        if fi.NextEntryOffset == 0 {
            break;
        }
        at += fi.NextEntryOffset as usize;
    }
    out
}

/// Every file and folder under `root`, by place, never following links
pub(crate) fn walk(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut todo = vec![(String::new(), root.to_path_buf())];
    while let Some((rel, dir)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { name } else { format!("{rel}\\{name}") };
            let p = e.path();
            let link = e.file_type().is_ok_and(|t| t.is_symlink());
            if !link && e.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push((r.clone(), p.clone()));
            }
            out.push((r, p));
        }
    }
    out
}

/// The full path of a place under the root
pub(crate) fn full(root: &Path, rel: &str) -> PathBuf {
    if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    }
}
