//! Write-only SQLite index of gallery images.
//!
//! The index mirrors per-image metadata into a queryable form so future
//! features (search UI, sidecar-less metadata browsing, duplicate detection)
//! can read it without walking the gallery directory and parsing every
//! image. Writes are best-effort and never block or fail the save/delete
//! paths. The only reader is `video_durations()`, used by the gallery
//! listing; it is equally best-effort and degrades to an empty map.
//!
//! The DB lives at `{gallery_dir}/index.sqlite` and is opened lazily on first
//! use, and reopened whenever the gallery directory changes (Settings can
//! point the gallery elsewhere at runtime), so rows always land in the index
//! of the gallery they describe. FTS5 provides full-text search over prompt,
//! negative_prompt, and checkpoint.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{params, Connection};

use crate::metadata::ImageFormat;

/// The open index and the gallery directory it belongs to. `conn` is `None`
/// when opening that gallery's index failed; it is retried only once the
/// gallery directory changes, so a broken index is not reopened per call.
struct IndexDb {
    dir: PathBuf,
    conn: Option<Connection>,
}

static DB: Mutex<Option<IndexDb>> = Mutex::new(None);

fn open_index(dir: &Path) -> Option<Connection> {
    let path = dir.join("index.sqlite");
    let _ = std::fs::create_dir_all(dir);
    match Connection::open(&path) {
        Ok(c) => {
            if let Err(e) = init_schema(&c) {
                log::warn!("gallery_index: schema init failed: {e}; index disabled");
                return None;
            }
            log::info!("gallery_index: opened at {}", path.display());
            Some(c)
        }
        Err(e) => {
            log::warn!(
                "gallery_index: failed to open {}: {e}; index disabled",
                path.display()
            );
            None
        }
    }
}

/// Run `f` on the index of gallery `dir`, (re)opening `slot` when it holds
/// another gallery's index. `None` when the index is unavailable.
fn with_conn_in<T>(
    slot: &mut Option<IndexDb>,
    dir: &Path,
    f: impl FnOnce(&Connection, &Path) -> T,
) -> Option<T> {
    if slot.as_ref().is_none_or(|db| db.dir != dir) {
        *slot = Some(IndexDb {
            dir: dir.to_path_buf(),
            conn: open_index(dir),
        });
    }
    let IndexDb { dir, conn } = slot.as_ref()?;
    conn.as_ref().map(|c| f(c, dir))
}

/// Run `f` on the index of the current gallery directory. Best-effort: `None`
/// when the gallery directory or its index is unavailable.
fn with_conn<T>(f: impl FnOnce(&Connection, &Path) -> T) -> Option<T> {
    let dir = crate::config::gallery_dir()?;
    let Ok(mut slot) = DB.lock() else {
        log::warn!("gallery_index: mutex poisoned, skipping");
        return None;
    };
    with_conn_in(&mut slot, &dir, f)
}

fn init_schema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;

        CREATE TABLE IF NOT EXISTS images (
            id              INTEGER PRIMARY KEY AUTOINCREMENT,
            path            TEXT    NOT NULL UNIQUE,
            format          TEXT    NOT NULL,
            file_size       INTEGER NOT NULL DEFAULT 0,
            width           INTEGER,
            height          INTEGER,
            created_at      INTEGER NOT NULL,
            checkpoint      TEXT,
            sampler         TEXT,
            scheduler       TEXT,
            cfg             REAL,
            steps           INTEGER,
            seed            INTEGER,
            bit_depth       TEXT,
            prompt          TEXT,
            negative_prompt TEXT
        );

        CREATE INDEX IF NOT EXISTS idx_images_created_at ON images(created_at);
        CREATE INDEX IF NOT EXISTS idx_images_checkpoint ON images(checkpoint);

        CREATE VIRTUAL TABLE IF NOT EXISTS images_fts USING fts5(
            prompt, negative_prompt, checkpoint,
            content='images', content_rowid='id'
        );

        CREATE TRIGGER IF NOT EXISTS images_ai AFTER INSERT ON images BEGIN
            INSERT INTO images_fts(rowid, prompt, negative_prompt, checkpoint)
            VALUES (new.id, new.prompt, new.negative_prompt, new.checkpoint);
        END;

        CREATE TRIGGER IF NOT EXISTS images_ad AFTER DELETE ON images BEGIN
            INSERT INTO images_fts(images_fts, rowid, prompt, negative_prompt, checkpoint)
            VALUES ('delete', old.id, old.prompt, old.negative_prompt, old.checkpoint);
        END;

        CREATE TRIGGER IF NOT EXISTS images_au AFTER UPDATE ON images BEGIN
            INSERT INTO images_fts(images_fts, rowid, prompt, negative_prompt, checkpoint)
            VALUES ('delete', old.id, old.prompt, old.negative_prompt, old.checkpoint);
            INSERT INTO images_fts(rowid, prompt, negative_prompt, checkpoint)
            VALUES (new.id, new.prompt, new.negative_prompt, new.checkpoint);
        END;

        CREATE TABLE IF NOT EXISTS image_embeddings (
            path        TEXT PRIMARY KEY,
            model_id    TEXT NOT NULL,
            dim         INTEGER NOT NULL,
            vec         BLOB NOT NULL,
            map_x       REAL,
            map_y       REAL,
            cluster_id  INTEGER,
            indexed_at  INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_image_embeddings_model ON image_embeddings(model_id);

        CREATE TABLE IF NOT EXISTS semantic_clusters (
            scope       TEXT NOT NULL,
            cluster_id  INTEGER NOT NULL,
            label       TEXT NOT NULL,
            color       TEXT NOT NULL,
            count       INTEGER NOT NULL,
            PRIMARY KEY (scope, cluster_id)
        );
        "#,
    )?;
    apply_migrations(c);
    Ok(())
}

/// Additive, idempotent column migrations. SQLite has no ADD COLUMN IF NOT
/// EXISTS, so a re-run fails with "duplicate column name" — that exact error
/// is expected and swallowed; anything else is logged.
fn apply_migrations(c: &Connection) {
    for ddl in [
        "ALTER TABLE images ADD COLUMN media_type TEXT NOT NULL DEFAULT 'image'",
        "ALTER TABLE images ADD COLUMN duration_seconds REAL",
        "ALTER TABLE images ADD COLUMN fps REAL",
        "ALTER TABLE images ADD COLUMN poster_path TEXT",
        // Perceptual hash and watermark ID (`crate::watermark`), stored as
        // the i64 bit pattern of their u64.
        "ALTER TABLE images ADD COLUMN fingerprint INTEGER",
        "ALTER TABLE images ADD COLUMN watermark_id INTEGER",
    ] {
        if let Err(e) = c.execute_batch(ddl) {
            let msg = e.to_string();
            if !msg.contains("duplicate column name") {
                log::warn!("gallery_index: migration failed ({ddl}): {msg}");
            }
        }
    }
    if let Err(e) =
        c.execute_batch("CREATE INDEX IF NOT EXISTS idx_images_watermark ON images(watermark_id)")
    {
        log::warn!("gallery_index: watermark index failed: {e}");
    }
}

