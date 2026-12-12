//! FTP browsing and transfers through WinINet (built into Windows: no extra dependency, uses
//! the system proxy settings). Locations are `ftp://[user[:pass]@]host[:port]/path` strings;
//! inside the app they travel as `PathBuf`s, so backslashes that `Path::join` adds are
//! normalized here. Blocking: call off the UI thread.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use rf_core::Entry;
use windows::Win32::Networking::WinInet::{
    FTP_TRANSFER_TYPE_BINARY, FtpCreateDirectoryW, FtpDeleteFileW, FtpFindFirstFileW, FtpGetFileW, FtpPutFileW, FtpRemoveDirectoryW,
    FtpRenameFileW, INTERNET_DEFAULT_FTP_PORT,
    INTERNET_FLAG_NO_CACHE_WRITE, INTERNET_FLAG_PASSIVE, INTERNET_FLAG_RELOAD, INTERNET_OPEN_TYPE_PRECONFIG,
    INTERNET_SERVICE_FTP, InternetCloseHandle, InternetConnectW, InternetFindNextFileW, InternetOpenW,
};
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::core::PCWSTR;

use crate::wide::wide;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtpUrl {
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub pass: Option<String>,
    /// Always starts with '/', no trailing '/' except for the root.
    pub path: String,
}

pub fn is_ftp(p: &Path) -> bool {
    // byte-safe: never slice inside a multi-byte character (C:\Öğrenci)
    p.to_str().is_some_and(|s| s.len() > 6 && s.as_bytes()[..6].eq_ignore_ascii_case(b"ftp://"))
}

impl FtpUrl {
    pub fn parse(s: &str) -> Option<FtpUrl> {
        let s = s.replace('\\', "/");
        let rest = s.get(..6).filter(|p| p.eq_ignore_ascii_case("ftp://")).map(|_| &s[6..])?;
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let (cred, hostport) = match authority.rfind('@') {
            Some(i) => (Some(&authority[..i]), &authority[i + 1..]),
            None => (None, authority),
        };
        let (user, pass) = match cred {
            Some(c) => match c.split_once(':') {
                Some((u, p)) => (Some(u.to_string()), Some(p.to_string())),
                None => (Some(c.to_string()), None),
            },
            None => (None, None),
        };
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (h, p.parse().ok()?),
            _ => (hostport, INTERNET_DEFAULT_FTP_PORT),
        };
        if host.is_empty() {
            return None;
        }
        let mut path = path.replace("//", "/");
        while path.len() > 1 && path.ends_with('/') {
            path.pop();
        }
        Some(FtpUrl { host: host.to_string(), port, user, pass, path })
    }
}

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = InternetCloseHandle(self.0);
            }
        }
    }
}

/// WinINet codes live in wininet.dll's message table, which `io::Error` cannot format.
fn wininet_message(code: i32) -> Option<&'static str> {
    Some(match code {
        12002 => crate::tr::tr("zaman aşımı"),
        12007 => crate::tr::tr("sunucu adı çözülemedi"),
        12013 => crate::tr::tr("kullanıcı adı yanlış"),
        12014 => crate::tr::tr("parola yanlış"),
        12015 => crate::tr::tr("oturum açılamadı"),
        12029 => crate::tr::tr("sunucuya bağlanılamadı"),
        12030 => crate::tr::tr("bağlantı kesildi"),
        12031 => crate::tr::tr("bağlantı sunucu tarafından sıfırlandı"),
        12003 => crate::tr::tr("sunucu isteği reddetti"),
        12111 => crate::tr::tr("FTP oturumu iptal edildi"),
        _ => return None,
    })
}

fn describe(e: std::io::Error) -> String {
    match e.raw_os_error().and_then(wininet_message) {
        Some(m) => m.to_string(),
        None => e.to_string(),
    }
}

fn last_err(what: &str) -> std::io::Error {
    let e = std::io::Error::last_os_error();
    std::io::Error::new(e.kind(), format!("{what}: {}", describe(e)))
}

struct Connection {
    handle: Handle,
    utf8: bool,
}

