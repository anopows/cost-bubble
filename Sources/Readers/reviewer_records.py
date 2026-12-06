"""Cache only parent IDs and request counts from Codex's separate reviewer rollouts."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


@contextmanager
def lines(path):
    if path.suffix != ".zst":
        with path.open("rb") as stream:
            yield stream
        return
    try:
        from compression import zstd as py_zstd
        with py_zstd.open(path, "rb") as stream:
            yield stream
        return
    except ImportError:
        pass
    binary = shutil.which("zstd")
    if binary:
        command = [binary, "-dc", "--", str(path)]
    elif shutil.which("node"):
        command = ["node", "-e", "const fs=require('node:fs'),z=require('node:zlib');"
                   "require('node:stream').pipeline(fs.createReadStream(process.argv[1]),"
                   "z.createZstdDecompress(),process.stdout,e=>{if(e)process.exitCode=1})", str(path)]
    else:
        raise OSError("No Zstandard decoder available for compressed rollout")
    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as process:
        try:
            yield process.stdout
        finally:
            process.stdout.close()
        if process.wait() != 0:
            raise OSError("Compressed reviewer record could not be read")


def scan(path, session):
    parent = None
    modern = legacy = 0
    with lines(path) as stream:
        for line in stream:
            if not any(marker in line for marker in (b'"session_meta"', b'"token_usage_record"', b'"token_count"')):
                continue
            try:
                event = json.loads(line)
            except ValueError:
                continue
            payload = event.get("payload") or {}
            if event.get("type") == "session_meta" and (payload.get("id") or payload.get("session_id")) == session:
                parent = payload.get("parent_thread_id") or payload.get("forked_from_id") or parent
            elif event.get("type") == "token_usage_record":
                modern += 1
            elif event.get("type") == "event_msg" and payload.get("type") == "token_count" and payload.get("info"):
                legacy += 1
    return {"parent": parent, "calls": modern or legacy}


def review_index(paths, cache):
    try:
        previous = json.loads(cache.read_bytes())
    except (ValueError, OSError):
        previous = {}
    result = {}
    for session, name in paths.items():
        path = Path(name)
        if not path.is_file():
            path = Path(name + ".zst")
        try:
            stat = path.stat()
            signature = [stat.st_ino, stat.st_size, stat.st_mtime_ns]
            entry = previous.get(session, {})
            if entry.get("file") != signature:
                scanned = scan(path, session)
                if not scanned.get("parent") and entry.get("parent"):
                    result[session] = entry
                    continue
                entry = dict(scanned, file=signature)
            result[session] = entry
        except (ValueError, OSError, AttributeError):
            if session in previous:
                result[session] = previous[session]
    if result != previous:
        try:
            cache.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            with tempfile.NamedTemporaryFile(mode="w", dir=cache.parent, delete=False) as stream:
                json.dump(result, stream, separators=(",", ":"))
            os.replace(stream.name, cache)
        except OSError:
            pass
    return result
