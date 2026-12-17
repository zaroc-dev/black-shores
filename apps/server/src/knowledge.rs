//! PC-10 shared Markdown vault (K1–K4).
//!
//! The files under `BS_VAULT_DIR` are authoritative; ordinary editors may change them at any
//! time. The database keeps observed digests, immutable snapshots for history and rollback,
//! preserved conflicting submissions, review proposals and clarifications.
//!
//! Layout and default access:
//! - `projects/<KEY>/…` belongs to project `KEY`.
//! - `shared/…` holds explicitly shared references.
//! - everything else (for example `private/…`) is visible to the owner only.
//!
//! The owner sees the whole vault. A specialist sees the project of an issue it can currently
//! access plus `shared/`; the active coordinator names a project. Every listing, count,
//! backlink, attachment and search result is computed from that view only, and access is
//! checked before any file is opened. Symbolic links, hard-linked files, hidden names and path
//! escapes are refused. Notes are evidence: they never grant access or authority.

use crate::api::{self, Error, Result, forbidden, invalid, missing};
use crate::{auth, authority};
use axum::{
    Extension, Json, Router,
    extract::{Path as UrlPath, RawQuery, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::RwLock,
};
use tokio_postgres::Transaction;

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FILES: usize = 10_000;
const MAX_DEPTH: usize = 16;
const MAX_TERMS: usize = 8;
const MAX_REFS: usize = 10;
const DEFAULT_LIMIT: usize = 20;
const MAX_LIMIT: usize = 100;
const EXCERPT_CHARS: usize = 600;

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

static DIR_OVERRIDE: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Tests point the vault at a temporary directory instead of `BS_VAULT_DIR`.
#[cfg(test)]
pub fn set_vault_dir(dir: Option<PathBuf>) {
    *DIR_OVERRIDE.write().unwrap() = dir;
}

/// Create the configured vault directory at startup (owner-only permissions when new).
pub fn prepare() -> crate::Result<()> {
    if let Some(dir) = configured_dir() {
        if !dir.is_absolute() {
            return Err("BS_VAULT_DIR must be an absolute path".into());
        }
        if !dir.exists() {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)?;
        }
    }
    Ok(())
}

fn configured_dir() -> Option<PathBuf> {
    if let Some(dir) = DIR_OVERRIDE.read().unwrap().clone() {
        return Some(dir);
    }
    std::env::var_os("BS_VAULT_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn unavailable() -> Error {
    Error(
        StatusCode::SERVICE_UNAVAILABLE,
        json!({"error":"vault_unavailable"}),
    )
}

/// The canonical vault directory. The configured root itself may be a link; nothing below it.
fn vault_root() -> Result<PathBuf> {
    let dir = configured_dir().ok_or_else(unavailable)?;
    if !dir.is_absolute() {
        return Err(unavailable());
    }
    let canonical = dir.canonicalize().map_err(|_| unavailable())?;
    if !canonical.is_dir() {
        return Err(unavailable());
    }
    Ok(canonical)
}

fn fail(status: StatusCode, code: &str) -> Error {
    Error(status, json!({ "error": code }))
}

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

/// Normalize an untrusted relative vault path. Rejects escapes, hidden names and odd bytes.
pub fn normalize(raw: &str) -> Result<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 400 || raw.starts_with('/') {
        return Err(fail(StatusCode::BAD_REQUEST, "invalid_path"));
    }
    let mut parts = Vec::new();
    for part in raw.split('/') {
        let bad = part.is_empty()
            || part.starts_with('.')
            || part.len() > 255
            || part.chars().any(|c| c.is_control() || c == '\\');
        if bad {
            return Err(fail(StatusCode::BAD_REQUEST, "invalid_path"));
        }
        parts.push(part);
    }
    if parts.len() > MAX_DEPTH {
        return Err(fail(StatusCode::BAD_REQUEST, "invalid_path"));
    }
    Ok(parts.join("/"))
}

fn is_note(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".md")
}

/// Which top-level area a normalized path belongs to.
#[derive(Debug, PartialEq)]
enum Area<'a> {
    Shared,
    Project(&'a str),
    Private,
}

fn area_of(path: &str) -> Area<'_> {
    let mut it = path.split('/');
    match (it.next(), it.next(), it.next()) {
        (Some("shared"), Some(_), _) => Area::Shared,
        (Some("projects"), Some(key), Some(_)) => Area::Project(key),
        _ => Area::Private,
    }
}

// ---------------------------------------------------------------------------
// Symlink-resistant filesystem access
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum FsError {
    Missing,
    /// A symbolic link, hard link or non-regular file was found on the path.
    Unsafe,
    TooLarge,
    Io,
}

impl From<io::Error> for FsError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::NotFound {
            FsError::Missing
        } else {
            FsError::Io
        }
    }
}

/// Check each component below `root` without following links. Returns the final metadata.
fn lstat_chain(root: &Path, rel: &str) -> std::result::Result<fs::Metadata, FsError> {
    let mut current = root.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    let mut meta = None;
    for (i, part) in parts.iter().enumerate() {
        current.push(part);
        let m = fs::symlink_metadata(&current)?;
        if m.file_type().is_symlink() {
            return Err(FsError::Unsafe);
        }
        if i + 1 < parts.len() && !m.is_dir() {
            return Err(FsError::Missing);
        }
        meta = Some(m);
    }
    meta.ok_or(FsError::Missing)
}

/// Read a regular, singly linked file. The opened handle must be the inode that was checked.
fn read_file(root: &Path, rel: &str) -> std::result::Result<Vec<u8>, FsError> {
    use std::io::Read;
    let meta = lstat_chain(root, rel)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(FsError::Unsafe);
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(FsError::TooLarge);
    }
    let file = fs::File::open(root.join(rel))?;
    let opened = file.metadata()?;
    if opened.dev() != meta.dev() || opened.ino() != meta.ino() || !opened.is_file() {
        return Err(FsError::Unsafe);
    }
    let mut bytes = Vec::with_capacity(opened.len() as usize);
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(FsError::TooLarge);
    }
    Ok(bytes)
}

/// Optional read: a missing file is `None`; links and other unsafe entries are errors.
fn read_optional(root: &Path, rel: &str) -> Result<Option<Vec<u8>>> {
    match read_file(root, rel) {
        Ok(b) => Ok(Some(b)),
        Err(FsError::Missing) => Ok(None),
        Err(FsError::Unsafe) => Err(fail(StatusCode::CONFLICT, "unsafe_path")),
        Err(FsError::TooLarge) => Err(fail(StatusCode::PAYLOAD_TOO_LARGE, "too_large")),
        Err(FsError::Io) => Err(unavailable()),
    }
}

/// Replace `rel` atomically: write a hidden temporary file beside it, sync, then rename.
fn write_file(root: &Path, rel: &str, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let io_fail = |_| unavailable();
    let mut dir = root.to_path_buf();
    let parts: Vec<&str> = rel.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        dir.push(part);
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
            Ok(_) => return Err(fail(StatusCode::CONFLICT, "unsafe_path")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&dir).map_err(io_fail)?;
            }
            Err(_) => return Err(unavailable()),
        }
    }
    let target = dir.join(parts[parts.len() - 1]);
    match fs::symlink_metadata(&target) {
        Ok(m) if !m.is_file() || m.file_type().is_symlink() || m.nlink() != 1 => {
            return Err(fail(StatusCode::CONFLICT, "unsafe_path"));
        }
        _ => {}
    }
    let tmp = dir.join(format!(".bs-{}.tmp", random_hex()));
    let result = (|| -> io::Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, &target)?;
        if let Ok(d) = fs::File::open(&dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(unavailable());
    }
    Ok(())
}

