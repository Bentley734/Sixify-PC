"""Build a single, offline VODKA phone host for Digamma and Spotiϝy."""
from argparse import ArgumentParser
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
TRIPLE = "x86_64-pc-windows-msvc"


def assets():
    OUT.mkdir(exist_ok=True)
    for name, source, size in (
        ("digamma.rgba", PC / "assets/icon.rgba", 256 * 256 * 4),
        ("plexify.rgba", MUSIC / "icon.rgba", 256 * 256 * 4),
        ("splash.bgra", PC / "phone/src/splash.bgra", 864 * 1536 * 4),
    ):
        if not source.is_file() and name in {"digamma.rgba", "splash.bgra"}:
            source = HERE / "assets" / name
        if not source.is_file() or source.stat().st_size != size:
            raise SystemExit(f"Missing or invalid phone artwork {source}")
        dest = OUT / name
        if not dest.exists() or dest.read_bytes() != source.read_bytes():
            shutil.copyfile(source, dest)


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
    assets()
    env = environment()
    cargo = shutil.which("cargo", path=env["PATH"])
    if not cargo:
        raise SystemExit("Install Rust for x86_64-pc-windows-msvc with the MSVC C++ tools.")
    flags = ["--release", "--locked", "--offline", "--lib", "--target", TRIPLE,
             "--no-default-features", "--features", "phone"]
    if test:
        with TemporaryDirectory(dir=OUT) as scratch:
            # Never run tests in an installed mod folder or import its settings.
            env.pop("DIGAMMA_TEST_IMAGE", None)
            env.pop("DIGAMMA_TEST_GPU", None)
            env["PAIRED_TEST_ROOT"] = scratch
            # Run in separate processes so each test sees a fresh app list.
            for app, folder in [("Plexify", MUSIC / "mods"), ("Digamma", PC)]:
                if app == "Digamma" and not (folder / app / "Player.dll").is_file():
                    print("Digamma player absent. Skipping dual-app integration tests.")
                    break
                dll = Path(scratch) / app / "Player.dll"
                dll.parent.mkdir()
                shutil.copyfile(folder / app / "Player.dll", dll)
                if app == "Plexify":
                    env["PAIRED_TEST_APPS"] = "Spotiϝy"
                    subprocess.run([cargo, "test", *flags, "only_installed_entries"],
                                   cwd=HERE, env=env, check=True)
            else:
                env["PAIRED_TEST_APPS"] = "Digamma,Spotiϝy"
                subprocess.run([cargo, "test", *flags, "--", "--test-threads=1"],
                               cwd=HERE, env=env, check=True)
    subprocess.run([cargo, "build", *flags], cwd=HERE, env=env, check=True)
    shutil.copyfile(OUT / "target" / TRIPLE / "release/digamma.dll", OUT / "Digamma.dll")
    print("Built", OUT / "Digamma.dll")


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--test", action="store_true")
    build(**vars(parser.parse_args()))
