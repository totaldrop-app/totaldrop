// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Hyprland.
//!
//! The compositor draws the window frame, so the app has no decoration of
//! its own. What the app does take from Hyprland is its corner rounding,
//! so cards inside the window have the same corners as the window itself.
//! The value is read again whenever Hyprland reloads its configuration.
//!
//! Outside confined packages (Flatpak and Snap) the value comes from
//! Hyprland's control socket (`j/getoption decoration:rounding`), which also
//! has the value set at run time with `hyprctl keyword`.
//!
//! Inside confined packages (Flatpak and Snap) the socket is never used
//! (GHSA-3j8x-9m9f-2v6x): Hyprland runs any command written to it
//! (`dispatch exec …`) without asking who sent it, and a read-only mount does
//! not stop a process from connecting to a socket and writing to it. Giving
//! the sandbox the socket would let a flaw in the app run commands on the
//! host. The sandbox reads the person's configuration files instead, read
//! only (`xdg-config/hypr:ro` in Flatpak, `personal-files` in Snap), and
//! reads them again when they change.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use super::host;

/// Maximum time spent querying Hyprland's IPC socket for corner rounding (#770).
const ROUNDING_TIMEOUT: Duration = Duration::from_secs(2);
/// Maximum bytes accepted from a single Hyprland IPC reply or event line (#770).
const MAX_IPC_BYTES: usize = 16 * 1024;

fn valid_signature(sig: &OsString) -> bool {
    if sig.is_empty() {
        return false;
    }
    let Some(s) = sig.to_str() else {
        return false;
    };
    if s.contains(['/', '\0']) {
        return false;
    }
    let mut comps = Path::new(s).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn socket_dir_from(
    sandboxed: bool,
    runtime: Option<OsString>,
    sig: Option<OsString>,
) -> Option<PathBuf> {
    if sandboxed {
        return None;
    }
    let runtime = runtime.filter(|r| !r.is_empty())?;
    let sig = sig.filter(valid_signature)?;
    Some(PathBuf::from(runtime).join("hypr").join(sig))
}

fn socket_dir() -> Option<PathBuf> {
    let e = host::env();
    socket_dir_from(
        host::sandboxed(),
        e.xdg_runtime_dir.clone(),
        e.hyprland_instance_signature.clone(),
    )
}

/// Hyprland's configuration folder on the host, usually `~/.config/hypr`.
fn config_dir() -> Option<PathBuf> {
    host::config_dir().map(|d| d.join("hypr"))
}

/// Read `decoration:rounding` from `hyprland.lua` when present (Hyprland
/// 0.55+ loads Lua instead of `.conf` whenever `hyprland.lua` exists), else
/// from `hyprland.conf`. Also returns `hyprland.lua` even when missing so the
/// watcher notices if it is created later.
fn active_config_rounding(
    dir: &Path,
    home: Option<&Path>,
    state: Option<&Path>,
) -> (Option<i32>, Vec<PathBuf>) {
    let lua = dir.join("hyprland.lua");
    if std::fs::metadata(&lua).is_ok_and(|m| m.is_file()) {
        return config_rounding_with_state(&lua, home, state);
    }
    let conf = dir.join("hyprland.conf");
    let (value, mut files) = config_rounding_with_state(&conf, home, state);
    if !files.iter().any(|f| f == &lua) {
        files.push(lua);
    }
    (value, files)
}

/// Whether this session runs under Hyprland.
pub fn running() -> bool {
    if host::sandboxed() {
        // Hyprland sets this for every program it starts, and Flatpak/Snap
        // pass it on; the socket itself is not in the sandbox. Do not stat
        // the host config file here because SystemTheme calls running() before
        // its bounded startup timeout; rounding() reads it off-thread.
        return host::env()
            .hyprland_instance_signature
            .as_ref()
            .is_some_and(valid_signature);
    }
    socket_dir().is_some_and(|d| d.join(".socket.sock").exists())
}

async fn rounding_at(socket: &Path) -> Option<i32> {
    tokio::time::timeout(ROUNDING_TIMEOUT, async {
        let mut s = UnixStream::connect(socket).await.ok()?;
        s.write_all(b"j/getoption decoration:rounding").await.ok()?;
        let mut reply = Vec::new();
        s.take(MAX_IPC_BYTES as u64 + 1)
            .read_to_end(&mut reply)
            .await
            .ok()?;
        if reply.len() > MAX_IPC_BYTES {
            return None;
        }
        let text = std::str::from_utf8(&reply).ok()?;
        parse_rounding(text)
    })
    .await
    .ok()
    .flatten()
}

/// `decoration:rounding`, in pixels.
///
/// Outside Flatpak this queries Hyprland's IPC socket; inside Flatpak (where
/// `xdg-run/hypr` is intentionally never mounted because `:ro` does not block
/// Unix socket `connect()`/`write()`), it parses the read-only
/// `hyprland.conf` and confined Omarchy `source =` files (#770).
pub async fn rounding() -> Option<i32> {
    if host::sandboxed() {
        let dir = config_dir()?;
        let home = host::host_home_dir();
        let state = host::state_dir();
        return tokio::task::spawn_blocking(move || {
            active_config_rounding(&dir, home.as_deref(), state.as_deref()).0
        })
        .await
        .ok()
        .flatten();
    }
    rounding_at(&socket_dir()?.join(".socket.sock")).await
}

fn parse_rounding(reply: &str) -> Option<i32> {
    let v: serde_json::Value = serde_json::from_str(reply).ok()?;
    let n = v.get("int")?.as_i64()?;
    clamp(n)
}

fn clamp(n: i64) -> Option<i32> {
    i32::try_from(n.clamp(0, 64)).ok()
}

/// Read one `\n`-terminated line up to `limit` bytes, discarding excess bytes
/// until the next newline so an unbounded event line cannot grow memory (#770).
async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut overflow = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if buf.is_empty() && !overflow {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if !overflow && buf.len() + pos <= limit {
                buf.extend_from_slice(&available[..pos]);
            } else {
                overflow = true;
            }
            reader.consume(pos + 1);
            break;
        }
        let n = available.len();
        if !overflow && buf.len() + n <= limit {
            buf.extend_from_slice(available);
        } else {
            overflow = true;
        }
        reader.consume(n);
    }
    if overflow {
        return Ok(Some(String::new()));
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

/// Call `on_reload` each time Hyprland reloads its configuration (in
/// Flatpak and Snap: each time one of its configuration files changes).
/// Returns when the event socket closes.
pub async fn on_config_reload(on_reload: impl FnMut() + Send + 'static) {
    if host::sandboxed() {
        watch_config(on_reload).await;
        return;
    }
    let mut on_reload = on_reload;
    let Some(dir) = socket_dir() else { return };
    let Ok(s) = UnixStream::connect(dir.join(".socket2.sock")).await else {
        return;
    };
    let mut reader = BufReader::new(s);
    while let Ok(Some(line)) = read_bounded_line(&mut reader, MAX_IPC_BYTES).await {
        if line.starts_with("configreloaded>>") {
            on_reload();
        }
    }
}

/// Flatpak and Snap: watch the folders of every configuration file read, and
/// call `on_reload` once changes settle. Hyprland itself reloads when its
/// files change, so this follows the same moments.
async fn watch_config(mut on_reload: impl FnMut() + Send + 'static) {
    use notify::{RecursiveMode, Watcher};
    use std::sync::{Arc, Mutex};

    let Some(dir) = config_dir() else { return };
    let home = host::host_home_dir();
    let state = host::state_dir();
    let read: Arc<Mutex<HashSet<PathBuf>>> = Arc::default();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<()>(1);
    let seen = Arc::clone(&read);
    let Ok(mut watcher) = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(event) = res else { return };
        let Ok(files) = seen.lock() else { return };
        if relevant(&event, &files) {
            let _ = tx.try_send(());
        }
    }) else {
        return;
    };
    let mut watched: HashSet<PathBuf> = HashSet::new();
    loop {
        // Read off the async threads: up to MAX_FILES files.
        let (d, h, s) = (dir.clone(), home.clone(), state.clone());
        let Ok((files, folders)) = tokio::task::spawn_blocking(move || {
            let (_, files) = active_config_rounding(&d, h.as_deref(), s.as_deref());
            let folders = folders_to_watch(&files, h.as_deref());
            (read_paths(&files), folders)
        })
        .await
        else {
            return;
        };
        // Watch again on every pass, not once: a folder that was removed
        // and made again, or a link that now points elsewhere, is a new
        // folder for inotify, and the old watch is gone. Only a watch that
        // took is remembered.
        for gone in watched.difference(&folders) {
            let _ = watcher.unwatch(gone);
        }
        watched = folders
            .into_iter()
            .filter(|dir| watcher.watch(dir, RecursiveMode::NonRecursive).is_ok())
            .collect();
        if let Ok(mut set) = read.lock() {
            *set = files;
        }
        // Push the current value right after watches are armed so changes
        // between startup and watch registration are never missed, and after
        // each debounced event.
        on_reload();
        if rx.recv().await.is_none() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        while rx.try_recv().is_ok() {}
    }
}

/// The folders to watch for the files read (or tried): the nearest folder
/// that exists above each one, so a folder made again is seen; the folder
/// of each link on the way, since replacing a link changes what is read
/// while a watch on it follows the old target; and the folder of the file
/// the path leads to now.
///
/// Links are looked for only below the home folder: above it (`/home` is a
/// link on Fedora Silverblue) a watch would be on `/` itself.
fn folders_to_watch(paths: &[PathBuf], home: Option<&Path>) -> HashSet<PathBuf> {
    let mut out = HashSet::new();
    for path in paths {
        if let Some(dir) = path.ancestors().skip(1).find(|a| a.is_dir()) {
            out.insert(dir.to_path_buf());
        }
        for link in path
            .ancestors()
            .take_while(|a| home.is_some_and(|h| a.starts_with(h) && *a != h))
            .filter(|a| std::fs::symlink_metadata(a).is_ok_and(|m| m.file_type().is_symlink()))
        {
            if let Some(dir) = link.parent() {
                out.insert(dir.to_path_buf());
            }
        }
        if let Some(dir) = std::fs::canonicalize(path)
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
        {
            out.insert(dir);
        }
    }
    out
}

/// The paths a change can be reported under: each file as named, and the
/// file it leads to through links. A link's folder and its target are one
/// folder for inotify, and notify reports its events under either name.
fn read_paths(files: &[PathBuf]) -> HashSet<PathBuf> {
    files
        .iter()
        .flat_map(|f| [Some(f.clone()), std::fs::canonicalize(f).ok()])
        .flatten()
        .collect()
}

/// Whether a change in a watched folder can change the value. Reading the
/// files is an event too (`Access`) and must not count, or every reload
/// would cause the next one. A file written to counts when it is one the
/// configuration reads; a name created, removed or renamed counts
/// anywhere, since a `source = …/*` line may now match it, an editor may
/// save by renaming, and a theme may be switched by replacing a link.
fn relevant(event: &notify::Event, read: &HashSet<PathBuf>) -> bool {
    use notify::EventKind;
    use notify::event::ModifyKind;
    match event.kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
            true
        }
        EventKind::Modify(ModifyKind::Metadata(_)) => false,
        EventKind::Modify(_) => event.paths.iter().any(|p| read.contains(p)),
        _ => false,
    }
}

