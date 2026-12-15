"""Build Sixify for iFruit as a VODKA mod and standalone Windows player. Python 3.10+ and Pillow."""
from argparse import ArgumentParser
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZIP_DEFLATED
import hashlib
import os
import shutil
import subprocess
import sys

from PIL import Image

ROOT = Path(__file__).resolve().parent
BUILD = ROOT / "build"
DATA = BUILD / "mods/Plexify"
ICON = "assets/icon.png"
HEADER_SIZE = 72
# Persisted enum menu_style order. Vice Pink precedes Golden Hour Dark.
THEMES = ("iphone", "iphone-dark", "liquid-glass", "liquid-glass-dark",
          "golden-hour", "vice-pink", "golden-hour-dark", "vice-pink-dark")


def header_pixels(theme):
    raw = (ROOT / "paired/assets/headers/spotify" / (theme + ".bgra")).read_bytes()
    if len(raw) != HEADER_SIZE * HEADER_SIZE * 4:
        raise ValueError(f"Invalid header icon for {theme}")
    return raw


FLAGS = ["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-fms-extensions", "-I."]
# Netsix also builds Player.dll. Keep its PE timestamp stable across installers.
LINK = ["-s", "-Wl,--no-insert-timestamp"]
UI = ["-lgdi32", "-lxinput1_4"]
ART = ["-lole32", "-lwindowscodecs"]


def run(*parts, cwd=ROOT):
    subprocess.run(parts, check=True, cwd=cwd)


def resources(toolchain):
    with Image.open(ROOT / ICON) as im:
        icon = im.convert("RGBA").resize((256, 256), Image.Resampling.LANCZOS)
        (BUILD / "icon.rgba").write_bytes(icon.tobytes())
        # BGRX with alpha in the high byte, embedded in both player builds.
        with (BUILD / "header_icon.h").open("w", encoding="ascii") as out:
            out.write(f"enum {{ HEADER_SIZE = {HEADER_SIZE} }};\n")
            out.write("static const uint32_t header_icon[][HEADER_SIZE][HEADER_SIZE] = {\n")
            for theme in THEMES:
                raw = header_pixels(theme)
                out.write("  {\n")
                for y in range(HEADER_SIZE):
                    offset = y * HEADER_SIZE * 4
                    row = (int.from_bytes(raw[i:i+4], "little")
                           for i in range(offset, offset + HEADER_SIZE * 4, 4))
                    out.write("    {" + ",".join(f"0x{px:08x}" for px in row) + "},\n")
                out.write("  },\n")
            out.write("};\n")
        (BUILD / "preview").mkdir(exist_ok=True)
        icon.save(BUILD / "preview/icon.png")
        icon.save(BUILD / "icon.ico", sizes=[(16, 16), (32, 32), (48, 48), (256, 256)])
    (BUILD / "icon.rc").write_text('1 ICON "icon.ico"\n')
    run(toolchain / "llvm-windres.exe", "-i", "icon.rc", "-o", "icon.o", "-O", "coff", cwd=BUILD)


