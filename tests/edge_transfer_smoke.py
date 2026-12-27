"""Manual Windows integration test. Edge uses a temporary profile and a loopback-only fixture."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "builtin-plugins" / "download-activity"))
import transfer_reader as tr


class Files(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        assert self.path == "/activities/downloads"
        self.server.feeds.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b'{"ok":true,"commands":[]}')

    def do_GET(self):
        self.send_response(200)
        if self.path == "/":
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(b'<html><body><a id="dl" href="/fixture.zip" download>Download</a>'
                             b'<script>document.getElementById("dl").click()</script><img src="/wait"></body></html>')
        elif self.path == "/fixture.zip":
            self.send_header("Content-Disposition", 'attachment; filename="fixture.zip"')
            self.send_header("Content-Length", str(32768 if self.server.tiny else 1024 * 1024))
            self.send_header("Content-Type", "application/octet-stream")
            self.end_headers()
            for _ in range(1 if self.server.tiny else 32):
                self.wfile.write(b"T" * 32768)
                self.wfile.flush()
                time.sleep(0.18)
        else:
            if self.path == "/wait":
                time.sleep(4 if self.server.tiny else 10)
            self.end_headers()


def run():
    extension = "--extension" in sys.argv
    tiny = "--tiny" in sys.argv
    edge = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft/Edge/Application/msedge.exe"
    tmp = tempfile.TemporaryDirectory(prefix="ciallo-edge-transfer-", ignore_cleanup_errors=True)
    directory = Path(tmp.name)
    profile = directory / "users"
    output = directory / "downloads"
    output.mkdir()
    pref = profile / "Default/Preferences"
    pref.parent.mkdir(parents=True)
    pref.write_text(json.dumps({"download":{"default_directory":str(output),"prompt_for_download":False}}))
    history = pref.with_name("History")
    tracker = tr.Tracker()
    tracker.chromium("edge", history)
    tracker.partials([output], [])
    with ThreadingHTTPServer(("127.0.0.1", 0), Files) as server:
        server.feeds = []
        server.tiny = tiny
        threading.Thread(target=server.serve_forever, daemon=True).start()
        edge_args = [str(edge), "--headless", "--disable-gpu", "--no-first-run", "--disable-extensions",
                     "--no-default-browser-check", "--disable-background-networking", "--disable-sync",
                     "--user-data-dir=" + str(profile), "--dump-dom", "http://127.0.0.1:%d/" % server.server_port]
        if extension:
            import shutil
            dest = directory / "extension"
            shutil.copytree(Path(tr.__file__).parent / "browser-extension", dest)
            script = dest / "worker.js"
            script.write_text(script.read_text(encoding="utf8").replace(":47235/", ":%d/" % server.server_port), encoding="utf8")
            edge_args.remove("--disable-extensions")
            edge_args[1:1] = ["--disable-extensions-except=" + str(dest), "--load-extension=" + str(dest)]
        proc = subprocess.Popen(edge_args, cwd=directory, creationflags=subprocess.CREATE_NO_WINDOW,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        observations = []
        try:
            stop = time.monotonic() + 30
            while time.monotonic() < stop:
                states = tracker.chromium("edge", history)
                states += tracker.partials([output], states)
                for row in states:
                    observations.append((row["source"], row["state"], row["received"], row["total"]))
                if proc.poll() is not None and observations and observations[-1][1] == "complete":
                    break
                time.sleep(0.35)
            print("Browser history exists:", history.exists(), "File exists:", (output / "fixture.zip").exists())
            print("Observed source/state/bytes/total:", observations[:3], observations[-2:])
            size_expected = 32768 if tiny else 1048576
            assert (output / "fixture.zip").stat().st_size == size_expected
            measured = [size for _,s,size,total in observations if s == "running"]
            if not tiny:
                assert len(set(measured)) >= 3 and 0 < min(measured) < max(measured) <= size_expected
            assert all(total in (0,size_expected) for _,_,_,total in observations)
            assert observations[-1][1:] == ("complete", size_expected, size_expected)
            assert sum(s == "complete" for _,s,_,_ in observations) == 1
            if extension:
                rows = [r for feed in server.feeds for r in feed["tasks"]]
                print("Extension observations:", len(rows))
                assert rows and all(feed["provider"] == "extension" for feed in server.feeds)
                assert all("url" not in row and "referrer" not in row for row in rows)
                assert all(feed["source"] == "edge" for feed in server.feeds)
                if not tiny:
                    assert any(0 < r["received"] < r["total"] == size_expected for r in rows)
                assert sum(r["state"] == "complete" and r.get("fresh") is True for r in rows) == 1
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=8)
            server.shutdown()
            tmp.cleanup()


if __name__ == "__main__":
    run()
