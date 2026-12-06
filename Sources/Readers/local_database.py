"""Read local desktop databases without creating a journal in the provider's directory."""
from contextlib import contextmanager, closing
from pathlib import Path
import shutil
import sqlite3
import tempfile


@contextmanager
def read_database(path):
    uri = path.as_uri() + "?mode=ro"
    conn = sqlite3.connect(uri, uri=True, timeout=0.4)
    try:
        conn.execute("pragma schema_version").fetchone()
    except sqlite3.OperationalError:
        conn.close()
    else:
        with closing(conn):
            yield conn
        return
    # SQLite can require a writable SHM file even after a WAL database was checkpointed.
    # Only take a snapshot when the file and its sidecar state stay stable throughout.
    def fingerprint():
        stat = path.stat()
        return (stat.st_ino, stat.st_size, stat.st_mtime_ns, stat.st_ctime_ns)
    def has_journal():
        return any(Path(str(path) + suffix).exists() for suffix in ("-wal", "-journal"))
    before = fingerprint()
    if has_journal():
        raise sqlite3.OperationalError("Live database journal is inaccessible")
    with tempfile.TemporaryDirectory() as directory:
        copy = Path(directory) / "snapshot.db"
        shutil.copyfile(path, copy)
        if has_journal() or before != fingerprint():
            raise sqlite3.OperationalError("Database changed while taking a snapshot")
        with closing(sqlite3.connect(copy.as_uri()+"?immutable=1", uri=True)) as snapshot:
            yield snapshot
