//! The package brought up to date from its GitHub releases: the newest
//! release looked up, its zip downloaded and checked against the SHA-256
//! GitHub gives for it, unpacked beside the package and put in its place
//! file by file. What is the player's stays ([`PLAYERS`], `options.ini`'s
//! values, Menyoo's settings); what is replaced goes to `update\previous`,
//! and back from there if a step fails.
//!
//! Windows does the work (WinHTTP, its SHA-256, its `tar.exe`). Nothing is
//! sent but the plain request for the release.

use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
};

use crate::ini::Ini;

const RELEASES: &str = "https://api.github.com/repos/SASKOMANDO/SAS-CNF-LARP-LAUNCHER/releases?per_page=30";
const PACKAGE: &str = "SAS-CNF-LARP-LAUNCHER-";
/// The folder in the package where an update is made ready.
const WORK: &str = "update";
/// `options.ini` as the package had it: which values the player changed.
const SHIPPED_OPTIONS: &str = "bin\\options.shipped.ini";
/// Never touched, whatever a package holds.
const PLAYERS: &[&str] = &["data", "cache", "logs", WORK, "game-dir.txt", "launcher.ini", "sas-launcher.ini"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// As `1.4`.
    pub version: String,
    url: String,
    pub size: u64,
    sha256: String,
}

#[cfg(test)]
impl Release {
    pub fn for_test(version: &str, size: u64) -> Self {
        Self { version: version.to_owned(), url: String::new(), size, sha256: String::new() }
    }
}

/// What a version changed, in short.
#[derive(Debug, PartialEq, Eq)]
pub struct Notes {
    pub version: String,
    pub lines: Vec<String>,
}

/// The versions up to this one, the newest first (`changelog.txt`).
pub fn history() -> &'static [Notes] {
    static HISTORY: OnceLock<Vec<Notes>> = OnceLock::new();
    HISTORY.get_or_init(|| {
        let mut all: Vec<Notes> = Vec::new();
        for line in include_str!("../changelog.txt").lines().map(str::trim).filter(|l| !l.is_empty()) {
            match (line.strip_prefix("- "), all.last_mut()) {
                (Some(line), Some(notes)) => notes.lines.push(line.to_owned()),
                _ => all.push(Notes { version: line.to_owned(), lines: Vec::new() }),
            }
        }
        all
    })
}

/// The newest release, if it is newer than this launcher, and what it and
/// those between changed.
pub fn check() -> Result<(Option<Release>, Vec<Notes>)> {
    let mut text = Vec::new();
    get(RELEASES, &mut |bytes| {
        ensure!(text.len() + bytes.len() < 4 << 20, "GitHub's answer is too long");
        text.extend_from_slice(bytes);
        Ok(())
    })?;
    read_releases(std::str::from_utf8(&text)?, env!("CARGO_PKG_VERSION"))
}

/// GitHub's list of releases: the ones after version `than`.
fn read_releases(text: &str, than: &str) -> Result<(Option<Release>, Vec<Notes>)> {
    let list = json::parse(text).context("GitHub's answer is not understood")?;
    let mut found: Vec<(Release, Notes)> = list
        .items()
        .iter()
        .filter(|r| !["draft", "prerelease"].iter().any(|k| matches!(r.get(k), Some(json::Value::True))))
        // One without its package (it may still be on its way up) is not out yet.
        .filter_map(|r| {
            let release = parse(r).ok().filter(|release| newer(&release.version, than))?;
            let notes = Notes { version: release.version.clone(), lines: short(r.get("body").and_then(json::Value::text).unwrap_or("")) };
            Some((release, notes))
        })
        .collect();
    found.sort_by(|a, b| parts(&b.0.version).cmp(&parts(&a.0.version)));
    let release = found.first().map(|f| f.0.clone());
    Ok((release, found.into_iter().map(|f| f.1).collect()))
}

/// The points under "New in ..." of a release's notes, as plain text.
fn short(body: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in body.lines().skip_while(|l| !l.trim_start_matches(['*', '#', ' ']).starts_with("New in")).skip(1) {
        match (line.strip_prefix("- "), line.trim_start().strip_prefix("- ")) {
            (Some(point), _) => lines.push(plain(point)),
            // What belongs to a point that ends in a colon.
            (None, Some(part)) => {
                if let Some(last) = lines.last_mut().filter(|l| l.ends_with([':', ';'])) {
                    last.push(' ');
                    last.push_str(&plain(part));
                }
            }
            _ if line.trim().is_empty() && lines.is_empty() => {}
            _ => break,
        }
    }
    lines.truncate(12);
    lines
}

