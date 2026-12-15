"""Loopback integration test. The EXE and config live in a disposable folder."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import threading
from urllib.parse import parse_qs, urlsplit

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]


def fixtures():
    tracks = []
    routes = {}
    for key, title, color in ((12, "B song", "#802040"), (11, "A song", "#204080")):
        thumb = f"/library/metadata/{key}/thumb"
        part = f"/library/parts/{key}/file.mp3"
        tracks.append(dict(ratingKey=str(key), type="track", title=title, grandparentTitle="Test artist",
                           parentTitle="Test album", thumb=thumb, duration=780, Media=[{"Part": [{"key": part}]}]))
        png = io.BytesIO()
        Image.new("RGB", (80, 64), color).save(png, "PNG")
        routes[thumb] = "image/png", png.getvalue()
        routes[part] = "audio/mpeg", (ROOT / "tests/tone.mp3").read_bytes()
    for path, data in (
        ("/library/sections", dict(Directory=[dict(key="1", type="artist", title="Music")])),
        ("/library/sections/1/all", dict(offset=0, totalSize=2, size=2, Metadata=tracks)),
    ):
        routes[path] = "application/json", json.dumps(dict(MediaContainer=data)).encode()
    return routes


class Plex(BaseHTTPRequestHandler):
    routes = fixtures()
    seen = set()

    def do_GET(self):
        url = urlsplit(self.path)
        if (self.headers.get("X-Plex-Token") != "local-test" or "local-test" in self.path
                or self.headers.get("X-Plex-Product") != "Sixify"
                or self.headers.get("X-Plex-Client-Identifier") != "plexify-pc"
                or url.path not in self.routes
                or (url.path.endswith("/all") and parse_qs(url.query).get("type") != ["10"])):
            self.send_error(400)
            return
        self.seen.add(url.path)
        mime, body = self.routes[url.path]
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cc", default="clang")
    args = parser.parse_args()
    (ROOT / "build").mkdir(exist_ok=True)
    with TemporaryDirectory(dir=ROOT / "build") as folder, ThreadingHTTPServer(("127.0.0.1", 0), Plex) as server:
        app = Path(folder) / "mods" / "Plexify"
        legacy = app.parent / "Spotify"
        app.mkdir(parents=True)
        legacy.mkdir()
        exe = app / "flow_test.exe"
        sources = ("tests/flow_test.c", "view.c", "art.c", "library.c", "http.c", "player.c")
        subprocess.run([args.cc, "-std=c11", "-Wall", "-Wextra", "-Werror", "-O2",
                        *(str(ROOT / name) for name in sources),
                        "-lgdi32", "-lwindowscodecs", "-lole32", "-lwinhttp", "-o", str(exe)], check=True)
        (legacy / "plex.txt").write_text(
            f"url=http://127.0.0.1:{server.server_port}\ntoken=local-test\nlibrary=Music\n", encoding="utf-8")
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            # A legacy output choice must never prevent Windows playback.
            (app / "settings.txt").write_text("Plexify-PC 1\n7 0 100 0 0\n", encoding="ascii")
            subprocess.run([str(exe)], cwd=folder, timeout=30, check=True)
            assert Plex.seen == set(Plex.routes)
            # A local configuration takes precedence over a stale sibling.
            (app / "plex.txt").write_bytes((legacy / "plex.txt").read_bytes())
            (legacy / "plex.txt").write_text("invalid", encoding="utf-8")
            (app / "settings.txt").write_text("Plexify-PC 1\n7 2 100 0 0\n", encoding="ascii")
            Plex.seen.clear()
            subprocess.run([str(exe)], cwd=folder, timeout=30, check=True)
            assert Plex.seen == set(Plex.routes)
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