fn random_hex() -> String {
    let mut bytes = [0u8; 12];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
    hex(&bytes)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex(&Sha256::digest(bytes)))
}

/// One visible file found by a walk.
struct Entry {
    path: String,
}

/// Walk `start` (a normalized directory path) without following links or entering hidden
/// directories. Unsafe entries are skipped, so they never appear in listings or counts.
fn walk(root: &Path, start: &str, out: &mut Vec<Entry>) {
    fn visit(root: &Path, rel: &str, depth: usize, out: &mut Vec<Entry>) {
        if depth > MAX_DEPTH || out.len() >= MAX_FILES {
            return;
        }
        let Ok(entries) = fs::read_dir(root.join(rel)) else {
            return;
        };
        let mut names: Vec<(String, fs::FileType)> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| Some((e.file_name().into_string().ok()?, e.file_type().ok()?)))
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, ty) in names {
            let child = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if normalize(&child).is_err() || ty.is_symlink() {
                continue;
            }
            if ty.is_dir() {
                visit(root, &child, depth + 1, out);
            } else if ty.is_file() {
                if out.len() >= MAX_FILES {
                    return;
                }
                if fs::symlink_metadata(root.join(&child)).is_ok_and(|m| m.nlink() == 1) {
                    out.push(Entry { path: child });
                }
            }
        }
    }
    if !start.is_empty() {
        match lstat_chain(root, start) {
            Ok(m) if m.is_dir() => {}
            _ => return,
        }
    }
    visit(root, start, 0, out);
}

// ---------------------------------------------------------------------------
// Authorized views
// ---------------------------------------------------------------------------

/// What one caller may see in one request.
struct View {
    owner: bool,
    /// Project the request is scoped to (current project first in search order).
    project: Option<(String, String)>, // (project id, key)
    /// Owner global view: the entire vault.
    global: bool,
}

impl View {
    fn allows(&self, path: &str) -> bool {
        if self.owner && self.global {
            return true;
        }
        match area_of(path) {
            Area::Shared => true,
            Area::Project(key) => self.project.as_ref().is_some_and(|(_, k)| k == key),
            Area::Private => false,
        }
    }

    /// Directories to search in priority order.
    fn starts(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some((_, key)) = &self.project {
            v.push(format!("projects/{key}"));
        }
        v.push("shared".to_owned());
        if self.owner && self.global {
            v.push(String::new());
        }
        v
    }

    /// Owner may read anything; others only their view.
    fn can_read(&self, path: &str) -> bool {
        self.owner || self.allows(path)
    }
}

/// `(is owner, is active coordinator)` for an enabled actor; disabled actors are refused.
pub(crate) async fn actor_kind(tx: &Transaction<'_>, actor: &auth::Actor) -> Result<(bool, bool)> {
    let row = tx
        .query_opt(
            "SELECT a.disabled_at IS NULL,
                    w.owner_actor_id = a.id,
                    EXISTS(SELECT 1 FROM coordinator_binding cb
                           WHERE cb.workspace_id = a.workspace_id AND cb.actor_id = a.id)
             FROM actor a JOIN workspace w ON w.id = a.workspace_id
             JOIN local_workspace lw ON lw.id = w.id
             WHERE a.id = $1",
            &[&actor.id],
        )
        .await?
        .ok_or_else(forbidden)?;
    if !row.get::<_, bool>(0) {
        return Err(forbidden());
    }
    let owner = row.get::<_, bool>(1) && actor.kind == "human";
    let coordinator = row.get::<_, bool>(2) && actor.kind == "coordinator";
    Ok((owner, coordinator))
}

/// Resolve the caller's view. Access is checked here, before any file is touched.
async fn resolve_view(
    tx: &Transaction<'_>,
    actor: &auth::Actor,
    project_key: Option<&str>,
    issue_id: Option<&str>,
) -> Result<View> {
    let (owner, coordinator) = actor_kind(tx, actor).await?;
    let project = if let Some(issue) = issue_id {
        let row = tx
            .query_opt(
                "SELECT p.id::text, p.key FROM issue i JOIN project p ON p.id = i.project_id
                 JOIN local_workspace w ON w.id = p.workspace_id WHERE i.id = $1",
                &[&issue],
            )
            .await?;
        let Some(row) = row else {
            return Err(if owner { missing() } else { issue_denied() });
        };
        if !owner && !authority::has_active_issue_access(tx, issue, &actor.id).await? {
            return Err(issue_denied());
        }
        let found: (String, String) = (row.get(0), row.get(1));
        if project_key.is_some_and(|k| k != found.1) {
            return Err(invalid());
        }
        Some(found)
    } else if let Some(key) = project_key {
        if !owner && !coordinator {
            return Err(issue_denied());
        }
        let row = tx
            .query_opt(
                "SELECT p.id::text, p.key FROM project p
                 JOIN local_workspace w ON w.id = p.workspace_id WHERE p.key = $1",
                &[&key],
            )
            .await?
            .ok_or_else(missing)?;
        Some((row.get(0), row.get(1)))
    } else {
        if !owner {
            return Err(issue_denied());
        }
        None
    };
    Ok(View {
        owner,
        global: owner && project.is_none(),
        project,
    })
}

fn issue_denied() -> Error {
    fail(StatusCode::FORBIDDEN, "issue_access_denied")
}

/// Paths outside the view are reported exactly like missing files.
fn hidden() -> Error {
    missing()
}

// ---------------------------------------------------------------------------
// Markdown helpers: headings and relative links
// ---------------------------------------------------------------------------

/// Heading text for each line (the nearest preceding heading outside frontmatter and fences).
fn headings(text: &str) -> Vec<Option<String>> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    let mut fence = false;
    let mut frontmatter = false;
    for (i, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if i == 0 && line.trim_end() == "---" {
            frontmatter = true;
        } else if frontmatter && (line.trim_end() == "---" || line.trim_end() == "...") {
            frontmatter = false;
        } else if !frontmatter {
            if t.starts_with("```") || t.starts_with("~~~") {
                fence = !fence;
            } else if !fence && t.starts_with('#') {
                let hashes = t.chars().take_while(|c| *c == '#').count();
                let rest = &t[hashes..];
                if hashes <= 6 && (rest.is_empty() || rest.starts_with(' ')) {
                    current = Some(rest.trim().trim_end_matches('#').trim().to_owned());
                }
            }
        }
        out.push(current.clone());
    }
    out
}