/// The most files and bytes read for one value, so a `source` loop or a
/// huge file cannot hold the app.
const MAX_FILES: usize = 64;
const MAX_FILE_BYTES: u64 = 1 << 20;
const MAX_LISTED: usize = 4096;
const MAX_VAR_BYTES: usize = 64 * 1024;
const MAX_EXPAND_BYTES: usize = 4096;

const MAX_LUA_DEPTH: usize = 64;
const MAX_MISSING: usize = MAX_FILES * 5;

/// `decoration:rounding` from Hyprland's configuration starting at `file`,
/// following `source = …` lines (for `.conf`) or `require` / `dofile` calls
/// (for `.lua`) in order; the last value set wins, as in Hyprland. Also
/// returns every file read. `None` when no file sets it.
#[cfg(test)]
fn config_rounding(file: &Path, home: Option<&Path>) -> (Option<i32>, Vec<PathBuf>) {
    config_rounding_with_state(file, home, None)
}

fn config_rounding_with_state(
    file: &Path,
    home: Option<&Path>,
    state_dir: Option<&Path>,
) -> (Option<i32>, Vec<PathBuf>) {
    let mut state = Parse {
        home,
        state_dir,
        config_dir: file.parent().map(Path::to_path_buf).unwrap_or_default(),
        vars: HashMap::new(),
        var_bytes: 0,
        value: None,
        reads: 0,
        listed: 0,
        active: Vec::new(),
        required: HashSet::new(),
        files: Vec::new(),
        globs: Vec::new(),
        missing: Vec::new(),
        omarchy_defaults_applied: false,
        omarchy_toggles_deferred: false,
        omarchy_toggles_loaded: false,
    };
    state.file(file);
    if state.omarchy_toggles_deferred {
        state.omarchy_toggles_deferred = false;
        state.load_omarchy_toggles();
    }
    let value = state.value.and_then(clamp);
    let mut files = state.files;
    files.extend(state.globs);
    files.extend(state.missing);
    (value, files)
}

struct Parse<'a> {
    home: Option<&'a Path>,
    /// Host state folder (usually `~/.local/state`) for Omarchy 4 Lua modules and toggles.
    state_dir: Option<&'a Path>,
    /// Root folder of the entry config file (used to resolve Lua `require`).
    config_dir: PathBuf,
    vars: HashMap<String, String>,
    /// Aggregate byte size of keys and values currently stored in `vars`.
    var_bytes: usize,
    value: Option<i64>,
    /// Total file reads performed so repeated `source` lines stay bounded.
    reads: usize,
    /// Shared directory-entry budget across all `source = …/*` directives.
    listed: usize,
    /// Files currently on the recursion stack (stops cycles without hiding repeats).
    active: Vec<PathBuf>,
    /// Files already loaded via Lua `require` (memoized per Lua semantics).
    required: HashSet<PathBuf>,
    /// Unique file paths tried (kept deduplicated for watching).
    files: Vec<PathBuf>,
    /// `source = …/*` patterns, kept apart so they take no room from the
    /// files, and so their folder is watched even while empty or missing.
    globs: Vec<PathBuf>,
    /// Missing Lua module candidates kept apart from `files` so missing
    /// optional modules never displace real files from the watch budget.
    missing: Vec<PathBuf>,
    omarchy_defaults_applied: bool,
    omarchy_toggles_deferred: bool,
    omarchy_toggles_loaded: bool,
}

impl Parse<'_> {
    fn file(&mut self, path: &Path) {
        self.file_as(path, false);
    }

    fn file_as(&mut self, path: &Path, force_lua: bool) {
        if self.reads >= MAX_FILES || self.active.iter().any(|f| f == path) {
            return;
        }
        self.reads += 1;
        if self.files.len() < MAX_FILES && !self.files.iter().any(|f| f == path) {
            self.files.push(path.to_path_buf());
        }
        self.active.push(path.to_path_buf());
        self.read_file(path, force_lua);
        self.active.pop();
    }

    fn read_file(&mut self, path: &Path, force_lua: bool) {
        // Only regular files: opening a FIFO or a device would block.
        if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
            return;
        }
        let Some(f) = open_regular(path) else {
            return;
        };
        let mut bytes = Vec::new();
        if std::io::Read::read_to_end(&mut std::io::Read::take(f, MAX_FILE_BYTES), &mut bytes)
            .is_err()
        {
            return;
        }
        // A stray byte that is not UTF-8 must not hide the rest of the file.
        let text = String::from_utf8_lossy(&bytes);
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        if force_lua || path.extension().and_then(|e| e.to_str()) == Some("lua") {
            self.read_lua(&text, &base);
            return;
        }
        let mut categories: Vec<String> = Vec::new();
        for raw in text.lines() {
            let line = strip_comment(raw);
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if line == "}" {
                categories.pop();
                continue;
            }
            if let Some(name) = line.strip_suffix('{') {
                categories.push(name.trim().to_owned());
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            if let Some(var) = key.strip_prefix('$') {
                if let Some(v) = self.expand(value) {
                    self.insert_var(var, v);
                }
                continue;
            }
            if categories.is_empty() && key == "source" {
                if let Some(target) = self.expand(value) {
                    for p in self.sources(&target, &base) {
                        self.file(&p);
                    }
                }
                continue;
            }
            let mut full = categories.join(":");
            if !full.is_empty() {
                full.push(':');
            }
            full.push_str(key);
            if full == "decoration:rounding"
                && let Some(expanded) = self.expand(value)
                && let Ok(n) = expanded.parse::<i64>()
            {
                self.value = Some(n);
            }
        }
    }

    fn insert_var(&mut self, var: &str, value: String) {
        let prev = self.vars.get(var).map_or(0, String::len);
        let cost = if self.vars.contains_key(var) {
            value.len()
        } else {
            let Some(n) = var.len().checked_add(value.len()) else {
                return;
            };
            n
        };
        let Some(next) = self
            .var_bytes
            .saturating_sub(prev)
            .checked_add(cost)
            .filter(|&n| n <= MAX_VAR_BYTES)
        else {
            return;
        };
        self.var_bytes = next;
        self.vars.insert(var.to_owned(), value);
    }

    /// Replace `$name` tokens with their values, preserving surrounding text
    /// (such as `$cfg/look.conf`). Returns `None` if the result exceeds
    /// `MAX_EXPAND_BYTES` so a truncated prefix is never treated as a path.
    fn expand(&self, value: &str) -> Option<String> {
        let mut out = String::new();
        let mut rest = value;
        while let Some(pos) = rest.find('$') {
            let prefix = &rest[..pos];
            if out.len().checked_add(prefix.len())? > MAX_EXPAND_BYTES {
                return None;
            }
            out.push_str(prefix);
            let after = &rest[pos + 1..];
            let name_len = after
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            if name_len == 0 {
                if out.len() >= MAX_EXPAND_BYTES {
                    return None;
                }
                out.push('$');
                rest = after;
                continue;
            }
            let name = &after[..name_len];
            if let Some(val) = self.vars.get(name) {
                if out.len().checked_add(val.len())? > MAX_EXPAND_BYTES {
                    return None;
                }
                out.push_str(val);
            }
            rest = &after[name_len..];
        }
        if out.len().checked_add(rest.len())? > MAX_EXPAND_BYTES {
            return None;
        }
        out.push_str(rest);
        Some(out)
    }

    /// The files a `source` line names: `~` is the home folder, a relative
    /// path is beside the current file, and `*` in the last part matches
    /// any name (sorted, as Hyprland reads them).
    fn sources(&mut self, target: &str, base: &Path) -> Vec<PathBuf> {
        if self.reads >= MAX_FILES {
            return Vec::new();
        }
        let path = match target.strip_prefix("~/") {
            Some(rest) => match self.home {
                Some(h) => h.join(rest),
                None => return Vec::new(),
            },
            None => base.join(target),
        };
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return Vec::new();
        };
        if !name.contains('*') {
            return vec![path];
        }
        let Some((prefix, suffix)) = name.split_once('*') else {
            return Vec::new();
        };
        let Some(dir) = path.parent() else {
            return Vec::new();
        };
        if self.globs.len() < MAX_FILES && !self.globs.contains(&path) {
            self.globs.push(path.clone());
        }
        self.list_dir_matching(dir, prefix, suffix)
    }

    /// List entries in `dir` matching `prefix*suffix` in sorted order, sharing
    /// `MAX_LISTED` and capping the result at remaining `MAX_FILES` reads.
    fn list_dir_matching(&mut self, dir: &Path, prefix: &str, suffix: &str) -> Vec<PathBuf> {
        let remaining_listed = MAX_LISTED.saturating_sub(self.listed);
        if remaining_listed == 0 {
            return Vec::new();
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        // A folder with a huge number of names shares one budget per parse.
        let mut out: Vec<PathBuf> = entries
            .take(remaining_listed)
            .inspect(|_| self.listed += 1)
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.len() >= prefix.len() + suffix.len()
                        && n.starts_with(prefix)
                        && n.ends_with(suffix)
                })
            })
            .collect();
        out.sort();
        out.truncate(MAX_FILES.saturating_sub(self.reads));
        out
    }
}

/// `path` opened for reading if it is a regular file. Opened without
/// waiting (`O_NONBLOCK`), so a name changed into a FIFO after the check
/// above cannot hold the reader; the check is then made on what was
/// opened. Reading a regular file is the same either way.
fn open_regular(path: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    f.metadata().is_ok_and(|m| m.is_file()).then_some(f)
}

/// A line without its comment. `##` is a literal `#` in Hyprland.
fn strip_comment(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '#' {
            if chars.peek() == Some(&'#') {
                chars.next();
                out.push('#');
                continue;
            }
            break;
        }
        out.push(c);
    }
    out
}

type LuaShadowList = Vec<(String, Option<Option<i64>>)>;

