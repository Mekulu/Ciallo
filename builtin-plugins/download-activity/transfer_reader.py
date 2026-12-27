"""Read local download progress only. Write task snapshots to Ciallo's private stdout pipe."""
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import sys
import time
from urllib.parse import unquote, urlsplit
from urllib.request import url2pathname
import winreg


def key(value):
    return hashlib.blake2s(str(value).casefold().encode("utf8", "replace"), digest_size=12).hexdigest()


def stat(path):
    try:
        s = path.stat()
        return s.st_size, s.st_mtime_ns
    except (ValueError, OSError):
        return None


def local(path):
    # Never initiate a network connection to a UNC download target.
    return path.is_absolute() and not str(path).startswith(("\\\\", "//"))


def task(source, uid, path, state, have=0, total=0):
    return dict(source=source, id=uid, startedAt=uid, name=path.name, path=str(path),
                state=state, received=max(0, int(have)), total=max(0, int(total)))


def rows(path, query):
    uri = path.as_uri() + "?mode=ro"
    for suffix in ("", "&immutable=1"):
        try:
            with closing(sqlite3.connect(uri + suffix, uri=True, timeout=0.04)) as db:
                db.execute("pragma query_only=on")
                return db.execute(query).fetchall()
        except sqlite3.Error:
            continue
    return None


def idm_info(log, fallback):
    with log.open("rb") as handle:
        data = handle.read(131072)
        if handle.seek(0, 2) > 131072:
            handle.seek(-65536, 2)
            data += b"\n" + handle.read(65536)
    text = data.decode("utf8", errors="replace")
    ranges = re.findall(r"(?im)^content-range:\s*bytes\s+\d+-\d+/(\d{1,19})", text)
    lengths = re.findall(r"(?im)^content-length:\s*(\d{1,19})", text)
    name = re.search(r'''(?i)filename\*?\s*=\s*(?:UTF-8''|")?([^";\r\n]+)''', text)
    if not name:
        name = re.search(r"(?im)^url\s+(?:\S+/)([^/?#\s]+)", text)
    filename = Path(unquote(name[1]).strip()).name if name else fallback
    if not filename or filename in (".", "..") or ":" in filename:
        filename = fallback
    return filename, max(map(int, ranges or lengths or ["0"]))


