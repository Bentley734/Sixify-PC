"""Build one offline VODKA phone host for Digamma, Sixify, Netsix and GameShark."""
from argparse import ArgumentParser
from itertools import combinations
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
OUT = HERE / "build"
MUSIC = HERE.parent / "build"
DIGAMMA = HERE.parent.parent / "Digamma" / "build"
PC = DIGAMMA / "pc"
VIDEO = HERE.parent.parent / "PlexVideo-PC/build/mods/PlexVideo"
GAMESHARK = HERE.parent.parent / "GameShark-PC/build/mods/GameShark"
TRIPLE = "x86_64-pc-windows-msvc"


def environment():
    env = os.environ.copy()
    tools = DIGAMMA / f"rustup/toolchains/stable-{TRIPLE}/bin"
    if not shutil.which("cargo") and (tools / "cargo.exe").exists():
        env["PATH"] = str(tools) + os.pathsep + env["PATH"]
        # Use portable Rust without modifying Digamma's registry or build.
        home = OUT / "cargo"
        env["CARGO_HOME"] = str(home)
        for folder in ("registry/index", "registry/cache"):
            if not (home / folder).exists():
                shutil.copytree(DIGAMMA / "cargo" / folder, home / folder)
    env["CARGO_TARGET_DIR"] = str(OUT / "target")
    flags = (env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
             if "CARGO_ENCODED_RUSTFLAGS" in env else env.get("RUSTFLAGS", "").split())
    home = Path(env.get("CARGO_HOME", Path.home() / ".cargo"))
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([
        *flags, "-Ctarget-feature=+crt-static",
        f"--remap-path-prefix={home}=/cargo", f"--remap-path-prefix={HERE}=/paired"
    ])
    return env


def build(test=False):
    OUT.mkdir(exist_ok=True)
    env = environment()
    cargo = shutil.which("cargo", path=env["PATH"])
    if not cargo:
        raise SystemExit("Install Rust for x86_64-pc-windows-msvc with the MSVC C++ tools.")
    flags = ["--release", "--locked", "--offline", "--lib", "--target", TRIPLE,
             "--no-default-features", "--features", "phone"]
    if test:
        # Never run tests in an installed mod folder or import its settings.
        env.pop("DIGAMMA_TEST_IMAGE", None)
        env.pop("DIGAMMA_TEST_GPU", None)
        available = []
        for label, folder in [("Digamma", PC / "Digamma"), ("Sixify", MUSIC / "mods/Plexify"),
                              ("Netsix", VIDEO), ("GameShark", GAMESHARK)]:
            if (folder / "Player.dll").is_file():
                available.append((label, folder))
            else:
                print(f"{label} player absent. Skipping that integration.")
        if not available:
            raise SystemExit("Build at least one phone player before testing.")
        # Each process snapshots its installed apps once. Exercise placement,
        # activation and actual native frames for every available combination.
        for size in range(1, len(available) + 1):
            for subset in combinations(available, size):
                with TemporaryDirectory(dir=OUT) as scratch:
                    env["PAIRED_TEST_ROOT"] = scratch
                    env["PAIRED_TEST_APPS"] = ",".join(label for label, _ in subset)
                    print(f"Testing {env['PAIRED_TEST_APPS']}", flush=True)
                    # The icon preference test also runs without a Digamma DLL.
                    (Path(scratch) / "Digamma").mkdir()
                    for _, folder in subset:
                        dest = Path(scratch) / folder.name
                        dest.mkdir(exist_ok=True)
                        shutil.copyfile(folder / "Player.dll", dest / "Player.dll")
                    quiet = [] if size == len(available) else ["--quiet"]
                    subprocess.run([cargo, "test", *flags, *quiet, "--", "--test-threads=1"],
                                   cwd=HERE, env=env, check=True)
    subprocess.run([cargo, "build", *flags], cwd=HERE, env=env, check=True)
    shutil.copyfile(OUT / "target" / TRIPLE / "release/digamma.dll", OUT / "Digamma.dll")
    print("Built", OUT / "Digamma.dll")


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--test", action="store_true")
    build(**vars(parser.parse_args()))