// WinINet converts the W API's FTP names through the Windows ANSI code page.
// For a UTF-8 session the bytes on the control connection must instead spell the
// UTF-8 name. Require a lossless conversion before addressing a remote object.
fn ansi_bytes(value: &[u16]) -> std::io::Result<Vec<u8>> {
    use windows::Win32::Globalization::{CP_ACP, WideCharToMultiByte};
    if value.is_empty() { return Ok(Vec::new()); }
    let size = unsafe { WideCharToMultiByte(CP_ACP, 0, value, None, None, None) };
    if size == 0 { return Err(std::io::Error::last_os_error()); }
    let mut bytes = vec![0; size as usize];
    if unsafe { WideCharToMultiByte(CP_ACP, 0, value, Some(&mut bytes), None, None) } != size {
        return Err(std::io::Error::last_os_error());
    }
    Ok(bytes)
}

fn ansi_units(bytes: &[u8]) -> std::io::Result<Vec<u16>> {
    use windows::Win32::Globalization::{CP_ACP, MB_ERR_INVALID_CHARS, MultiByteToWideChar};
    let mut name = vec![0; bytes.len()];
    let length = unsafe { MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, bytes, Some(&mut name)) };
    if length == 0 { return Err(std::io::Error::last_os_error()); }
    name.truncate(length as usize);
    Ok(name)
}

impl Connection {
    fn path(&self, path: &str) -> std::io::Result<Vec<u16>> {
        if path.contains('\0') { return Err(std::io::ErrorKind::InvalidInput.into()); }
        if path.is_ascii() { return Ok(wide(path)); }
        let mut name = if self.utf8 {
            let bytes = path.as_bytes();
            let name = ansi_units(bytes)?;
            if ansi_bytes(&name)? != bytes { return Err(std::io::ErrorKind::InvalidData.into()); }
            name
        } else {
            // WinINet may substitute an unsupported character or map it to a similar one.
            // Never rename or remove a different object as a result of that substitution.
            let name: Vec<_> = path.encode_utf16().collect();
            if ansi_units(&ansi_bytes(&name)?)? != name { return Err(std::io::ErrorKind::InvalidInput.into()); }
            name
        };
        name.push(0);
        Ok(name)
    }

    fn decode_listing(&self, name: &mut [u16]) -> std::io::Result<()> {
        let end = name.iter().position(|&c| c == 0).ok_or(std::io::ErrorKind::InvalidData)?;
        if !self.utf8 || name[..end].iter().all(|&c| c < 128) { return Ok(()); }
        let bytes = ansi_bytes(&name[..end])?;
        let decoded = std::str::from_utf8(&bytes).map_err(|_| std::io::ErrorKind::InvalidData)?;
        if self.path(decoded)?[..] != name[..=end] { return Err(std::io::ErrorKind::InvalidData.into()); }
        let decoded = wide(decoded);
        name.get_mut(..decoded.len()).ok_or(std::io::ErrorKind::InvalidData)?.copy_from_slice(&decoded);
        Ok(())
    }
}

/// (session, connection) — the session must outlive the connection; keep both.
fn connect(u: &FtpUrl) -> std::io::Result<(Handle, Connection)> {
    let agent = wide("native. Path");
    let session = Handle(unsafe { InternetOpenW(PCWSTR(agent.as_ptr()), INTERNET_OPEN_TYPE_PRECONFIG.0, PCWSTR::null(), PCWSTR::null(), 0) });
    if session.0.is_null() {
        return Err(last_err("InternetOpen"));
    }
    let host = wide(&u.host);
    let user = u.user.as_deref().map(wide);
    let pass = u.pass.as_deref().map(wide);
    let p = |w: &Option<Vec<u16>>| w.as_ref().map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr()));
    let conn = Handle(unsafe {
        InternetConnectW(session.0, PCWSTR(host.as_ptr()), u.port, p(&user), p(&pass), INTERNET_SERVICE_FTP, INTERNET_FLAG_PASSIVE, None)
    });
    if conn.0.is_null() {
        return Err(last_err(crate::tr::tr("FTP bağlantısı")));
    }
    use windows::Win32::Networking::WinInet::{FtpCommandW, FTP_FLAGS};
    let utf8 = unsafe { FtpCommandW(conn.0, false, FTP_FLAGS(0), windows::core::w!("OPTS UTF8 ON"), None, None) }.is_ok();
    Ok((session, Connection { handle: conn, utf8 }))
}

/// Lists a remote directory.
pub fn list(url: &str) -> std::io::Result<Vec<Entry>> {
    let u = parsed(url)?;
    let (_s, conn) = connect(&u)?;
    list_on(&conn, &u.path)
}