class Tracker:
    def __init__(self):
        self.status = {}
        self.partial = {}
        self.jobs = {}
        self.db_cache = {}
        self.stalls = {}
        self.file_confirmations = {}

    def already_confirmed(self, target, size):
        last = self.file_confirmations.pop(target, None)
        return bool(last and time.monotonic() - last[0] < 12 and (not size or size == last[1]))

    def query(self, db, sql):
        signature = stat(db), stat(Path(str(db) + "-wal")), stat(Path(str(db) + "-journal"))
        now = time.monotonic()
        saved = self.db_cache.get(db)
        # Windows can hold the old mtime until the last writable file handle closes.
        if saved and saved[0] == signature and now - saved[1] < (0.7 if self.partial else 2):
            return saved[2]
        result = rows(db, sql) if signature[0] else []
        if result is None:
            return saved[2] if saved else None
        self.db_cache[db] = signature, now, result
        return result

    def chromium(self, source, db):
        data = self.query(db, """SELECT id,current_path,target_path,received_bytes,total_bytes,state,start_time
                                 FROM downloads ORDER BY id DESC LIMIT 80""")
        if data is None:
            return []
        previous = self.status.get(db)
        current, result = {}, []
        for idx, cur, dest, have, total, code, started in data:
            if not dest:
                continue
            target = Path(dest)
            if not local(target):
                continue
            uid = key((db, idx, started))
            current[uid] = code
            if code == 0:
                tmp = Path(cur or (dest + ".crdownload"))
                partial = stat(tmp) if tmp != target and local(tmp) else None
                if partial is None:
                    partial = stat(Path(dest + ".crdownload"))
                if not partial and (previous is None or (previous.get(uid) == 0 and uid not in self.stalls)):
                    continue
                if previous is None and partial and time.time() - partial[1] / 1e9 > 60:
                    continue
                have = max(have or 0, partial[0] if partial else 0)
                stamp = (have, partial)
                old_stamp, changed = self.stalls.get(uid, (None, 0))
                if stamp != old_stamp:
                    changed = time.monotonic()
                    self.stalls[uid] = (stamp, changed)
                if not partial and previous is not None and previous.get(uid) == 0 and not have:
                    continue
                if time.monotonic() - changed > 120 or (not partial and stat(target)):
                    continue
                if partial and time.time() - partial[1] / 1e9 > 180:
                    continue
                state = "running"
            else:
                self.stalls.pop(uid, None)
                if previous is None or previous.get(uid) == code:
                    continue
                state = {1: "complete", 2: "cancelled", 3: "error", 4: "error"}.get(code)
                if not state:
                    continue
                if state == "complete" and self.already_confirmed(target, have):
                    continue
            result.append(task(source, uid, target, state, have or 0, total or 0))
        self.status[db] = current
        return result

    def firefox(self, db):
        data = self.query(db, """SELECT a.place_id,a.lastModified,a.content,d.content FROM moz_annos a
            JOIN moz_anno_attributes t ON a.anno_attribute_id=t.id
            JOIN moz_annos d ON d.place_id=a.place_id
            JOIN moz_anno_attributes u ON d.anno_attribute_id=u.id
            WHERE t.name='downloads/metaData' AND u.name='downloads/destinationFileURI'
            ORDER BY a.lastModified DESC LIMIT 80""")
        if data is None:
            return []
        previous = self.status.get(db)
        result, current = [], {}
        for idx, stamp, raw, uri in data:
            current[idx] = stamp
            if previous is None or previous.get(idx) == stamp:
                continue
            try:
                meta = json.loads(raw)
                parsed = urlsplit(uri)
                if parsed.scheme != "file" or parsed.netloc or not isinstance(meta, dict):
                    continue
                dest = Path(url2pathname(parsed.path))
                state = {1:"complete", 2:"error", 3:"cancelled"}.get(meta.get("state"))
                if state and local(dest):
                    size = int(meta.get("fileSize") or 0)
                    if state == "complete" and self.already_confirmed(dest, size):
                        continue
                    result.append(task("firefox", key((db,idx,stamp)), dest, state, size, size))
            except (TypeError, ValueError, OSError):
                pass
        self.status[db] = current
        return result

    def partials(self, directories, known):
        now = time.monotonic()
        self.file_confirmations = {p:v for p,v in self.file_confirmations.items() if now - v[0] < 12}
        targets = {Path(row["path"]) for row in known if row.get("path")}
        result, live = [], {}
        for folder in directories:
            if not local(folder):
                continue
            try:
                with os.scandir(folder) as entries:
                    for entry in entries:
                        suffix = Path(entry.name).suffix.lower()
                        if suffix not in (".crdownload", ".part") or not entry.is_file(follow_symlinks=False):
                            continue
                        tmp = Path(entry.path)
                        final = tmp.with_suffix("")
                        if suffix == ".part":
                            final = final.with_name(re.sub(r"\.[\w-]{8}(?=\.[^.]+$)", "", final.name))
                        if final in targets:
                            continue
                        info = stat(tmp)
                        if not info or time.time() - info[1] / 1e9 > 120:
                            continue
                        prior = self.partial.get(tmp)
                        if prior:
                            uid, before = prior[:2]
                        else:
                            uid, before = key((tmp, info[1])), stat(final)
                            self.file_confirmations.pop(final, None)
                        src = "firefox" if suffix == ".part" else "browser"
                        row = task(src, uid, final, "running", info[0])
                        live[tmp] = (uid, before, row, 0)
                        result.append(row)
            except OSError:
                continue
        for tmp, (uid, before, row, since) in self.partial.items():
            final = Path(row["path"])
            if tmp in live or final in targets or stat(tmp):
                continue
            info = stat(final)
            if info and before != info and info[0] >= row["received"]:
                result.append(task(row["source"], uid, final, "complete", info[0], info[0]))
                self.file_confirmations[final] = (now, info[0])
            elif not since or now - since < 1.1:
                # A missing partial is no longer an active job. Wait briefly for delayed rename.
                live[tmp] = (uid, before, row, since or now)
        self.partial = live
        return result

    def idm(self, root, destinations):
        if not local(root) or not root.is_dir():
            return []
        now = time.monotonic()
        result, found = [], set()
        try:
            dirs = [d for d in root.iterdir() if d.is_dir() and not d.is_junction()]
            for d in list(dirs):
                dirs.extend(c for c in d.iterdir() if c.is_dir() and not c.is_junction())
        except OSError:
            return []
        for d in dirs:
            try:
                files = [p for p in d.iterdir() if p.is_file()]
                logs = [p for p in files if p.suffix.lower() == ".log" or p.name.lower() in ("log.txt","log")]
                if not files or (not logs and not re.search(r"_\d+$", d.name)):
                    continue
                log = max(logs, key=lambda p:p.stat().st_mtime_ns, default=None)
                sig = stat(log) if log else (0, 0)
                job = self.jobs.get(d)
                fallback = re.sub(r"_\d+$","",d.name)
                if not sig:
                    continue
                if log and (not job or job["sig"] != sig):
                    name, total = idm_info(log, fallback)
                elif not job:
                    name, total = fallback, 0
                else:
                    name, total = job["name"], job["total"]
                segments = [p.stat() for p in files if p not in logs and p.suffix.lower() not in (".idx",".ini")]
                if not segments and not log:
                    continue
                have = sum(s.st_size for s in segments)
                latest = max([sig[1]] + [s.st_mtime_ns for s in segments])
                if not job and time.time() - latest / 1e9 > 90:
                    continue
                if not job or job["name"] != name:
                    paths = [folder / name for folder in destinations if local(folder)]
                    job = dict(id=job["id"] if job else key((d, latest)), before={p:stat(p) for p in paths})
                    self.jobs[d] = job
                job.update(name=name, total=total, sig=sig, have=have, seen=now)
                found.add(d)
                if time.time() - latest / 1e9 <= 120:
                    item = task("idm", job["id"], Path(name), "running", have, total)
                    item.pop("path")
                    result.append(item)
            except (OSError, ValueError):
                continue
        for d, job in list(self.jobs.items()):
            if d in found or not d.is_relative_to(root):
                continue
            for path, old in job["before"].items():
                info = stat(path)
                if info and info != old and info[0] >= max(job["have"],job["total"]):
                    result.append(task("idm", job["id"], path, "complete", info[0], info[0]))
                    del self.jobs[d]
                    break
            else:
                if now - job["seen"] > 12:
                    del self.jobs[d]
        return result