/// Markdown's marks and link addresses taken out.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text.trim();
    while let Some(at) = rest.find("](") {
        let (before, after) = rest.split_at(at);
        let Some(end) = after.find(')') else { break };
        out.push_str(before);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out.replace(['*', '`', '['], "")
}

/// A version's numbers (`1.4` and `1.4.0` are the same).
fn parts(version: &str) -> [u32; 4] {
    let mut parts = [0; 4];
    for (part, text) in parts.iter_mut().zip(version.split('.')) {
        *part = text.parse().unwrap_or(0);
    }
    parts
}

/// Whether version `a` is later than `b`.
fn newer(a: &str, b: &str) -> bool {
    parts(a) > parts(b)
}

/// GitHub's description of a release, with the package in it.
fn parse(release: &json::Value) -> Result<Release> {
    let tag = release.get("tag_name").and_then(json::Value::text).context("the release has no tag")?;
    let version = tag.trim_start_matches('v').to_owned();
    ensure!(
        !version.is_empty() && version.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())),
        "the release's version is not understood: {tag}"
    );
    let name = format!("{PACKAGE}{version}.zip");
    let asset = release
        .get("assets")
        .map_or(&[][..], json::Value::items)
        .iter()
        .find(|a| a.get("name").and_then(json::Value::text) == Some(&name))
        .with_context(|| format!("the release has no {name}"))?;
    let field = |key: &str| asset.get(key).and_then(json::Value::text).with_context(|| format!("the release does not give its {key}"));
    let url = field("browser_download_url")?.to_owned();
    ensure!(url.starts_with("https://github.com/") && url.contains("/releases/download/"), "an unexpected download address: {url}");
    let sha256 = field("digest")?.strip_prefix("sha256:").context("the release gives no SHA-256")?.to_ascii_lowercase();
    ensure!(sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()), "the release's SHA-256 is not understood");
    let size = asset.get("size").and_then(json::Value::number).filter(|s| *s > 0).context("the release does not give its size")?;
    Ok(Release { version, url, size, sha256 })
}

/// Whether the game of the package at `root` runs (its program cannot be
/// written to then).
pub fn game_runs(root: &Path) -> bool {
    let exe = root.join("bin").join("larp.exe");
    exe.is_file() && std::fs::OpenOptions::new().write(true).open(exe).is_err_and(|e| e.raw_os_error() == Some(32))
}

/// Downloads `release` and puts it in the place of the package at `root`.
/// `progress` is told the bytes that came; `installing` is called once,
/// before the first file of the package is touched.
pub fn update(release: &Release, root: &Path, progress: &mut dyn FnMut(u64), installing: &mut dyn FnMut()) -> Result<()> {
    ensure!(!game_runs(root), "the game is running. Close it first");
    let work = root.join(WORK);
    let new = work.join("new");
    // What an update that was broken off left. The files it had put aside
    // are kept until a new version is there whole.
    remove(&new)?;
    std::fs::create_dir_all(&new).with_context(|| format!("{} cannot be made", new.display()))?;
    let zip = new.join("package.zip");
    let made = (|| {
        download(release, &zip, progress)?;
        unpack(&new)?;
        std::fs::remove_file(&zip).ok();
        let package = new.join(format!("{PACKAGE}{}", release.version));
        for file in ["sas-launcher.exe", "series-x.cmd", "options.ini", "bin\\larp.exe", "bin\\launch.ps1"] {
            ensure!(package.join(file).is_file(), "the new version has no {file}");
        }
        ensure!(!game_runs(root), "the game is running. Close it first");
        installing();
        let previous = work.join("previous");
        remove(&previous)?;
        install(&package, root, &previous)
    })();
    remove(&new).ok();
    made
}

fn remove(dir: &Path) -> Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("{} cannot be removed", dir.display())),
        _ => Ok(()),
    }
}

fn download(release: &Release, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let mut file = std::fs::File::create(to).with_context(|| format!("{} cannot be written", to.display()))?;
    let mut hash = Sha256::new()?;
    let mut came = 0u64;
    get(&release.url, &mut |bytes| {
        came += bytes.len() as u64;
        ensure!(came <= release.size, "the download is longer than GitHub says");
        hash.add(bytes)?;
        file.write_all(bytes).context("the download cannot be written (is the disk full?)")?;
        progress(came);
        Ok(())
    })?;
    ensure!(came == release.size, "the download broke off ({came} of {} bytes)", release.size);
    ensure!(hash.finish()? == release.sha256, "the download is damaged (its SHA-256 differs)");
    Ok(())
}

