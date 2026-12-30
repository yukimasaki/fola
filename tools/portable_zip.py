"""Build and audit a portable ZIP from the very same EXE used for self-updates."""
import argparse
import hashlib
from pathlib import Path
import tempfile
import zipfile

APP = "Flutto-Portable/flutto.exe"
MARKER = "Flutto-Portable/portable.txt"


def sha256(stream):
    digest = hashlib.sha256()
    for block in iter(lambda: stream.read(1024 * 1024), b""):
        digest.update(block)
    return digest.digest()


def verify_portable(exe, archive):
    with zipfile.ZipFile(archive) as package:
        if sorted(package.namelist()) != [APP, MARKER]:
            raise ValueError("unexpected portable ZIP contents")
        if package.getinfo(MARKER).file_size or package.read(MARKER):
            raise ValueError("portable.txt must be empty")
        if package.getinfo(APP).file_size != exe.stat().st_size or not exe.stat().st_size:
            raise ValueError("portable EXE size mismatch")
        with package.open(APP) as zipped, exe.open("rb") as original:
            if sha256(zipped) != sha256(original):
                raise ValueError("portable EXE hash mismatch")


def build_portable(exe, archive):
    if exe.suffix.lower() != ".exe" or archive.suffix.lower() != ".zip":
        raise ValueError("expected EXE and ZIP paths")
    # Do not recursively archive a directory. It could contain settings or keys.
    with tempfile.TemporaryDirectory(dir=archive.parent) as scratch:
        tmp = Path(scratch) / archive.name
        with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as package:
            package.write(exe, APP)
            package.writestr(zipfile.ZipInfo(MARKER), b"")
        verify_portable(exe, tmp)
        tmp.replace(archive)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--verify", action="store_true")
    args = parser.parse_args()
    (verify_portable if args.verify else build_portable)(args.exe, args.archive)
    print("Verified portable ZIP and EXE SHA-256:", args.archive.name)