def setting(group, name):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, group) as reg:
            val = winreg.QueryValueEx(reg, name)[0]
            if isinstance(val, bytes):
                val = val.decode("utf-16-le", "ignore").rstrip("\0")
            return os.path.expandvars(val) if isinstance(val, str) else ""
    except OSError:
        return ""


def discover(sandbox):
    home = Path(os.environ["USERPROFILE"])
    appdata = Path(os.environ["APPDATA"])
    local_appdata = Path(os.environ["LOCALAPPDATA"])
    dest = home / "Downloads"
    if not sandbox:
        known = setting(r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
                        "{374DE290-123F-4565-9164-39C4925E467B}")
        if known:
            dest = Path(known)
    folders = {dest}
    profiles = []
    for source, relative in [
        ("edge", "Microsoft/Edge/User Data"), ("chrome", "Google/Chrome/User Data"),
        ("browser", "BraveSoftware/Brave-Browser/User Data"), ("browser", "Vivaldi/User Data"),
        ("browser", "Chromium/User Data"),
    ]:
        base = local_appdata / relative
        if not base.is_dir():
            continue
        for p in [base / "Default", *base.glob("Profile *")]:
            if not p.is_dir():
                continue
            profiles.append((source, p / "History"))
            try:
                with (p / "Preferences").open(encoding="utf8") as f:
                    directory = json.load(f).get("download", {}).get("default_directory")
                if directory:
                    folders.add(Path(directory))
            except (OSError, ValueError, TypeError, AttributeError):
                pass
    for p in (appdata / "Mozilla/Firefox/Profiles").glob("*/places.sqlite"):
        profiles.append(("firefox", p))
        try:
            for line in (p.parent / "prefs.js").read_text(encoding="utf8").splitlines():
                if line.startswith('user_pref("browser.download.dir",'):
                    folders.add(Path(json.loads(line.split(",", 1)[1].strip()[:-2])))
        except (OSError, ValueError, TypeError):
            pass
    idm_roots = {appdata / "IDM/DwnlData"}
    if not sandbox:
        base = r"Software\DownloadManager"
        for name in ("AppDataIDMFolder", "TempPathW", "TempPath"):
            directory = setting(base, name)
            if directory:
                path = Path(directory)
                idm_roots.add(path if path.name.casefold() == "dwnldata" else path / "DwnlData")
        for name in ("LocalPathW", "LocalPath"):
            directory = setting(base, name)
            if directory:
                folders.add(Path(directory))
    folders = [p for p in folders if local(p) and p.parent != p]
    idm_dest = set(folders)
    for directory in folders:
        for category in ("Programs", "Compressed", "Documents", "Music", "Video", "General"):
            idm_dest.add(directory / category)
    return profiles, folders, idm_roots, idm_dest


def run(samples=0, owner=None):
    tracker = Tracker()
    next_scan = last_send = 0
    previous = None
    while not owner or owner.running():
        now = time.monotonic()
        if now >= next_scan:
            profiles, folders, roots, destinations = discover(bool(samples))
            next_scan = now + 20
        result = []
        for source, profile in profiles:
            try:
                if source == "firefox":
                    result.extend(tracker.firefox(profile))
                else:
                    result.extend(tracker.chromium(source, profile))
            except (ValueError, OSError, TypeError, sqlite3.Error):
                continue
        for root in roots:
            result.extend(tracker.idm(root, destinations))
        result.extend(tracker.partials(folders, result))
        if samples or result != previous or now - last_send >= 4:
            print(json.dumps(result, ensure_ascii=True, separators=(",",":")), flush=True)
            previous = result
            last_send = now
        if samples:
            samples -= 1
            if not samples:
                return
        time.sleep(0.4 if result else 0.8)


if __name__ == "__main__":
    try:
        if sys.argv[1:2] == ["--sample"]:
            run(int(sys.argv[2]))
        else:
            from reader_runtime import ProcessParent
            with ProcessParent(int(sys.argv[1])) as owner:
                run(owner=owner)
    except (BrokenPipeError, KeyboardInterrupt):
        pass