/// Unpacks `dir\package.zip` into `dir` (with Windows' own tar, named by
/// nothing but ASCII: the folder may have any name).
fn unpack(dir: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let windows = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    let out = std::process::Command::new(windows.join("System32").join("tar.exe"))
        .args(["-xf", "package.zip"])
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("Windows' tar.exe could not be started")?;
    ensure!(out.status.success(), "the new version could not be unpacked: {}", String::from_utf8_lossy(&out.stderr).trim());
    Ok(())
}

/// The moves made so far, to be taken back if a later one fails.
#[derive(Default)]
struct Moves(Vec<(PathBuf, PathBuf)>);

impl Moves {
    fn make(&mut self, from: &Path, to: &Path) -> Result<()> {
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("{} cannot be made", dir.display()))?;
        }
        rename(from, to).with_context(|| format!("{} cannot be replaced", if from.exists() { from } else { to }.display()))?;
        self.0.push((from.to_owned(), to.to_owned()));
        Ok(())
    }

    fn take_back(self) -> bool {
        self.0.iter().rev().fold(true, |all, (from, to)| rename(to, from).is_ok() && all)
    }
}

/// A rename, tried again for a while: a virus scanner may hold a new file.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if tries < 20 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

/// The files and folders under `dir`, as paths from it.
fn walk(dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let (mut files, mut folders, mut next) = (Vec::new(), Vec::new(), vec![PathBuf::new()]);
    while let Some(at) = next.pop() {
        for entry in std::fs::read_dir(dir.join(&at))? {
            let entry = entry?;
            let path = at.join(entry.file_name());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(path.clone());
                next.push(path);
            } else if kind.is_file() {
                files.push(path);
            }
        }
    }
    Ok((files, folders))
}

fn same(a: &Path, b: &Path) -> bool {
    let (Ok(mut a), Ok(mut b)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    if a.metadata().map(|m| m.len()).ok() != b.metadata().map(|m| m.len()).ok() {
        return false;
    }
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let Ok(n) = a.read(&mut x) else { return false };
        if n == 0 {
            return true;
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// Puts the unpacked package `new` in the place of the one at `root`; what
/// it replaces goes to `previous`. All of it or, on an error, nothing.
fn install(new: &Path, root: &Path, previous: &Path) -> Result<()> {
    let mut moves = Moves::default();
    match put(new, root, previous, &mut moves) {
        Ok(()) => Ok(()),
        Err(e) if moves.take_back() => Err(e),
        Err(e) => Err(e.context(format!("the old files are in {}", previous.display()))),
    }
}

fn put(new: &Path, root: &Path, previous: &Path, moves: &mut Moves) -> Result<()> {
    merge_options(new, root)?;
    let players = |path: &Path| {
        let first = path.components().next().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase());
        first.is_none_or(|first| PLAYERS.contains(&first.as_str()))
    };
    // Menyoo: in use, put aside by the launcher, or thrown out.
    let bin = root.join("bin");
    let has_menyoo = bin.join("menyooStuff").is_dir();
    let (proxy, aside) = (Path::new("bin\\dxgi.dll"), Path::new("bin\\dxgi.dll.disabled"));
    let place = |path: &Path| -> Option<PathBuf> {
        if players(path) {
            return None;
        }
        if path == proxy {
            return if root.join(aside).is_file() {
                Some(aside.to_owned())
            } else {
                (has_menyoo && root.join(proxy).is_file()).then(|| proxy.to_owned())
            };
        }
        if path.starts_with("bin\\menyooStuff") && !has_menyoo {
            return None;
        }
        // The player's own, once they are there.
        let kept = ["bindings.ini", "bin\\menyooStuff\\menyooConfig.ini"].iter().any(|k| path == Path::new(k));
        (!kept || !root.join(path).exists()).then(|| path.to_owned())
    };
    let (files, folders) = walk(new)?;
    ensure!(!files.is_empty(), "the new version is empty");
    for path in &files {
        let Some(to) = place(path) else { continue };
        let (from, at) = (new.join(path), root.join(&to));
        if at.exists() {
            if same(&from, &at) {
                continue;
            }
            moves.make(&at, &previous.join(&to))?;
        }
        moves.make(&from, &at)?;
    }
    for path in &folders {
        if place(path).is_some() {
            std::fs::create_dir_all(root.join(path)).ok();
        }
    }
    // Left by an older version, and still used if they stayed: shaders
    // replaced no more, and a larp.exe that waits for the next start.
    let replaced = Path::new("bin\\shader-replace");
    if root.join(replaced).is_dir() && new.join(replaced).is_dir() {
        for file in walk(&root.join(replaced))?.0 {
            let path = replaced.join(file);
            if !files.contains(&path) {
                moves.make(&root.join(&path), &previous.join(&path))?;
            }
        }
    }
    let waiting = Path::new("bin\\larp.exe.new");
    if root.join(waiting).is_file() {
        moves.make(&root.join(waiting), &previous.join(waiting))?;
    }
    Ok(())
}

/// Gives the new package's `options.ini` the values the player changed in
/// the old one. Only options the new version has: its start script stops at
/// a line it does not know.
fn merge_options(new: &Path, root: &Path) -> Result<()> {
    let options = new.join("options.ini");
    std::fs::copy(&options, new.join(SHIPPED_OPTIONS)).context("options.ini cannot be copied")?;
    let mine = root.join("options.ini");
    if !mine.is_file() {
        return Ok(());
    }
    let (mine, shipped, mut merged) = (Ini::load(&mine), Ini::load(&root.join(SHIPPED_OPTIONS)), Ini::load(&options));
    for (key, value) in mine.entries() {
        let changed = shipped.get(key).is_none_or(|was| !was.eq_ignore_ascii_case(value));
        if changed && merged.get(key).is_some_and(|now| !now.eq_ignore_ascii_case(value)) {
            merged.set(key, value);
        }
    }
    merged.save().context("options.ini cannot be written")
}

/// A WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn of(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() { Err(net_error()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of ours, closed once.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn net_error() -> anyhow::Error {
    let e = std::io::Error::last_os_error();
    anyhow::anyhow!("GitHub cannot be reached (is there an internet connection? error {})", e.raw_os_error().unwrap_or(0))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Host, port, path and whether it is encrypted. Only https, but for a
/// test's own server on this PC.
fn address(url: &str) -> Result<(&str, u16, &str, bool)> {
    let (rest, secure) = match url.strip_prefix("https://") {
        Some(rest) => (rest, true),
        None => match url.strip_prefix("http://") {
            Some(rest) if cfg!(test) && rest.starts_with("127.0.0.1:") => (rest, false),
            _ => bail!("not a https address: {url}"),
        },
    };
    let at = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse()?),
        None => (host, 443),
    };
    Ok((host, port, if path.is_empty() { "/" } else { path }, secure))
}