fn format_label(fmt: ImageFormat) -> &'static str {
    match fmt {
        ImageFormat::Png => "png",
        ImageFormat::Jxl => "jxl",
        ImageFormat::WebP => "webp",
        ImageFormat::Mp4 => "mp4",
        ImageFormat::Avif => "avif",
        ImageFormat::Gif => "gif",
        ImageFormat::Unknown => "unknown",
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Read a JSON value as i64, accepting either a number or a decimal string.
fn json_i64(v: &serde_json::Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Read a JSON value as f64, accepting either a number or a decimal string.
fn json_f64(v: &serde_json::Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Parse image metadata into queryable columns: the embedded SwarmUI
/// `sui_image_params` JSON, or the flat key map the save commands receive.
fn extract_params(metadata: &HashMap<String, String>) -> ParsedParams {
    let mut p = ParsedParams::default();
    if let Some(raw) = metadata.get("sui_image_params") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
            if let Some(obj) = v.as_object() {
                p.prompt = obj
                    .get("prompt")
                    .and_then(|x| x.as_str())
                    .map(str::to_owned);
                p.negative_prompt = obj
                    .get("negativeprompt")
                    .and_then(|x| x.as_str())
                    .map(str::to_owned);
                p.checkpoint = obj.get("model").and_then(|x| x.as_str()).map(str::to_owned);
                p.sampler = obj
                    .get("sampler")
                    .and_then(|x| x.as_str())
                    .map(str::to_owned);
                p.scheduler = obj
                    .get("scheduler")
                    .and_then(|x| x.as_str())
                    .map(str::to_owned);
                // MooshieUI writes these SwarmUI values as JSON strings (see
                // metadata::format_swarmui_json); SwarmUI itself uses numbers.
                p.cfg = obj.get("cfgscale").and_then(json_f64);
                p.steps = obj.get("steps").and_then(json_i64);
                p.seed = obj.get("seed").and_then(json_i64);
                p.width = obj.get("width").and_then(|x| x.as_i64());
                p.height = obj.get("height").and_then(|x| x.as_i64());
            }
        }
    }
    // What the save commands actually pass: the frontend's flat map
    // (`buildPngMetadata`), which only becomes `sui_image_params` inside the
    // file. Fills whatever the SwarmUI JSON above did not.
    let flat = |key: &str| {
        metadata
            .get(key)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    p.prompt = p.prompt.or_else(|| flat("positive_prompt"));
    p.negative_prompt = p.negative_prompt.or_else(|| flat("negative_prompt"));
    p.checkpoint = p.checkpoint.or_else(|| flat("model"));
    p.sampler = p.sampler.or_else(|| flat("sampler"));
    p.scheduler = p.scheduler.or_else(|| flat("scheduler"));
    p.cfg = p.cfg.or_else(|| flat("cfg").and_then(|v| v.parse().ok()));
    p.steps = p
        .steps
        .or_else(|| flat("steps").and_then(|v| v.parse().ok()));
    p.seed = p.seed.or_else(|| flat("seed").and_then(|v| v.parse().ok()));
    if p.width.is_none() || p.height.is_none() {
        if let Some((w, h)) = flat("size").as_deref().and_then(|s| s.split_once('x')) {
            p.width = p.width.or_else(|| w.trim().parse().ok());
            p.height = p.height.or_else(|| h.trim().parse().ok());
        }
    }
    p.bit_depth = p.bit_depth.or_else(|| flat("bit_depth"));
    if let Some(extra_raw) = metadata.get("mooshie_extra") {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(extra_raw) {
            if let Some(obj) = v.as_object() {
                if p.bit_depth.is_none() {
                    p.bit_depth = obj
                        .get("bit_depth")
                        .and_then(|x| x.as_str())
                        .map(str::to_owned);
                }
            }
        }
    }
    p
}

#[derive(Default)]
struct ParsedParams {
    prompt: Option<String>,
    negative_prompt: Option<String>,
    checkpoint: Option<String>,
    sampler: Option<String>,
    scheduler: Option<String>,
    cfg: Option<f64>,
    steps: Option<i64>,
    seed: Option<i64>,
    width: Option<i64>,
    height: Option<i64>,
    bit_depth: Option<String>,
}

/// Upsert a gallery image into the index. Best-effort: errors are logged, not returned.
pub fn upsert(
    path: &Path,
    file_size: u64,
    format: ImageFormat,
    metadata: Option<&HashMap<String, String>>,
) {
    with_conn(|c, _| upsert_in(c, path, file_size, format, metadata));
}

fn upsert_in(
    c: &Connection,
    path: &Path,
    file_size: u64,
    format: ImageFormat,
    metadata: Option<&HashMap<String, String>>,
) {
    let path_str = path.to_string_lossy().to_string();
    let params_parsed = metadata.map(extract_params).unwrap_or_default();

    let res = c.execute(
        r#"
        INSERT INTO images (
            path, format, file_size, width, height, created_at,
            checkpoint, sampler, scheduler, cfg, steps, seed, bit_depth,
            prompt, negative_prompt
        )
        VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6,
            ?7, ?8, ?9, ?10, ?11, ?12, ?13,
            ?14, ?15
        )
        ON CONFLICT(path) DO UPDATE SET
            format          = excluded.format,
            file_size       = excluded.file_size,
            width           = excluded.width,
            height          = excluded.height,
            checkpoint      = excluded.checkpoint,
            sampler         = excluded.sampler,
            scheduler       = excluded.scheduler,
            cfg             = excluded.cfg,
            steps           = excluded.steps,
            seed            = excluded.seed,
            bit_depth       = excluded.bit_depth,
            prompt          = excluded.prompt,
            negative_prompt = excluded.negative_prompt
        "#,
        params![
            path_str,
            format_label(format),
            file_size as i64,
            params_parsed.width,
            params_parsed.height,
            now_ms(),
            params_parsed.checkpoint,
            params_parsed.sampler,
            params_parsed.scheduler,
            params_parsed.cfg,
            params_parsed.steps,
            params_parsed.seed,
            params_parsed.bit_depth,
            params_parsed.prompt,
            params_parsed.negative_prompt,
        ],
    );

    if let Err(e) = res {
        log::warn!("gallery_index: upsert failed for {}: {e}", path_str);
    }
}

/// Metadata for an indexed video, computed by the save pipeline.
pub struct VideoIndexMeta {
    pub duration_seconds: f64,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    /// Absolute path of the `{stem}_poster.webp` sidecar, if one was saved.
    pub poster_path: Option<String>,
}

/// Upsert a gallery video into the index. Best-effort: errors are logged, not
/// returned. Videos carry no embedded generation metadata in v1, so
/// prompt/seed/checkpoint stay NULL (enrichment is a later PR).
pub fn upsert_video(path: &Path, file_size: u64, meta: &VideoIndexMeta) {
    with_conn(|c, _| upsert_video_in(c, path, file_size, meta));
}

fn upsert_video_in(c: &Connection, path: &Path, file_size: u64, meta: &VideoIndexMeta) {
    let path_str = path.to_string_lossy().to_string();
    let res = c.execute(
        r#"
        INSERT INTO images (
            path, format, file_size, width, height, created_at,
            media_type, duration_seconds, fps, poster_path
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'video', ?7, ?8, ?9)
        ON CONFLICT(path) DO UPDATE SET
            format           = excluded.format,
            file_size        = excluded.file_size,
            width            = excluded.width,
            height           = excluded.height,
            media_type       = excluded.media_type,
            duration_seconds = excluded.duration_seconds,
            fps              = excluded.fps,
            poster_path      = excluded.poster_path
        "#,
        params![
            path_str,
            format_label(ImageFormat::Mp4),
            file_size as i64,
            meta.width as i64,
            meta.height as i64,
            now_ms(),
            meta.duration_seconds,
            meta.fps,
            meta.poster_path,
        ],
    );

    if let Err(e) = res {
        log::warn!("gallery_index: video upsert failed for {}: {e}", path_str);
    }
}

/// Point a video row at a new poster path after a rename. Best-effort.
pub fn update_poster_path(video_path: &Path, poster_path: &Path) {
    let video_str = video_path.to_string_lossy().to_string();
    let poster_str = poster_path.to_string_lossy().to_string();
    let res = with_conn(|c, _| {
        c.execute(
            "UPDATE images SET poster_path = ?1 WHERE path = ?2",
            params![poster_str, video_str],
        )
    });
    if let Some(Err(e)) = res {
        log::warn!("gallery_index: poster update failed for {video_str}: {e}");
    }
}

/// Playback metadata for one indexed video row.
#[derive(Debug, Clone, Copy)]
pub struct VideoMeta {
    pub duration_seconds: f64,
    /// `None` when the row predates the `fps` column or the encoder did not
    /// report a rate. Callers fall back to 24.
    pub fps: Option<f64>,
}

/// Pixel dimensions for one indexed video, by gallery path.
pub fn video_dimensions(path: &str) -> Option<(u32, u32)> {
    with_conn(|c, _| {
        c.query_row(
            "SELECT width, height FROM images WHERE path = ?1",
            [path],
            |row| Ok((row.get::<_, i64>(0)? as u32, row.get::<_, i64>(1)? as u32)),
        )
        .ok()
    })
    .flatten()
    .filter(|(w, h)| *w > 0 && *h > 0)
}

/// Source frame rate for one indexed video, by gallery path.
///
/// `None` when the row is unknown, predates the `fps` column, or stored a rate
/// the encoder never reported. Callers treat that as "unverifiable" rather than
/// substituting a default, because a wrong assumed rate is worse than no check.
pub fn video_fps(path: &str) -> Option<f64> {
    with_conn(|c, _| {
        c.query_row("SELECT fps FROM images WHERE path = ?1", [path], |row| {
            row.get::<_, Option<f64>>(0)
        })
        .ok()
        .flatten()
    })
    .flatten()
    .filter(|v| *v > 0.0)
}

/// The key a stored gallery path is matched on: its path relative to the
/// gallery root, `/`-separated (`clip.mp4`, `users/alice/clip.mp4`), and
/// whether it came from the current root (`true`) or had to be rebuilt.
///
/// Rows written before the gallery moved (the folder was relocated with its
/// index, or the setting now points at a copy) are not under `root`. The
/// gallery layout is `<root>/<file>` or `<root>/users/<name>/<file>`, so their
/// key is rebuilt from the tail of the stored path.
fn gallery_relative_key(root: &Path, stored: &Path) -> (String, bool) {
    let parts = |p: &Path| -> Vec<String> {
        p.components()
            .filter_map(|c| match c {
                Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect()
    };
    if let Ok(rel) = stored.strip_prefix(root) {
        return (parts(rel).join("/"), true);
    }
    let parts = parts(stored);
    let key = match parts.as_slice() {
        [.., users, name, file] if users == "users" => format!("users/{name}/{file}"),
        [.., file] => file.clone(),
        [] => String::new(),
    };
    (key, false)
}

/// Pick the rows for files directly inside `dir` (the gallery root or one
/// user's folder under it) and key them by file name. A row stored under the
/// current root wins over a rebuilt legacy key for the same file.
fn video_meta_for_dir(
    root: &Path,
    dir: &Path,
    rows: impl IntoIterator<Item = (String, f64, Option<f64>)>,
) -> HashMap<String, VideoMeta> {
    let mut out = HashMap::new();
    let Ok(dir_rel) = dir.strip_prefix(root) else {
        return out;
    };
    let (dir_key, _) = gallery_relative_key(Path::new(""), dir_rel);
    let prefix = if dir_key.is_empty() {
        String::new()
    } else {
        format!("{dir_key}/")
    };
    for (path, duration_seconds, fps) in rows {
        let (key, exact) = gallery_relative_key(root, Path::new(&path));
        let Some(name) = key.strip_prefix(&prefix) else {
            continue;
        };
        if name.is_empty() || name.contains('/') {
            continue;
        }
        let meta = VideoMeta {
            duration_seconds,
            // A stored 0.0 is meaningless as a frame rate; treat it as absent.
            fps: fps.filter(|v| *v > 0.0),
        };
        if exact {
            out.insert(name.to_string(), meta);
        } else {
            out.entry(name.to_string()).or_insert(meta);
        }
    }
    out
}

/// Playback metadata for the videos directly inside `dir` (the gallery root,
/// or one user's folder in LAN mode), keyed by file name. One query for the
/// whole video table beats a lookup per directory entry.
///
/// Rows are matched by their path relative to the gallery root, not by bare
/// file name, so one user's listing never picks up another user's (or the
/// root's) video that happens to share a name.
///
/// Best-effort like every other function here: an unavailable or broken index
/// yields an empty map and the listing simply shows no duration badges.
pub fn video_meta(dir: &Path) -> HashMap<String, VideoMeta> {
    with_conn(|c, root| video_meta_in(c, root, dir)).unwrap_or_default()
}

fn video_meta_in(c: &Connection, root: &Path, dir: &Path) -> HashMap<String, VideoMeta> {
    let out = HashMap::new();
    let mut stmt = match c.prepare(
        "SELECT path, duration_seconds, fps FROM images \
         WHERE media_type = 'video' AND duration_seconds IS NOT NULL",
    ) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("gallery_index: video meta query prepare failed: {e}");
            return out;
        }
    };
    let rows = match stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, f64>(1)?,
            row.get::<_, Option<f64>>(2)?,
        ))
    }) {
        Ok(r) => r,
        Err(e) => {
            log::warn!("gallery_index: video meta query failed: {e}");
            return out;
        }
    };
    video_meta_for_dir(root, dir, rows.flatten())
}

