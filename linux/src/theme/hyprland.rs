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

/// Hyprland's main configuration file on the host, usually
/// `~/.config/hypr/hyprland.conf`.
fn config_file() -> Option<PathBuf> {
    host::config_dir().map(|d| d.join("hypr").join("hyprland.conf"))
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
        let file = config_file()?;
        let home = host::host_home_dir();
        return tokio::task::spawn_blocking(move || config_rounding(&file, home.as_deref()).0)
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

    let Some(file) = config_file() else { return };
    let home = host::host_home_dir();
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
        let (f, h) = (file.clone(), home.clone());
        let Ok((files, folders)) = tokio::task::spawn_blocking(move || {
            let (_, files) = config_rounding(&f, h.as_deref());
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

/// `decoration:rounding` from Hyprland's configuration starting at `file`,
/// following `source = …` lines in order; the last value set wins, as in
/// Hyprland. Also returns every file read. `None` when no file sets it.
fn config_rounding(file: &Path, home: Option<&Path>) -> (Option<i32>, Vec<PathBuf>) {
    let mut state = Parse {
        home,
        vars: HashMap::new(),
        var_bytes: 0,
        value: None,
        reads: 0,
        listed: 0,
        active: Vec::new(),
        files: Vec::new(),
        globs: Vec::new(),
    };
    state.file(file);
    let value = state.value.and_then(clamp);
    let mut files = state.files;
    files.extend(state.globs);
    (value, files)
}

struct Parse<'a> {
    home: Option<&'a Path>,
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
    /// Unique file paths tried (kept deduplicated for watching).
    files: Vec<PathBuf>,
    /// `source = …/*` patterns, kept apart so they take no room from the
    /// files, and so their folder is watched even while empty or missing.
    globs: Vec<PathBuf>,
}

impl Parse<'_> {
    fn file(&mut self, path: &Path) {
        if self.reads >= MAX_FILES || self.active.iter().any(|f| f == path) {
            return;
        }
        self.reads += 1;
        if self.files.len() < MAX_FILES && !self.files.iter().any(|f| f == path) {
            self.files.push(path.to_path_buf());
        }
        self.active.push(path.to_path_buf());
        self.read_file(path);
        self.active.pop();
    }

    fn read_file(&mut self, path: &Path) {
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
            vars: HashMap::new(),
            var_bytes: 0,
            value: None,
            reads: 0,
            listed: 0,
            active: Vec::new(),
            files: Vec::new(),
            globs: Vec::new(),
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
            vars: HashMap::new(),
            var_bytes: 0,
            value: None,
            reads: 0,
            listed: MAX_LISTED - 1,
            active: Vec::new(),
            files: Vec::new(),
            globs: Vec::new(),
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
}