impl Parse<'_> {
    /// Read `decoration:rounding` from a Hyprland 0.55+ Lua configuration
    /// file (`hl.config({ decoration = { rounding = … } })`), following
    /// literal `require`, `pcall(require, …)`, and `dofile` calls within the
    /// same `MAX_FILES` and cycle budgets as `.conf`. All `function` bodies are
    /// skipped statically, including functions that are called later (such as
    /// `local function f() hl.config(…) end f()`). When a config loads
    /// `default.hypr.omarchy` or `default.hypr.toggles` without a local module
    /// file, the stock Omarchy 4 state layout under `state_dir` is applied.
    fn read_lua(&mut self, text: &str, base: &Path) {
        enum BlockKind {
            Fn,
            Scope {
                shadows: LuaShadowList,
                awaiting_do: bool,
                is_repeat: bool,
            },
        }

        let mut cur = LuaCursor::new(text);
        let mut ints: HashMap<String, Option<i64>> = HashMap::new();
        let mut int_bytes: usize = 0;
        let mut blocks: Vec<BlockKind> = Vec::new();
        let mut skip_fn_depth: usize = 0;
        let mut prev_member = false;
        let mut prev_cmp_prefix = false;
        let mut brace_depth: usize = 0;

        let restore_shadows = |shadows: LuaShadowList,
                               ints: &mut HashMap<String, Option<i64>>,
                               int_bytes: &mut usize| {
            for (name, prev) in shadows.into_iter().rev() {
                match prev {
                    Some(v) => set_lua_int(ints, int_bytes, name, v),
                    None => remove_lua_int(ints, int_bytes, &name),
                }
            }
        };

        loop {
            match cur.next_tok() {
                LuaTok::Eof => break,
                LuaTok::Sym('.' | ':') => {
                    prev_member = true;
                    prev_cmp_prefix = false;
                }
                LuaTok::Sym('{') => {
                    brace_depth = brace_depth.saturating_add(1);
                    prev_member = false;
                    prev_cmp_prefix = false;
                }
                LuaTok::Sym('}') => {
                    brace_depth = brace_depth.saturating_sub(1);
                    prev_member = false;
                    prev_cmp_prefix = false;
                }
                LuaTok::Sym('=' | '~' | '<' | '>') => {
                    prev_member = false;
                    prev_cmp_prefix = true;
                }
                LuaTok::Ident(name) if !prev_member && name == "function" => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    // Stop reading on block-depth overflow so an unclosed or
                    // mis-matched function body past MAX_LUA_DEPTH cannot apply.
                    if blocks.len() >= MAX_LUA_DEPTH {
                        return;
                    }
                    skip_fn_depth = skip_fn_depth.saturating_add(1);
                    blocks.push(BlockKind::Fn);
                }
                LuaTok::Ident(name)
                    if !prev_member
                        && matches!(name.as_str(), "if" | "for" | "while" | "repeat") =>
                {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    if blocks.len() >= MAX_LUA_DEPTH {
                        return;
                    }
                    blocks.push(BlockKind::Scope {
                        shadows: Vec::new(),
                        awaiting_do: matches!(name.as_str(), "for" | "while"),
                        is_repeat: name == "repeat",
                    });
                }
                LuaTok::Ident(name) if !prev_member && name == "do" => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    if let Some(BlockKind::Scope { awaiting_do, .. }) = blocks.last_mut()
                        && *awaiting_do
                    {
                        *awaiting_do = false;
                    } else {
                        if blocks.len() >= MAX_LUA_DEPTH {
                            return;
                        }
                        blocks.push(BlockKind::Scope {
                            shadows: Vec::new(),
                            awaiting_do: false,
                            is_repeat: false,
                        });
                    }
                }
                LuaTok::Ident(name) if !prev_member && name == "end" => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    match blocks.last() {
                        Some(BlockKind::Fn) => {
                            blocks.pop();
                            skip_fn_depth = skip_fn_depth.saturating_sub(1);
                        }
                        Some(BlockKind::Scope {
                            is_repeat: false, ..
                        }) => {
                            if let Some(BlockKind::Scope { shadows, .. }) = blocks.pop() {
                                restore_shadows(shadows, &mut ints, &mut int_bytes);
                            }
                        }
                        Some(BlockKind::Scope {
                            is_repeat: true, ..
                        })
                        | None => {}
                    }
                }
                LuaTok::Ident(name) if !prev_member && name == "until" => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    if matches!(
                        blocks.last(),
                        Some(BlockKind::Scope {
                            is_repeat: true,
                            ..
                        })
                    ) && let Some(BlockKind::Scope { shadows, .. }) = blocks.pop()
                    {
                        restore_shadows(shadows, &mut ints, &mut int_bytes);
                    }
                }
                _ if skip_fn_depth > 0 => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                }
                LuaTok::Ident(name) if !prev_member && name == "local" => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    let shadows = blocks.last_mut().and_then(|b| match b {
                        BlockKind::Scope { shadows, .. } => Some(shadows),
                        BlockKind::Fn => None,
                    });
                    self.read_lua_local_ints(&mut cur, &mut ints, &mut int_bytes, shadows);
                }
                LuaTok::Ident(name)
                    if !prev_member && (name == "require" || name == "__require") =>
                {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    if let Some(module) = read_lua_call_str(&mut cur) {
                        self.load_lua_module(&module, base);
                    }
                }
                LuaTok::Ident(name) if !prev_member && name == "pcall" => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    if let Some(module) = read_lua_pcall_require_str(&mut cur) {
                        self.load_lua_module(&module, base);
                    }
                }
                LuaTok::Ident(name) if !prev_member && name == "dofile" => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    if let Some(target) = read_lua_call_str(&mut cur)
                        && let Some(path) = self.lua_dofile_path(&target, base)
                    {
                        self.file_as(&path, true);
                    }
                }
                LuaTok::Ident(name) if !prev_member && name == "hl" => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    if cur.peek() == &LuaTok::Sym('.') {
                        cur.next_tok();
                        if matches!(cur.peek(), LuaTok::Ident(m) if m == "config") {
                            cur.next_tok();
                            let has_paren = if cur.peek() == &LuaTok::Sym('(') {
                                cur.next_tok();
                                true
                            } else {
                                false
                            };
                            if cur.peek() == &LuaTok::Sym('{') {
                                cur.next_tok();
                                self.parse_lua_config(&mut cur, &ints);
                            }
                            if has_paren && cur.peek() == &LuaTok::Sym(')') {
                                cur.next_tok();
                            }
                        }
                    }
                }
                LuaTok::Ident(name)
                    if brace_depth == 0
                        && !prev_member
                        && !prev_cmp_prefix
                        && (cur.peek() == &LuaTok::Sym('=') || cur.peek() == &LuaTok::Sym(',')) =>
                {
                    prev_member = false;
                    prev_cmp_prefix = false;
                    if let Some(targets) = read_lua_assign_targets(&mut cur, name) {
                        let vals = read_lua_int_rhs_list(&mut cur, &ints, targets.len());
                        for (idx, var) in targets.into_iter().enumerate() {
                            if ints.contains_key(&var) {
                                let v = vals.get(idx).copied().flatten();
                                set_lua_int(&mut ints, &mut int_bytes, var, v);
                            }
                        }
                    } else if cur.peek() == &LuaTok::Sym('=') {
                        // Look past `=` so `==` sets `prev_cmp_prefix` on the comparison RHS.
                        let mut probe = cur.clone();
                        probe.next_tok();
                        if probe.peek() == &LuaTok::Sym('=') {
                            cur.next_tok();
                            cur.next_tok();
                            prev_cmp_prefix = true;
                        }
                    }
                }
                _ => {
                    prev_member = false;
                    prev_cmp_prefix = false;
                }
            }
        }
    }

    fn read_lua_local_ints(
        &self,
        cur: &mut LuaCursor<'_>,
        ints: &mut HashMap<String, Option<i64>>,
        int_bytes: &mut usize,
        mut shadows: Option<&mut LuaShadowList>,
    ) {
        if matches!(cur.peek(), LuaTok::Ident(k) if k == "function") {
            return;
        }
        let mut names: Vec<String> = Vec::new();
        loop {
            let LuaTok::Ident(var) = cur.peek().clone() else {
                return;
            };
            cur.next_tok();
            if cur.peek() == &LuaTok::Sym('<') {
                cur.next_tok();
                if matches!(cur.peek(), LuaTok::Ident(_)) {
                    cur.next_tok();
                    if cur.peek() == &LuaTok::Sym('>') {
                        cur.next_tok();
                    } else {
                        return;
                    }
                } else {
                    return;
                }
            }
            if names.len() < MAX_LUA_DEPTH {
                names.push(var);
            }
            if cur.peek() == &LuaTok::Sym(',') {
                cur.next_tok();
                continue;
            }
            break;
        }
        let vals = if cur.peek() == &LuaTok::Sym('=') {
            cur.next_tok();
            read_lua_int_rhs_list(cur, ints, names.len())
        } else {
            Vec::new()
        };
        for (idx, var) in names.into_iter().enumerate() {
            if let Some(scope) = shadows.as_deref_mut()
                && !scope.iter().any(|(k, _)| k == &var)
                && scope.len() < MAX_LUA_DEPTH
            {
                let prev = ints.get(&var).copied();
                scope.push((var.clone(), prev));
            }
            let v = vals.get(idx).copied().flatten();
            set_lua_int(ints, int_bytes, var, v);
        }
    }

    /// Iteratively scan the table body passed to `hl.config({ ... })` (the
    /// opening `{` has already been consumed). Never recurses on table depth.
    fn parse_lua_config(&mut self, cur: &mut LuaCursor<'_>, ints: &HashMap<String, Option<i64>>) {
        let mut stack: Vec<Option<String>> = Vec::new();
        let mut skip_depth: usize = 0;
        loop {
            match cur.peek().clone() {
                LuaTok::Eof => break,
                LuaTok::Sym('}') => {
                    cur.next_tok();
                    if skip_depth > 0 {
                        skip_depth -= 1;
                    } else if stack.pop().is_none() {
                        break;
                    }
                }
                LuaTok::Sym(',' | ';') => {
                    cur.next_tok();
                }
                LuaTok::Sym('{') => {
                    cur.next_tok();
                    if skip_depth > 0 || stack.len() >= MAX_LUA_DEPTH {
                        skip_depth = skip_depth.saturating_add(1);
                    } else {
                        stack.push(None);
                    }
                }
                LuaTok::Sym('[') => {
                    cur.next_tok();
                    let key = if let LuaTok::Str(s) = cur.peek().clone() {
                        cur.next_tok();
                        if cur.peek() == &LuaTok::Sym(']') {
                            cur.next_tok();
                            Some(s)
                        } else {
                            None
                        }
                    } else {
                        skip_lua_delimited(cur, '[', ']');
                        None
                    };
                    if cur.peek() == &LuaTok::Sym('=') {
                        cur.next_tok();
                        self.read_lua_entry(cur, ints, &mut stack, &mut skip_depth, key);
                    }
                }
                LuaTok::Ident(key) => {
                    cur.next_tok();
                    if cur.peek() == &LuaTok::Sym('=') {
                        cur.next_tok();
                        self.read_lua_entry(cur, ints, &mut stack, &mut skip_depth, Some(key));
                    } else {
                        skip_lua_value(cur);
                    }
                }
                _ => {
                    cur.next_tok();
                }
            }
        }
    }

    fn read_lua_entry(
        &mut self,
        cur: &mut LuaCursor<'_>,
        ints: &HashMap<String, Option<i64>>,
        stack: &mut Vec<Option<String>>,
        skip_depth: &mut usize,
        key: Option<String>,
    ) {
        if cur.peek() == &LuaTok::Sym('{') {
            cur.next_tok();
            if *skip_depth > 0 || stack.len() >= MAX_LUA_DEPTH {
                *skip_depth = skip_depth.saturating_add(1);
            } else {
                stack.push(key);
            }
            return;
        }
        let is_rounding = *skip_depth == 0
            && match (stack.as_slice(), key.as_deref()) {
                ([Some(cat)], Some("rounding")) => cat == "decoration",
                ([], Some("decoration:rounding" | "decoration.rounding")) => true,
                _ => false,
            };
        if is_rounding {
            if let Some(n) = read_lua_int(cur, ints)
                && matches!(cur.peek(), LuaTok::Sym(',' | ';' | '}') | LuaTok::Eof)
            {
                self.value = Some(n);
                return;
            }
            self.value = None;
        }
        skip_lua_value(cur);
    }

    fn load_lua_module(&mut self, module: &str, base: &Path) {
        if self.reads >= MAX_FILES {
            return;
        }
        let Some(rel) = lua_module_rel(module) else {
            return;
        };
        let all = self.lua_module_candidates(&rel, base);
        if let Some(target) = all
            .iter()
            .find(|c| std::fs::metadata(c).is_ok_and(|m| m.is_file()))
            .cloned()
        {
            if !self.required.insert(target.clone()) {
                return;
            }
            self.file(&target);
            return;
        }
        if self.load_omarchy_module(module) {
            return;
        }
        // Keep missing module candidates separate from `files` so optional
        // missing modules never displace real files from the watch budget.
        for candidate in all {
            self.remember_missing(candidate);
        }
    }

    fn load_omarchy_module(&mut self, module: &str) -> bool {
        match module {
            "default.hypr.omarchy" => {
                if !self.omarchy_defaults_applied {
                    self.omarchy_defaults_applied = true;
                    // Omarchy 4 defaults to rounding = 0 in default/hypr/looknfeel.lua.
                    self.value = Some(0);
                    if let Some(state) = self.state_dir {
                        let theme = state.join("omarchy/current/theme/hyprland.lua");
                        if std::fs::metadata(&theme).is_ok_and(|m| m.is_file()) {
                            if self.required.insert(theme.clone()) {
                                self.file(&theme);
                            }
                        } else {
                            self.remember_missing(theme);
                        }
                    }
                    if !self.omarchy_toggles_loaded {
                        self.omarchy_toggles_deferred = true;
                    }
                }
                true
            }
            "default.hypr.toggles" => {
                self.omarchy_toggles_deferred = false;
                self.load_omarchy_toggles();
                true
            }
            _ => false,
        }
    }

    fn load_omarchy_toggles(&mut self) {
        if self.omarchy_toggles_loaded {
            return;
        }
        self.omarchy_toggles_loaded = true;
        let Some(state) = self.state_dir else {
            return;
        };
        let toggles_dir = state.join("omarchy/toggles/hypr");
        let pattern = toggles_dir.join("*.lua");
        if self.globs.len() < MAX_FILES && !self.globs.contains(&pattern) {
            self.globs.push(pattern);
        }
        for path in self.list_dir_matching(&toggles_dir, "", ".lua") {
            self.file(&path);
        }
    }

    fn remember_missing(&mut self, candidate: PathBuf) {
        if self.missing.len() >= MAX_MISSING {
            return;
        }
        if !self.files.iter().any(|f| f == &candidate)
            && !self.missing.iter().any(|f| f == &candidate)
        {
            self.missing.push(candidate);
        }
    }

    fn lua_module_candidates(&self, rel: &Path, base: &Path) -> Vec<PathBuf> {
        let lua_rel = rel.with_extension("lua");
        let init_rel = rel.join("init.lua");
        let mut candidates = vec![
            self.config_dir.join(&lua_rel),
            self.config_dir.join(&init_rel),
            base.join(&lua_rel),
        ];
        if let Some(parent) = self.config_dir.parent() {
            candidates.push(parent.join(&lua_rel));
            candidates.push(parent.join(&init_rel));
        }
        if let Some(state) = self.state_dir {
            candidates.push(state.join(&lua_rel));
            candidates.push(state.join(&init_rel));
        }
        candidates
    }

    fn lua_dofile_path(&self, target: &str, base: &Path) -> Option<PathBuf> {
        if target.is_empty()
            || target.len() > MAX_EXPAND_BYTES
            || target.contains('\0')
            || target.contains('*')
        {
            return None;
        }
        let path = match target.strip_prefix("~/") {
            Some(rest) => self.home?.join(rest),
            None => base.join(target),
        };
        Some(path)
    }
}