/// One indexed image, as the MCP gallery tools report it.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct IndexedImage {
    pub filename: String,
    pub prompt: Option<String>,
    pub negative_prompt: Option<String>,
    pub model: Option<String>,
    pub seed: Option<i64>,
    pub steps: Option<i64>,
    pub cfg: Option<f64>,
    pub sampler: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

const INDEXED_COLUMNS: &str =
    "path, prompt, negative_prompt, checkpoint, seed, steps, cfg, sampler, width, height";

fn indexed_image(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, IndexedImage)> {
    let path: String = row.get(0)?;
    let filename = Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((
        path,
        IndexedImage {
            filename,
            prompt: row.get(1)?,
            negative_prompt: row.get(2)?,
            model: row.get(3)?,
            seed: row.get(4)?,
            steps: row.get(5)?,
            cfg: row.get(6)?,
            sampler: row.get(7)?,
            width: row.get(8)?,
            height: row.get(9)?,
        },
    ))
}

/// Turn free text into an FTS5 query: every word must appear, each one as a
/// quoted prefix so `cat` also finds `cats`. FTS syntax in the input (quotes,
/// `OR`, `NEAR`, column filters) is neutralised. `None` when nothing is left.
fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .take(16)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// Full-text search over prompt, negative prompt and model for the images
/// directly inside `dir`, best match first.
pub fn search(dir: &Path, text: &str, limit: usize) -> Vec<IndexedImage> {
    with_conn(|c, _| search_in(c, dir, text, limit)).unwrap_or_default()
}