/// Measure the logical size from directory listings, reusing one control connection.
pub(crate) fn folder_size(url: &str, cancelled: &dyn Fn() -> bool, progress: &mut dyn FnMut(&crate::foldersize::FolderSize)) -> anyhow::Result<crate::foldersize::FolderSize> {
    use crate::foldersize::{Cancelled, FolderSize};
    if cancelled() { return Err(Cancelled.into()); }
    let u = parsed(url)?;
    let (_session, conn) = connect(&u)?;
    let mut total = FolderSize::default();
    let mut pending = vec![(u.path, 0usize)];
    while let Some((path, depth)) = pending.pop() {
        if cancelled() { return Err(Cancelled.into()); }
        anyhow::ensure!(depth <= 64, crate::tr::tr("Kullanılamıyor"));
        for entry in list_on(&conn, &path)? {
            if cancelled() { return Err(Cancelled.into()); }
            if entry.is_symlink() { continue; }
            if entry.is_dir() {
                let name = &*entry.name;
                anyhow::ensure!(!name.is_empty() && !matches!(name, "." | "..") && !name.contains(['/', '\\', '\0']), crate::tr::tr("Geçersiz dosya adı"));
                pending.push((join(&path, name), depth + 1));
                total.dirs += 1;
            } else {
                total.files += 1;
                total.bytes = total.bytes.checked_add(entry.size).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
            }
        }
        progress(&total);
    }
    Ok(total)
}

fn parsed(url: &str) -> std::io::Result<FtpUrl> {
    FtpUrl::parse(url).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, crate::tr::tr("geçersiz FTP adresi")))
}

/// `name` inside the remote directory `dir` (a path on the server).
fn join(dir: &str, name: &str) -> String {
    if dir == "/" { format!("/{name}") } else { format!("{dir}/{name}") }
}

/// The address of `name` inside the directory at `dir_url`, with slashes whatever `dir_url` had (`Path::join` adds backslashes).
pub fn child_url(dir_url: &str, name: &str) -> String {
    format!("{}/{name}", dir_url.replace('\\', "/").trim_end_matches('/'))
}

fn failed(what: &str, e: windows::core::Error) -> std::io::Error {
    std::io::Error::other(format!("{what}: {}", describe(std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF))))
}

/// Deletes `url`: a file, or a directory with all it holds (the server's own delete; Windows' FTP folder cannot be asked: its delete
/// through the shell's engine answers "No such interface supported", issue 223).
///
/// Only what the listing said is a directory is emptied: a server that answers a file's listing with its folder's must not have the
/// file's neighbours deleted.
pub fn delete(url: &str, is_dir: bool) -> std::io::Result<()> {
    let u = parsed(url)?;
    let (_s, conn) = connect(&u)?;
    delete_on(&conn, &u.path, is_dir, 0)
}

fn delete_on(conn: &Connection, path: &str, is_dir: bool, depth: u32) -> std::io::Result<()> {
    let w = conn.path(path)?;
    if !is_dir {
        return unsafe { FtpDeleteFileW(conn.handle.0, PCWSTR(w.as_ptr())) }.map_err(|e| failed(crate::tr::tr("FTP silme"), e));
    }
    // emptied first (the listing is read whole before anything is deleted: one search at a time on a connection)
    if depth > 64 {
        return Err(std::io::Error::other(crate::tr::tr("FTP silme: klasörler çok derin")));
    }
    for e in list_on(conn, path)? {
        delete_on(conn, &join(path, &e.name), e.is_dir(), depth + 1)?;
    }
    unsafe { FtpRemoveDirectoryW(conn.handle.0, PCWSTR(w.as_ptr())) }.map_err(|e| failed(crate::tr::tr("FTP silme"), e))
}

/// Renames `url` to `new_name` in the same directory.
pub fn rename(url: &str, new_name: &str) -> std::io::Result<()> {
    let u = parsed(url)?;
    let (_s, conn) = connect(&u)?;
    let parent = u.path.rsplit_once('/').map_or("/", |(p, _)| if p.is_empty() { "/" } else { p }).to_string();
    let (from, to) = (conn.path(&u.path)?, conn.path(&join(&parent, new_name))?);
    unsafe { FtpRenameFileW(conn.handle.0, PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) }.map_err(|e| failed(crate::tr::tr("FTP yeniden adlandırma"), e))
}

