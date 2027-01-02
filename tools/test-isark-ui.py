# SPDX-License-Identifier: AGPL-3.0-only
"""Run the Labs UI tests with isolated settings. Pass a test name regex to narrow the run."""
import argparse
import concurrent.futures
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

def main():
    # Accessibility labels may contain characters outside the Windows code page.
    sys.stdout.reconfigure(errors="backslashreplace")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pattern", nargs="?", default=".")
    parser.add_argument("--exe", type=Path, help="Explicit cargo test --no-run executable")
    parser.add_argument("--workers", default=4, type=int)
    parser.add_argument("--repeat", type=int, default=1, help="Run every case N times, alternating order. Any failure fails the run.")
    parser.add_argument("--package", choices=["arke-app", "arke-core", "arke-platform"], default="arke-app")
    args = parser.parse_args()
    if args.repeat < 1 or args.workers < 1:
        parser.error("--repeat and --workers must be positive")
    os.chdir(Path(__file__).resolve().parents[1])
    exe = args.exe
    if not exe:
        features = ["--features", "labs"] if args.package == "arke-app" else []
        result = subprocess.run(["cargo", "test", "--locked", "-p", args.package, *features,
                                 "--lib", "--no-run"], stderr=subprocess.PIPE,
                                encoding="utf-8", errors="replace")
        print(result.stderr, flush=True)
        result.check_returncode()
        exe = Path(re.findall(r"Executable .* \((.+)\)", result.stderr)[-1])
    exe = exe.resolve(strict=True)

    def listing(*flags):
        data = subprocess.check_output([exe, "--list", *flags]).decode("utf-8")
        return re.findall(r"^(\S+): test$", data.replace("\r", ""), re.M)

    ignored = set(listing("--ignored"))
    tests = [s for s in listing() if s not in ignored and re.search(args.pattern, s)]
    if not tests:
        raise SystemExit("No tests matched")
    tests.sort(key=lambda n: not re.search("pane_operations|preview_pane|menu_drag|file_ops|delete|conflict", n))
    print(exe, len(tests), "selected,", len(ignored), "ignored in binary", flush=True)

    def run(name):
        with tempfile.TemporaryDirectory(prefix="flutto-test-", ignore_cleanup_errors=True) as tmp:
            env = os.environ.copy()
            env["ARKE_LANG"] = "en"
            for key in ["APPDATA", "LOCALAPPDATA", "TEMP", "TMP"]:
                folder = Path(tmp) / key
                folder.mkdir()
                env[key] = str(folder)
            try:
                res = subprocess.run([exe, "--exact", name, "--test-threads=1"], env=env,
                                     capture_output=True, timeout=150)
            except subprocess.TimeoutExpired:
                print("TIMEOUT", name, flush=True)
                return name
            if res.returncode or not re.search(rb"test result: ok\. 1 passed; 0 failed;", res.stdout):
                print("FAIL", name, res.returncode,
                      (res.stdout + res.stderr).decode("utf-8", "replace")[-2400:], flush=True)
                return name
            print("PASS", name, flush=True)

    failures = set()
    for attempt in range(1, args.repeat + 1):
        # Vary scheduling while keeping a reproducible order. Each case gets its own
        # process (locale, focus and window layout globals) and profile directory.
        order = tests if attempt % 2 else list(reversed(tests))
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
            failed = list(filter(None, pool.map(run, order)))
        failures.update(failed)
        print("Pass", attempt, len(tests)-len(failed), "passed,", len(failed), "failed", flush=True)
    if failures:
        print("Failed in at least one pass:", sorted(failures), flush=True)
    return int(bool(failures))

if __name__ == "__main__":
    raise SystemExit(main())
