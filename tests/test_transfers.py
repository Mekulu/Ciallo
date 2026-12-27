"""Exercise actual sqlite databases, partial files and IDM log folders, never a user profile."""
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "builtin-plugins" / "download-activity"))
import transfer_reader as tr


class ReaderTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.target = self.dir / "测试文件.zip"
        self.part = self.dir / "测试文件.zip.crdownload"
        self.history = self.dir / "History"
        self.db = sqlite3.connect(self.history)
        self.addCleanup(self.db.close)
        self.db.execute("CREATE TABLE downloads(id INTEGER PRIMARY KEY, current_path TEXT, target_path TEXT, received_bytes INT, total_bytes INT, state INT, start_time INT)")
        self.reader = tr.Tracker()
        self.reader.chromium("edge", self.history)

    def row(self, idx, state, received=0, total=100):
        self.db.execute("INSERT OR REPLACE INTO downloads VALUES(?,?,?,?,?,?,?)",
                        (idx, str(self.part), str(self.target), received, total, state, 130000 + idx))
        self.db.commit()

    def scan(self):
        return self.reader.chromium("edge", self.history)

    def test_chromium_data_drives_progress_and_one_terminal_event(self):
        self.row(1, 0, 20)
        self.part.write_bytes(b"x" * 46)
        self.assertTrue(self.scan(), "没有识别浏览器下载")
        task, = self.scan()
        self.assertEqual((task["received"], task["total"], task["name"]), (46, 100, "测试文件.zip"))
        self.part.rename(self.target)
        self.row(1, 1, 100)
        done, = self.scan()
        self.assertEqual((done["id"], done["state"]), (task["id"], "complete"))
        self.assertEqual(self.scan(), [])

    def test_one_poll_download_but_no_startup_replay(self):
        self.row(1, 1, 100)
        self.assertEqual(tr.Tracker().chromium("edge", self.history), [])
        rows = self.scan()
        self.assertEqual(len(rows), 1)
        task, = rows
        self.assertEqual(task["state"], "complete")
        self.assertEqual(self.scan(), [])
        self.row(2, 1, 100)
        self.assertNotEqual(self.scan()[0]["id"], task["id"])

    def test_history_refresh_even_when_windows_defers_timestamp_change(self):
        saved = tr.stat(self.history)
        with patch.object(tr, "stat", side_effect=lambda p: saved if p == self.history else None):
            with patch.object(tr.time, "monotonic", return_value=time.monotonic() + 2.5):
                self.row(4, 1, 100)
                self.assertEqual([r["state"] for r in self.scan()], ["complete"])

    def test_no_phantom_activity_from_old_interrupted_history(self):
        self.row(8, 0, 95)
        fresh = tr.Tracker()
        for _ in range(3):
            self.assertEqual(fresh.chromium("edge", self.history), [])

    def test_late_browser_transaction_does_not_repeat_file_confirmation(self):
        self.part.write_bytes(b"abc")
        self.reader.partials([self.dir], [])
        self.part.rename(self.target)
        self.assertEqual([r["state"] for r in self.reader.partials([self.dir], [])], ["complete"])
        self.assertEqual(self.reader.partials([self.dir], []), [])
        self.row(1, 1, 3, 3)
        self.assertEqual(self.scan(), [])
        self.row(2, 1, 3, 3)
        self.assertEqual(len(self.scan()), 1)

    def test_cancel_and_indeterminate_length(self):
        self.row(1, 0, 12, -1)
        self.assertTrue(self.scan())
        self.assertEqual(self.scan()[0]["total"], 0)
        self.row(1, 2, 12, -1)
        self.assertEqual(self.scan()[0]["state"], "cancelled")
        self.assertEqual(self.scan(), [])

    def test_live_reader_recognizes_tiny_download_between_polls_without_restart_replay(self):
        profile = self.dir / "Microsoft" / "Edge" / "User Data" / "Default"
        profile.mkdir(parents=True)
        other = sqlite3.connect(profile / "History")
        self.addCleanup(other.close)
        self.db.backup(other)
        import os
        env = dict(os.environ, LOCALAPPDATA=str(self.dir), APPDATA=str(self.dir), USERPROFILE=str(self.dir))
        proc = subprocess.Popen([sys.executable, "-B", str(tr.__file__), "--sample", "3"],
                                env=env, stdout=subprocess.PIPE, text=True, encoding="utf8")
        try:
            first = proc.stdout.readline()
            self.assertTrue(first, "应收到启动基线")
            self.assertEqual(json.loads(first), [])
            other.execute("INSERT INTO downloads VALUES(1,?,?,42,42,1,300)", (str(self.target),str(self.target)))
            other.commit()
            rest, _ = proc.communicate(timeout=8)
            frames = list(map(json.loads, rest.splitlines()))
            self.assertEqual([r["state"] for frame in frames for r in frame], ["complete"])
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait()
            proc.stdout.close()

    def test_temp_files_require_final_name_and_ordinary_files_are_ignored(self):
        self.assertEqual(self.reader.partials([self.dir], []), [])
        self.target.write_bytes(b"plain")
        self.assertEqual(self.reader.partials([self.dir], []), [])
        self.target.unlink()
        self.part.write_bytes(b"abc")
        self.assertTrue(self.reader.partials([self.dir], []))
        active, = self.reader.partials([self.dir], [])
        self.assertEqual(active["received"], 3)
        self.part.unlink()
        self.assertFalse(any(r["state"] == "complete" for r in self.reader.partials([self.dir], [])))

    def test_late_history_reconciles_existing_partial(self):
        self.reader.partials([self.dir], [])
        self.part.write_bytes(b"x")
        self.assertTrue(self.reader.partials([self.dir], []))
        first, = self.reader.partials([self.dir], [])
        self.row(1, 0)
        current = self.scan()
        self.assertEqual(self.reader.partials([self.dir], current), [])
        self.assertEqual(current[0]["name"], first["name"])
        self.part.rename(self.target)
        self.row(1, 1)
        current = self.scan()
        self.assertEqual(len(current + self.reader.partials([self.dir], current)), 1)

    def test_firefox_instant_download_uses_annotations(self):
        self.db.executescript("""
        CREATE TABLE moz_anno_attributes(id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE moz_annos(id INTEGER PRIMARY KEY,place_id INTEGER,anno_attribute_id INTEGER,content TEXT,lastModified INT);
        INSERT INTO moz_anno_attributes VALUES(1,'downloads/destinationFileURI'),(2,'downloads/metaData');
        """)
        self.reader.firefox(self.history)
        self.db.execute("INSERT INTO moz_annos VALUES(1,33,1,?,1)", (self.target.as_uri(),))
        self.db.execute("INSERT INTO moz_annos VALUES(2,33,2,?,2)", (json.dumps({"state":1,"fileSize":1234}),))
        self.db.commit()
        rows = self.reader.firefox(self.history)
        self.assertEqual(len(rows), 1)
        done, = rows
        self.assertEqual((done["name"], done["source"], done["received"]), ("测试文件.zip", "firefox", 1234))
        self.assertEqual(self.reader.firefox(self.history), [])

    def test_idm_before_response_headers_and_rfc_filename(self):
        root = self.dir / "DwnlData"
        job = root / "user" / "tmp.zip_3"
        job.mkdir(parents=True)
        (job / "tmp.zip0").write_bytes(b"x" * 9)
        pending, = self.reader.idm(root, [self.dir])
        self.assertEqual((pending["name"],pending["total"],pending["received"]), ("tmp.zip",0,9))
        (job / "progress.log").write_bytes(b"Content-Length: 30\r\nContent-Disposition: attachment; filename*=UTF-8''%E6%B5%8B%E8%AF%95.zip\r\n")
        active, = self.reader.idm(root,[self.dir])
        self.assertEqual((active["name"],active["total"],active["id"]), ("测试.zip",30,pending["id"]))
        (self.dir / "测试.zip").write_bytes(b"x" * 30)
        for item in job.iterdir():
            item.unlink()
        job.rmdir()
        self.assertEqual([r["state"] for r in self.reader.idm(root,[self.dir])], ["complete"])

    def test_idm_segments_confirm_only_when_final_file_arrives(self):
        root = self.dir / "DwnlData"
        parts = root / "user" / "package_19"
        parts.mkdir(parents=True)
        self.reader.idm(root, [self.dir])
        (parts / "request.log").write_bytes(b'HTTP/1.1 206\r\nContent-Range: bytes 0-9/120\r\nContent-Disposition: attachment; filename="package.zip"\r\n')
        (parts / "package.zip0").write_bytes(b"123456")
        (parts / "package.zip1").write_bytes(b"1234")
        self.assertTrue(self.reader.idm(root, [self.dir]))
        active, = self.reader.idm(root, [self.dir])
        self.assertEqual((active["name"], active["received"], active["total"]), ("package.zip", 10, 120))
        for p in parts.iterdir():
            p.unlink()
        parts.rmdir()
        self.assertFalse(any(t["state"] == "complete" for t in self.reader.idm(root, [self.dir])))
        (self.dir / "package.zip").write_bytes(b"x" * 120)
        done, = self.reader.idm(root, [self.dir])
        self.assertEqual((done["state"], done["id"]), ("complete", active["id"]))
        self.assertEqual(self.reader.idm(root, [self.dir]), [])

    def test_idm_does_not_report_preexisting_same_name_or_unrelated_files(self):
        root = self.dir / "DwnlData"
        root.mkdir()
        (self.dir / "archive.zip").write_bytes(b"x" * 30)
        self.reader.idm(root, [self.dir])
        job = root / "archive_1"
        job.mkdir()
        log = job / "Log.txt"
        log.write_bytes(b'Content-Length: 30\r\nContent-Disposition: attachment; filename="archive.zip"\r\n')
        seg = job / "archive.zip0"
        seg.write_bytes(b"x" * 5)
        self.assertTrue(self.reader.idm(root, [self.dir]))
        self.assertEqual(self.reader.idm(root, [self.dir])[0]["received"], 5)
        log.unlink()
        seg.unlink()
        job.rmdir()
        self.assertFalse(any(t["state"] == "complete" for t in self.reader.idm(root, [self.dir])))


if __name__ == "__main__":
    unittest.main()
