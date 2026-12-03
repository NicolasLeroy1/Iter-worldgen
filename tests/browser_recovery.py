"""Exercise draft recovery across real page navigations in an isolated Chrome profile."""
import os
from pathlib import Path
import queue
import shutil
import subprocess
import tempfile
from threading import Thread
from http.server import ThreadingHTTPServer

from lab import AtlasHandler
from studio.engine import Host
from studio.jobs import ProjectJobs


class RecoveryHandler(AtlasHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == "/test":
            self.send(200, Path(__file__).with_suffix(".html").read_bytes(), "text/html")
        elif self.path in ("/artist_views.js", "/artist_timeline.js", "/artist_masks.js"):
            self.send(200, Path(__file__).with_name(self.path[1:]).read_bytes(), "text/javascript")
        else:
            super().do_GET()

    def do_POST(self):
        if self.path == "/test-result":
            self.server.result.put(self.read_body(8192).decode())
            self.send(200, b"", "text/plain")
        else:
            super().do_POST()


def main():
    chrome = os.environ.get("CHROME_BIN") or shutil.which("google-chrome") or shutil.which("chromium")
    if not chrome:
        raise SystemExit("Set CHROME_BIN to a Chrome or Chromium executable")
    with ThreadingHTTPServer(("127.0.0.1", 0), RecoveryHandler) as server:
        server.credential = None
        server.host = Host()
        server.project_jobs = ProjectJobs(server.host)
        server.result = queue.Queue()
        thread = Thread(target=server.serve_forever)
        thread.start()
        try:
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
                url = f"http://127.0.0.1:{server.server_port}/test"
                browser = subprocess.Popen([chrome, "--headless", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--no-first-run",
                                            "--disable-dev-shm-usage", "--disable-background-networking",
                                            f"--user-data-dir={profile}", url], stderr=subprocess.DEVNULL)
                try:
                    for _ in range(180):
                        if browser.poll() is not None:
                            raise RuntimeError(f"Chrome exited with status {browser.returncode}")
                        try:
                            result = server.result.get(timeout=1)
                            break
                        except queue.Empty:
                            continue
                    else:
                        raise RuntimeError("The browser did not complete its recovery checks")
                    if result != "passed":
                        raise RuntimeError(result)
                finally:
                    browser.terminate()
                    browser.wait(timeout=10)
        finally:
            server.shutdown()
            thread.join()
            server.project_jobs.close()
    print("Passed editor recovery, growth, voxel editing, timeline audition, terrain masks and composition review.")


if __name__ == "__main__":
    main()