/// Reads `url`, redirections followed (never from https to http: WinHTTP's
/// rule), and gives what comes to `each`, piece by piece.
fn get(url: &str, each: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let (host, port, path, secure) = address(url)?;
    let (host, path) = (wide(host), wide(path));
    // SAFETY: NUL-terminated texts, handles of ours, and buffers of the sizes given.
    unsafe {
        let agent = wide(concat!("SAS-Launcher/", env!("CARGO_PKG_VERSION")));
        let session = Handle::of(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000);
        let connection = Handle::of(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
        let flags = WINHTTP_FLAG_REFRESH | if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = Handle::of(WinHttpOpenRequest(connection.0, wide("GET").as_ptr(), path.as_ptr(), null(), null(), null(), flags))?;
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err(net_error());
        }
        let (mut code, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        if WinHttpQueryHeaders(request.0, what, null(), (&raw mut code).cast(), &mut size, null_mut()) == 0 {
            return Err(net_error());
        }
        match code {
            200 => {}
            403 | 429 => bail!("GitHub wants no more questions for now. Try again in an hour"),
            _ => bail!("GitHub answered {code}"),
        }
        let mut buffer = vec![0u8; 256 << 10];
        loop {
            let mut came = 0u32;
            if WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut came) == 0 {
                return Err(net_error());
            }
            if came == 0 {
                return Ok(());
            }
            each(&buffer[..came as usize])?;
        }
    }
}

struct Sha256(BCRYPT_HASH_HANDLE);

impl Sha256 {
    fn new() -> Result<Self> {
        let mut hash = null_mut();
        // SAFETY: Windows' own SHA-256, which makes the hash's memory itself.
        let status = unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, null_mut(), 0, null(), 0, 0) };
        ensure!(status >= 0, "Windows' SHA-256 is not there ({status:#x})");
        Ok(Self(hash))
    }

    fn add(&mut self, bytes: &[u8]) -> Result<()> {
        // SAFETY: a live hash and bytes of the length given.
        let status = unsafe { BCryptHashData(self.0, bytes.as_ptr(), bytes.len() as u32, 0) };
        ensure!(status >= 0, "Windows' SHA-256 failed ({status:#x})");
        Ok(())
    }

    fn finish(self) -> Result<String> {
        let mut digest = [0u8; 32];
        // SAFETY: a live hash and room for its 32 bytes.
        let status = unsafe { BCryptFinishHash(self.0, digest.as_mut_ptr(), 32, 0) };
        ensure!(status >= 0, "Windows' SHA-256 failed ({status:#x})");
        Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: a hash of ours, released once.
        unsafe { BCryptDestroyHash(self.0) };
    }
}