fn search_in(c: &Connection, dir: &Path, text: &str, limit: usize) -> Vec<IndexedImage> {
    let Some(query) = fts_query(text) else {
        return Vec::new();
    };
    let sql = format!(
        "SELECT {} FROM images JOIN images_fts ON images_fts.rowid = images.id \
         WHERE images_fts MATCH ?1 ORDER BY rank LIMIT ?2",
        INDEXED_COLUMNS
            .split(", ")
            .map(|col| format!("images.{col}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let mut stmt = match c.prepare(&sql) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("gallery_index: search prepare failed: {e}");
            return Vec::new();
        }
    };
    // Rows from users' folders share the index; over-fetch, then keep `dir`'s.
    let fetch = (limit.saturating_mul(4)).max(50) as i64;
    let rows = match stmt.query_map(params![query, fetch], indexed_image) {
        Ok(r) => r,
        Err(e) => {
            log::warn!("gallery_index: search failed: {e}");
            return Vec::new();
        }
    };
    rows.flatten()
        .filter(|(path, _)| Path::new(path).parent() == Some(dir))
        .map(|(_, img)| img)
        .take(limit)
        .collect()
}

/// Index rows for the given files, keyed by full path. Files without a row
/// are simply missing from the map.
pub fn rows_for(paths: &[PathBuf]) -> HashMap<String, IndexedImage> {
    with_conn(|c, _| rows_for_in(c, paths)).unwrap_or_default()
}

fn rows_for_in(c: &Connection, paths: &[PathBuf]) -> HashMap<String, IndexedImage> {
    let sql = format!("SELECT {INDEXED_COLUMNS} FROM images WHERE path = ?1");
    let Ok(mut stmt) = c.prepare(&sql) else {
        return HashMap::new();
    };
    paths
        .iter()
        .filter_map(|p| {
            stmt.query_row([p.to_string_lossy().as_ref()], indexed_image)
                .ok()
        })
        .collect()
}

/// Record a saved image's fingerprint and, when it was watermarked, its
/// watermark ID. Best-effort: errors are logged.
pub fn set_protection(path: &Path, fingerprint: u64, watermark_id: Option<u64>) {
    let res = with_conn(|c, _| set_protection_in(c, path, fingerprint, watermark_id));
    if let Some(Err(e)) = res {
        log::warn!(
            "gallery_index: protection update failed for {}: {e}",
            path.display()
        );
    }
}

fn set_protection_in(
    c: &Connection,
    path: &Path,
    fingerprint: u64,
    watermark_id: Option<u64>,
) -> rusqlite::Result<usize> {
    c.execute(
        "UPDATE images SET fingerprint = ?1, watermark_id = ?2 WHERE path = ?3",
        params![
            fingerprint as i64,
            watermark_id.map(|id| id as i64),
            path.to_string_lossy()
        ],
    )
}

/// The image directly inside `dir` carrying watermark `id`, if any.
pub fn path_for_watermark(id: u64, dir: &Path) -> Option<PathBuf> {
    with_conn(|c, _| path_for_watermark_in(c, id, dir)).flatten()
}

fn path_for_watermark_in(c: &Connection, id: u64, dir: &Path) -> Option<PathBuf> {
    let mut stmt = c
        .prepare("SELECT path FROM images WHERE watermark_id = ?1")
        .ok()?;
    let rows = stmt
        .query_map(params![id as i64], |r| r.get::<_, String>(0))
        .ok()?;
    let found = rows
        .flatten()
        .map(PathBuf::from)
        .find(|p| p.parent() == Some(dir));
    found
}

/// The image directly inside `dir` whose fingerprint is closest to
/// `fingerprint`, when that is at most `max_distance` bits away. A linear scan:
/// 100,000 rows compare in a few milliseconds.
pub fn nearest_fingerprint(fingerprint: u64, dir: &Path, max_distance: u32) -> Option<PathBuf> {
    with_conn(|c, _| nearest_fingerprint_in(c, fingerprint, dir, max_distance)).flatten()
}

fn nearest_fingerprint_in(
    c: &Connection,
    fingerprint: u64,
    dir: &Path,
    max_distance: u32,
) -> Option<PathBuf> {
    let mut stmt = c
        .prepare(
            "SELECT path, fingerprint FROM images \
             WHERE fingerprint IS NOT NULL AND media_type = 'image'",
        )
        .ok()?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .ok()?;
    let nearest = rows
        .flatten()
        .map(|(path, fp)| ((fp as u64 ^ fingerprint).count_ones(), PathBuf::from(path)))
        .filter(|(d, p)| *d <= max_distance && p.parent() == Some(dir))
        .min_by_key(|(d, _)| *d)
        .map(|(_, p)| p);
    nearest
}

/// A cluster of visually matching gallery images grouped by perceptual hash
/// Hamming distance.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VisualDuplicateGroup {
    pub filenames: Vec<String>,
    pub max_distance: u32,
}

fn find_root(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

/// Cluster `(filename, fingerprint)` pairs into connected components whose
/// edges have Hamming distance at most `max_distance` (clamped to `32`).
pub fn group_visual_duplicates(
    items: &[(String, u64)],
    max_distance: u32,
) -> Vec<VisualDuplicateGroup> {
    let n = items.len();
    if n < 2 {
        return Vec::new();
    }
    let threshold = max_distance.min(32);
    let mut parent: Vec<usize> = (0..n).collect();
    for (i, (_, fp_i)) in items.iter().enumerate() {
        for (j, (_, fp_j)) in items.iter().enumerate().skip(i + 1) {
            if (*fp_i ^ *fp_j).count_ones() <= threshold {
                let ri = find_root(&mut parent, i);
                let rj = find_root(&mut parent, j);
                if ri != rj {
                    parent[rj] = ri;
                }
            }
        }
    }

    let mut buckets: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        let root = find_root(&mut parent, i);
        buckets.entry(root).or_default().push(i);
    }

    let mut groups: Vec<VisualDuplicateGroup> = buckets
        .into_values()
        .filter(|indices| indices.len() >= 2)
        .map(|indices| {
            let mut max_d = 0u32;
            for a in 0..indices.len() {
                for b in (a + 1)..indices.len() {
                    let d = (items[indices[a]].1 ^ items[indices[b]].1).count_ones();
                    if d > max_d {
                        max_d = d;
                    }
                }
            }
            let mut filenames: Vec<String> =
                indices.into_iter().map(|i| items[i].0.clone()).collect();
            filenames.sort();
            VisualDuplicateGroup {
                filenames,
                max_distance: max_d,
            }
        })
        .collect();

    groups.sort_by(|a, b| {
        b.filenames
            .len()
            .cmp(&a.filenames.len())
            .then_with(|| a.max_distance.cmp(&b.max_distance))
            .then_with(|| a.filenames.first().cmp(&b.filenames.first()))
    });
    groups
}

struct DiskGalleryFile {
    name: String,
    path: PathBuf,
    size: u64,
}

fn list_still_gallery_files(dir: &Path) -> Vec<DiskGalleryFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !crate::commands::api::is_listable_gallery_file(&name)
                || name.to_ascii_lowercase().ends_with(".mp4")
            {
                return None;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            Some(DiskGalleryFile {
                name,
                path: entry.path(),
                size,
            })
        })
        .collect()
}