/// Makes the directory `name` inside `dir_url`.
pub fn make_dir(dir_url: &str, name: &str) -> std::io::Result<()> {
    let u = parsed(dir_url)?;
    let (_s, conn) = connect(&u)?;
    let w = conn.path(&join(&u.path, name))?;
    unsafe { FtpCreateDirectoryW(conn.handle.0, PCWSTR(w.as_ptr())) }.map_err(|e| failed(crate::tr::tr("FTP klasör oluşturma"), e))
}

fn safe_leaf_name(name: &str) -> std::io::Result<&str> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| matches!(c, '/' | '\\' | ':') || c.is_control())
    {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{}: {name}", crate::tr::tr("Geçersiz dosya adı"))));
    }
    let stem = name.split('.').next().unwrap_or(name);
    if matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    ) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{}: {name}", crate::tr::tr("Geçersiz dosya adı"))));
    }
    Ok(name)
}

/// Downloads `url` into the local folder `dest_dir` under its own name: a file, or a directory with all it holds. Returns what was made.
pub fn download_into(url: &str, is_dir: bool, dest_dir: &Path) -> std::io::Result<std::path::PathBuf> {
    download_into_cancellable(url, is_dir, dest_dir, &AtomicBool::new(false))
}

pub fn download_into_cancellable(url: &str, is_dir: bool, dest_dir: &Path, cancel: &AtomicBool) -> std::io::Result<std::path::PathBuf> {
    check_cancel(cancel)?;
    let u = parsed(url)?;
    let raw_name = u.path.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("ftp");
    let name = safe_leaf_name(raw_name)?.to_string();
    let (_s, conn) = connect(&u)?;
    let local = dest_dir.join(&name);
    fetch(&conn, &u.path, is_dir, &local, 0, cancel)?;
    Ok(local)
}

fn fetch(conn: &Connection, path: &str, is_dir: bool, local: &Path, depth: u32, cancel: &AtomicBool) -> std::io::Result<()> {
    check_cancel(cancel)?;
    if !is_dir {
        return download_file(conn, path, local, false, cancel);
    }
    if depth > 64 {
        return Err(std::io::Error::other(crate::tr::tr("FTP indirme: klasörler çok derin")));
    }
    std::fs::create_dir_all(local)?;
    for e in list_on(conn, path)? {
        // a name that could step out of the folder or that Windows cannot make is left out, the rest is still downloaded
        // (one odd name on a Linux server, like "notes:1" or "aux.c", used to stop the whole download)
        let Ok(leaf) = safe_leaf_name(&e.name) else {
            log::warn!("ftp download: left out {:?} in {path}", e.name);
            continue;
        };
        fetch(conn, &join(path, leaf), e.is_dir(), &local.join(leaf), depth + 1, cancel)?;
    }
    Ok(())
}

/// A cut snapshots the names actually fetched. Later cleanup may only remove these entries.
pub struct StagedCut {
    pub paths: Vec<std::path::PathBuf>,
    origin: FtpUrl,
    entries: Vec<(std::path::PathBuf, String, bool)>,
}

impl StagedCut {
    pub fn download(items: &[(String, bool)], dest: &Path) -> std::io::Result<Self> {
        Self::download_cancellable(items, dest, &AtomicBool::new(false))
    }

    pub fn download_cancellable(items: &[(String, bool)], dest: &Path, cancel: &AtomicBool) -> std::io::Result<Self> {
        check_cancel(cancel)?;
        let Some((first, _)) = items.first() else { return Err(std::io::ErrorKind::InvalidInput.into()) };
        let origin = parsed(first)?;
        let (_session, conn) = connect(&origin)?;
        let mut cut = Self { paths: Vec::new(), origin, entries: Vec::new() };
        for (url, folder) in items {
            let u = parsed(url)?;
            let name = safe_leaf_name(u.path.rsplit('/').next().unwrap_or(""))?;
            let local = dest.join(name);
            if (&u.host, u.port, &u.user, &u.pass) != (&cut.origin.host, cut.origin.port, &cut.origin.user, &cut.origin.pass) {
                return Err(std::io::ErrorKind::InvalidInput.into());
            }
            cut.fetch(&conn, &u.path, *folder, &local, 0, cancel)?;
            cut.paths.push(local);
        }
        Ok(cut)
    }

