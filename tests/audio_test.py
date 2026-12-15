"""Test the Windows player using a loopback server and a synthetic tone.

Regenerate tests/tone.mp3 with
ffmpeg -f lavfi -i sine=frequency=997:sample_rate=44100:duration=0.75 -ac 2 \
  -c:a libmp3lame -b:a 96k -write_xing 0 -map_metadata -1 tests/tone.mp3
"""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import subprocess
import threading
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parents[1]
TONE = (ROOT / "tests/tone.mp3").read_bytes()
# Keep ID3 metadata at the start only. Inserting a tag between repetitions
# makes an MP3 decoder lose synchronization at each join.
FRAMES = TONE[TONE.index(b"\xff\xfb"):]
release = threading.Event()
resume = threading.Event()
transcoded = threading.Event()
unexpected = threading.Event()


class Plex(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_GET(self):
        url = urlsplit(self.path)
        query = parse_qs(url.query)
        status, data = 200, b"hello"
        if self.headers.get("X-Plex-Token") != "test-only" or "test-only" in self.path:
            unexpected.set()
            status = 401
        elif url.path == "/library/parts/42/tone.mp3":
            data = TONE
        elif url.path == "/library/parts/42/delayed.mp3":
            data = TONE + FRAMES * 11
        elif url.path == "/resume":
            resume.set()
        elif url.path == "/music/:/transcode/universal/start.mp3":
            if (query.get("path") != ["/library/metadata/42"] or query.get("musicBitrate") != ["320"]
                    or "audioCodec=mp3" not in self.headers.get("X-Plex-Client-Profile-Extra", "")):
                unexpected.set()
                status = 400
            else:
                transcoded.set()
                data = TONE + FRAMES * 4
        elif url.path == "/release":
            release.set()
        elif url.path == "/redirect":
            status = 302
        elif url.path == "/rejected":
            status = 401
        elif url.path not in {"/hello", "/chunks", "/cut", "/library/parts/42/bad.mp3"}:
            unexpected.set()
            status = 404
        self.send_response(status)
        if status == 302:
            self.send_header("Location", "/must-not-visit")
        self.send_header("Connection", "close")
        if url.path == "/chunks":
            self.send_header("Transfer-Encoding", "chunked")
            data = b"2\r\nhe\r\n3\r\nllo\r\n0\r\n\r\n"
        else:
            self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        if url.path == "/cut":
            data = data[:-1]
        try:
            if url.path == "/library/parts/42/delayed.mp3":
                split = len(TONE) + 5 * len(FRAMES)
                self.wfile.write(data[:split])
                if not resume.wait(8):
                    unexpected.set()
                data = data[split:]
            elif len(data) > len(TONE):
                self.wfile.write(data[:-1])
                if not release.wait(8):
                    unexpected.set()
                data = data[-1:]
            self.wfile.write(data)
        except ConnectionError:
            pass  # Cancellation is part of the test.


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cc", default="clang")
    args = parser.parse_args()
    exe = ROOT / "build/audio_test.exe"
    exe.parent.mkdir(exist_ok=True)
    subprocess.run([args.cc, "-std=c11", "-Wall", "-Wextra", "-Werror", "-O2",
                    *(str(ROOT / s) for s in ("tests/audio_test.c", "library.c", "http.c", "player.c")),
                    "-lwinhttp", "-o", str(exe)], check=True)
    with ThreadingHTTPServer(("127.0.0.1", 0), Plex) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            subprocess.run([str(exe), f"http://127.0.0.1:{server.server_port}"], timeout=25, check=True)
            assert resume.is_set() and transcoded.is_set() and not unexpected.is_set()
        finally:
            resume.set()
            release.set()
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