fn lua_module_rel(module: &str) -> Option<PathBuf> {
    if module.is_empty()
        || module.len() > MAX_EXPAND_BYTES
        || module.contains('/')
        || module.contains('\\')
        || module.contains('\0')
    {
        return None;
    }
    let mut rel = PathBuf::new();
    for seg in module.split('.') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        rel.push(seg);
    }
    Some(rel)
}

fn read_lua_call_str(cur: &mut LuaCursor<'_>) -> Option<String> {
    if cur.peek() == &LuaTok::Sym('(') {
        cur.next_tok();
        let LuaTok::Str(s) = cur.next_tok() else {
            return None;
        };
        if cur.peek() == &LuaTok::Sym(')') {
            cur.next_tok();
            Some(s)
        } else {
            None
        }
    } else if let LuaTok::Str(s) = cur.peek().clone() {
        cur.next_tok();
        if is_lua_call_arg_continued(cur.peek()) {
            None
        } else {
            Some(s)
        }
    } else {
        None
    }
}

fn read_lua_pcall_require_str(cur: &mut LuaCursor<'_>) -> Option<String> {
    if cur.peek() != &LuaTok::Sym('(') {
        return None;
    }
    cur.next_tok();
    if !matches!(cur.peek(), LuaTok::Ident(f) if f == "require" || f == "__require") {
        return None;
    }
    cur.next_tok();
    if cur.peek() != &LuaTok::Sym(',') {
        return None;
    }
    cur.next_tok();
    let LuaTok::Str(module) = cur.next_tok() else {
        return None;
    };
    if cur.peek() == &LuaTok::Sym(')') {
        cur.next_tok();
        Some(module)
    } else {
        None
    }
}

fn is_lua_call_arg_continued(tok: &LuaTok) -> bool {
    matches!(
        tok,
        LuaTok::Sym(
            '.' | '+'
                | '-'
                | '*'
                | '/'
                | '%'
                | '^'
                | ':'
                | '('
                | '['
                | '&'
                | '|'
                | '~'
                | '='
                | '<'
                | '>'
        )
    ) || matches!(tok, LuaTok::Ident(kw) if kw == "and" || kw == "or")
}

fn read_lua_assign_targets(cur: &mut LuaCursor<'_>, first: String) -> Option<Vec<String>> {
    let mut probe = cur.clone();
    let mut names = vec![first];
    while probe.peek() == &LuaTok::Sym(',') {
        probe.next_tok();
        let LuaTok::Ident(next) = probe.next_tok() else {
            return None;
        };
        if names.len() >= MAX_LUA_DEPTH {
            return None;
        }
        names.push(next);
    }
    if probe.peek() != &LuaTok::Sym('=') {
        return None;
    }
    probe.next_tok();
    // Reject equality comparison (`==`).
    if probe.peek() == &LuaTok::Sym('=') {
        return None;
    }
    *cur = probe;
    Some(names)
}

fn is_lua_int_end(tok: &LuaTok) -> bool {
    match tok {
        LuaTok::Eof | LuaTok::Sym(',' | ';' | ')' | '}' | ']') => true,
        LuaTok::Ident(kw) => !matches!(kw.as_str(), "and" | "or"),
        _ => false,
    }
}

fn read_lua_int_rhs_list(
    cur: &mut LuaCursor<'_>,
    ints: &HashMap<String, Option<i64>>,
    max_targets: usize,
) -> Vec<Option<i64>> {
    let mut vals = Vec::with_capacity(max_targets);
    for idx in 0..max_targets {
        let Some(v) = read_lua_int(cur, ints) else {
            break;
        };
        if !is_lua_int_end(cur.peek()) {
            break;
        }
        vals.push(Some(v));
        if idx + 1 < max_targets && cur.peek() == &LuaTok::Sym(',') {
            cur.next_tok();
        } else {
            break;
        }
    }
    vals
}

fn set_lua_int(
    ints: &mut HashMap<String, Option<i64>>,
    int_bytes: &mut usize,
    var: String,
    val: Option<i64>,
) {
    if let Some(slot) = ints.get_mut(&var) {
        *slot = val;
        return;
    }
    let Some(cost) = var.len().checked_add(std::mem::size_of::<Option<i64>>()) else {
        return;
    };
    let Some(next) = int_bytes.checked_add(cost).filter(|&n| n <= MAX_VAR_BYTES) else {
        return;
    };
    *int_bytes = next;
    ints.insert(var, val);
}

fn remove_lua_int(ints: &mut HashMap<String, Option<i64>>, int_bytes: &mut usize, var: &str) {
    if let Some(old_key) = ints.remove_entry(var).map(|(k, _)| k) {
        let cost = old_key
            .len()
            .saturating_add(std::mem::size_of::<Option<i64>>());
        *int_bytes = int_bytes.saturating_sub(cost);
    }
}

fn read_lua_int(cur: &mut LuaCursor<'_>, ints: &HashMap<String, Option<i64>>) -> Option<i64> {
    let neg = if cur.peek() == &LuaTok::Sym('-') {
        cur.next_tok();
        true
    } else {
        false
    };
    match cur.peek().clone() {
        LuaTok::Int(n) => {
            cur.next_tok();
            Some(if neg { n.checked_neg()? } else { n })
        }
        LuaTok::Ident(name) if !neg && ints.contains_key(&name) => {
            cur.next_tok();
            ints.get(&name).copied().flatten()
        }
        _ => None,
    }
}