    fn fetch(&mut self, conn: &Connection, path: &str, folder: bool, local: &Path, depth: u32, cancel: &AtomicBool) -> std::io::Result<()> {
        check_cancel(cancel)?;
        if folder {
            if depth > 64 {
                return Err(std::io::Error::other(crate::tr::tr("FTP indirme: klasörler çok derin")));
            }
            // Also rejects two different server names colliding on this volume.
            std::fs::create_dir(local)?;
            for e in list_on(conn, path)? {
                let name = safe_leaf_name(&e.name)?;
                self.fetch(conn, &join(path, name), e.is_dir(), &local.join(name), depth + 1, cancel)?;
            }
        } else {
            download_file(conn, path, local, true, cancel)?;
        }
        self.entries.push((local.to_owned(), path.to_owned(), folder));
        Ok(())
    }

    pub fn staging_intact(&self) -> bool {
        self.entries.iter().all(|(path, _, folder)| {
            std::fs::symlink_metadata(path).is_ok_and(|m| if *folder { m.is_dir() } else { m.is_file() })
        })
    }

    /// The transfer engine supplies actual successful source/destination pairs, including renames.
    /// Require a receipt for the whole selection, then verify each file immediately before deleting it.
    pub fn finish(&self, pairs: &[(std::path::PathBuf, std::path::PathBuf)], cancel: &std::sync::atomic::AtomicBool) -> std::io::Result<bool> {
        use std::sync::atomic::Ordering;
        let moved: std::collections::HashMap<_, _> = pairs.iter().map(|(from, to)| (from.as_path(), to)).collect();
        let mut landed_entries = Vec::with_capacity(self.entries.len());
        for (local, path, folder) in &self.entries {
            if cancel.load(Ordering::Acquire) { return Ok(false); }
            if !std::fs::symlink_metadata(local).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
                return Ok(false);
            }
            let mut prefix = local.as_path();
            let dest = loop {
                if let Some(&landed) = moved.get(prefix) {
                    break if local == prefix { landed.clone() } else { landed.join(local.strip_prefix(prefix).unwrap()) };
                }
                let Some(parent) = prefix.parent() else { return Ok(false) };
                prefix = parent;
            };
            let metadata = std::fs::symlink_metadata(&dest)?;
            if metadata.file_type().is_symlink() || (*folder && !metadata.is_dir()) || (!*folder && !metadata.is_file()) {
                return Ok(false);
            }
            landed_entries.push((dest, path, *folder));
        }
        let (_session, conn) = connect(&self.origin)?;
        for (dest, path, folder) in landed_entries {
            if cancel.load(Ordering::Acquire) { return Ok(false); }
            let name = conn.path(path)?;
            if folder {
                // A server-side RMD refuses a nonempty directory. Never traverse new children.
                unsafe { FtpRemoveDirectoryW(conn.handle.0, PCWSTR(name.as_ptr())) }.map_err(|e| failed(crate::tr::tr("FTP silme"), e))?;
            } else {
                use std::os::windows::fs::OpenOptionsExt;
                use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
                let mut file = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(dest)?;
                if !matches_remote(&conn, path, &mut file, cancel)? || cancel.load(Ordering::Acquire) {
                    return Ok(false);
                }
                unsafe { FtpDeleteFileW(conn.handle.0, PCWSTR(name.as_ptr())) }.map_err(|e| failed(crate::tr::tr("FTP silme"), e))?;
            }
        }
        Ok(true)
    }
}

fn check_cancel(cancel: &AtomicBool) -> std::io::Result<()> {
    if cancel.load(Ordering::Acquire) { return Err(std::io::ErrorKind::Interrupted.into()); }
    Ok(())
}

struct RemoteFile(Handle);

impl RemoteFile {
    fn open(conn: &Connection, path: &str) -> std::io::Result<Self> {
        use windows::Win32::Foundation::GENERIC_READ;
        use windows::Win32::Networking::WinInet::{FTP_FLAGS, FtpOpenFileW};
        let remote = Handle(unsafe { FtpOpenFileW(conn.handle.0, PCWSTR(conn.path(path)?.as_ptr()), GENERIC_READ.0,
            FTP_FLAGS(FTP_TRANSFER_TYPE_BINARY.0 | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE), None) });
        if remote.0.is_null() { return Err(last_err(crate::tr::tr("FTP indirme"))); }
        Ok(Self(remote))
    }

