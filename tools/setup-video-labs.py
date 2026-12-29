"""Prepare private Windows x64 Labs video dependencies in a new directory. Python 3.11+."""
import argparse
import hashlib
from pathlib import Path
import json
import shutil
import subprocess
import tempfile
import urllib.request
import zipfile

WHEELS = {
    "gstreamer_cli": "fa58505013117aafbe4eb440bf7892cefaf726346e162bce33536fda4a2d78f3",
    "gstreamer_libs": "b2de088f190f7515e5eb5e28a2575b506584dd6847b5f682673de9d1f8d318b1",
    "gstreamer_plugins": "d34bd48bbe5f944ce91cb7b228bfa500a1bb758240c45ff674a9fe0af2a4a537",
    "gstreamer_plugins_restricted": "8f8d68eb2f326a8a9bef429f38055750b0be4353032d3a35fda2bb37ae94c967",
}
MPV = "mpv-dev-x86_64-20261210-git-afd386480c.7z"
MPV_SHA = "9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5"


def fetch(path, url, sha):
    urllib.request.urlretrieve(url, path)
    with path.open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != sha:
            raise ValueError(f"Unexpected SHA-256: {path.name}")
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="directory containing the Labs executable")
    args = parser.parse_args()
    seven = shutil.which("7z") or r"C:\Program Files\7-Zip\7z.exe"
    out = args.directory.resolve()/"VideoLabs"
    if out.exists() or not Path(seven).is_file():
        parser.error("Requires 7-Zip and a destination without VideoLabs")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as temp:
        d = Path(temp)
        staged = d/"VideoLabs"
        for pkg, sha in WHEELS.items():
            with urllib.request.urlopen(f"https://pypi.org/pypi/{pkg}/1.28.10/json") as r:
                url = next(x["url"] for x in json.load(r)["urls"] if x["digests"]["sha256"] == sha)
            with zipfile.ZipFile(fetch(d/f"{pkg}.whl", url, sha)) as z:
                z.extractall(d/"gst")
        for src in (d/"gst").glob("*/purelib/gstreamer_*"):
            for part in ("bin", "lib", "libexec", "share"):
                if (src/part).is_dir():
                    shutil.copytree(src/part, staged/"gst"/part, dirs_exist_ok=True)
        url = f"https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/{MPV}"
        archive = fetch(d/MPV, url, MPV_SHA)
        subprocess.run([seven, "x", str(archive), "-o"+str(d/"mpv")], check=True)
        shutil.copy2(d/"mpv/libmpv-2.dll", staged/"libmpv-2.dll")
        if not (staged/"gst/bin/gstreamer-1.0-0.dll").is_file():
            raise FileNotFoundError("GStreamer runtime")
        staged.rename(out)


if __name__ == "__main__":
    main()