fn skip_lua_delimited(cur: &mut LuaCursor<'_>, open: char, close: char) {
    let mut depth: usize = 1;
    loop {
        match cur.next_tok() {
            LuaTok::Eof => break,
            LuaTok::Sym(c) if c == open => depth = depth.saturating_add(1),
            LuaTok::Sym(c) if c == close => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
}

/// Skip the remainder of a Lua table entry value without consuming its
/// terminating `,`, `;`, or `}` at depth 0.
fn skip_lua_value(cur: &mut LuaCursor<'_>) {
    let mut paren: usize = 0;
    let mut bracket: usize = 0;
    let mut brace: usize = 0;
    loop {
        match cur.peek() {
            LuaTok::Eof => break,
            LuaTok::Sym(',' | ';') if paren == 0 && bracket == 0 && brace == 0 => break,
            LuaTok::Sym('}') if paren == 0 && bracket == 0 && brace == 0 => break,
            LuaTok::Sym('(') => {
                paren = paren.saturating_add(1);
                cur.next_tok();
            }
            LuaTok::Sym(')') => {
                paren = paren.saturating_sub(1);
                cur.next_tok();
            }
            LuaTok::Sym('[') => {
                bracket = bracket.saturating_add(1);
                cur.next_tok();
            }
            LuaTok::Sym(']') => {
                bracket = bracket.saturating_sub(1);
                cur.next_tok();
            }
            LuaTok::Sym('{') => {
                brace = brace.saturating_add(1);
                cur.next_tok();
            }
            LuaTok::Sym('}') => {
                brace = brace.saturating_sub(1);
                cur.next_tok();
            }
            _ => {
                cur.next_tok();
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LuaTok {
    Ident(String),
    Str(String),
    Int(i64),
    NotInt,
    Sym(char),
    Eof,
}

/// Streaming Lua lexer: O(1) token memory, ignores comments, bounds strings.
#[derive(Clone)]
struct LuaCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    peeked: Option<LuaTok>,
}

impl<'a> LuaCursor<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
            peeked: None,
        }
    }

    fn peek(&mut self) -> &LuaTok {
        if self.peeked.is_none() {
            self.peeked = Some(self.scan());
        }
        self.peeked.as_ref().unwrap_or(&LuaTok::Eof)
    }

    fn next_tok(&mut self) -> LuaTok {
        self.peeked.take().unwrap_or_else(|| self.scan())
    }

    fn skip_ws_and_comments(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() {
                self.pos += 1;
                continue;
            }
            if b == b'-' && self.bytes.get(self.pos + 1) == Some(&b'-') {
                self.pos += 2;
                if let Some((eqs, hdr)) = long_bracket_open(self.bytes, self.pos) {
                    self.pos += hdr;
                    self.skip_long_bracket(eqs);
                } else {
                    while let Some(&c) = self.bytes.get(self.pos) {
                        self.pos += 1;
                        if c == b'\n' {
                            break;
                        }
                    }
                }
                continue;
            }
            break;
        }
    }

    fn skip_long_bracket(&mut self, eqs: usize) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if b == b']'
                && let Some(close_len) = long_bracket_close(self.bytes, self.pos, eqs)
            {
                self.pos += close_len;
                return;
            }
            self.pos += 1;
        }
    }

    fn scan_long_string(&mut self, eqs: usize) -> LuaTok {
        let mut out: Vec<u8> = Vec::new();
        let mut overflow = false;
        if self.bytes.get(self.pos) == Some(&b'\r') {
            self.pos += 1;
        }
        if self.bytes.get(self.pos) == Some(&b'\n') {
            self.pos += 1;
        }
        while let Some(&b) = self.bytes.get(self.pos) {
            if b == b']'
                && let Some(close_len) = long_bracket_close(self.bytes, self.pos, eqs)
            {
                self.pos += close_len;
                return if overflow {
                    LuaTok::NotInt
                } else {
                    LuaTok::Str(String::from_utf8_lossy(&out).into_owned())
                };
            }
            if out.len() < MAX_EXPAND_BYTES {
                out.push(b);
            } else {
                overflow = true;
            }
            self.pos += 1;
        }
        LuaTok::Eof
    }

    fn scan_quoted_string(&mut self, quote: u8) -> LuaTok {
        let mut out: Vec<u8> = Vec::new();
        let mut overflow = false;
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            if b == quote {
                return if overflow {
                    LuaTok::NotInt
                } else {
                    LuaTok::Str(String::from_utf8_lossy(&out).into_owned())
                };
            }
            if b == b'\n' || b == b'\r' {
                return LuaTok::NotInt;
            }
            let ch = if b == b'\\' {
                let Some(&esc) = self.bytes.get(self.pos) else {
                    return LuaTok::Eof;
                };
                self.pos += 1;
                match esc {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    other => other,
                }
            } else {
                b
            };
            if out.len() < MAX_EXPAND_BYTES {
                out.push(ch);
            } else {
                overflow = true;
            }
        }
        LuaTok::Eof
    }

    fn scan(&mut self) -> LuaTok {
        self.skip_ws_and_comments();
        let Some(&b) = self.bytes.get(self.pos) else {
            return LuaTok::Eof;
        };
        if b == b'"' || b == b'\'' {
            self.pos += 1;
            return self.scan_quoted_string(b);
        }
        if b == b'['
            && let Some((eqs, hdr)) = long_bracket_open(self.bytes, self.pos)
        {
            self.pos += hdr;
            return self.scan_long_string(eqs);
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = self.pos;
            while self
                .bytes
                .get(self.pos)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
            {
                self.pos += 1;
            }
            let ident = self
                .bytes
                .get(start..self.pos)
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .unwrap_or_default();
            return LuaTok::Ident(ident);
        }
        if b.is_ascii_digit() {
            let start = self.pos;
            while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                self.pos += 1;
            }
            let next = self.bytes.get(self.pos).copied();
            let is_non_int = match next {
                Some(b'.') => self.bytes.get(self.pos + 1) != Some(&b'.'),
                Some(c) => c.is_ascii_alphanumeric() || c == b'_',
                None => false,
            };
            if is_non_int {
                while self
                    .bytes
                    .get(self.pos)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.')
                {
                    self.pos += 1;
                }
                return LuaTok::NotInt;
            }
            let num = self
                .bytes
                .get(start..self.pos)
                .and_then(|s| std::str::from_utf8(s).ok())
                .and_then(|s| s.parse::<i64>().ok());
            return num.map_or(LuaTok::NotInt, LuaTok::Int);
        }
        self.pos += 1;
        LuaTok::Sym(char::from(b))
    }
}

fn long_bracket_open(bytes: &[u8], pos: usize) -> Option<(usize, usize)> {
    if bytes.get(pos) != Some(&b'[') {
        return None;
    }
    let mut i = pos + 1;
    while bytes.get(i) == Some(&b'=') {
        i += 1;
    }
    if bytes.get(i) == Some(&b'[') {
        Some((i - pos - 1, i - pos + 1))
    } else {
        None
    }
}