    fn read_chunk(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        use windows::Win32::Networking::WinInet::InternetReadFile;
        let mut n = 0;
        unsafe { InternetReadFile(self.0.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) }
            .map_err(|e| failed(crate::tr::tr("FTP indirme"), e))?;
        Ok(n as usize)
    }
}

impl Read for RemoteFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(64 * 1024);
        self.read_chunk(&mut buf[..n])
    }
}

/// Compute all requested digests in one binary transfer, without writing the remote file to disk.
pub fn hashes(
    url: &str, listed_size: u64, progress: &mut dyn FnMut(u64, u64), cancelled: &dyn Fn() -> bool,
) -> anyhow::Result<crate::hash::Hashes> {
    if cancelled() { return Err(crate::hash::Cancelled.into()); }
    let file = parsed(url)?;
    let (_session, conn) = connect(&file)?;
    let mut stream = RemoteFile::open(&conn, &file.path)?;
    crate::hash::compute_reader(&mut stream, listed_size, progress, cancelled)
}

fn download_file(conn: &Connection, path: &str, local: &Path, exclusive: bool, cancel: &AtomicBool) -> std::io::Result<()> {
    let remote = RemoteFile::open(conn, path)?;
    let mut file = std::fs::OpenOptions::new().write(true).create(true).create_new(exclusive).truncate(true).open(local)?;
    let mut buf = vec![0; 65536];
    loop {
        check_cancel(cancel)?;
        let size = remote.read_chunk(&mut buf)?;
        if size == 0 { return file.flush(); }
        file.write_all(&buf[..size])?;
    }
}

fn matches_remote(conn: &Connection, path: &str, local: &mut std::fs::File, cancel: &AtomicBool) -> std::io::Result<bool> {
    let remote = RemoteFile::open(conn, path)?;
    let mut a = vec![0u8; 65536];
    let mut b = vec![0u8; a.len()];
    while !cancel.load(std::sync::atomic::Ordering::Acquire) {
        let size = remote.read_chunk(&mut a)?;
        if size == 0 { return Ok(local.read(&mut b[..1])? == 0); }
        match local.read_exact(&mut b[..size]) {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(e) => return Err(e),
            Ok(()) if a[..size] != b[..size] => return Ok(false),
            Ok(()) => {}
        }
    }
    Ok(false)
}

/// Uploads the local file or folder `local` into the remote directory `dir_url` (a folder with all it holds; one that is already
/// there is written into).
pub fn upload_tree(local: &Path, dir_url: &str) -> std::io::Result<()> {
    if !local.is_dir() {
        return upload(local, dir_url);
    }
    let name = local.file_name().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, crate::tr::tr("dosya adı yok")))?.to_string_lossy().into_owned();
    if let Err(e) = make_dir(dir_url, &name) {
        // (already there: written into; anything else shows when its files fail)
        log::debug!("ftp mkdir {name}: {e}");
    }
    let inner = child_url(dir_url, &name);
    for e in std::fs::read_dir(local)? {
        upload_tree(&e?.path(), &inner)?;
    }
    Ok(())
}

fn list_on(conn: &Connection, path: &str) -> std::io::Result<Vec<Entry>> {
    let pattern = conn.path(&join(path, "*"))?;
    let mut data = WIN32_FIND_DATAW::default();
    let find = Handle(unsafe {
        FtpFindFirstFileW(conn.handle.0, PCWSTR(pattern.as_ptr()), Some(&mut data), INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE, None)
    });
    let mut out = Vec::new();
    if find.0.is_null() {
        let e = std::io::Error::last_os_error();
        // ERROR_NO_MORE_FILES (18): empty directory
        if e.raw_os_error() == Some(18) {
            return Ok(out);
        }
        return Err(std::io::Error::new(e.kind(), crate::tr::tr("FTP listeleme: {error}").replace("{error}", &describe(e))));
    }
    loop {
        conn.decode_listing(&mut data.cFileName)?;
        if let Some(e) = crate::listing::to_entry(&data) {
            out.push(e);
        }
        if let Err(e) = unsafe { InternetFindNextFileW(find.0, &mut data as *mut _ as *mut _) } {
            if e.code() != windows::Win32::Foundation::ERROR_NO_MORE_FILES.to_hresult() {
                return Err(failed(crate::tr::tr("FTP listeleme"), e));
            }
            break;
        }
    }
    Ok(out)
}