/// Relative Markdown link targets in `text`, resolved against the note's directory.
fn links(from: &str, text: &str) -> Vec<(String, usize)> {
    let dir: Vec<&str> = from
        .rsplit_once('/')
        .map_or(vec![], |(d, _)| d.split('/').collect());
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut rest = line;
        while let Some(i) = rest.find("](") {
            rest = &rest[i + 2..];
            let Some(end) = rest.find(')') else { break };
            let raw = rest[..end].split_whitespace().next().unwrap_or("");
            rest = &rest[end..];
            let target = raw.split('#').next().unwrap_or("");
            if target.is_empty()
                || target.contains(':')
                || target.starts_with('/')
                || target.starts_with('<')
            {
                continue;
            }
            let mut parts = dir.clone();
            let mut ok = true;
            for p in target.split('/') {
                match p {
                    "" | "." => {}
                    ".." => ok &= parts.pop().is_some(),
                    p => parts.push(p),
                }
            }
            if ok && let Ok(norm) = normalize(&parts.join("/")) {
                out.push((norm, n + 1));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// History bookkeeping
// ---------------------------------------------------------------------------

/// Make sure the index knows `path` and its latest snapshot matches the observed bytes.
/// A difference means an ordinary editor changed the file; record it with an unknown author.
async fn observe(tx: &Transaction<'_>, path: &str, bytes: &[u8]) -> Result<String> {
    let d = digest(bytes);
    let row = tx
        .query_one(
            "INSERT INTO vault_file(workspace_id, path, current_digest)
             SELECT id, $1, $2 FROM local_workspace
             ON CONFLICT (workspace_id, path) DO UPDATE SET path = EXCLUDED.path
             RETURNING id,
                 (SELECT digest FROM vault_revision r WHERE r.file_id = vault_file.id
                  ORDER BY number DESC LIMIT 1)",
            &[&path, &d],
        )
        .await?;
    let file_id: String = row.get(0);
    let latest: Option<String> = row.get(1);
    if latest.as_deref() != Some(d.as_str()) {
        append_revision(tx, &file_id, bytes, None, "external", "", None).await?;
    }
    Ok(file_id)
}

async fn append_revision(
    tx: &Transaction<'_>,
    file_id: &str,
    bytes: &[u8],
    actor: Option<&str>,
    origin: &str,
    source_ref: &str,
    restored_from: Option<&str>,
) -> Result<Value> {
    let d = digest(bytes);
    let row = tx
        .query_one(
            "WITH f AS (
                 UPDATE vault_file SET revision_count = revision_count + 1,
                     current_digest = $3, updated_at = clock_timestamp()
                 WHERE id = $1 RETURNING revision_count)
             INSERT INTO vault_revision(file_id, number, digest, content, actor_id, origin,
                 source_ref, restored_from_id)
             SELECT $1, f.revision_count, $3, $2, $4, $5, $6, $7 FROM f
             RETURNING id, number",
            &[
                &file_id,
                &bytes,
                &d,
                &actor,
                &origin,
                &source_ref,
                &restored_from,
            ],
        )
        .await?;
    Ok(json!({"id": row.get::<_, String>(0), "number": row.get::<_, i32>(1), "digest": d}))
}

async fn lock_path(tx: &Transaction<'_>, path: &str) -> Result<()> {
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext('bs-vault:' || $1))",
        &[&path],
    )
    .await?;
    Ok(())
}

/// Workspace events are readable by every authenticated actor, so vault events carry no
/// paths or content, and edits outside shared and project areas produce none.
async fn record_event(
    tx: &Transaction<'_>,
    view_project: Option<&str>,
    path: &str,
    actor: &str,
    kind: &str,
    file_id: &str,
    number: i64,
) -> Result<()> {
    let project_id = match area_of(path) {
        Area::Private => return Ok(()),
        Area::Shared => None,
        Area::Project(_) => view_project,
    };
    authority::record_workspace_event(
        tx,
        project_id,
        None,
        "vault_file",
        file_id,
        number as i32,
        actor,
        kind,
        &json!({ "fileId": file_id, "revision": number }),
        &format!("vault-{file_id}-{number}"),
    )
    .await?;
    Ok(())
}

/// Read the project id for a path in the `projects/<KEY>` area.
async fn project_id_for(tx: &Transaction<'_>, path: &str) -> Result<Option<String>> {
    let Area::Project(key) = area_of(path) else {
        return Ok(None);
    };
    Ok(tx
        .query_opt(
            "SELECT p.id::text FROM project p JOIN local_workspace w ON w.id = p.workspace_id
             WHERE p.key = $1",
            &[&key],
        )
        .await?
        .map(|r| r.get(0)))
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScopeQuery {
    project_key: Option<String>,
    issue_id: Option<String>,
    path: Option<String>,
}

fn parse_query(raw: Option<&str>) -> Result<ScopeQuery> {
    let mut q = ScopeQuery::default();
    for part in raw.unwrap_or("").split('&').filter(|p| !p.is_empty()) {
        let (k, v) = part.split_once('=').ok_or_else(invalid)?;
        let v = percent_decode(v)?;
        let slot = match k {
            "projectKey" => &mut q.project_key,
            "issueId" => &mut q.issue_id,
            "path" => &mut q.path,
            _ => return Err(invalid()),
        };
        if slot.replace(v).is_some() {
            return Err(invalid());
        }
    }
    Ok(q)
}

fn percent_decode(raw: &str) -> Result<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let h = bytes.get(i + 1..i + 3).ok_or_else(invalid)?;
                let h = std::str::from_utf8(h).map_err(|_| invalid())?;
                out.push(u8::from_str_radix(h, 16).map_err(|_| invalid())?);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).map_err(|_| invalid())
}

async fn begin(c: &mut tokio_postgres::Client) -> Result<Transaction<'_>> {
    Ok(c.transaction().await?)
}

/// Folder tree of the caller's view: notes and attachments with digests.
pub async fn tree(actor: &auth::Actor, q: ScopeQuery) -> Result<Value> {
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let view = resolve_view(&tx, actor, q.project_key.as_deref(), q.issue_id.as_deref()).await?;
    let root = vault_root()?;
    let mut files = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for start in view.starts() {
        let mut entries = Vec::new();
        walk(&root, &start, &mut entries);
        for e in entries {
            if !view.allows(&e.path) || !seen.insert(e.path.clone()) {
                continue;
            }
            let Ok(bytes) = read_file(&root, &e.path) else {
                continue;
            };
            files.push(json!({
                "path": e.path,
                "kind": if is_note(&e.path) { "note" } else { "attachment" },
                "size": bytes.len(),
                "digest": digest(&bytes),
            }));
        }
    }
    tx.commit().await?;
    Ok(json!({
        "scope": view.project.as_ref().map(|(_, k)| k.clone()),
        "roots": view.starts().into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>(),
        "files": files,
    }))
}

/// Notes in the view, read once for backlink and search scans.
fn visible_notes(root: &Path, view: &View) -> (Vec<(String, String)>, Vec<String>) {
    let mut notes = Vec::new();
    let mut unreadable = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for start in view.starts() {
        let mut entries = Vec::new();
        walk(root, &start, &mut entries);
        for e in entries {
            if !is_note(&e.path) || !view.allows(&e.path) || !seen.insert(e.path.clone()) {
                continue;
            }
            match read_file(root, &e.path) {
                Ok(bytes) => notes.push((e.path, String::from_utf8_lossy(&bytes).into_owned())),
                Err(FsError::Unsafe) | Err(FsError::Missing) => {}
                Err(_) => unreadable.push(e.path),
            }
        }
    }
    (notes, unreadable)
}