fn long_bracket_close(bytes: &[u8], pos: usize, eqs: usize) -> Option<usize> {
    if bytes.get(pos) != Some(&b']') {
        return None;
    }
    let mut i = pos + 1;
    let mut seen = 0;
    while seen < eqs {
        if bytes.get(i) != Some(&b'=') {
            return None;
        }
        i += 1;
        seen += 1;
    }
    (bytes.get(i) == Some(&b']')).then_some(i - pos + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_getoption() {
        assert_eq!(
            parse_rounding(r#"{"option": "decoration:rounding", "int": 0, "set": true }"#),
            Some(0)
        );
        assert_eq!(parse_rounding(r#"{"int": 10}"#), Some(10));
        assert_eq!(parse_rounding("no such option"), None);
    }

    /// GHSA-3j8x-9m9f-2v6x: the Flatpak must never be given Hyprland's
    /// control socket.
    /// Hyprland runs `dispatch exec …` from anyone who can write to it, and
    /// `:ro` does not stop writing to a socket.
    #[test]
    fn flatpak_has_no_hyprland_socket() {
        let manifest = include_str!("../../../packaging/flatpak/app.totaldrop.TotalDrop.yml");
        let grants: Vec<&str> = manifest
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("- --filesystem=") || l.starts_with("- --socket="))
            .collect();
        assert!(
            !grants.iter().any(|g| g.contains("xdg-run/hypr")),
            "the Flatpak must not see Hyprland's socket: {grants:?}"
        );
        assert!(
            grants.contains(&"- --filesystem=xdg-config/hypr:ro"),
            "the Flatpak reads Hyprland's configuration instead: {grants:?}"
        );
    }

    fn tree(test: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("totaldrop-hypr-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (name, text) in files {
            let p = dir.join(name);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(p, text).unwrap();
        }
        dir
    }

    #[test]
    fn reads_rounding_from_a_category_and_from_a_full_key() {
        let d = tree(
            "t1",
            &[(
                "hypr/hyprland.conf",
                "general {\n  gaps_in = 5\n}\ndecoration {\n  blur {\n    size = 3 # not this\n  }\n  rounding = 8\n}\n",
            )],
        );
        let (v, files) = config_rounding(&d.join("hypr/hyprland.conf"), None);
        assert_eq!(v, Some(8));
        assert_eq!(files.len(), 1);

        let d = tree(
            "t2",
            &[(
                "hypr/hyprland.conf",
                "decoration {\n  rounding = 8\n}\ndecoration:rounding=12\n",
            )],
        );
        assert_eq!(
            config_rounding(&d.join("hypr/hyprland.conf"), None).0,
            Some(12)
        );
    }

    /// Omarchy's layout: the main file sources the defaults, then the
    /// person's own file, which sets rounding through a variable.
    #[test]
    fn follows_sources_in_order_and_the_last_value_wins() {
        let d = tree(
            "t3",
            &[
                (
                    "home/.config/hypr/hyprland.conf",
                    "source = ~/.local/share/omarchy/default/hypr/looknfeel.conf\nsource = looknfeel.conf\n",
                ),
                (
                    "home/.local/share/omarchy/default/hypr/looknfeel.conf",
                    "decoration {\n    rounding = 0\n}\n",
                ),
                (
                    "home/.config/hypr/looknfeel.conf",
                    "$r = 6\ndecoration {\n    rounding = $r\n}\n",
                ),
            ],
        );
        let home = d.join("home");
        let (v, files) = config_rounding(&home.join(".config/hypr/hyprland.conf"), Some(&home));
        assert_eq!(v, Some(6));
        assert_eq!(files.len(), 3);
    }

    #[test]
    fn a_glob_source_reads_matching_files_sorted() {
        let d = tree(
            "t4",
            &[
                ("hypr/hyprland.conf", "source = conf.d/*.conf\n"),
                ("hypr/conf.d/10-a.conf", "decoration:rounding = 3\n"),
                ("hypr/conf.d/20-b.conf", "decoration:rounding = 9\n"),
                ("hypr/conf.d/30-c.txt", "decoration:rounding = 40\n"),
            ],
        );
        assert_eq!(
            config_rounding(&d.join("hypr/hyprland.conf"), None).0,
            Some(9)
        );
    }

    #[test]
    fn a_source_loop_ends_and_values_are_clamped() {
        let d = tree(
            "t5",
            &[
                (
                    "hypr/hyprland.conf",
                    "source = other.conf\ndecoration:rounding = 500\n",
                ),
                ("hypr/other.conf", "source = hyprland.conf\n"),
            ],
        );
        let (v, files) = config_rounding(&d.join("hypr/hyprland.conf"), None);
        assert_eq!(v, Some(64));
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn no_file_or_no_value_gives_none() {
        let d = tree(
            "t6",
            &[(
                "hypr/hyprland.conf",
                "# decoration:rounding = 4\ngeneral {\n}\n",
            )],
        );
        assert_eq!(config_rounding(&d.join("hypr/hyprland.conf"), None).0, None);
        assert_eq!(config_rounding(&d.join("hypr/missing.conf"), None).0, None);
    }

    /// Reading the files must not count as a change, or each reload would
    /// start the next one (notify reports opens as `Access`).
    #[test]
    fn only_changes_to_read_files_reload() {
        use notify::event::{
            AccessKind, CreateKind, DataChange, MetadataKind, ModifyKind, RenameMode,
        };
        use notify::{Event, EventKind};
        let conf = PathBuf::from("/h/.config/hypr/hyprland.conf");
        let other = PathBuf::from("/h/.config/hypr/hyprlock.conf");
        let read: HashSet<PathBuf> = [conf.clone()].into();
        let ev = |kind, p: &PathBuf| Event::new(kind).add_path(p.clone());
        assert!(!relevant(
            &ev(EventKind::Access(AccessKind::Any), &conf),
            &read
        ));
        assert!(!relevant(
            &ev(
                EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
                &conf
            ),
            &read
        ));
        assert!(relevant(
            &ev(EventKind::Modify(ModifyKind::Data(DataChange::Any)), &conf),
            &read
        ));
        assert!(!relevant(
            &ev(EventKind::Modify(ModifyKind::Data(DataChange::Any)), &other),
            &read
        ));
        assert!(relevant(
            &ev(EventKind::Create(CreateKind::File), &other),
            &read
        ));
        // An editor saving by rename, or a theme link replaced.
        assert!(relevant(
            &ev(EventKind::Modify(ModifyKind::Name(RenameMode::Any)), &other),
            &read
        ));
    }

    /// A `source` line naming a FIFO is skipped, not opened: opening it
    /// would wait for a writer forever.
    #[test]
    fn a_fifo_is_not_opened() {
        let d = tree(
            "t7",
            &[(
                "hypr/hyprland.conf",
                "source = pipe\ndecoration:rounding = 5\n",
            )],
        );
        let fifo = d.join("hypr/pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        let file = d.join("hypr/hyprland.conf");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(config_rounding(&file, None).0));
        // An upper bound for a hang, not a wait: the answer comes at once.
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(10)),
            Ok(Some(5))
        );
    }

    /// A folder removed and made again, a link replaced (Omarchy switches
    /// themes so) and an empty `source = …/*` folder are all still seen.
    #[test]
    fn watches_folders_that_can_come_back_and_links() {
        let d = tree(
            "t8",
            &[
                (
                    "hypr/hyprland.conf",
                    "source = gone/x.conf\nsource = empty.d/*.conf\nsource = theme/look.conf\n",
                ),
                ("themes/a/look.conf", "decoration:rounding = 2\n"),
            ],
        );
        std::os::unix::fs::symlink(d.join("themes/a"), d.join("hypr/theme")).unwrap();
        let (v, files) = config_rounding(&d.join("hypr/hyprland.conf"), None);
        assert_eq!(v, Some(2));
        let folders = folders_to_watch(&files, Some(&d));
        let canonical = |p: &str| std::fs::canonicalize(d.join(p)).unwrap();
        // `gone/` and `empty.d/` do not exist: their nearest folder is
        // watched, so making them is seen.
        assert!(folders.contains(&d.join("hypr")), "{folders:?}");
        assert!(!folders.contains(&d.join("hypr/gone")), "{folders:?}");
        // The link's own folder, and where it leads now.
        assert!(folders.contains(&canonical("themes/a")), "{folders:?}");
        assert!(
            files.iter().any(|f| f.ends_with("empty.d/*.conf")),
            "{files:?}"
        );

        // The folder appears: it is watched itself on the next pass.
        std::fs::create_dir(d.join("hypr/gone")).unwrap();
        std::fs::write(d.join("hypr/gone/x.conf"), "").unwrap();
        let (_, files) = config_rounding(&d.join("hypr/hyprland.conf"), None);
        assert!(folders_to_watch(&files, Some(&d)).contains(&d.join("hypr/gone")));

        // A file written in place through the link: notify may name it by
        // the link's target, and that still counts.
        let read = read_paths(&files);
        let through_target = notify::Event::new(notify::EventKind::Modify(
            notify::event::ModifyKind::Data(notify::event::DataChange::Any),
        ))
        .add_path(canonical("themes/a/look.conf"));
        assert!(relevant(&through_target, &read));
    }

    /// Links above the home folder are not followed up to `/`.
    #[test]
    fn links_above_home_are_not_watched() {
        let d = tree("t10", &[("real/home/.config/hypr/hyprland.conf", "")]);
        std::os::unix::fs::symlink(d.join("real"), d.join("link")).unwrap();
        let home = d.join("link/home");
        let files = [home.join(".config/hypr/hyprland.conf")];
        let folders = folders_to_watch(&files, Some(&home));
        assert!(!folders.contains(&d), "{folders:?}");
        assert!(folders.contains(&home.join(".config/hypr")), "{folders:?}");
    }

    /// Many `source = …/*` lines leave room for the files themselves.
    #[test]
    fn glob_lines_take_no_room_from_files() {
        let mut main: String = (0..MAX_FILES)
            .map(|i| format!("source = none{i}/*.conf\n"))
            .collect();
        main.push_str("source = look.conf\n");
        let d = tree(
            "t11",
            &[
                ("hypr/hyprland.conf", main.as_str()),
                ("hypr/look.conf", "decoration:rounding = 4\n"),
            ],
        );
        assert_eq!(
            config_rounding(&d.join("hypr/hyprland.conf"), None).0,
            Some(4)
        );
    }

    #[test]
    fn embedded_variables_expand_in_source_and_values() {
        let d = tree(
            "t13",
            &[
                (
                    "hypr/hyprland.conf",
                    "$cfg = conf.d\nsource = $cfg/look.conf\n",
                ),
                (
                    "hypr/conf.d/look.conf",
                    "$r = 9\ndecoration:rounding = $r\n",
                ),
            ],
        );
        assert_eq!(
            config_rounding(&d.join("hypr/hyprland.conf"), None).0,
            Some(9)
        );
    }

    #[test]
    fn repeated_source_overrides_earlier_rounding() {
        let d = tree(
            "t14",
            &[
                (
                    "hypr/hyprland.conf",
                    "source = base.conf\ndecoration:rounding = 10\nsource = base.conf\n",
                ),
                ("hypr/base.conf", "decoration:rounding = 3\n"),
            ],
        );
        let (v, files) = config_rounding(&d.join("hypr/hyprland.conf"), None);
        assert_eq!(v, Some(3));
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn variable_expansion_respects_memory_budgets() {
        let big = "a".repeat(3000);
        let mut conf = format!("$a = {big}\n$b = $a$a\n");
        for i in 0..30 {
            let chunk = "b".repeat(3000);
            conf.push_str(&format!("$v{i} = {chunk}\n"));
        }
        conf.push_str("decoration:rounding = 7\n");
        let d = tree("t15", &[("hypr/hyprland.conf", &conf)]);
        let mut state = Parse {
            home: None,
            state_dir: None,
            config_dir: PathBuf::new(),
            vars: HashMap::new(),
            var_bytes: 0,
            value: None,
            reads: 0,
            listed: 0,
            active: Vec::new(),
            required: HashSet::new(),
            files: Vec::new(),
            globs: Vec::new(),
            missing: Vec::new(),
            omarchy_defaults_applied: false,
            omarchy_toggles_deferred: false,
            omarchy_toggles_loaded: false,
        };
        state.file(&d.join("hypr/hyprland.conf"));
        assert!(!state.vars.contains_key("b"));
        assert!(state.var_bytes <= MAX_VAR_BYTES);
        assert_eq!(state.value.and_then(clamp), Some(7));
    }

    #[test]
    fn glob_listing_budget_is_shared_and_stops_at_max_files() {
        let d = tree(
            "t16",
            &[
                ("hypr/conf.d/a.conf", "decoration:rounding = 2\n"),
                ("hypr/conf.d/b.conf", "decoration:rounding = 5\n"),
            ],
        );
        let base = d.join("hypr");
        let mut state = Parse {
            home: None,
            state_dir: None,
            config_dir: PathBuf::new(),
            vars: HashMap::new(),
            var_bytes: 0,
            value: None,
            reads: 0,
            listed: MAX_LISTED - 1,
            active: Vec::new(),
            required: HashSet::new(),
            files: Vec::new(),
            globs: Vec::new(),
            missing: Vec::new(),
            omarchy_defaults_applied: false,
            omarchy_toggles_deferred: false,
            omarchy_toggles_loaded: false,
        };
        let first = state.sources("conf.d/*.conf", &base);
        assert!(first.len() <= 1);
        assert_eq!(state.listed, MAX_LISTED);
        assert!(state.sources("conf.d/*.conf", &base).is_empty());

        state.listed = 0;
        state.reads = MAX_FILES;
        assert!(state.sources("conf.d/*.conf", &base).is_empty());
    }

    /// Opening a FIFO returns at once instead of waiting for a writer, even
    /// without the check before it.
    #[test]
    fn opening_a_fifo_does_not_wait() {
        let d = tree("t12", &[]);
        std::fs::create_dir_all(&d).unwrap();
        let fifo = d.join("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(open_regular(&fifo).is_none()));
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(10)),
            Ok(true)
        );
    }

    /// Exactly the sandbox permissions reviewed for GHSA-3j8x-9m9f-2v6x.
    /// A new one must be added here on purpose, with its reason in the
    /// manifest: a list of what is forbidden misses grants such as
    /// `--filesystem=xdg-run` or `--socket=session-bus`.
    fn finish_args(manifest: &str) -> Vec<&str> {
        manifest
            .lines()
            .skip_while(|l| *l != "finish-args:")
            .skip(1)
            .take_while(|l| l.starts_with(' ') || l.is_empty() || l.starts_with('#'))
            .map(str::trim)
            .filter_map(|l| l.strip_prefix("- "))
            .collect()
    }

    #[test]
    fn flatpak_permissions_are_exactly_the_reviewed_ones() {
        let manifest = include_str!("../../../packaging/flatpak/app.totaldrop.TotalDrop.yml");
        let grants = finish_args(manifest);
        assert_eq!(
            grants,
            [
                "--share=network",
                "--share=ipc",
                "--socket=wayland",
                "--socket=fallback-x11",
                "--device=dri",
                "--filesystem=xdg-download/TotalDrop:create",
                "--filesystem=xdg-config/hypr:ro",
                "--filesystem=xdg-config/niri:ro",
                "--filesystem=xdg-config/omarchy:ro",
                "--filesystem=xdg-data/omarchy:ro",
                "--filesystem=~/.local/state/omarchy:ro",
                "--filesystem=xdg-config/gtk-3.0:ro",
                "--filesystem=xdg-config/gtk-4.0:ro",
                "--filesystem=xdg-config/cosmic:ro",
                "--filesystem=xdg-data/themes:ro",
            ]
        );
        let with_col0_comment = "finish-args:\n  - --share=network\n# note\n  - --filesystem=xdg-run/hypr:ro\nmodules:\n";
        assert_eq!(
            finish_args(with_col0_comment),
            ["--share=network", "--filesystem=xdg-run/hypr:ro"]
        );
    }

    /// A byte that is not UTF-8 (a Latin-1 comment) does not hide the value.
    #[test]
    fn a_file_with_a_stray_byte_is_still_read() {
        let d = tree("t9", &[]);
        std::fs::create_dir_all(d.join("hypr")).unwrap();
        std::fs::write(
            d.join("hypr/hyprland.conf"),
            b"# caf\xe9\ndecoration:rounding = 7\n",
        )
        .unwrap();
        assert_eq!(
            config_rounding(&d.join("hypr/hyprland.conf"), None).0,
            Some(7)
        );
    }

    #[test]
    fn a_double_hash_is_a_literal_hash() {
        assert_eq!(strip_comment("col = rgba(##ff) # c"), "col = rgba(#ff) ");
    }

    #[test]
    fn socket_dir_rejects_sandbox_and_traversal() {
        let rt = Some(OsString::from("/run/user/1000"));
        assert_eq!(
            socket_dir_from(false, rt.clone(), Some(OsString::from("abc123_1700"))),
            Some(PathBuf::from("/run/user/1000/hypr/abc123_1700"))
        );
        assert_eq!(
            socket_dir_from(true, rt.clone(), Some(OsString::from("abc123_1700"))),
            None
        );
        for bad in ["", ".", "..", "../escape", "a/b", "/abs", "bad\0sig"] {
            assert_eq!(
                socket_dir_from(false, rt.clone(), Some(OsString::from(bad))),
                None,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn bounded_line_discards_oversized_events_and_keeps_following_ones() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut input = vec![b'a'; 64];
            input.push(b'\n');
            input.extend_from_slice(b"configreloaded>>\n");
            let mut reader = BufReader::new(&input[..]);
            assert_eq!(
                read_bounded_line(&mut reader, 16).await.unwrap(),
                Some(String::new())
            );
            assert_eq!(
                read_bounded_line(&mut reader, 16).await.unwrap(),
                Some("configreloaded>>".to_owned())
            );
            assert_eq!(read_bounded_line(&mut reader, 16).await.unwrap(), None);
        });
    }

    #[test]
    fn rounding_at_caps_oversized_reply() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let sock =
                std::env::temp_dir().join(format!("totaldrop-hypr-{}.sock", std::process::id()));
            let _ = std::fs::remove_file(&sock);
            let listener = tokio::net::UnixListener::bind(&sock).unwrap();
            let server = tokio::spawn(async move {
                if let Ok((mut s, _)) = listener.accept().await {
                    let mut req = [0u8; 64];
                    let _ = s.read(&mut req).await;
                    let big = vec![b' '; MAX_IPC_BYTES + 128];
                    let _ = s.write_all(&big).await;
                }
            });
            assert_eq!(rounding_at(&sock).await, None);
            let _ = server.await;
            let _ = std::fs::remove_file(&sock);
        });
    }

    #[test]
    fn lua_reads_hl_config_nested_sugar_and_bracket_keys() {
        let d = tree(
            "t17",
            &[(
                "hypr/hyprland.lua",
                r#"
                local decoy = { decoration = { rounding = 99 } }
                other.hl.config({ decoration = { rounding = 88 } })
                hl.config({
                    general = { gaps_in = 5 },
                    decoration = {
                        blur = { rounding = 77, size = 3 },
                        rounding = 14,
                        rounding_power = 4.5,
                    },
                })
                hl.config { ["decoration:rounding"] = 8 }
                hl.config({ ["decoration.rounding"] = 11 })
                "#,
            )],
        );
        let (v, files) = config_rounding(&d.join("hypr/hyprland.lua"), None);
        assert_eq!(v, Some(11));
        assert_eq!(files.len(), 1);

        let d2 = tree(
            "t17b",
            &[(
                "hypr/hyprland.lua",
                "hl.config({ decoration = { blur = { rounding = 77 }, rounding = 6 } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d2.join("hypr/hyprland.lua"), None).0,
            Some(6)
        );
    }

    #[test]
    fn lua_handles_local_ints_and_clears_unresolved_rounding() {
        let d = tree(
            "t18",
            &[(
                "hypr/hyprland.lua",
                r#"
                local r = 9
                hl.config({
                    decoration = {
                        rounding = r,
                        shadow = { enabled = true },
                        extra = bar({ rounding = 55 }),
                    },
                })
                "#,
            )],
        );
        assert_eq!(
            config_rounding(&d.join("hypr/hyprland.lua"), None).0,
            Some(9)
        );

        for (label, snippet) in [
            (
                "t18_float",
                "hl.config({ decoration = { rounding = 9 } })\nhl.config({ decoration = { rounding = 3.5 } })\n",
            ),
            (
                "t18_expr",
                "hl.config({ decoration = { rounding = 9 } })\nhl.config({ decoration = { rounding = 4 + 2 } })\n",
            ),
            (
                "t18_field",
                "hl.config({ decoration = { rounding = 6 } })\nhl.config({ decoration = { rounding = theme.r } })\n",
            ),
        ] {
            let d_clear = tree(label, &[("hypr/hyprland.lua", snippet)]);
            assert_eq!(
                config_rounding(&d_clear.join("hypr/hyprland.lua"), None).0,
                None,
                "{label}"
            );
        }

        let neg = tree(
            "t18b",
            &[(
                "hypr/hyprland.lua",
                "hl.config({ decoration = { rounding = -4 } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&neg.join("hypr/hyprland.lua"), None).0,
            Some(0)
        );
    }

    #[test]
    fn lua_follows_require_memoizes_and_rejects_traversal() {
        let d = tree(
            "t19",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    r#"
                    require("base")
                    hl.config({ decoration = { rounding = 10 } })
                    require("base")
                    pcall(require, "hypr.docking")
                    __require("../escape")
                    require("a/b")
                    require("missing_mod")
                    "#,
                ),
                (
                    "home/.config/hypr/base.lua",
                    "hl.config({ decoration = { rounding = 3 } })\n",
                ),
                (
                    "home/.config/hypr/docking.lua",
                    "hl.config({ decoration = { rounding = 12 } })\n",
                ),
                (
                    "home/.config/escape.lua",
                    "hl.config({ decoration = { rounding = 64 } })\n",
                ),
            ],
        );
        let (v, files) = config_rounding(&d.join("home/.config/hypr/hyprland.lua"), None);
        assert_eq!(v, Some(12));
        assert!(files.iter().any(|p| p.ends_with("missing_mod.lua")));
        assert!(!files.iter().any(|p| p.ends_with("escape.lua")));

        let memo = tree(
            "t19b",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "require(\"base\")\nhl.config({ decoration = { rounding = 10 } })\nrequire(\"base\")\n",
                ),
                (
                    "home/.config/hypr/base.lua",
                    "hl.config({ decoration = { rounding = 3 } })\n",
                ),
            ],
        );
        assert_eq!(
            config_rounding(&memo.join("home/.config/hypr/hyprland.lua"), None).0,
            Some(10)
        );
    }

    #[test]
    fn lua_dofile_repeats_and_stops_on_cycles() {
        let d = tree(
            "t20",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "dofile(\"~/shared.lua\")\nhl.config({ decoration = { rounding = 10 } })\ndofile(\"~/shared.lua\")\ndofile(\"a.lua\")\n",
                ),
                (
                    "home/shared.lua",
                    "hl.config({ decoration = { rounding = 4 } })\n",
                ),
                ("home/.config/hypr/a.lua", "dofile(\"b.lua\")\n"),
                ("home/.config/hypr/b.lua", "dofile(\"a.lua\")\n"),
            ],
        );
        let (v, _) = config_rounding(
            &d.join("home/.config/hypr/hyprland.lua"),
            Some(&d.join("home")),
        );
        assert_eq!(v, Some(4));
    }

    #[test]
    fn lua_takes_precedence_over_conf_and_conf_watches_lua() {
        let d_both = tree(
            "t21a",
            &[
                ("hypr/hyprland.conf", "decoration:rounding = 5\n"),
                (
                    "hypr/hyprland.lua",
                    "hl.config({ decoration = { rounding = 16 } })\n",
                ),
            ],
        );
        let (v, _) = active_config_rounding(&d_both.join("hypr"), None, None);
        assert_eq!(v, Some(16));

        let d_conf = tree(
            "t21b",
            &[("hypr/hyprland.conf", "decoration:rounding = 5\n")],
        );
        let (v, files) = active_config_rounding(&d_conf.join("hypr"), None, None);
        assert_eq!(v, Some(5));
        assert!(files.iter().any(|p| p.ends_with("hyprland.lua")));
    }

    #[test]
    fn lua_skips_comments_long_strings_bad_utf8_and_deep_nesting() {
        let d = tree("t22", &[]);
        std::fs::create_dir_all(d.join("hypr")).unwrap();
        let mut raw = Vec::new();
        raw.extend_from_slice(b"-- caf\xe9\n-- hl.config({ decoration = { rounding = 99 } })\n");
        raw.extend_from_slice(b"--[=[ hl.config({ decoration = { rounding = 88 } }) ]=]\n");
        raw.extend_from_slice(b"local s = [[ hl.config({ decoration = { rounding = 77 } }) ]]\n");
        let deep_open = "{".repeat(500);
        let deep_close = "}".repeat(500);
        raw.extend_from_slice(
            format!(
                "hl.config({{ deep = {deep_open}{deep_close}, decoration = {{ rounding = 7 }} }})\n"
            )
            .as_bytes(),
        );
        std::fs::write(d.join("hypr/hyprland.lua"), &raw).unwrap();
        assert_eq!(
            config_rounding(&d.join("hypr/hyprland.lua"), None).0,
            Some(7)
        );
    }

    #[test]
    fn lua_follows_assigned_require_pcall_const_and_reassignment() {
        let d_req = tree(
            "t23a",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "local look = require(\"look\")\n",
                ),
                (
                    "home/.config/hypr/look.lua",
                    "hl.config({ decoration = { rounding = 12 } })\n",
                ),
            ],
        );
        let (v, files) = config_rounding(&d_req.join("home/.config/hypr/hyprland.lua"), None);
        assert_eq!(v, Some(12));
        assert!(files.iter().any(|p| p.ends_with("look.lua")));

        let d_pcall = tree(
            "t23b",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "local ok = pcall(require, \"look\")\n",
                ),
                (
                    "home/.config/hypr/look.lua",
                    "hl.config({ decoration = { rounding = 12 } })\n",
                ),
            ],
        );
        let (v, files) = config_rounding(&d_pcall.join("home/.config/hypr/hyprland.lua"), None);
        assert_eq!(v, Some(12));
        assert!(files.iter().any(|p| p.ends_with("look.lua")));

        let d_const = tree(
            "t23c",
            &[(
                "hypr/hyprland.lua",
                "local r <const> = 12\nhl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_const.join("hypr/hyprland.lua"), None).0,
            Some(12)
        );

        let d_reassign = tree(
            "t23d",
            &[(
                "hypr/hyprland.lua",
                "local r = 5\nlocal decoy = { r = 99 }\nif r == 5 then r = 12 end\nhl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_reassign.join("hypr/hyprland.lua"), None).0,
            Some(12)
        );

        let d_cmp = tree(
            "t23e",
            &[(
                "hypr/hyprland.lua",
                "local r = 5\nlocal decoy = { r = 99 }\nif r == 5 then hl.config({ decoration = { rounding = r } }) end\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_cmp.join("hypr/hyprland.lua"), None).0,
            Some(5)
        );

        let d_forget = tree(
            "t23f",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "local r = 5\nr = 4 + 2\nlocal ok = pcall(require, \"look\")\nhl.config({ decoration = { rounding = r } })\n",
                ),
                ("home/.config/hypr/look.lua", "-- no rounding here\n"),
            ],
        );
        let (v, files) = config_rounding(&d_forget.join("home/.config/hypr/hyprland.lua"), None);
        assert_eq!(v, None);
        assert!(files.iter().any(|p| p.ends_with("look.lua")));

        let d_reassign_req = tree(
            "t23g",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "local r = 5\nr = require(\"look\")\nhl.config({ decoration = { rounding = r } })\n",
                ),
                ("home/.config/hypr/look.lua", "-- no rounding here\n"),
            ],
        );
        let (v, files) =
            config_rounding(&d_reassign_req.join("home/.config/hypr/hyprland.lua"), None);
        assert_eq!(v, None);
        assert!(files.iter().any(|p| p.ends_with("look.lua")));
    }

    #[test]
    fn lua_handles_dofile_scopes_multi_assign_and_strict_calls() {
        // 1. Extensionless dofile target parses as Lua.
        let d_dofile = tree(
            "t24_dofile",
            &[
                ("hypr/hyprland.lua", "dofile(\"look\")\n"),
                (
                    "hypr/look",
                    "hl.config({ decoration = { rounding = 27 } })\n",
                ),
            ],
        );
        assert_eq!(
            config_rounding(&d_dofile.join("hypr/hyprland.lua"), None).0,
            Some(27)
        );

        // 2. Uncalled function bodies (with nested blocks) are ignored.
        let d_fn = tree(
            "t24_fn",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "hl.config({ decoration = { rounding = 5 } })\n\
                     local function unused()\n\
                         if true then return 1 end\n\
                         require(\"side\")\n\
                         hl.config({ decoration = { rounding = 27 } })\n\
                     end\n\
                     local f = function()\n\
                         pcall(require, \"side\")\n\
                         hl.config({ decoration = { rounding = 33 } })\n\
                     end\n",
                ),
                (
                    "home/.config/hypr/side.lua",
                    "hl.config({ decoration = { rounding = 44 } })\n",
                ),
            ],
        );
        let (v, files) = config_rounding(&d_fn.join("home/.config/hypr/hyprland.lua"), None);
        assert_eq!(v, Some(5));
        assert!(!files.iter().any(|p| p.ends_with("side.lua")));

        // 3. Unsupported reassignment invalidates value without forgetting the local.
        let d_restore = tree(
            "t24_restore",
            &[(
                "hypr/hyprland.lua",
                "local r = 5\nr = 4 + 2\nr = 27\nhl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_restore.join("hypr/hyprland.lua"), None).0,
            Some(27)
        );

        // 4. Multiple assignment updates tracked locals (including swap and invalidation).
        let d_multi_assign = tree(
            "t24_multi_assign",
            &[(
                "hypr/hyprland.lua",
                "local r = 5\nr, other = 27, 1\nhl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_multi_assign.join("hypr/hyprland.lua"), None).0,
            Some(27)
        );
        let d_multi_assign_second = tree(
            "t24_multi_assign_second",
            &[(
                "hypr/hyprland.lua",
                "local r = 5\nother, r = 1, 19\nhl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_multi_assign_second.join("hypr/hyprland.lua"), None).0,
            Some(19)
        );
        let d_swap = tree(
            "t24_swap",
            &[(
                "hypr/hyprland.lua",
                "local a, b = 5, 13\na, b = b, a\nhl.config({ decoration = { rounding = a } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_swap.join("hypr/hyprland.lua"), None).0,
            Some(13)
        );

        // 5. Multiple local declaration tracks each name.
        let d_multi_local = tree(
            "t24_multi_local",
            &[(
                "hypr/hyprland.lua",
                "local r, other = 5, 1\nhl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_multi_local.join("hypr/hyprland.lua"), None).0,
            Some(5)
        );

        // 6. Alternative module candidate `look/init.lua` is retained for watching.
        let d_watch = tree(
            "t24_watch",
            &[(
                "home/.config/hypr/hyprland.lua",
                "pcall(require, \"look\")\n",
            )],
        );
        std::fs::create_dir_all(d_watch.join("home/.config/hypr/look")).unwrap();
        let (_, files) = config_rounding(&d_watch.join("home/.config/hypr/hyprland.lua"), None);
        assert!(files.iter().any(|p| p.ends_with("look.lua")));
        assert!(files.iter().any(|p| p.ends_with("look/init.lua")));

        // 7. Concatenated require / pcall(require, ...) arguments are rejected.
        let d_concat = tree(
            "t24_concat",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "require(\"base\" .. \".look\")\npcall(require, \"base\" .. \".look\")\nrequire \"base\" .. \".look\"\n",
                ),
                (
                    "home/.config/hypr/base.lua",
                    "hl.config({ decoration = { rounding = 3 } })\n",
                ),
            ],
        );
        let (v, files) = config_rounding(&d_concat.join("home/.config/hypr/hyprland.lua"), None);
        assert_eq!(v, None);
        assert!(!files.iter().any(|p| p.ends_with("base.lua")));

        // 8. Logical/comparison/bitwise initializers are rejected completely.
        let d_logic = tree(
            "t24_logic",
            &[(
                "hypr/hyprland.lua",
                "local r = 5 and 27\nhl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_logic.join("hypr/hyprland.lua"), None).0,
            None
        );

        // 9. Nested local shadowing restores outer value on `end`.
        let d_scope = tree(
            "t24_scope",
            &[(
                "hypr/hyprland.lua",
                "local r = 5\ndo local r = 27 end\nhl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_scope.join("hypr/hyprland.lua"), None).0,
            Some(5)
        );
    }

    #[test]
    fn omarchy_4_lua_layout_orders_default_theme_user_and_toggles() {
        let d = tree(
            "t25_omarchy4",
            &[
                (
                    "home/.config/hypr/hyprland.lua",
                    "require(\"default.hypr.omarchy\")\nrequire(\"looknfeel\")\n",
                ),
                (
                    "home/.local/state/omarchy/current/theme/hyprland.lua",
                    "hl.config({ decoration = { rounding = 6 } })\n",
                ),
            ],
        );
        let home = d.join("home");
        let state = home.join(".local/state");
        let hypr = home.join(".config/hypr");

        // Theme (6) overrides default (0).
        let (v, files) = active_config_rounding(&hypr, Some(&home), Some(&state));
        assert_eq!(v, Some(6));
        assert!(
            files
                .iter()
                .any(|p| p.ends_with("omarchy/current/theme/hyprland.lua")),
            "{files:?}"
        );
        assert!(
            files
                .iter()
                .any(|p| p.ends_with("omarchy/toggles/hypr/*.lua")),
            "{files:?}"
        );

        // User module (8) overrides theme (6).
        std::fs::write(
            hypr.join("looknfeel.lua"),
            "hl.config({ decoration = { rounding = 8 } })\n",
        )
        .unwrap();
        let (v, _) = active_config_rounding(&hypr, Some(&home), Some(&state));
        assert_eq!(v, Some(8));

        // Toggles override user modules in sorted order (even when default.hypr.toggles is implicit).
        let toggles = state.join("omarchy/toggles/hypr");
        std::fs::create_dir_all(&toggles).unwrap();
        std::fs::write(
            toggles.join("10-corners-sharp.lua"),
            "hl.config({ decoration = { rounding = 0 } })\n",
        )
        .unwrap();
        std::fs::write(
            toggles.join("20-corners-rounded.lua"),
            "hl.config({ decoration = { rounding = 6 } })\n",
        )
        .unwrap();
        let (v, files) = active_config_rounding(&hypr, Some(&home), Some(&state));
        assert_eq!(v, Some(6));
        assert!(files.iter().any(|p| p.ends_with("10-corners-sharp.lua")));
        assert!(files.iter().any(|p| p.ends_with("20-corners-rounded.lua")));

        // Explicit require("default.hypr.toggles") applies toggles where placed.
        std::fs::write(
            hypr.join("hyprland.lua"),
            "require(\"default.hypr.omarchy\")\nrequire(\"looknfeel\")\nrequire(\"default.hypr.toggles\")\n",
        )
        .unwrap();
        std::fs::remove_file(toggles.join("20-corners-rounded.lua")).unwrap();
        assert_eq!(
            active_config_rounding(&hypr, Some(&home), Some(&state)).0,
            Some(0)
        );

        // Without theme or toggles, Omarchy 4 default is 0.
        std::fs::remove_file(toggles.join("10-corners-sharp.lua")).unwrap();
        std::fs::remove_file(hypr.join("looknfeel.lua")).unwrap();
        std::fs::remove_file(state.join("omarchy/current/theme/hyprland.lua")).unwrap();
        let (v, files) = active_config_rounding(&hypr, Some(&home), Some(&state));
        assert_eq!(v, Some(0));
        assert!(
            files
                .iter()
                .any(|p| p.ends_with("omarchy/current/theme/hyprland.lua")),
            "{files:?}"
        );
    }

    #[test]
    fn lua_block_overflow_repeat_scope_missing_watch_and_loop_header_closure() {
        // 1. Function opened past MAX_LUA_DEPTH cannot leak hl.config.
        let mut overflow = String::from("hl.config({ decoration = { rounding = 5 } })\n");
        overflow.push_str(&"do ".repeat(MAX_LUA_DEPTH));
        overflow.push_str(
            "local function unused() if true then end hl.config({ decoration = { rounding = 27 } }) end ",
        );
        overflow.push_str(&"end ".repeat(MAX_LUA_DEPTH));
        let d_overflow = tree("t26_overflow", &[("hypr/hyprland.lua", &overflow)]);
        assert_eq!(
            config_rounding(&d_overflow.join("hypr/hyprland.lua"), None).0,
            Some(5)
        );

        // 2. repeat..until forms a scope so inner locals do not leak.
        let d_repeat = tree(
            "t26_repeat",
            &[(
                "hypr/hyprland.lua",
                "local r = 5 repeat local r = 27 until true hl.config({ decoration = { rounding = r } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_repeat.join("hypr/hyprland.lua"), None).0,
            Some(5)
        );

        // 3. Many missing optional modules do not displace real files from watch list.
        let mut many_missing: String = (0..16)
            .map(|i| format!("pcall(require, \"missing_{i}\")\n"))
            .collect();
        many_missing.push_str("require(\"look\")\n");
        let d_missing = tree(
            "t26_missing",
            &[
                ("home/.config/hypr/hyprland.lua", &many_missing),
                (
                    "home/.config/hypr/look.lua",
                    "hl.config({ decoration = { rounding = 4 } })\n",
                ),
            ],
        );
        let (v, files) = config_rounding(&d_missing.join("home/.config/hypr/hyprland.lua"), None);
        assert_eq!(v, Some(4));
        assert!(
            files.iter().any(|p| p.ends_with("look.lua")),
            "real module displaced by missing candidates: {files:?}"
        );

        // 4. Function literal inside a for/while header does not consume the loop's `do`.
        let d_loop_fn = tree(
            "t26_loop_fn",
            &[(
                "hypr/hyprland.lua",
                "local function f() for _, x in ipairs(map(t, function(v) return v end)) do g(x) end end\n\
                 hl.config({ decoration = { rounding = 6 } })\n",
            )],
        );
        assert_eq!(
            config_rounding(&d_loop_fn.join("hypr/hyprland.lua"), None).0,
            Some(6)
        );
    }
}