/// Downloads `url` (a file) to `dest`.
pub fn download(url: &str, dest: &Path) -> std::io::Result<()> {
    let u = FtpUrl::parse(url).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, crate::tr::tr("geçersiz FTP adresi")))?;
    let (_s, conn) = connect(&u)?;
    let remote = conn.path(&u.path)?;
    let local = wide(dest);
    unsafe {
        FtpGetFileW(
            conn.handle.0,
            PCWSTR(remote.as_ptr()),
            PCWSTR(local.as_ptr()),
            false,
            0,
            FTP_TRANSFER_TYPE_BINARY.0 | INTERNET_FLAG_RELOAD,
            None,
        )
    }
    .map_err(|e| failed(crate::tr::tr("FTP indirme"), e))
}

/// Uploads a local file into the remote directory `dir_url`.
pub fn upload(local: &Path, dir_url: &str) -> std::io::Result<()> {
    let u = FtpUrl::parse(dir_url).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, crate::tr::tr("geçersiz FTP adresi")))?;
    let name = local.file_name().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, crate::tr::tr("dosya adı yok")))?;
    let (_s, conn) = connect(&u)?;
    let remote_path = if u.path == "/" { format!("/{}", name.to_string_lossy()) } else { format!("{}/{}", u.path, name.to_string_lossy()) };
    let remote = conn.path(&remote_path)?;
    let l = wide(local);
    unsafe { FtpPutFileW(conn.handle.0, PCWSTR(l.as_ptr()), PCWSTR(remote.as_ptr()), FTP_TRANSFER_TYPE_BINARY, None) }
        .map_err(|e| std::io::Error::other(crate::tr::tr("FTP yükleme: {error}").replace("{error}", &describe(std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_address_has_slashes_whatever_the_folder_had() {
        assert_eq!(child_url(r"ftp://h:21\DCIM", "a b.jpg"), "ftp://h:21/DCIM/a b.jpg");
        assert_eq!(child_url("ftp://h/", "x"), "ftp://h/x");
        assert_eq!(join("/", "x"), "/x");
        assert_eq!(join("/a", "x"), "/a/x");
    }

    #[test]
    fn parse_urls() {
        let u = FtpUrl::parse("ftp://user:pw@example.com:2121/pub/dir/").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.user.as_deref(), u.pass.as_deref(), u.path.as_str()), ("example.com", 2121, Some("user"), Some("pw"), "/pub/dir"));
        let u = FtpUrl::parse(r"ftp://example.com\pub\x").unwrap();
        assert_eq!((u.port, u.path.as_str(), u.user), (21, "/pub/x", None));
        assert_eq!(FtpUrl::parse("ftp://h").unwrap().path, "/");
        assert!(FtpUrl::parse("http://h").is_none());
        assert!(is_ftp(Path::new("FTP://h/x")));
        assert!(!is_ftp(Path::new(r"C:\Öğrenci")));
        assert!(!is_ftp(Path::new(r"C:\aaç")));
    }

    #[test]
    fn safe_leaf_name_rejects_traversal_and_reserved_names() {
        assert_eq!(safe_leaf_name("report.pdf").unwrap(), "report.pdf");
        assert_eq!(safe_leaf_name("my folder").unwrap(), "my folder");
        for bad in ["", ".", "..", "a/b", r"a\b", r"..\..\evil", "C:evil", "CON", "nul.txt", "foo.", "foo ", "a\0b"] {
            assert!(safe_leaf_name(bad).is_err(), "expected {bad:?} to be rejected");
        }
    }

    /// Needs a local server: `python -m pyftpdlib -p 2121 -d <dir>` and RF_FTP_TEST=ftp://127.0.0.1:2121
    #[test]
    fn live_server() {
        let Ok(base) = std::env::var("RF_FTP_TEST") else { return };
        let entries = list(&base).expect("list");
        eprintln!("{:?}", entries.iter().map(|e| e.name.to_string()).collect::<Vec<_>>());
        assert!(!entries.is_empty());
        let file = entries.iter().find(|e| !e.is_dir()).expect("a file");
        let dest = std::env::temp_dir().join(format!("rf-ftp-{}", file.name));
        download(&format!("{base}/{}", file.name), &dest).expect("download");
        assert_eq!(std::fs::metadata(&dest).unwrap().len(), file.size);
        let _ = std::fs::remove_file(dest);
    }
}