/// One note with rendered-ready Markdown, digest, outgoing links and filtered backlinks.
pub async fn read_note(actor: &auth::Actor, q: ScopeQuery) -> Result<Value> {
    let path = normalize(q.path.as_deref().ok_or_else(invalid)?)?;
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let view = resolve_view(&tx, actor, q.project_key.as_deref(), q.issue_id.as_deref()).await?;
    if !view.can_read(&path) {
        return Err(hidden());
    }
    let root = vault_root()?;
    let bytes = match read_file(&root, &path) {
        Ok(b) => b,
        Err(FsError::Missing) | Err(FsError::Unsafe) => return Err(hidden()),
        Err(FsError::TooLarge) => return Err(fail(StatusCode::PAYLOAD_TOO_LARGE, "too_large")),
        Err(FsError::Io) => return Err(unavailable()),
    };
    if !is_note(&path) {
        return Err(fail(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_a_note"));
    }
    let file_id = observe(&tx, &path, &bytes).await?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // A link never grants access: targets outside the view look exactly like missing ones.
    let outgoing: Vec<Value> = links(&path, &text)
        .into_iter()
        .map(|(target, line)| {
            let available = view.can_read(&target) && read_file(&root, &target).is_ok();
            json!({"line": line, "path": if available { Some(target) } else { None }})
        })
        .collect();
    let backlink_view = View {
        owner: view.owner,
        project: view.project.clone(),
        global: view.global,
    };
    let (notes, _) = visible_notes(&root, &backlink_view);
    let mut backlinks = Vec::new();
    for (from, body) in &notes {
        if from == &path {
            continue;
        }
        for (target, line) in links(from, body) {
            if target == path {
                backlinks.push(json!({"path": from, "line": line}));
            }
        }
    }
    let revisions: i32 = tx
        .query_one(
            "SELECT revision_count FROM vault_file WHERE id=$1",
            &[&file_id],
        )
        .await?
        .get(0);
    tx.commit().await?;
    Ok(json!({
        "path": path,
        "digest": digest(&bytes),
        "content": text,
        "links": outgoing,
        "backlinks": backlinks,
        "revisions": revisions,
        "writable": writable_hint(&view, &path),
    }))
}

fn writable_hint(view: &View, path: &str) -> bool {
    is_note(path) && view.can_read(path)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SearchBody {
    terms: Vec<String>,
    #[serde(default)]
    project_key: Option<String>,
    #[serde(default)]
    issue_id: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

/// Literal, case-insensitive fixed-string search over the caller's view only.
/// `status` distinguishes a match, a clean zero-match result and a partial failure.
pub async fn search(actor: &auth::Actor, body: Value) -> Result<Value> {
    let b: SearchBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let limit = b.limit.unwrap_or(DEFAULT_LIMIT);
    if b.terms.is_empty() || b.terms.len() > MAX_TERMS || !(1..=MAX_LIMIT).contains(&limit) {
        return Err(invalid());
    }
    let mut terms = Vec::new();
    for t in &b.terms {
        let t = t.trim();
        if t.is_empty() || t.chars().count() > 200 || t.contains('\n') {
            return Err(invalid());
        }
        terms.push((t.to_owned(), t.to_lowercase()));
    }
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let view = resolve_view(&tx, actor, b.project_key.as_deref(), b.issue_id.as_deref()).await?;
    tx.commit().await?;
    let root = vault_root()?;
    let (notes, unreadable) = visible_notes(&root, &view);
    let mut results = Vec::new();
    let mut matched_files = 0usize;
    let mut truncated = false;
    for (path, text) in &notes {
        let lines: Vec<&str> = text.lines().collect();
        let heads = headings(text);
        let d = digest(text.as_bytes());
        let mut file_matched = false;
        for (i, line) in lines.iter().enumerate() {
            let lower = line.to_lowercase();
            let Some((term, _)) = terms.iter().find(|(_, l)| lower.contains(l.as_str())) else {
                continue;
            };
            file_matched = true;
            if results.len() >= limit {
                truncated = true;
                break;
            }
            let from = i.saturating_sub(1);
            let to = (i + 4).min(lines.len());
            let mut excerpt = lines[from..to].join("\n");
            if excerpt.chars().count() > EXCERPT_CHARS {
                excerpt = excerpt.chars().take(EXCERPT_CHARS).collect();
            }
            results.push(json!({
                "path": path,
                "line": i + 1,
                "heading": heads.get(i).cloned().flatten(),
                "excerpt": excerpt,
                "term": term,
                "digest": d,
            }));
        }
        if file_matched {
            matched_files += 1;
        }
    }
    // Digests above are of the lossy text; recompute from bytes for non-UTF-8 files.
    for r in &mut results {
        let p = r["path"].as_str().unwrap_or_default().to_owned();
        if let Ok(bytes) = read_file(&root, &p) {
            r["digest"] = json!(digest(&bytes));
        }
    }
    let status = if !unreadable.is_empty() {
        "partial"
    } else if results.is_empty() {
        "no_match"
    } else {
        "matched"
    };
    Ok(json!({
        "status": status,
        "scope": view.project.as_ref().map(|(_, k)| k.clone()),
        "searchedFiles": notes.len(),
        "matchedFiles": matched_files,
        "results": results,
        "truncated": truncated,
        "unreadable": unreadable,
    }))
}

pub async fn history(actor: &auth::Actor, q: ScopeQuery) -> Result<Value> {
    let path = normalize(q.path.as_deref().ok_or_else(invalid)?)?;
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let view = resolve_view(&tx, actor, q.project_key.as_deref(), q.issue_id.as_deref()).await?;
    if !view.can_read(&path) {
        return Err(hidden());
    }
    let root = vault_root()?;
    if let Some(bytes) = read_optional(&root, &path).map_err(|_| hidden())? {
        observe(&tx, &path, &bytes).await?;
    }
    let rows = tx
        .query(
            "SELECT jsonb_build_object('id', r.id, 'number', r.number, 'digest', r.digest,
                 'origin', r.origin, 'actorId', r.actor_id, 'actorName', a.name,
                 'sourceRef', r.source_ref, 'restoredFromId', r.restored_from_id,
                 'recordedAt', r.recorded_at, 'size', octet_length(r.content))
             FROM vault_revision r JOIN vault_file f ON f.id = r.file_id
             JOIN local_workspace w ON w.id = f.workspace_id
             LEFT JOIN actor a ON a.id = r.actor_id
             WHERE f.path = $1 ORDER BY r.number DESC",
            &[&path],
        )
        .await?;
    tx.commit().await?;
    if rows.is_empty() {
        return Err(hidden());
    }
    Ok(json!({
        "path": path,
        "revisions": rows.iter().map(|r| r.get::<_, Value>(0)).collect::<Vec<_>>(),
    }))
}

pub async fn revision(actor: &auth::Actor, id: &str, q: ScopeQuery) -> Result<Value> {
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let view = resolve_view(&tx, actor, q.project_key.as_deref(), q.issue_id.as_deref()).await?;
    let row = tx
        .query_opt(
            "SELECT f.path, r.number, r.digest, r.content, r.origin
             FROM vault_revision r JOIN vault_file f ON f.id = r.file_id
             JOIN local_workspace w ON w.id = f.workspace_id WHERE r.id = $1",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let path: String = row.get(0);
    if !view.can_read(&path) {
        return Err(hidden());
    }
    let content: Vec<u8> = row.get(3);
    tx.commit().await?;
    Ok(json!({
        "id": id, "path": path, "number": row.get::<_, i32>(1),
        "digest": row.get::<_, String>(2), "origin": row.get::<_, String>(4),
        "content": String::from_utf8_lossy(&content),
    }))
}

/// Attachment or note bytes for download. Never rendered inline.
pub async fn raw(actor: &auth::Actor, q: ScopeQuery) -> Result<Response> {
    let path = normalize(q.path.as_deref().ok_or_else(invalid)?)?;
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let view = resolve_view(&tx, actor, q.project_key.as_deref(), q.issue_id.as_deref()).await?;
    tx.commit().await?;
    if !view.can_read(&path) {
        return Err(hidden());
    }
    let root = vault_root()?;
    let bytes = read_optional(&root, &path)
        .map_err(|_| hidden())?
        .ok_or_else(hidden)?;
    Ok((
        [
            ("content-type", "application/octet-stream"),
            ("content-disposition", "attachment"),
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", "sandbox; default-src 'none'"),
        ],
        bytes,
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// Writes
// ---------------------------------------------------------------------------

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WriteBody {
    idempotency_key: String,
    path: String,
    /// `null` creates a new note; otherwise the digest the editor last observed.
    expected_digest: Option<String>,
    content: String,
    #[serde(default)]
    source_ref: Option<String>,
    #[serde(default)]
    project_key: Option<String>,
    #[serde(default)]
    issue_id: Option<String>,
}

/// Effective mode for an agent write: the most specific owner rule, else area defaults.
async fn agent_mode(tx: &Transaction<'_>, path: &str) -> Result<String> {
    let row = tx
        .query_opt(
            "SELECT mode FROM vault_path_policy p JOIN local_workspace w ON w.id = p.workspace_id
             WHERE $1 = p.path_prefix OR $1 LIKE replace(replace(replace(p.path_prefix,
                 '\\', '\\\\'), '%', '\\%'), '_', '\\_') || '/%'
             ORDER BY char_length(p.path_prefix) DESC LIMIT 1",
            &[&path],
        )
        .await?;
    Ok(match row {
        Some(r) => r.get(0),
        None => match area_of(path) {
            Area::Project(_) => "write".to_owned(),
            _ => "review".to_owned(),
        },
    })
}

fn receipt_error(v: &Value) -> Option<Error> {
    let status = v.get("httpStatus")?.as_u64()?;
    let mut body = v.clone();
    body.as_object_mut()?.remove("httpStatus");
    Some(Error(StatusCode::from_u16(status as u16).ok()?, body))
}

async fn replay(
    tx: &Transaction<'_>,
    actor: &str,
    op: &str,
    key: &str,
    request: &str,
) -> Result<Option<Result<Value>>> {
    Ok(authority::check_receipt(tx, actor, op, key, request)
        .await?
        .map(|v| receipt_error(&v).map_or(Ok(v), Err)))
}

pub async fn write(actor: &auth::Actor, body: Value) -> Result<Value> {
    let b: WriteBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let path = normalize(&b.path)?;
    if !is_note(&path) || b.content.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid());
    }
    let key = b.idempotency_key.trim().to_owned();
    let source = b.source_ref.clone().unwrap_or_default();
    if key.is_empty() || key.len() > 200 || source.len() > 400 {
        return Err(invalid());
    }
    let request = serde_json::to_string(&b).map_err(|_| invalid())?;
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let view = resolve_view(&tx, actor, b.project_key.as_deref(), b.issue_id.as_deref()).await?;
    if !view.can_read(&path) {
        return Err(hidden());
    }
    if let Some(r) = replay(&tx, &actor.id, "knowledge.write", &key, &request).await? {
        return r;
    }
    let result = apply_write(&tx, actor, &view, &path, &b, &source).await?;
    authority::store_receipt(&tx, &actor.id, "knowledge.write", &key, &request, &result).await?;
    tx.commit().await?;
    receipt_error(&result).map_or(Ok(result), Err)
}

/// Decide and apply one write inside the caller's transaction. Refusals that should replay
/// identically are returned as values carrying `httpStatus`.
async fn apply_write(
    tx: &Transaction<'_>,
    actor: &auth::Actor,
    view: &View,
    path: &str,
    b: &WriteBody,
    source: &str,
) -> Result<Value> {
    let (tx, path, source) = (tx, path.to_owned(), source.to_owned());
    lock_path(tx, &path).await?;
    let root = vault_root()?;
    let current = read_optional(&root, &path)?;
    let file_id = match &current {
        Some(bytes) => Some(observe(tx, &path, bytes).await?),
        None => None,
    };
    let current_digest = current.as_deref().map(digest);
    let proposed = b.content.as_bytes();
    let new_digest = digest(proposed);
    if current_digest != b.expected_digest {
        // Keep the rejected contribution so both versions can be resolved.
        let file_id = match file_id {
            Some(id) => id,
            None => tx
                .query_one(
                    "INSERT INTO vault_file(workspace_id, path, current_digest)
                     SELECT id, $1, '' FROM local_workspace
                     ON CONFLICT (workspace_id, path) DO UPDATE SET path = EXCLUDED.path
                     RETURNING id",
                    &[&path],
                )
                .await?
                .get(0),
        };
        let conflict_id: String = tx
            .query_one(
                "INSERT INTO vault_conflict(file_id, actor_id, base_digest, current_digest,
                     proposed, source_ref) VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
                &[
                    &file_id,
                    &actor.id,
                    &b.expected_digest,
                    &current_digest.clone().unwrap_or_default(),
                    &proposed,
                    &source,
                ],
            )
            .await?
            .get(0);
        let current_text = current
            .as_deref()
            .map(|c| String::from_utf8_lossy(c).into_owned());
        return Ok(json!({
            "httpStatus": 409,
            "error": "digest_conflict",
            "conflictId": conflict_id,
            "path": path,
            "expectedDigest": b.expected_digest,
            "currentDigest": current_digest,
            "currentContent": current_text,
            "proposedDigest": new_digest,
            "proposedContent": b.content,
        }));
    }
    if current_digest.as_deref() == Some(new_digest.as_str()) {
        return Ok(json!({
            "status": "unchanged",
            "note": note_link(&path, &new_digest),
        }));
    }
    if !view.owner {
        match agent_mode(tx, &path).await?.as_str() {
            "read_only" => {
                return Ok(json!({"httpStatus": 403, "error": "read_only_path", "path": path}));
            }
            "review" => {
                let project_id = project_id_for(tx, &path).await?;
                let row = tx
                    .query_one(
                        "INSERT INTO vault_proposal(workspace_id, path, project_id, issue_id,
                             actor_id, base_digest, content, digest, source_ref)
                         SELECT id, $1, $2::text::uuid, $3, $4, $5, $6, $7, $8 FROM local_workspace
                         ON CONFLICT (workspace_id, actor_id, path, digest)
                             DO UPDATE SET path = EXCLUDED.path
                         RETURNING id, state",
                        &[
                            &path,
                            &project_id,
                            &b.issue_id,
                            &actor.id,
                            &current_digest,
                            &proposed,
                            &new_digest,
                            &source,
                        ],
                    )
                    .await?;
                return Ok(json!({
                    "status": "review_required",
                    "proposal": {
                        "id": row.get::<_, String>(0), "state": row.get::<_, String>(1),
                        "path": path, "digest": new_digest, "baseDigest": current_digest,
                    },
                }));
            }
            _ => {}
        }
    }
    let file_id = match file_id {
        Some(id) => id,
        None => tx
            .query_one(
                "INSERT INTO vault_file(workspace_id, path, current_digest)
                 SELECT id, $1, $2 FROM local_workspace
                 ON CONFLICT (workspace_id, path) DO UPDATE SET path = EXCLUDED.path
                 RETURNING id",
                &[&path, &new_digest],
            )
            .await?
            .get(0),
    };
    let origin = if view.owner { "owner" } else { "agent" };
    let rev = append_revision(
        tx,
        &file_id,
        proposed,
        Some(&actor.id),
        origin,
        &source,
        None,
    )
    .await?;
    let project_id = project_id_for(tx, &path).await?;
    record_event(
        tx,
        project_id.as_deref(),
        &path,
        &actor.id,
        "vault.note_saved",
        &file_id,
        rev["number"].as_i64().unwrap_or(0),
    )
    .await?;
    // The file is replaced last, after every database check passed.
    write_file(&root, &path, proposed)?;
    Ok(json!({
        "status": "saved",
        "note": note_link(&path, &new_digest),
        "revision": rev,
    }))
}

fn note_link(path: &str, digest: &str) -> Value {
    json!({"path": path, "digest": digest, "link": format!("vault:{path}")})
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RestoreBody {
    idempotency_key: String,
    revision_id: String,
    expected_digest: Option<String>,
}

/// Owner rollback: write an earlier snapshot back as a new revision.
pub async fn restore(actor: &auth::Actor, body: Value) -> Result<Value> {
    let b: RestoreBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let request = serde_json::to_string(&b).map_err(|_| invalid())?;
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let (owner, _) = actor_kind(&tx, actor).await?;
    if !owner {
        return Err(forbidden());
    }
    if let Some(r) = replay(
        &tx,
        &actor.id,
        "knowledge.restore",
        &b.idempotency_key,
        &request,
    )
    .await?
    {
        return r;
    }
    let row = tx
        .query_opt(
            "SELECT f.id, f.path, r.content FROM vault_revision r
             JOIN vault_file f ON f.id = r.file_id
             JOIN local_workspace w ON w.id = f.workspace_id WHERE r.id = $1",
            &[&b.revision_id],
        )
        .await?
        .ok_or_else(missing)?;
    let (file_id, path, content): (String, String, Vec<u8>) = (row.get(0), row.get(1), row.get(2));
    lock_path(&tx, &path).await?;
    let root = vault_root()?;
    let current = read_optional(&root, &path)?;
    if let Some(bytes) = &current {
        observe(&tx, &path, bytes).await?;
    }
    let current_digest = current.as_deref().map(digest);
    if current_digest != b.expected_digest {
        return Err(Error(
            StatusCode::CONFLICT,
            json!({"error": "digest_conflict", "currentDigest": current_digest}),
        ));
    }
    let rev = append_revision(
        &tx,
        &file_id,
        &content,
        Some(&actor.id),
        "restore",
        "",
        Some(&b.revision_id),
    )
    .await?;
    let project_id = project_id_for(&tx, &path).await?;
    record_event(
        &tx,
        project_id.as_deref(),
        &path,
        &actor.id,
        "vault.note_restored",
        &file_id,
        rev["number"].as_i64().unwrap_or(0),
    )
    .await?;
    write_file(&root, &path, &content)?;
    let result =
        json!({"status": "saved", "note": note_link(&path, &digest(&content)), "revision": rev});
    authority::store_receipt(
        &tx,
        &actor.id,
        "knowledge.restore",
        &b.idempotency_key,
        &request,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// Path rules and review proposals (owner)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PolicyBody {
    path_prefix: String,
    mode: String,
}

pub async fn set_policy(actor: &auth::Actor, body: Value) -> Result<Value> {
    let b: PolicyBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let prefix = normalize(&b.path_prefix)?;
    if !["read_only", "review", "write"].contains(&b.mode.as_str()) {
        return Err(invalid());
    }
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    if !actor_kind(&tx, actor).await?.0 {
        return Err(forbidden());
    }
    tx.execute(
        "INSERT INTO vault_path_policy(workspace_id, path_prefix, mode, updated_by)
         SELECT id, $1, $2, $3 FROM local_workspace
         ON CONFLICT (workspace_id, path_prefix) DO UPDATE
             SET mode = EXCLUDED.mode, updated_by = EXCLUDED.updated_by,
                 updated_at = clock_timestamp()",
        &[&prefix, &b.mode, &actor.id],
    )
    .await?;
    tx.commit().await?;
    list_policies(actor).await
}

pub async fn list_policies(actor: &auth::Actor) -> Result<Value> {
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    if !actor_kind(&tx, actor).await?.0 {
        return Err(forbidden());
    }
    let rows = tx
        .query(
            "SELECT jsonb_build_object('pathPrefix', path_prefix, 'mode', mode)
             FROM vault_path_policy p JOIN local_workspace w ON w.id = p.workspace_id
             ORDER BY path_prefix",
            &[],
        )
        .await?;
    tx.commit().await?;
    Ok(json!({"policies": rows.iter().map(|r| r.get::<_, Value>(0)).collect::<Vec<_>>()}))
}

pub async fn list_proposals(actor: &auth::Actor) -> Result<Value> {
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    if !actor_kind(&tx, actor).await?.0 {
        return Err(forbidden());
    }
    let rows = tx
        .query(
            "SELECT jsonb_build_object('id', p.id, 'path', p.path, 'state', p.state,
                 'digest', p.digest, 'baseDigest', p.base_digest, 'actorId', p.actor_id,
                 'actorName', a.name, 'issueId', p.issue_id, 'sourceRef', p.source_ref,
                 'content', convert_from(p.content, 'UTF8'), 'createdAt', p.created_at)
             FROM vault_proposal p JOIN local_workspace w ON w.id = p.workspace_id
             JOIN actor a ON a.id = p.actor_id
             ORDER BY p.state <> 'pending', p.created_at DESC LIMIT 200",
            &[],
        )
        .await?;
    tx.commit().await?;
    Ok(json!({"proposals": rows.iter().map(|r| r.get::<_, Value>(0)).collect::<Vec<_>>()}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DecideBody {
    verdict: String,
    expected_digest: String,
}

/// Approve or reject one exact proposal. Approval writes only while the base digest holds.
pub async fn decide_proposal(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    let b: DecideBody = serde_json::from_value(body).map_err(|_| invalid())?;
    if !["approve", "reject"].contains(&b.verdict.as_str()) {
        return Err(invalid());
    }
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    if !actor_kind(&tx, actor).await?.0 {
        return Err(forbidden());
    }
    let row = tx
        .query_opt(
            "SELECT p.path, p.base_digest, p.content, p.digest, p.state, p.actor_id, p.source_ref
             FROM vault_proposal p JOIN local_workspace w ON w.id = p.workspace_id
             WHERE p.id = $1 FOR UPDATE",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let (path, base, content, d, state, proposer, source): (
        String,
        Option<String>,
        Vec<u8>,
        String,
        String,
        String,
        String,
    ) = (
        row.get(0),
        row.get(1),
        row.get(2),
        row.get(3),
        row.get(4),
        row.get(5),
        row.get(6),
    );
    if d != b.expected_digest {
        return Err(fail(StatusCode::CONFLICT, "stale_proposal"));
    }
    if state != "pending" {
        return Err(Error(
            StatusCode::CONFLICT,
            json!({"error": "not_pending", "state": state}),
        ));
    }
    if b.verdict == "reject" {
        tx.execute(
            "UPDATE vault_proposal SET state='rejected', decided_by=$2, decided_at=clock_timestamp()
             WHERE id=$1",
            &[&id, &actor.id],
        )
        .await?;
        tx.commit().await?;
        return Ok(json!({"status": "rejected", "id": id}));
    }
    lock_path(&tx, &path).await?;
    let root = vault_root()?;
    let current = read_optional(&root, &path)?;
    let file_id = match &current {
        Some(bytes) => Some(observe(&tx, &path, bytes).await?),
        None => None,
    };
    if current.as_deref().map(digest) != base {
        tx.execute(
            "UPDATE vault_proposal SET state='stale', decided_by=$2, decided_at=clock_timestamp()
             WHERE id=$1",
            &[&id, &actor.id],
        )
        .await?;
        tx.commit().await?;
        return Err(fail(StatusCode::CONFLICT, "base_changed"));
    }
    let file_id = match file_id {
        Some(id) => id,
        None => tx
            .query_one(
                "INSERT INTO vault_file(workspace_id, path, current_digest)
                 SELECT id, $1, $2 FROM local_workspace
                 ON CONFLICT (workspace_id, path) DO UPDATE SET path = EXCLUDED.path
                 RETURNING id",
                &[&path, &d],
            )
            .await?
            .get(0),
    };
    let rev = append_revision(
        &tx,
        &file_id,
        &content,
        Some(&proposer),
        "review",
        &source,
        None,
    )
    .await?;
    let rev_id = rev["id"].as_str().unwrap_or_default().to_owned();
    tx.execute(
        "UPDATE vault_proposal SET state='approved', decided_by=$2, decided_at=clock_timestamp(),
             revision_id=$3 WHERE id=$1",
        &[&id, &actor.id, &rev_id],
    )
    .await?;
    let project_id = project_id_for(&tx, &path).await?;
    record_event(
        &tx,
        project_id.as_deref(),
        &path,
        &actor.id,
        "vault.note_saved",
        &file_id,
        rev["number"].as_i64().unwrap_or(0),
    )
    .await?;
    write_file(&root, &path, &content)?;
    tx.commit().await?;
    Ok(json!({"status": "approved", "note": note_link(&path, &d), "revision": rev}))
}

// ---------------------------------------------------------------------------
// Clarifications (K3 inbox fallback)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CheckedRef {
    path: String,
    #[serde(default)]
    line: Option<usize>,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AskBody {
    issue_id: String,
    question_key: String,
    question: String,
    #[serde(default)]
    checked_refs: Vec<CheckedRef>,
}

const CLARIFICATION_JSON: &str = "jsonb_build_object('id', c.id, 'issueId', c.issue_id,
    'issueKey', p.key || '-' || i.number, 'issueTitle', i.title, 'questionKey', c.question_key,
    'question', c.question, 'checkedRefs', c.checked_refs, 'askedBy', c.asked_by,
    'askedByName', a.name, 'state', c.state, 'answer', c.answer, 'version', c.version,
    'createdAt', c.created_at, 'answeredAt', c.answered_at)";

async fn fetch_clarification(tx: &Transaction<'_>, id: &str) -> Result<Value> {
    Ok(tx
        .query_opt(
            &format!(
                "SELECT {CLARIFICATION_JSON} FROM clarification c
                 JOIN issue i ON i.id = c.issue_id JOIN project p ON p.id = i.project_id
                 JOIN actor a ON a.id = c.asked_by
                 JOIN local_workspace w ON w.id = c.workspace_id WHERE c.id = $1"
            ),
            &[&id],
        )
        .await?
        .ok_or_else(missing)?
        .get(0))
}

/// Ask one focused question for an issue. Retries with the same key reuse the same item.
pub async fn ask(actor: &auth::Actor, body: Value) -> Result<Value> {
    let b: AskBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let key = b.question_key.trim();
    let question = b.question.trim();
    if key.is_empty()
        || key.len() > 200
        || question.is_empty()
        || question.chars().count() > 4000
        || b.checked_refs.len() > MAX_REFS
    {
        return Err(invalid());
    }
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let view = resolve_view(&tx, actor, None, Some(&b.issue_id)).await?;
    let root = vault_root().ok();
    // Checked sources are re-read under the asker's view; untrusted excerpts are not accepted.
    let mut refs = Vec::new();
    for r in &b.checked_refs {
        let path = normalize(&r.path)?;
        if !view.can_read(&path) {
            return Err(hidden());
        }
        let bytes = match &root {
            Some(root) => read_optional(root, &path).ok().flatten(),
            None => None,
        };
        let Some(bytes) = bytes else {
            return Err(hidden());
        };
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let line = r.line.unwrap_or(1).clamp(1, lines.len().max(1));
        let from = line.saturating_sub(2);
        let to = (line + 3).min(lines.len());
        let excerpt: String = lines
            .get(from..to)
            .unwrap_or_default()
            .join("\n")
            .chars()
            .take(EXCERPT_CHARS)
            .collect();
        let d = digest(&bytes);
        refs.push(json!({
            "path": path, "line": line, "digest": d, "excerpt": excerpt,
            "stale": r.digest.as_ref().is_some_and(|x| x != &d),
        }));
    }
    let inserted = tx
        .query_opt(
            "INSERT INTO clarification(workspace_id, issue_id, question_key, question,
                 checked_refs, asked_by)
             SELECT id, $1, $2, $3, $4, $5 FROM local_workspace
             ON CONFLICT (issue_id, question_key) DO NOTHING RETURNING id",
            &[&b.issue_id, &key, &question, &json!(refs), &actor.id],
        )
        .await?;
    let created = inserted.is_some();
    let id: String = match inserted {
        Some(r) => r.get(0),
        None => tx
            .query_one(
                "SELECT id FROM clarification WHERE issue_id=$1 AND question_key=$2",
                &[&b.issue_id, &key],
            )
            .await?
            .get(0),
    };
    if created {
        authority::record_workspace_event(
            &tx,
            view.project.as_ref().map(|(id, _)| id.as_str()),
            Some(&b.issue_id),
            "clarification",
            &id,
            1,
            &actor.id,
            "clarification.requested",
            &json!({"clarificationId": id}),
            &format!("clarification-{id}"),
        )
        .await?;
    }
    let doc = fetch_clarification(&tx, &id).await?;
    tx.commit().await?;
    Ok(json!({"clarification": doc, "created": created}))
}

/// Inbox list: the owner and coordinator see all; specialists only issues they can access.
pub async fn list_clarifications(actor: &auth::Actor, raw: Option<&str>) -> Result<Value> {
    let state = match raw.unwrap_or("") {
        "" => None,
        "state=open" => Some("open"),
        "state=answered" => Some("answered"),
        _ => return Err(invalid()),
    };
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let (owner, coordinator) = actor_kind(&tx, actor).await?;
    let rows = tx
        .query(
            &format!(
                "SELECT c.issue_id, {CLARIFICATION_JSON} FROM clarification c
                 JOIN issue i ON i.id = c.issue_id JOIN project p ON p.id = i.project_id
                 JOIN actor a ON a.id = c.asked_by
                 JOIN local_workspace w ON w.id = c.workspace_id
                 WHERE $1::text IS NULL OR c.state = $1
                 ORDER BY c.state <> 'open', c.created_at DESC LIMIT 200"
            ),
            &[&state],
        )
        .await?;
    let mut out = Vec::new();
    for r in rows {
        let issue: String = r.get(0);
        if owner
            || coordinator
            || authority::has_active_issue_access(&tx, &issue, &actor.id).await?
        {
            out.push(r.get::<_, Value>(1));
        }
    }
    tx.commit().await?;
    Ok(json!({ "clarifications": out }))
}

pub async fn get_clarification(actor: &auth::Actor, id: &str) -> Result<Value> {
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    let (owner, coordinator) = actor_kind(&tx, actor).await?;
    let doc = fetch_clarification(&tx, id).await?;
    let issue = doc["issueId"].as_str().unwrap_or_default().to_owned();
    if !owner && !coordinator && !authority::has_active_issue_access(&tx, &issue, &actor.id).await?
    {
        return Err(missing());
    }
    tx.commit().await?;
    Ok(json!({ "clarification": doc }))
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AnswerBody {
    idempotency_key: String,
    expected_version: i32,
    answer: String,
}

/// The owner answers once; dependent work resumes from the `clarification.answered` event.
pub async fn answer(actor: &auth::Actor, id: &str, body: Value) -> Result<Value> {
    let b: AnswerBody = serde_json::from_value(body).map_err(|_| invalid())?;
    let text = b.answer.trim();
    if text.is_empty() || text.chars().count() > 8000 {
        return Err(invalid());
    }
    let request = serde_json::to_string(&json!({"id": id, "b": b})).map_err(|_| invalid())?;
    let mut c = api::database().await?;
    let tx = begin(&mut c).await?;
    if !actor_kind(&tx, actor).await?.0 {
        return Err(forbidden());
    }
    if let Some(r) = replay(
        &tx,
        &actor.id,
        "clarification.answer",
        &b.idempotency_key,
        &request,
    )
    .await?
    {
        return r;
    }
    let row = tx
        .query_opt(
            "SELECT c.version, c.state, c.issue_id, i.project_id::text FROM clarification c
             JOIN issue i ON i.id = c.issue_id
             JOIN local_workspace w ON w.id = c.workspace_id WHERE c.id = $1 FOR UPDATE",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    let (version, state, issue, project): (i32, String, String, String) =
        (row.get(0), row.get(1), row.get(2), row.get(3));
    if version != b.expected_version || state != "open" {
        let current = fetch_clarification(&tx, id).await?;
        return Err(Error(
            StatusCode::CONFLICT,
            json!({"error": "stale_version", "clarification": current}),
        ));
    }
    tx.execute(
        "UPDATE clarification SET state='answered', answer=$2, answered_by=$3,
             answered_at=clock_timestamp(), version=version+1 WHERE id=$1",
        &[&id, &text, &actor.id],
    )
    .await?;
    authority::record_workspace_event(
        &tx,
        Some(&project),
        Some(&issue),
        "clarification",
        id,
        version + 1,
        &actor.id,
        "clarification.answered",
        &json!({"clarificationId": id}),
        &format!("clarification-{id}-answer"),
    )
    .await?;
    let doc = fetch_clarification(&tx, id).await?;
    let result = json!({ "clarification": doc });
    authority::store_receipt(
        &tx,
        &actor.id,
        "clarification.answer",
        &b.idempotency_key,
        &request,
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

fn who(a: Option<Extension<auth::Actor>>) -> auth::Actor {
    a.map_or_else(auth::Actor::owner, |Extension(a)| a)
}

fn json_body(body: std::result::Result<Json<Value>, JsonRejection>) -> Result<Value> {
    body.map(|Json(v)| v).map_err(|_| invalid())
}

pub fn routes() -> Router {
    Router::new()
        .route(
            "/api/knowledge/tree",
            get(
                |a: Option<Extension<auth::Actor>>, RawQuery(q): RawQuery| async move {
                    tree(&who(a), parse_query(q.as_deref())?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/knowledge/note",
            get(
                |a: Option<Extension<auth::Actor>>, RawQuery(q): RawQuery| async move {
                    read_note(&who(a), parse_query(q.as_deref())?)
                        .await
                        .map(Json)
                },
            ),
        )
        .route(
            "/api/knowledge/history",
            get(
                |a: Option<Extension<auth::Actor>>, RawQuery(q): RawQuery| async move {
                    history(&who(a), parse_query(q.as_deref())?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/knowledge/revisions/{id}",
            get(
                |a: Option<Extension<auth::Actor>>,
                 UrlPath(id): UrlPath<String>,
                 RawQuery(q): RawQuery| async move {
                    revision(&who(a), &id, parse_query(q.as_deref())?)
                        .await
                        .map(Json)
                },
            ),
        )
        .route(
            "/api/knowledge/raw",
            get(
                |a: Option<Extension<auth::Actor>>, RawQuery(q): RawQuery| async move {
                    raw(&who(a), parse_query(q.as_deref())?).await
                },
            ),
        )
        .route(
            "/api/knowledge/search",
            post(|a: Option<Extension<auth::Actor>>, b| async move {
                search(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/knowledge/write",
            post(|a: Option<Extension<auth::Actor>>, b| async move {
                write(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/knowledge/restore",
            post(|a: Option<Extension<auth::Actor>>, b| async move {
                restore(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/knowledge/policies",
            get(|a: Option<Extension<auth::Actor>>| async move {
                list_policies(&who(a)).await.map(Json)
            })
            .post(|a: Option<Extension<auth::Actor>>, b| async move {
                set_policy(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/knowledge/proposals",
            get(|a: Option<Extension<auth::Actor>>| async move {
                list_proposals(&who(a)).await.map(Json)
            }),
        )
        .route(
            "/api/knowledge/proposals/{id}/decide",
            post(
                |a: Option<Extension<auth::Actor>>, UrlPath(id): UrlPath<String>, b| async move {
                    decide_proposal(&who(a), &id, json_body(b)?).await.map(Json)
                },
            ),
        )
        .route(
            "/api/clarifications",
            get(
                |a: Option<Extension<auth::Actor>>, RawQuery(q): RawQuery| async move {
                    list_clarifications(&who(a), q.as_deref()).await.map(Json)
                },
            )
            .post(|a: Option<Extension<auth::Actor>>, b| async move {
                ask(&who(a), json_body(b)?).await.map(Json)
            }),
        )
        .route(
            "/api/clarifications/{id}",
            get(
                |a: Option<Extension<auth::Actor>>, UrlPath(id): UrlPath<String>| async move {
                    get_clarification(&who(a), &id).await.map(Json)
                },
            ),
        )
        .route(
            "/api/clarifications/{id}/answer",
            post(
                |a: Option<Extension<auth::Actor>>, UrlPath(id): UrlPath<String>, b| async move {
                    answer(&who(a), &id, json_body(b)?).await.map(Json)
                },
            ),
        )
}