fn dir_fingerprints_snapshot(
    c: &Connection,
    dir: &Path,
) -> (HashMap<String, u64>, std::collections::HashSet<String>) {
    let mut fps = HashMap::new();
    let mut has_row = std::collections::HashSet::new();
    let Ok(mut stmt) = c.prepare("SELECT path, fingerprint FROM images WHERE media_type = 'image'")
    else {
        return (fps, has_row);
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))
    }) else {
        return (fps, has_row);
    };
    for (path_str, fp) in rows.flatten() {
        let p = Path::new(&path_str);
        if p.parent() != Some(dir) {
            continue;
        }
        let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        has_row.insert(name.clone());
        if let Some(fp_val) = fp {
            fps.insert(name, fp_val as u64);
        }
    }
    (fps, has_row)
}

struct ComputedFingerprint {
    name: String,
    path: PathBuf,
    size: u64,
    format: ImageFormat,
    metadata: Option<HashMap<String, String>>,
    fingerprint: u64,
    needs_insert: bool,
}

fn compute_missing_fingerprints(
    disk_files: &[DiskGalleryFile],
    fps: &HashMap<String, u64>,
    has_row: &std::collections::HashSet<String>,
) -> Vec<ComputedFingerprint> {
    let mut computed = Vec::new();
    for file in disk_files {
        if fps.contains_key(&file.name) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&file.path) else {
            continue;
        };
        let Some(img) = crate::watermark::decode_pixels(&bytes) else {
            continue;
        };
        let fp = crate::watermark::fingerprint::fingerprint(&img);
        let needs_insert = !has_row.contains(&file.name);
        let (format, metadata) = if needs_insert {
            (
                crate::metadata::detect_format(&bytes),
                crate::metadata::read_image_metadata(&bytes).ok().flatten(),
            )
        } else {
            (ImageFormat::Unknown, None)
        };
        computed.push(ComputedFingerprint {
            name: file.name.clone(),
            path: file.path.clone(),
            size: file.size,
            format,
            metadata,
            fingerprint: fp,
            needs_insert,
        });
    }
    computed
}

fn persist_computed_fingerprints(c: &Connection, computed: &[ComputedFingerprint]) {
    if computed.is_empty() {
        return;
    }
    let tx = c.unchecked_transaction();
    for item in computed {
        if item.needs_insert {
            upsert_in(
                c,
                &item.path,
                item.size,
                item.format,
                item.metadata.as_ref(),
            );
        }
        let _ = c.execute(
            "UPDATE images SET fingerprint = ?1 WHERE path = ?2",
            params![item.fingerprint as i64, item.path.to_string_lossy()],
        );
    }
    if let Ok(tx) = tx {
        let _ = tx.commit();
    }
}

/// Find groups of visually near-identical still images directly inside `dir`
/// using the 64-bit perceptual hashes stored in `gallery_index`. Any still
/// images in `dir` that do not yet have a stored fingerprint are hashed and
/// persisted off the DB lock first. Blocking.
pub fn find_visual_duplicates(dir: &Path, max_distance: u32) -> Vec<VisualDuplicateGroup> {
    if !dir.exists() {
        return Vec::new();
    }
    let disk_files = list_still_gallery_files(dir);
    if disk_files.len() < 2 {
        return Vec::new();
    }
    let (mut fps, has_row) = with_conn(|c, _| dir_fingerprints_snapshot(c, dir))
        .unwrap_or_else(|| (HashMap::new(), std::collections::HashSet::new()));
    let computed = compute_missing_fingerprints(&disk_files, &fps, &has_row);
    if !computed.is_empty() {
        with_conn(|c, _| persist_computed_fingerprints(c, &computed));
        for item in computed {
            fps.insert(item.name, item.fingerprint);
        }
    }
    let items: Vec<(String, u64)> = disk_files
        .into_iter()
        .filter_map(|file| fps.get(&file.name).map(|&fp| (file.name, fp)))
        .collect();
    group_visual_duplicates(&items, max_distance)
}

/// Update an image's path in the index after a rename. Best-effort: errors are
/// logged. Preserves the existing row (and its metadata/created_at) rather than
/// dropping and re-inserting.
pub fn rename(old_path: &Path, new_path: &Path) {
    let old_str = old_path.to_string_lossy().to_string();
    let new_str = new_path.to_string_lossy().to_string();
    let res = with_conn(|c, _| rename_in(c, &old_str, &new_str));
    if let Some(Err(e)) = res {
        log::warn!("gallery_index: rename failed for {old_str} -> {new_str}: {e}");
    }
}

fn rename_in(c: &Connection, old_str: &str, new_str: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE images SET path = ?1 WHERE path = ?2",
        params![new_str, old_str],
    )?;
    c.execute(
        "UPDATE image_embeddings SET path = ?1 WHERE path = ?2",
        params![new_str, old_str],
    )?;
    Ok(())
}

/// Remove a gallery image from the index. Best-effort: errors are logged.
pub fn remove(path: &Path) {
    let path_str = path.to_string_lossy().to_string();
    let res = with_conn(|c, _| remove_in(c, &path_str));
    if let Some(Err(e)) = res {
        log::warn!("gallery_index: remove failed for {}: {e}", path_str);
    }
}