/// As much of JSON as GitHub's answer needs.
mod json {
    pub enum Value {
        Text(String),
        Number(f64),
        List(Vec<Value>),
        Object(Vec<(String, Value)>),
        True,
        /// false, null
        Other,
    }

    impl Value {
        pub fn get(&self, key: &str) -> Option<&Value> {
            match self {
                Value::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }

        pub fn text(&self) -> Option<&str> {
            if let Value::Text(t) = self { Some(t) } else { None }
        }

        pub fn number(&self) -> Option<u64> {
            match self {
                Value::Number(n) if *n >= 0.0 && n.fract() == 0.0 && *n < 9e15 => Some(*n as u64),
                _ => None,
            }
        }

        pub fn items(&self) -> &[Value] {
            if let Value::List(items) = self { items } else { &[] }
        }
    }

    pub fn parse(text: &str) -> Option<Value> {
        let mut at = Reader { rest: text };
        let value = at.value(0)?;
        at.space();
        at.rest.is_empty().then_some(value)
    }

    struct Reader<'a> {
        rest: &'a str,
    }

    impl Reader<'_> {
        fn space(&mut self) {
            self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
        }

        /// Steps over `c` (and space before it) if it is next.
        fn take(&mut self, c: char) -> bool {
            self.space();
            match self.rest.strip_prefix(c) {
                Some(rest) => {
                    self.rest = rest;
                    true
                }
                None => false,
            }
        }

        fn value(&mut self, depth: usize) -> Option<Value> {
            if depth > 64 {
                return None;
            }
            self.space();
            match self.rest.chars().next()? {
                '"' => self.string().map(Value::Text),
                '[' => {
                    self.take('[');
                    let mut items = Vec::new();
                    if self.take(']') {
                        return Some(Value::List(items));
                    }
                    loop {
                        items.push(self.value(depth + 1)?);
                        if self.take(']') {
                            return Some(Value::List(items));
                        }
                        if !self.take(',') {
                            return None;
                        }
                    }
                }
                '{' => {
                    self.take('{');
                    let mut fields = Vec::new();
                    if self.take('}') {
                        return Some(Value::Object(fields));
                    }
                    loop {
                        self.space();
                        let key = self.string()?;
                        if !self.take(':') {
                            return None;
                        }
                        fields.push((key, self.value(depth + 1)?));
                        if self.take('}') {
                            return Some(Value::Object(fields));
                        }
                        if !self.take(',') {
                            return None;
                        }
                    }
                }
                _ => {
                    let end = self.rest.find([',', ']', '}', ' ', '\t', '\r', '\n']).unwrap_or(self.rest.len());
                    let (word, rest) = self.rest.split_at(end);
                    self.rest = rest;
                    match word {
                        "true" => Some(Value::True),
                        "false" | "null" => Some(Value::Other),
                        _ => word.parse().ok().map(Value::Number),
                    }
                }
            }
        }

        fn string(&mut self) -> Option<String> {
            self.rest = self.rest.strip_prefix('"')?;
            let mut text = String::new();
            loop {
                let at = self.rest.find(['"', '\\'])?;
                text.push_str(&self.rest[..at]);
                let quote = self.rest.as_bytes()[at] == b'"';
                self.rest = &self.rest[at + 1..];
                if quote {
                    return Some(text);
                }
                let c = self.rest.chars().next()?;
                self.rest = &self.rest[c.len_utf8()..];
                text.push(match c {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'u' => {
                        let mut unit = self.unit()?;
                        if (0xd800..0xdc00).contains(&unit) {
                            self.rest = self.rest.strip_prefix("\\u")?;
                            unit = 0x10000 + ((unit - 0xd800) << 10) + self.unit()?.checked_sub(0xdc00)?;
                        }
                        char::from_u32(unit)?
                    }
                    '"' | '\\' | '/' => c,
                    _ => return None,
                });
            }
        }

