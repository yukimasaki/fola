"""Build the optional HEVC engine from a VS 2022 x64 developer prompt at the repo root."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request

VERSION = "1.1.3"
SHA256 = "554228bd17788c99a7e63b37ab5634722190e6e2bf60c1dcb01cef328e133905"
NAME = f"libde265-{VERSION}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Labs executable directory")
    args = parser.parse_args()
    dest = args.directory.resolve() / "VideoLabs" / "de265"
    if dest.exists():
        parser.error(f"{dest} already exists")
    dest.parent.mkdir(parents=True, exist_ok=True)
    source = Path(__file__).resolve().with_name("bridge.cpp")
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        d = Path(tmp)
        archive = d / f"{NAME}.tar.gz"
        url = f"https://github.com/strukturag/libde265/releases/download/v{VERSION}/{archive.name}"
        urllib.request.urlretrieve(url, archive)
        if hashlib.sha256(archive.read_bytes()).hexdigest() != SHA256:
            raise ValueError("libde265 archive digest mismatch")
        with tarfile.open(archive) as tar:
            tar.extractall(d, filter="data")
        subprocess.run(["cmake", "-S", NAME, "-B", "native", "-G", "Ninja",
                        "-DCMAKE_BUILD_TYPE=Release", "-DENABLE_DECODER=OFF",
                        "-DENABLE_SDL=OFF", "-DBUILD_SHARED_LIBS=ON"], cwd=d, check=True)
        subprocess.run(["cmake", "--build", "native", "--parallel", "8"], cwd=d, check=True)
        subprocess.run(["cl", "/nologo", "/std:c++17", "/EHsc", "/O2", "/MD", "/LD",
                        "/W4", "/I", "native", "/I", NAME, str(source), "/Fe:isark-de265.dll",
                        "/link", r"native\libde265\de265.lib", "mfplat.lib", "mfreadwrite.lib",
                        "mfuuid.lib", "xaudio2.lib", "ole32.lib"], cwd=d, check=True)
        stage = d / "de265"
        stage.mkdir()
        shutil.copy2(d / "native/libde265/libde265.dll", stage)
        shutil.copy2(d / "isark-de265.dll", stage)
        shutil.copy2(d / NAME / "COPYING", stage)
        stage.rename(dest)


if __name__ == "__main__":
    main()
