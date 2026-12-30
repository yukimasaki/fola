"""Offline release gate. Package only committed sources, never the working directory."""
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile
import zlib

from portable_zip import verify_portable

ROOT = Path(__file__).resolve().parents[1]
DOCS = ("LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_LICENSES.md")


def require(ok, message):
    if not ok:
        raise SystemExit(f"Flutto audit: {message}")


def run(*args):
    return subprocess.check_output(args, cwd=ROOT).decode("utf-8").strip()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def normalized(data):
    return data.replace(b"\r\n", b"\n")


def inspect_binary(data, name):
    lower = data.lower()
    for term in ("--labs-import-host", "main.rhai", "libde265", "-----begin private key",
                 str(Path.home()).lower() + "\\", str(ROOT).lower() + "\\"):
        for encoding in ("utf8", "utf-16le"):
            require(term.encode(encoding) not in lower, f"private or development data in {name}")
    for raw in [lower, lower.replace(b"\0", b"")]:
        require(not re.search(rb"[a-z]:[\\/]users[\\/][^\\/\x00]{1,80}[\\/](?:\.cargo|\.rustup|documents|appdata)[\\/]", raw),
                f"unmapped build path in {name}")


def embedded_document(data, inventory):
    for stream in re.finditer(b"x\xda", data):
        try:
            decoder = zlib.decompressobj()
            text = decoder.decompress(data[stream.start():stream.start()+len(inventory)+1024],
                                      len(inventory)*2+1)
            if decoder.eof and normalized(text) == normalized(inventory):
                return True
        except zlib.error:
            pass
    return False


def audit_deps(arch, inventory):
    tree = run("cargo", "tree", "-p", "arke-app", "--locked", "--offline",
               "--target", arch + "-pc-windows-msvc", "-e", "normal", "--prefix", "none",
               "--format", "{p}")
    entries = set(re.findall(r"^([\w-]+) v(\S+)", tree, re.M))
    internal = {p.parent.name for p in (ROOT / "crates").glob("*/Cargo.toml")}
    deps = {(n, v) for n, v in entries if not (n.startswith("arke-") and n[5:] in internal)}
    require(deps, "missing dependency graph")
    for name, version in sorted(deps):
        require(re.search(rf"^- {re.escape(name)} {re.escape(version)}(?: |$)", inventory, re.M),
                f"unlisted dependency {name} {version}")
    print(f"{arch}: {len(deps)} external packages listed")


def source_archive(dist, stem, commit, prepare):
    archive = dist / (stem + "-source.zip")
    checksum = dist / (archive.name + ".sha256")
    prefix = stem + "/"
    with tempfile.TemporaryDirectory() as tmp:
        clean = Path(tmp) / "source.zip"
        run("git", "archive", "--format=zip", "--prefix=" + prefix, "-o", str(clean), commit)
        if prepare:
            shutil.copyfile(clean, archive)
            checksum.write_bytes(f"{digest(archive)}  {archive.name}\n".encode())
        require(checksum.read_text().strip() == f"{digest(archive)}  {archive.name}", "ZIP checksum")
        with zipfile.ZipFile(clean) as expected, zipfile.ZipFile(archive) as actual:
            require(actual.comment == commit.encode(), "wrong source commit")
            require(actual.namelist() == expected.namelist(), "source file list changed")
            for entry in actual.namelist():
                content = actual.read(entry)
                require(content == expected.read(entry), f"source mismatch: {entry}")
                require(not re.search(r"(?i)(?:\.(?:pdb|pfx|p12|seckey|exe|dll)|/\.env)$", entry),
                        f"private file in sources: {entry}")
                require(not re.search(rb"-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----|ghp_[a-zA-Z0-9]{36}", content),
                        f"possible secret in {entry}")
            for path in (*DOCS, "Cargo.lock", "BUILD-FLUTTO.md", "third_party/nucleo-matcher/LICENSE",
                         "third_party/nucleo-matcher/src/exact.rs", "installer/arke.iss"):
                require(prefix + path in actual.namelist(), f"missing source: {path}")
            require(any(x.endswith(".cs") and "/plugins/profiles/" in x for x in actual.namelist()),
                    "profile helper sources missing")
    return {archive.name, checksum.name}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("version")
    parser.add_argument("--commit", default="HEAD")
    parser.add_argument("--prepare", action="store_true")
    parser.add_argument("--directory", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    require(re.fullmatch(r"\d+\.\d+\.\d+(?:-(?:rc|nightly)\.\d+)?", args.version), "invalid version")
    commit = run("git", "rev-parse", "HEAD")
    require(run("git", "rev-parse", args.commit) == commit and not run("git", "status", "--porcelain"),
            "source changed during packaging")
    dist = args.directory
    stem = "flutto-" + args.version
    allowed = set(DOCS) | {stem + ".md"}
    for name in DOCS:
        if args.prepare and name != "THIRD_PARTY_LICENSES.md":
            shutil.copyfile(ROOT / name, dist / name)
        require(normalized((dist / name).read_bytes()) == normalized((ROOT / name).read_bytes()),
                f"incorrect {name}")
    for page in [*ROOT.glob("README*.md"), dist / (stem + ".md")]:
        text = page.read_text(encoding="utf8")
        require("Flutto" in text and "source.zip" in text and
                "koimsurai/arke/releases/download/" not in text.lower() and
                "koimsurai/arke/releases/latest/download" not in text.lower(), f"wrong links in {page.name}")
    inventory = (dist / DOCS[-1]).read_bytes()
    found = False
    for suffix, arch in [("", "x86_64"), ("-arm64", "aarch64")]:
        base = stem + suffix
        if not (dist / (base + ".exe")).exists():
            continue
        found = True
        audit_deps(arch, inventory.decode("utf8"))
        portable = dist / (base + "-portable.zip")
        verify_portable(dist / (base + ".exe"), portable)
        checksum = portable.name + ".sha256"
        require((dist / checksum).read_text().strip() == f"{digest(portable)}  {portable.name}",
                f"bad checksum for {portable.name}")
        allowed.update([portable.name, checksum])
        for kind in ["", "-setup"]:
            name = base + kind + ".exe"
            file = dist / name
            require((dist / (name + ".sha256")).read_text().strip() == f"{digest(file)}  {name}",
                    f"bad checksum for {name}")
            allowed.update([name, name + ".sha256"])
            data = file.read_bytes()
            inspect_binary(data, name)
            if not kind:
                require(commit[:8].encode() in data, f"wrong build revision in {name}")
                # build.rs packs LICENSE and the crate inventory as separate zlib streams.
                require(embedded_document(data, (ROOT / "LICENSE").read_bytes()), "wrong embedded LICENSE")
                for doc in DOCS[1:-1]:
                    require((ROOT / doc).read_bytes() in data, f"missing embedded {doc}")
                require(embedded_document(data, inventory), "wrong embedded dependency licenses")
    require(found, "no Windows executable")
    allowed.update(source_archive(dist, stem, commit, args.prepare))
    extra = {p.name for p in dist.iterdir()} - allowed
    require(not extra, f"unexpected distribution files: {sorted(extra)}")
    print(f"Flutto audit passed: {stem}, {commit[:8]}, {len(allowed)} files")


if __name__ == "__main__":
    main()