        fn unit(&mut self) -> Option<u32> {
            let unit = u32::from_str_radix(self.rest.get(..4)?, 16).ok()?;
            self.rest = &self.rest[4..];
            Some(unit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sas-update-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, files: &[(&str, &str)]) {
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    fn read(root: &Path, path: &str) -> String {
        std::fs::read_to_string(root.join(path)).unwrap_or_else(|_| "(none)".to_owned())
    }

    #[test]
    fn versions_compare_by_number() {
        for (a, b, later) in
            [("1.4", "1.3.0", true), ("1.10", "1.9.2", true), ("1.4.1", "1.4", true), ("1.4", "1.4.0", false), ("1.3", "1.4.0", false)]
        {
            assert_eq!(newer(a, b), later, "{a} {b}");
        }
    }

    #[test]
    fn githubs_answer_is_read_and_a_wrong_one_refused() {
        let hash = "2F".repeat(32);
        let answer = |tag: &str, url: &str, digest: &str| {
            format!(
                r#"{{"url":"x","id":1.5e3,"draft":false,"body":"A \"1.4\"\r\n\u00fc \ud83d\ude00 \\ [}}","tag_name":"{tag}",
                "assets":[{{"name":"notes.txt","size":3}},{{"size":133514957,"digest":"{digest}","uploader":{{"a":[]}},
                "name":"SAS-CNF-LARP-LAUNCHER-1.4.zip","browser_download_url":"{url}"}}],"x":null}}"#
            )
        };
        let good = "https://github.com/a/b/releases/download/v1.4/SAS-CNF-LARP-LAUNCHER-1.4.zip";
        let digest = format!("sha256:{hash}");
        let parse = |text: &str| super::parse(&json::parse(text).context("not JSON")?);
        let release = parse(&answer("v1.4", good, &digest)).unwrap();
        assert_eq!((release.version.as_str(), release.size), ("1.4", 133514957));
        assert_eq!((release.url.as_str(), release.sha256), (good, hash.to_ascii_lowercase()));
        for wrong in [
            answer("v1.5", good, &digest),
            answer("v1.4/../..", good, &digest),
            answer("v1.4", "https://example.com/releases/download/x.zip", &digest),
            answer("v1.4", "http://github.com/releases/download/x.zip", &digest),
            answer("v1.4", good, "md5:00"),
            answer("v1.4", good, "sha256:00"),
            "{\"tag_name\":\"v1.4\"".to_owned(),
            "not json".to_owned(),
        ] {
            assert!(parse(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_newest_release_is_found_with_the_notes_since_this_one() {
        let one = |version: &str, more: &str, body: &str| {
            format!(
                r#"{{"tag_name":"v{version}",{more}"body":"{body}","assets":[{{"name":"SAS-CNF-LARP-LAUNCHER-{version}.zip","size":9,
                "digest":"sha256:{}","browser_download_url":"https://github.com/a/b/releases/download/v{version}/x.zip"}}]}}"#,
                "00".repeat(32)
            )
        };
        let body = r"**1.5**: the package.\r\n\r\n**New in 1.5**\r\n- **Fast** `x` of [larp](https://a.b/c).\r\n  - left out\r\n- From it:\r\n  - one;\r\n  - two.\r\n\r\n- not this\r\n";
        let body = &body.replace("\\\\", "\\");
        let list = [
            one("1.4", "", "nothing said"),
            one("1.10", r#""draft":true,"#, ""),
            one("1.9", r#""prerelease":true,"#, ""),
            one("1.5", r#""draft":false,"#, body),
            r#"{"tag_name":"v1.6","assets":[]}"#.to_owned(),
            one("1.3", "", ""),
        ];
        let (release, notes) = read_releases(&format!("[{}]", list.join(",")), "1.3.0").unwrap();
        assert_eq!(release.unwrap().version, "1.5");
        assert_eq!(notes.iter().map(|n| n.version.as_str()).collect::<Vec<_>>(), ["1.5", "1.4"]);
        assert_eq!(notes[0].lines, ["Fast x of larp.", "From it: one; two."]);
        assert_eq!(read_releases("[]", "1.3.0").unwrap(), (None, vec![]));
        assert!(read_releases("{", "1.3.0").is_err());
    }

    /// `changelog.txt` begins with this version, and says something of each.
    #[test]
    fn the_changelog_is_of_this_version() {
        let all = history();
        assert_eq!(parts(&all[0].version), parts(env!("CARGO_PKG_VERSION")));
        assert!(all.windows(2).all(|w| newer(&w[0].version, &w[1].version)));
        assert!(all.iter().all(|n| !n.lines.is_empty()));
    }

    #[test]
    fn only_https_is_asked() {
        assert_eq!(address("https://github.com/a?b").unwrap(), ("github.com", 443, "/a?b", true));
        assert!(address("http://github.com/a").is_err() && address("file:///c:/a").is_err());
    }

    #[test]
    fn an_update_keeps_what_is_the_players() {
        let dir = folder("keep");
        let (new, root, previous) = (dir.join("new"), dir.join("old"), dir.join("previous"));
        write(
            &root,
            &[
                ("sas-launcher.exe", "launcher 1"),
                ("bin\\larp.exe", "larp 1"),
                ("bin\\larp.exe.new", "larp 0"),
                ("bin\\SDL3.dll", "the same"),
                ("bin\\dxgi.dll.disabled", "menyoo 1"),
                ("bin\\menyooStuff\\menyooConfig.ini", "mine"),
                ("bin\\menyooStuff\\names.json", "names 1"),
                ("bin\\menyooStuff\\Outfits\\mine.xml", "mine"),
                ("bin\\shader-replace\\old.dxil", "old"),
                ("bin\\options.shipped.ini", "frame_rate = 60\r\ngone = a\r\nwave_lanes = default\r\nfg_proxy = auto\r\n"),
                ("options.ini", "; mine\r\nframe_rate = 40\r\ngone = b\r\nwave_lanes = default\r\nfg_proxy = auto\r\n"),
                ("bindings.ini", "my keys"),
                ("game-dir.txt", "D:\\Game"),
                ("launcher.ini", "s"),
                ("data\\7952987A\\save", "my save"),
                ("cache\\shaders", "my shaders"),
            ],
        );
        write(
            &new,
            &[
                ("sas-launcher.exe", "launcher 2"),
                ("bin\\larp.exe", "larp 2"),
                ("bin\\SDL3.dll", "the same"),
                ("bin\\dxgi.dll", "menyoo 2"),
                ("bin\\menyooStuff\\menyooConfig.ini", "default"),
                ("bin\\menyooStuff\\names.json", "names 2"),
                ("bin\\shader-replace\\new.dxil", "new"),
                ("options.ini", "; new\r\nframe_rate = 60\r\nwave_lanes = 32\r\nfg_proxy = auto\r\nadded = on\r\n"),
                ("bindings.ini", "default keys"),
                ("added\\file.txt", "added"),
                // Never in a package; not to be taken from one.
                ("data\\7952987A\\save", "not mine"),
                ("game-dir.txt", "not mine"),
            ],
        );
        std::fs::create_dir_all(new.join("bin\\menyooStuff\\Maps")).unwrap();
        install(&new, &root, &previous).unwrap();
        for (path, text) in [
            ("sas-launcher.exe", "launcher 2"),
            ("bin\\larp.exe", "larp 2"),
            ("bin\\larp.exe.new", "(none)"),
            ("bin\\dxgi.dll", "(none)"),
            ("bin\\dxgi.dll.disabled", "menyoo 2"),
            ("bin\\menyooStuff\\menyooConfig.ini", "mine"),
            ("bin\\menyooStuff\\names.json", "names 2"),
            ("bin\\menyooStuff\\Outfits\\mine.xml", "mine"),
            ("bin\\shader-replace\\old.dxil", "(none)"),
            ("bin\\shader-replace\\new.dxil", "new"),
            // The player's frame rate; the new default where the old one
            // was never changed; nothing the new version does not know.
            ("options.ini", "; new\r\nframe_rate = 40\r\nwave_lanes = 32\r\nfg_proxy = auto\r\nadded = on\r\n"),
            ("bin\\options.shipped.ini", "; new\r\nframe_rate = 60\r\nwave_lanes = 32\r\nfg_proxy = auto\r\nadded = on\r\n"),
            ("bindings.ini", "my keys"),
            ("game-dir.txt", "D:\\Game"),
            ("launcher.ini", "s"),
            ("data\\7952987A\\save", "my save"),
            ("cache\\shaders", "my shaders"),
            ("added\\file.txt", "added"),
        ] {
            assert_eq!(read(&root, path), text, "{path}");
        }
        assert!(root.join("bin\\menyooStuff\\Maps").is_dir());
        assert_eq!(read(&previous, "bin\\larp.exe"), "larp 1");
        assert_eq!(read(&previous, "bin\\SDL3.dll"), "(none)");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn menyoo_stays_away_when_it_was_thrown_out() {
        let dir = folder("menyoo");
        let (new, root) = (dir.join("new"), dir.join("old"));
        write(&root, &[("bin\\larp.exe", "1"), ("bin\\dxgi.dll", "another mod")]);
        write(&new, &[("bin\\larp.exe", "2"), ("bin\\dxgi.dll", "menyoo"), ("bin\\menyooStuff\\names.json", "n"), ("options.ini", "a = b\r\n")]);
        install(&new, &root, &dir.join("previous")).unwrap();
        assert_eq!((read(&root, "bin\\larp.exe"), read(&root, "bin\\dxgi.dll")), ("2".into(), "another mod".into()));
        assert!(!root.join("bin\\menyooStuff").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file that cannot be replaced: every file is as it was.
    #[test]
    fn a_failed_update_is_taken_back() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = folder("back");
        let (new, root) = (dir.join("new"), dir.join("old"));
        let names = ["a.txt", "bin\\larp.exe", "bin\\dlss\\x.dll", "z\\last.txt"];
        for name in names {
            write(&root, &[(name, "1")]);
            write(&new, &[(name, "2")]);
        }
        write(&new, &[("only\\new.txt", "2"), ("options.ini", "a = b\r\n")]);
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(root.join("bin\\dlss\\x.dll")).unwrap();
        assert!(install(&new, &root, &dir.join("previous")).is_err());
        drop(held);
        for name in names {
            assert_eq!(read(&root, name), "1", "{name}");
        }
        assert!(!root.join("only\\new.txt").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_running_game_is_seen() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = folder("runs");
        write(&dir, &[("bin\\larp.exe", "1")]);
        assert!(!game_runs(&dir));
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(dir.join("bin\\larp.exe")).unwrap();
        assert!(game_runs(&dir));
        drop(held);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Serves `files` on this PC; its address.
    fn serve(files: Vec<(String, Vec<u8>)>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut request = [0u8; 4096];
                let n = stream.read(&mut request).unwrap_or(0);
                let line = String::from_utf8_lossy(&request[..n]).lines().next().unwrap_or("").to_owned();
                let path = line.split(' ').nth(1).unwrap_or("").to_owned();
                let found = files.iter().find(|(p, _)| *p == path);
                let (code, body) = found.map_or(("404 Not Found", &[][..]), |(_, b)| ("200 OK", &b[..]));
                let _ = write!(stream, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(body);
            }
        });
        at
    }

    #[test]
    fn a_damaged_or_short_download_changes_nothing() {
        let dir = folder("damaged");
        write(&dir, &[("bin\\larp.exe", "1"), ("options.ini", "a = b\r\n")]);
        let at = serve(vec![("/p.zip".into(), b"not what was promised".to_vec())]);
        let release = |size, url: &str| Release { version: "9.9".into(), url: format!("{at}{url}"), size, sha256: "00".repeat(32) };
        for (release, says) in [(release(21, "/p.zip"), "damaged"), (release(30, "/p.zip"), "broke off"), (release(9, "/p.zip"), "longer"), (release(9, "/none"), "404")] {
            let mut installing = false;
            let e = update(&release, &dir, &mut |_| {}, &mut || installing = true).unwrap_err();
            assert!(format!("{e:#}").contains(says) && !installing, "{e:#}");
            assert!(!dir.join("update\\new").exists());
        }
        assert_eq!(read(&dir, "bin\\larp.exe"), "1");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// GitHub itself: the newest release, and the start of its package.
    #[test]
    #[ignore = "asks GitHub"]
    fn github_is_asked() {
        let mut text = Vec::new();
        get(RELEASES, &mut |b| {
            text.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
        let (release, notes) = read_releases(std::str::from_utf8(&text).unwrap(), "1.0").unwrap();
        let release = release.unwrap();
        println!("{release:?}; newer than this launcher: {:?}", check().unwrap());
        for notes in &notes {
            println!("{} {:#?}", notes.version, notes.lines);
            assert!(!notes.lines.is_empty());
        }
        let mut start = Vec::new();
        let e = get(&release.url, &mut |b| {
            start.extend_from_slice(b);
            ensure!(start.len() < 1 << 20, "enough");
            Ok(())
        })
        .unwrap_err();
        assert_eq!(e.to_string(), "enough");
        assert!(start.starts_with(b"PK\x03\x04"));
        if let Some(zip) = std::env::var_os("SAS_TEST_ZIP") {
            assert!(std::fs::read(zip).unwrap().starts_with(&start), "another file than the one published");
        }
    }

    /// A whole update of the package in `SAS_TEST_ROOT` with the zip
    /// `SAS_TEST_ZIP` (version `SAS_TEST_VERSION`), served on this PC.
    #[test]
    #[ignore = "needs a package"]
    fn a_whole_package_is_updated() {
        let var = |name| std::env::var(name).unwrap();
        let bytes = std::fs::read(var("SAS_TEST_ZIP")).unwrap();
        let mut hash = Sha256::new().unwrap();
        hash.add(&bytes).unwrap();
        let (size, sha256) = (bytes.len() as u64, hash.finish().unwrap());
        let at = serve(vec![("/p.zip".into(), bytes)]);
        println!("sha256 {sha256}");
        let release = Release { version: var("SAS_TEST_VERSION"), url: format!("{at}/p.zip"), size, sha256 };
        let (mut came, mut installing) = (0, 0);
        update(&release, Path::new(&var("SAS_TEST_ROOT")), &mut |n| came = n, &mut || installing += 1).unwrap();
        assert_eq!((came, installing), (size, 1));
    }
}