def screenshots(folder):
    docs = BUILD / "preview"
    docs.mkdir(exist_ok=True)

    # Check rendered pixels on a solid background, including transparent
    # corners. The phone frame must contain the tile artwork beside the title.
    for index, theme in enumerate(THEMES):
        mark = header_pixels(theme)
        frame = (folder / f"now-{index}.bgra").read_bytes()
        for i in range(HEADER_SIZE**2):
            offset = 4 * ((36 + i // HEADER_SIZE) * 864 + 40 + i % HEADER_SIZE)
            color = frame[offset:offset+3]
            if mark[i*4+3] == 255:
                assert color == mark[i*4:i*4+3], f"Wrong {theme} phone header"
            if index == 0 and mark[i*4+3] == 0:
                assert color == bytes((247,242,242)), "Icon background obscures the theme"

    def read(name):
        raw = (folder / (name + ".bgra")).read_bytes()
        return Image.frombytes("RGB", (864, 1536), raw, "raw", "BGRX").resize(
            (360, 640), Image.Resampling.LANCZOS)

    def sheet(file, rows):
        out = Image.new("RGB", (len(rows[0])*368+8, len(rows)*648+8), "#141722")
        for y, row in enumerate(rows):
            for x, screen in enumerate(row):
                out.paste(read(screen), (8+368*x, 8+648*y))
        out.save(docs / (file + ".png"))

    for page in ("library", "now", "settings", "icon"):
        sheet("icon-picker" if page == "icon" else page, [[f"{page}-{i}" for i in indices] for indices in ((0, 2, 4, 5), (1, 3, 6, 7))])
    sheet("preview", [["now-7", "library-4", "settings-3"]])
    sheet("screens", [["empty-0", "queue-0", "keyboard-0", "search-0"]])
    sheet("sixify", [["now-7", "library-7", "settings-7", "volume-7"]])


def tests(cc):
    with TemporaryDirectory(dir=BUILD) as tmp:
        work = Path(tmp)

        def check(name, *inputs, args=()):
            exe = work / (name + ".exe")
            run(cc, *FLAGS, "tests/" + name + ".c", *inputs, "-o", exe)
            subprocess.run([exe, *args], cwd=work, timeout=60, check=True)

        check("library_test", "library.c", args=["config.txt"])
        check("art_test", "art.c", "library.c", *ART)
        check("resample_test")
        for name in ("audio_buffer_test", "audio_queue_test"):
            check(name, "library.c", "http.c", "-lwinhttp")
        check("windows_audio_test")
        check("app_test", "view.c", *UI)
        screenshots(work)
    run(sys.executable, "tests/audio_test.py", "--cc", cc)
    run(sys.executable, "tests/flow_test.py", "--cc", cc)
    # Windows PowerShell must load its own Utility module even when the
    # build was started by PowerShell 7 with a different PSModulePath.
    env = os.environ.copy()
    env.pop("PSMODULEPATH", None)
    subprocess.run(["powershell.exe", "-NoProfile", "-File", "tests/install_test.ps1"],
                   cwd=ROOT, env=env, check=True)


def package():
    zip_path = BUILD / "Sixify-PC-v0.1.2-win64.zip"
    with ZipFile(zip_path, "w", ZIP_DEFLATED, compresslevel=9) as archive:
        for path in [BUILD / "mods/Digamma.dll", DATA / "Player.dll", DATA / "Sixify.exe",
                     DATA / "plex.txt.example"]:
            archive.write(path, path.relative_to(BUILD))
        for name in ("Install.ps1", "README.md", "NOTICE.txt", "LICENSE"):
            archive.write(ROOT / name, name)
        # Keep the installation guide and the bundled source readable offline.
        for screen in ("icon", "preview", "screens", "library", "icon-picker"):
            name = f"docs/{screen}.png"
            archive.write(BUILD / "preview" / (screen + ".png"), name)
            archive.write(BUILD / "preview" / (screen + ".png"), "source/" + name)
        archive.write(ROOT / "docs/pc-splashes.png", "docs/pc-splashes.png")
        archive.write(ROOT / "docs/pc-digamma-icons.png", "docs/pc-digamma-icons.png")
        for kind in ["icons", "splashes"]:
            name = f"docs/pc-spotify-{kind}.png"
            archive.write(ROOT / name, name)
        # Include the exact matching sources. Never package configs, builds, caches or user files.
        sources = []
        for pattern in ("*.c", "*.h", "build_pc.py", "Install.ps1", "LICENSE", "NOTICE.txt",
                        "README.md", "plex.txt.example", ".gitignore", ".gitattributes", "paired/.gitignore", "tests/*.py", "tests/*.c",
                        "tests/*.ps1", "tests/tone.mp3", ICON, "vendor/dr_mp3.*",
                        "paired/*.py", "paired/Cargo.*", "paired/LICENSE*", "paired/README.md", "paired/src/**/*.rs",
                        "paired/assets/intro/*.png", "paired/assets/icons/*.rgba", "paired/artwork/icons/*.png",
                        "paired/artwork/icons.ps1", "paired/artwork/icons/*/*.png",
                        "paired/assets/intro/*/*.png", "paired/assets/icons/*/*.rgba", "paired/assets/headers/spotify/*.bgra",
                        "paired/artwork/render-media.c", "paired/artwork/render-media.ps1",
                        "docs/pc-spotify-icons.png", "docs/pc-spotify-splashes.png", "docs/pc-plex-icons.png", "docs/pc-plex-splashes.png",
                        "docs/pc-digamma-icons.png", "docs/pc-icon-pickers.png", "paired/assets/plexvideo.rgba", "paired/artwork/*.png", "paired/artwork/render.c",
                        "paired/artwork/render.ps1", "paired/artwork/prompts.md", "docs/pc-splashes.png"):
            sources.extend(ROOT.glob(pattern))
        for path in sorted(set(sources)):
            archive.write(path, Path("source") / path.relative_to(ROOT))
    with ZipFile(zip_path) as archive:
        assert not archive.testzip()
    print(zip_path, hashlib.sha256(zip_path.read_bytes()).hexdigest())


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--toolchain", type=Path, help="LLVM-MinGW bin folder")
    parser.add_argument("--test", action="store_true")
    parser.add_argument("--desktop", action="store_true", help="skip the Rust phone adapter")
    parser.add_argument("--offline", action="store_true", help="paired builds always use cached Rust crates")
    parser.add_argument("--package", action="store_true")
    args = parser.parse_args()
    if args.package and args.desktop:
        parser.error("The full ZIP requires the phone adapter")
    name = "x86_64-w64-mingw32-clang.exe"
    local = ROOT.parent / "Digamma/build/toolchain/bin"
    tools = (args.toolchain or (local if (local / name).exists() else Path(shutil.which(name) or name).parent)).resolve()
    cc = tools / name
    if not cc.is_file():
        parser.error("Point --toolchain to LLVM-MinGW's bin directory")
    DATA.mkdir(parents=True, exist_ok=True)
    resources(tools)
    objects = []
    for item in ("library", "art", "http", "player", "windows_audio", "app", "view"):
        path = BUILD / (item + ".o")
        run(cc, *FLAGS, "-c", item + ".c", "-o", path)
        objects.append(path)
    run(cc, "-shared", *LINK, *objects, "-o", DATA / "Player.dll", "-Wl,--out-implib,build/player.a",
        *UI, *ART, "-lwinhttp", "-lwinmm")
    run(cc, *FLAGS, *LINK, "desktop.c", "build/player.a", "build/icon.o", "-o", DATA / "Sixify.exe",
        "-mwindows", "-lgdi32", "-lwinmm")
    shutil.copyfile(ROOT / "plex.txt.example", DATA / "plex.txt.example")
    if args.test or args.package:
        tests(cc)
    if not args.desktop:
        run(sys.executable, "paired/build.py", *(["--test"] if args.test or args.package else []))
        shutil.copyfile(ROOT / "paired/build/Digamma.dll", BUILD / "mods/Digamma.dll")
        shutil.copyfile(ROOT / "Install.ps1", BUILD / "Install.ps1")
    if args.package:
        package()
    print("Built", DATA)


if __name__ == "__main__":
    main()