fn remove_in(c: &Connection, path_str: &str) -> rusqlite::Result<()> {
    c.execute("DELETE FROM images WHERE path = ?1", params![path_str])?;
    c.execute(
        "DELETE FROM image_embeddings WHERE path = ?1",
        params![path_str],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Semantic embeddings & 2D cluster map storage
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct StoredSemanticEmbedding {
    pub path: PathBuf,
    pub filename: String,
    pub vec: Vec<f32>,
    pub map_x: Option<f32>,
    pub map_y: Option<f32>,
    pub cluster_id: Option<i32>,
    pub prompt: Option<String>,
    pub checkpoint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredSemanticCluster {
    pub id: i32,
    pub label: String,
    pub color: String,
    pub count: usize,
}

pub(crate) fn encode_embedding_blob(vec: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vec.len() * 4);
    for &v in vec {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub(crate) fn decode_embedding_blob(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

pub(crate) fn embedding_scope(root: &Path, dir: &Path) -> String {
    if let Ok(rel) = dir.strip_prefix(root) {
        let (key, _) = gallery_relative_key(Path::new(""), rel);
        return key;
    }
    dir.to_string_lossy().into_owned()
}

pub fn upsert_embedding(path: &Path, model_id: &str, vec: &[f32]) {
    with_conn(|c, _| upsert_embedding_in(c, path, model_id, vec));
}

pub(crate) fn upsert_embedding_in(c: &Connection, path: &Path, model_id: &str, vec: &[f32]) {
    let path_str = path.to_string_lossy().to_string();
    let blob = encode_embedding_blob(vec);
    let res = c.execute(
        r#"
        INSERT INTO image_embeddings (path, model_id, dim, vec, map_x, map_y, cluster_id, indexed_at)
        VALUES (?1, ?2, ?3, ?4, NULL, NULL, NULL, ?5)
        ON CONFLICT(path) DO UPDATE SET
            model_id   = excluded.model_id,
            dim        = excluded.dim,
            vec        = excluded.vec,
            map_x      = NULL,
            map_y      = NULL,
            cluster_id = NULL,
            indexed_at = excluded.indexed_at
        "#,
        params![path_str, model_id, vec.len() as i64, blob, now_ms()],
    );
    if let Err(e) = res {
        log::warn!(
            "gallery_index: embedding upsert failed for {}: {e}",
            path_str
        );
    }
}

/// Backfill an `images` row when indexing a legacy file that has no index row yet.
pub(crate) fn ensure_image_row_if_missing(
    path: &Path,
    file_size: u64,
    format: ImageFormat,
    metadata: Option<&HashMap<String, String>>,
) {
    with_conn(|c, _| {
        let path_str = path.to_string_lossy().to_string();
        let exists = c
            .query_row("SELECT 1 FROM images WHERE path = ?1", [&path_str], |_| {
                Ok(())
            })
            .is_ok();
        if !exists {
            upsert_in(c, path, file_size, format, metadata);
        }
    });
}

fn dir_indexed_paths_in(c: &Connection, dir: &Path, model_id: &str) -> Vec<PathBuf> {
    let Ok(mut stmt) = c.prepare("SELECT path FROM image_embeddings WHERE model_id = ?1") else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([model_id], |r| r.get::<_, String>(0)) else {
        return Vec::new();
    };
    rows.flatten()
        .map(PathBuf::from)
        .filter(|p| p.parent() == Some(dir))
        .collect()
}

pub(crate) fn prune_missing_embeddings_in(c: &Connection, dir: &Path) -> usize {
    let Ok(mut stmt) = c.prepare("SELECT path FROM image_embeddings") else {
        return 0;
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
        return 0;
    };
    let missing: Vec<String> = rows
        .flatten()
        .filter(|path_str| {
            let p = Path::new(path_str);
            p.parent() == Some(dir) && !p.is_file()
        })
        .collect();
    if missing.is_empty() {
        return 0;
    }
    let mut removed = 0usize;
    if let Ok(tx) = c.unchecked_transaction() {
        for path_str in &missing {
            if c.execute("DELETE FROM image_embeddings WHERE path = ?1", [path_str])
                .is_ok()
            {
                removed += 1;
            }
        }
        let _ = tx.commit();
    }
    removed
}

pub(crate) fn semantic_counts(dir: &Path, model_id: &str) -> (usize, usize) {
    if !dir.exists() {
        return (0, 0);
    }
    let disk_files = list_still_gallery_files(dir);
    let total = disk_files.len();
    if total == 0 {
        return (0, 0);
    }
    let indexed = with_conn(|c, _| semantic_counts_in(c, dir, &disk_files, model_id)).unwrap_or(0);
    (indexed, total)
}

fn semantic_counts_in(
    c: &Connection,
    dir: &Path,
    disk_files: &[DiskGalleryFile],
    model_id: &str,
) -> usize {
    let indexed_set: std::collections::HashSet<PathBuf> =
        dir_indexed_paths_in(c, dir, model_id).into_iter().collect();
    disk_files
        .iter()
        .filter(|f| indexed_set.contains(&f.path))
        .count()
}

pub(crate) fn unindexed_still_files(dir: &Path, model_id: &str) -> Vec<PathBuf> {
    if !dir.exists() {
        return Vec::new();
    }
    let disk_files = list_still_gallery_files(dir);
    with_conn(|c, _| {
        prune_missing_embeddings_in(c, dir);
        unindexed_still_files_in(c, dir, &disk_files, model_id)
    })
    .unwrap_or_else(|| disk_files.into_iter().map(|f| f.path).collect())
}

fn unindexed_still_files_in(
    c: &Connection,
    dir: &Path,
    disk_files: &[DiskGalleryFile],
    model_id: &str,
) -> Vec<PathBuf> {
    let indexed_set: std::collections::HashSet<PathBuf> =
        dir_indexed_paths_in(c, dir, model_id).into_iter().collect();
    disk_files
        .iter()
        .filter(|f| !indexed_set.contains(&f.path))
        .map(|f| f.path.clone())
        .collect()
}

pub(crate) fn embedding_for_path(path: &Path, model_id: &str) -> Option<Vec<f32>> {
    with_conn(|c, _| embedding_for_path_in(c, path, model_id)).flatten()
}

pub(crate) fn embedding_for_path_in(
    c: &Connection,
    path: &Path,
    model_id: &str,
) -> Option<Vec<f32>> {
    let path_str = path.to_string_lossy();
    let (dim, blob): (i64, Vec<u8>) = c
        .query_row(
            "SELECT dim, vec FROM image_embeddings WHERE path = ?1 AND model_id = ?2",
            params![path_str.as_ref(), model_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()?;
    let vec = decode_embedding_blob(&blob);
    (dim > 0 && vec.len() == dim as usize).then_some(vec)
}

pub(crate) fn load_dir_embeddings(dir: &Path, model_id: &str) -> Vec<StoredSemanticEmbedding> {
    with_conn(|c, _| {
        prune_missing_embeddings_in(c, dir);
        load_dir_embeddings_in(c, dir, model_id)
    })
    .unwrap_or_default()
}

pub(crate) fn load_dir_embeddings_in(
    c: &Connection,
    dir: &Path,
    model_id: &str,
) -> Vec<StoredSemanticEmbedding> {
    let mut stmt = match c.prepare(
        r#"
        SELECT e.path, e.dim, e.vec, e.map_x, e.map_y, e.cluster_id, i.prompt, i.checkpoint
        FROM image_embeddings e
        LEFT JOIN images i ON i.path = e.path
        WHERE e.model_id = ?1
        "#,
    ) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("gallery_index: load embeddings prepare failed: {e}");
            return Vec::new();
        }
    };
    let rows = match stmt.query_map([model_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Vec<u8>>(2)?,
            r.get::<_, Option<f64>>(3)?,
            r.get::<_, Option<f64>>(4)?,
            r.get::<_, Option<i32>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<String>>(7)?,
        ))
    }) {
        Ok(r) => r,
        Err(e) => {
            log::warn!("gallery_index: load embeddings query failed: {e}");
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for (path_str, dim, blob, map_x, map_y, cluster_id, prompt, checkpoint) in rows.flatten() {
        let path = PathBuf::from(&path_str);
        if path.parent() != Some(dir) {
            continue;
        }
        let Some(filename) = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        let vec = decode_embedding_blob(&blob);
        if dim <= 0 || vec.len() != dim as usize {
            continue;
        }
        out.push(StoredSemanticEmbedding {
            path,
            filename,
            vec,
            map_x: map_x.map(|v| v as f32),
            map_y: map_y.map(|v| v as f32),
            cluster_id,
            prompt,
            checkpoint,
        });
    }
    out
}

pub(crate) fn save_map_projection(
    dir: &Path,
    assignments: &[(PathBuf, f32, f32, i32)],
    clusters: &[StoredSemanticCluster],
) {
    with_conn(|c, root| {
        let scope = embedding_scope(root, dir);
        save_map_projection_in(c, &scope, assignments, clusters);
    });
}

pub(crate) fn save_map_projection_in(
    c: &Connection,
    scope: &str,
    assignments: &[(PathBuf, f32, f32, i32)],
    clusters: &[StoredSemanticCluster],
) {
    let Ok(tx) = c.unchecked_transaction() else {
        return;
    };
    for (path, x, y, cid) in assignments {
        let _ = c.execute(
            "UPDATE image_embeddings SET map_x = ?1, map_y = ?2, cluster_id = ?3 WHERE path = ?4",
            params![*x as f64, *y as f64, *cid, path.to_string_lossy()],
        );
    }
    let _ = c.execute("DELETE FROM semantic_clusters WHERE scope = ?1", [scope]);
    for cl in clusters {
        let _ = c.execute(
            "INSERT INTO semantic_clusters (scope, cluster_id, label, color, count) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![scope, cl.id, cl.label, cl.color, cl.count as i64],
        );
    }
    let _ = tx.commit();
}

pub(crate) fn load_semantic_clusters(dir: &Path) -> Vec<StoredSemanticCluster> {
    with_conn(|c, root| {
        let scope = embedding_scope(root, dir);
        load_semantic_clusters_in(c, &scope)
    })
    .unwrap_or_default()
}

pub(crate) fn load_semantic_clusters_in(c: &Connection, scope: &str) -> Vec<StoredSemanticCluster> {
    let Ok(mut stmt) = c.prepare(
        "SELECT cluster_id, label, color, count FROM semantic_clusters WHERE scope = ?1 ORDER BY cluster_id ASC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([scope], |r| {
        Ok(StoredSemanticCluster {
            id: r.get(0)?,
            label: r.get(1)?,
            color: r.get(2)?,
            count: r.get::<_, i64>(3)?.max(0) as usize,
        })
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-gallery-index-{}-{}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn row_count(c: &Connection) -> i64 {
        c.query_row("SELECT COUNT(*) FROM images", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn index_follows_the_gallery_directory() {
        let base = scratch_dir("follow");
        let (old, new) = (base.join("old"), base.join("new"));
        let mut slot = None;
        with_conn_in(&mut slot, &old, |c, _| {
            upsert_in(c, &old.join("a.png"), 1, ImageFormat::Png, None)
        })
        .unwrap();
        // The gallery moves: the next write goes to the new gallery's index.
        with_conn_in(&mut slot, &new, |c, root| {
            assert_eq!(root, new.as_path());
            upsert_in(c, &new.join("b.png"), 1, ImageFormat::Png, None);
            assert_eq!(row_count(c), 1);
        })
        .unwrap();
        let old_db = Connection::open(old.join("index.sqlite")).unwrap();
        assert_eq!(row_count(&old_db), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    fn flat_metadata(prompt: &str) -> HashMap<String, String> {
        HashMap::from([
            ("positive_prompt".to_string(), prompt.to_string()),
            ("negative_prompt".to_string(), "blurry".to_string()),
            (
                "model".to_string(),
                "illustrious_v2.safetensors".to_string(),
            ),
            ("seed".to_string(), "42".to_string()),
            ("steps".to_string(), "28".to_string()),
            ("cfg".to_string(), "5.5".to_string()),
            ("size".to_string(), "832x1216".to_string()),
        ])
    }

    #[test]
    fn the_flat_save_map_fills_the_columns() {
        let p = extract_params(&flat_metadata("a cat"));
        assert_eq!(p.prompt.as_deref(), Some("a cat"));
        assert_eq!(p.checkpoint.as_deref(), Some("illustrious_v2.safetensors"));
        assert_eq!(p.seed, Some(42));
        assert_eq!(p.steps, Some(28));
        assert_eq!(p.cfg, Some(5.5));
        assert_eq!((p.width, p.height), (Some(832), Some(1216)));
    }

    #[test]
    fn protection_lookups_stay_in_the_folder() {
        let dir = scratch_dir("protection");
        let other = dir.join("someone_else");
        let c = open_index(&dir).unwrap();
        let mine = dir.join("a.jxl");
        let theirs = other.join("b.jxl");
        upsert_in(&c, &mine, 10, ImageFormat::Jxl, None);
        upsert_in(&c, &theirs, 10, ImageFormat::Jxl, None);
        set_protection_in(&c, &mine, 0xF0F0_0000_0000_00FF, Some(7)).unwrap();
        set_protection_in(&c, &theirs, 0xF0F0_0000_0000_00FF, Some(8)).unwrap();

        assert_eq!(path_for_watermark_in(&c, 7, &dir), Some(mine.clone()));
        assert_eq!(path_for_watermark_in(&c, 8, &dir), None);
        assert_eq!(path_for_watermark_in(&c, 8, &other), Some(theirs.clone()));

        // Three bits off is a match; far off is not.
        assert_eq!(
            nearest_fingerprint_in(&c, 0xF0F0_0000_0000_00F8, &dir, 10),
            Some(mine)
        );
        assert_eq!(
            nearest_fingerprint_in(&c, !0xF0F0_0000_0000_00FF, &dir, 10),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fts_queries_are_quoted_prefixes() {
        assert_eq!(fts_query("red cat").as_deref(), Some("\"red\"* \"cat\"*"));
        assert_eq!(
            fts_query("\"x\" OR prompt:y").as_deref(),
            Some("\"x\"* \"OR\"* \"prompt\"* \"y\"*")
        );
        assert_eq!(fts_query("  ,,  "), None);
    }

    #[test]
    fn search_finds_prompts_in_the_listed_folder_only() {
        let root = scratch_dir("search");
        let alice = root.join("users").join("alice");
        let mut slot = None;
        with_conn_in(&mut slot, &root, |c, _| {
            let meta = flat_metadata("red cat on a sofa");
            upsert_in(c, &root.join("a.png"), 1, ImageFormat::Png, Some(&meta));
            upsert_in(c, &alice.join("b.png"), 1, ImageFormat::Png, Some(&meta));
            let other = flat_metadata("blue dog");
            upsert_in(c, &root.join("c.png"), 1, ImageFormat::Png, Some(&other));

            let hits = search_in(c, &root, "cats sofa", 10);
            assert!(hits.is_empty(), "every word must match: {hits:?}");
            let hits = search_in(c, &root, "red cat", 10);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].filename, "a.png");
            assert_eq!(hits[0].seed, Some(42));
            let hits = search_in(c, &root, "illustrious", 10);
            assert_eq!(hits.len(), 2);

            let rows = rows_for_in(c, &[root.join("c.png"), root.join("missing.png")]);
            assert_eq!(rows.len(), 1);
            let c_png = root.join("c.png").to_string_lossy().into_owned();
            assert_eq!(rows[&c_png].prompt.as_deref(), Some("blue dog"));
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn video_meta_is_scoped_to_the_listed_folder() {
        let root = Path::new("/g");
        let row = |p: &str, d: f64| (p.to_string(), d, Some(24.0));
        let rows = || {
            vec![
                row("/g/a.mp4", 1.0),
                row("/g/users/alice/b.mp4", 2.0),
                row("/g/users/bob/a.mp4", 3.0),
                // Written before the gallery moved from /old/g.
                row("/old/g/c.mp4", 4.0),
                row("/old/g/users/alice/d.mp4", 5.0),
                row("/old/g/a.mp4", 9.0),
            ]
        };
        let names = |m: &HashMap<String, VideoMeta>| {
            let mut v: Vec<_> = m.keys().cloned().collect();
            v.sort();
            v
        };

        let top = video_meta_for_dir(root, root, rows());
        assert_eq!(names(&top), ["a.mp4", "c.mp4"]);
        assert_eq!(top["a.mp4"].duration_seconds, 1.0, "current root wins");

        let alice = video_meta_for_dir(root, &root.join("users").join("alice"), rows());
        assert_eq!(names(&alice), ["b.mp4", "d.mp4"]);

        let bob = video_meta_for_dir(root, &root.join("users").join("bob"), rows());
        assert_eq!(names(&bob), ["a.mp4"]);
        assert_eq!(bob["a.mp4"].duration_seconds, 3.0);

        assert!(video_meta_for_dir(root, Path::new("/elsewhere"), rows()).is_empty());
    }

    #[test]
    fn group_visual_duplicates_clusters_near_matches_and_separates_unrelated() {
        let items = vec![
            ("a.png".to_string(), 0xFFFF_0000_0000_0000u64),
            ("b.png".to_string(), 0xFFFF_0000_0000_0003u64), // 2 bits from a
            ("c.png".to_string(), 0xFFFF_0000_0000_0013u64), // 1 bit from b, 3 from a
            ("d.png".to_string(), 0x0000_FFFF_0000_0000u64), // 32 bits away
            ("e.png".to_string(), 0x0000_0000_FFFF_FFFFu64),
            ("f.png".to_string(), 0x0000_0000_FFFF_FFFFu64), // 0 bits from e
        ];
        let groups = group_visual_duplicates(&items, 10);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].filenames, vec!["a.png", "b.png", "c.png"]);
        assert_eq!(groups[0].max_distance, 3);
        assert_eq!(groups[1].filenames, vec!["e.png", "f.png"]);
        assert_eq!(groups[1].max_distance, 0);

        // Tightening threshold to 0 keeps only exact perceptual matches.
        let strict = group_visual_duplicates(&items, 0);
        assert_eq!(strict.len(), 1);
        assert_eq!(strict[0].filenames, vec!["e.png", "f.png"]);
    }

    #[test]
    fn find_visual_duplicates_backfills_missing_fingerprints_and_scopes_to_dir() {
        let dir = scratch_dir("visual_dupes");
        let other = dir.join("users").join("alice");
        std::fs::create_dir_all(&other).unwrap();
        let c = open_index(&dir).unwrap();

        let make_png = |path: &Path, bias: u8| {
            let img = image::RgbImage::from_fn(64, 64, |x, y| {
                let r = ((x * 4 + bias as u32) % 256) as u8;
                let g = ((y * 4) % 256) as u8;
                let b = (((x + y) * 2) % 256) as u8;
                image::Rgb([r, g, b])
            });
            image::DynamicImage::ImageRgb8(img)
                .save_with_format(path, image::ImageFormat::Png)
                .unwrap();
        };

        let a = dir.join("a.png");
        let b = dir.join("b.png");
        let diff = dir.join("diff.png");
        let alice_copy = other.join("a_copy.png");
        make_png(&a, 0);
        make_png(&b, 1); // near-identical
                         // Checkerboard has completely different low-frequency DCT bits.
        let checker = image::RgbImage::from_fn(64, 64, |x, y| {
            if (x / 4 + y / 4) % 2 == 0 {
                image::Rgb([250, 250, 250])
            } else {
                image::Rgb([5, 5, 5])
            }
        });
        image::DynamicImage::ImageRgb8(checker)
            .save_with_format(&diff, image::ImageFormat::Png)
            .unwrap();
        make_png(&alice_copy, 0);

        // Only `alice_copy` is pre-indexed; `a`, `b`, `diff` are missing from the DB.
        upsert_in(&c, &alice_copy, 10, ImageFormat::Png, None);

        let disk_files = list_still_gallery_files(&dir);
        let (mut fps, has_row) = dir_fingerprints_snapshot(&c, &dir);
        assert!(fps.is_empty());
        let computed = compute_missing_fingerprints(&disk_files, &fps, &has_row);
        assert_eq!(computed.len(), 3);
        persist_computed_fingerprints(&c, &computed);
        for item in computed {
            fps.insert(item.name, item.fingerprint);
        }

        let items: Vec<(String, u64)> = disk_files
            .into_iter()
            .filter_map(|f| fps.get(&f.name).map(|&fp| (f.name, fp)))
            .collect();
        let groups = group_visual_duplicates(&items, crate::watermark::fingerprint::MATCH_DISTANCE);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].filenames, vec!["a.png", "b.png"]);

        // Backfilled rows are now persisted in SQLite for future instant lookups.
        let (persisted, _) = dir_fingerprints_snapshot(&c, &dir);
        assert_eq!(persisted.len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_embeddings_roundtrip_rename_remove_and_dir_scoping() {
        let dir = scratch_dir("embeddings");
        let alice = dir.join("users").join("alice");
        std::fs::create_dir_all(&alice).unwrap();
        let c = open_index(&dir).unwrap();

        let img_a = dir.join("a.png");
        let img_b = dir.join("b.png");
        let img_alice = alice.join("c.png");
        std::fs::write(&img_a, b"a").unwrap();
        std::fs::write(&img_b, b"b").unwrap();
        std::fs::write(&img_alice, b"c").unwrap();

        upsert_in(
            &c,
            &img_a,
            10,
            ImageFormat::Png,
            Some(&flat_metadata("cyberpunk neon city")),
        );
        let vec_a: Vec<f32> = (0..512).map(|i| (i as f32) * 0.001).collect();
        let vec_alice: Vec<f32> = vec![0.5; 512];
        upsert_embedding_in(&c, &img_a, "clip-vit-b32", &vec_a);
        upsert_embedding_in(&c, &img_alice, "clip-vit-b32", &vec_alice);

        assert_eq!(
            embedding_for_path_in(&c, &img_a, "clip-vit-b32"),
            Some(vec_a.clone())
        );
        assert!(embedding_for_path_in(&c, &img_a, "other-model").is_none());

        let disk = list_still_gallery_files(&dir);
        assert_eq!(semantic_counts_in(&c, &dir, &disk, "clip-vit-b32"), 1);
        let unindexed = unindexed_still_files_in(&c, &dir, &disk, "clip-vit-b32");
        assert_eq!(unindexed, vec![img_b.clone()]);

        let loaded = load_dir_embeddings_in(&c, &dir, "clip-vit-b32");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].filename, "a.png");
        assert_eq!(loaded[0].prompt.as_deref(), Some("cyberpunk neon city"));
        assert_eq!(loaded[0].vec, vec_a);

        let clusters = vec![StoredSemanticCluster {
            id: 0,
            label: "Cyberpunk · Neon".to_string(),
            color: "#6366f1".to_string(),
            count: 1,
        }];
        let scope = embedding_scope(&dir, &dir);
        save_map_projection_in(&c, &scope, &[(img_a.clone(), 0.25, -0.5, 0)], &clusters);
        let loaded_after = load_dir_embeddings_in(&c, &dir, "clip-vit-b32");
        assert_eq!(loaded_after[0].map_x, Some(0.25));
        assert_eq!(loaded_after[0].map_y, Some(-0.5));
        assert_eq!(loaded_after[0].cluster_id, Some(0));
        assert_eq!(load_semantic_clusters_in(&c, &scope), clusters);

        // Rename updates both images and image_embeddings.
        let img_a_renamed = dir.join("a_renamed.png");
        std::fs::rename(&img_a, &img_a_renamed).unwrap();
        rename_in(
            &c,
            &img_a.to_string_lossy(),
            &img_a_renamed.to_string_lossy(),
        )
        .unwrap();
        assert!(embedding_for_path_in(&c, &img_a, "clip-vit-b32").is_none());
        assert_eq!(
            embedding_for_path_in(&c, &img_a_renamed, "clip-vit-b32"),
            Some(vec_a)
        );

        // Remove drops from both tables, leaving alice untouched.
        remove_in(&c, &img_a_renamed.to_string_lossy()).unwrap();
        assert!(load_dir_embeddings_in(&c, &dir, "clip-vit-b32").is_empty());
        assert_eq!(load_dir_embeddings_in(&c, &alice, "clip-vit-b32").len(), 1);

        // Pruning drops rows whose files vanished from disk.
        std::fs::remove_file(&img_alice).unwrap();
        assert_eq!(prune_missing_embeddings_in(&c, &alice), 1);
        assert!(load_dir_embeddings_in(&c, &alice, "clip-vit-b32").is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
