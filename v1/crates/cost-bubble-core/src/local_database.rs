use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

const URI_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'#')
    .add(b'%')
    .add(b'?');

/// A read-only SQLite connection that may be backed by a temporary immutable snapshot.
pub struct ReadOnlyDb {
    pub conn: Connection,
    _snapshot_dir: Option<TempDir>,
}

impl std::ops::Deref for ReadOnlyDb {
    type Target = Connection;
    fn deref(&self) -> &Self::Target {
        &self.conn
    }
}

pub fn sqlite_file_uri(path: &Path, query: &str) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = abs.to_string_lossy().replace('\\', "/");
    let normalized = if raw.starts_with('/') {
        raw
    } else {
        format!("/{}", raw)
    };
    let encoded = utf8_percent_encode(&normalized, URI_ENCODE_SET).to_string();
    format!("file://{}?{}", encoded, query)
}

#[derive(Debug, PartialEq, Eq)]
struct FileFingerprint {
    size: u64,
    mtime_ns: u128,
    #[cfg(unix)]
    ino: u64,
}

fn fingerprint(path: &Path) -> std::io::Result<FileFingerprint> {
    let meta = fs::metadata(path)?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(FileFingerprint {
            size: meta.len(),
            mtime_ns,
            ino: meta.ino(),
        })
    }
    #[cfg(not(unix))]
    {
        Ok(FileFingerprint {
            size: meta.len(),
            mtime_ns,
        })
    }
}

fn has_journal(path: &Path) -> bool {
    let base = path.as_os_str().to_string_lossy();
    PathBuf::from(format!("{}-wal", base)).exists()
        || PathBuf::from(format!("{}-journal", base)).exists()
}

/// Open a local desktop SQLite database read-only without creating a journal in the provider's directory.
pub fn open_read_only(path: &Path) -> rusqlite::Result<ReadOnlyDb> {
    if !path.is_file() {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
            Some(format!("Database not found: {}", path.display())),
        ));
    }

    let uri = sqlite_file_uri(path, "mode=ro");
    let flags =
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if let Ok(conn) = Connection::open_with_flags(&uri, flags) {
        let _ = conn.busy_timeout(Duration::from_millis(400));
        if conn.query_row("PRAGMA schema_version", [], |_| Ok(())).is_ok() {
            return Ok(ReadOnlyDb {
                conn,
                _snapshot_dir: None,
            });
        }
    }

    // Fallback: take a stable snapshot when SQLite needs a writable SHM file in a read-only dir.
    let before = fingerprint(path).map_err(|e| {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
            Some(e.to_string()),
        )
    })?;
    if has_journal(path) {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            Some("Live database journal is inaccessible".to_string()),
        ));
    }
    let dir = TempDir::new().map_err(|e| {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
            Some(e.to_string()),
        )
    })?;
    let copy = dir.path().join("snapshot.db");
    fs::copy(path, &copy).map_err(|e| {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
            Some(e.to_string()),
        )
    })?;
    let after = fingerprint(path).map_err(|e| {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
            Some(e.to_string()),
        )
    })?;
    if has_journal(path) || before != after {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            Some("Database changed while taking a snapshot".to_string()),
        ));
    }
    let snap_uri = sqlite_file_uri(&copy, "immutable=1");
    let conn = Connection::open_with_flags(&snap_uri, flags)?;
    Ok(ReadOnlyDb {
        conn,
        _snapshot_dir: Some(dir),
    })
}
