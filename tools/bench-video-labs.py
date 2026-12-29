"""Compare Windows Labs hosts in a disposable portable directory (Python 3.11+)."""
import argparse
import ctypes as ct
import json
import os
from pathlib import Path
import subprocess
import threading
from time import perf_counter as now

engines = ["Media Foundation", "GStreamer", "libmpv"]


def sample(proc):
    handle = ct.c_void_p(int(proc._handle))
    # PROCESS_MEMORY_COUNTERS_EX (two DWORDs followed by nine SIZE_T fields).
    counts = (ct.c_size_t * 10)()
    counts[0] = ct.sizeof(counts)
    times = (ct.c_ulonglong * 4)()
    if not ct.windll.psapi.GetProcessMemoryInfo(handle, counts, ct.sizeof(counts)):
        raise ct.WinError()
    if not ct.windll.kernel32.GetProcessTimes(handle, *(ct.byref(times, i*8) for i in range(4))):
        raise ct.WinError()
    return counts[2]/2**20, counts[9]/2**20, (times[2]+times[3])/1e7


def run(d, engine, codec, adapter, switches, repeat, scaling=None):
    gst = d / "VideoLabs/gst"
    labs = d / "data/Labs"
    labs.mkdir(exist_ok=True, parents=True)
    (labs / "video-engine.txt").write_text(engine)
    if scaling is not None:
        (labs / "de265-scale.txt").write_text("1" if scaling else "0")
    width, height = (640, 360) if scaling is not None else (2000, 2000)
    expected = 640 if scaling else (3840 if codec == "uhd" else 1920)
    target = 1.9 if codec == "uhd" else 3.
    env = dict(os.environ, PATH=str(gst/"bin")+";"+os.environ["SystemRoot"]+"\\System32",
               GST_PLUGIN_SYSTEM_PATH_1_0=str(gst/"lib/gstreamer-1.0"),
               GST_PLUGIN_SCANNER_1_0=str(gst/"libexec/gstreamer-1.0/gst-plugin-scanner.exe"),
               GST_REGISTRY_1_0=str(labs/"gst-registry.bin"), GST_PLUGIN_PATH_1_0="")
    files = [str(d/f"{letter}-{codec}.mp4") for letter in "ab"]
    handles = []
    start = now()
    p = subprocess.Popen([d/"flutto.exe", "--video-host"], env=env, stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, creationflags=subprocess.CREATE_NO_WINDOW)
    timer = threading.Timer(20+switches*12, p.kill)
    timer.start()

    def send(cmd, **args):
        p.stdin.write((json.dumps(dict(cmd=cmd, **args))+"\n").encode())
        p.stdin.flush()

    def read(kind):
        while True:
            line = p.stdout.readline()
            if not line:
                raise RuntimeError(f"host exit {p.poll()}")
            msg = json.loads(line)
            if msg["report"] in ("error", "unavailable"):
                raise RuntimeError(msg["text"])
            if msg["report"] == kind:
                return msg

    def release():
        while handles:
            if not ct.windll.kernel32.CloseHandle(ct.c_void_p(handles.pop())):
                raise ct.WinError()

    try:
        for i in range(switches+1):
            row = dict(engine=engine, codec=codec, repeat=repeat, switch=i)
            if i:
                start = now()
                send("close")
                read("closed")
                release()
            send("open", session=i+1, path=files[i%2], adapter=adapter,
                 pid=os.getpid(), max_width=width, max_height=height)
            opened = read("opened")
            handles.extend(opened["handles"])
            if scaling is not None:
                row.update(scaling=scaling, width=opened["width"], height=opened["height"])
            if (not handles or (codec != "uhd" and not opened["has_audio"])
                    or (opened["width"], opened["height"]) != (expected, expected*9//16)):
                raise RuntimeError(str(opened))
            send("mute", muted=True)
            send("play")
            read("frame")
            row["ms"] = (now()-start)*1000
            if i in (0, switches):
                while read("frame")["position"] < .3:
                    pass
                cpu = sample(p)[2]
                t = now()
                frames = 0
                while now()-t < 1:
                    read("frame")
                    frames += 1
                elapsed = now()-t
                rss, private, cpu_end = sample(p)
                row.update(rss=rss, private=private, cpu=(cpu_end-cpu)*100/elapsed,
                           fps=frames/elapsed)
                t = now()
                send("seek", seconds=target)
                while read("frame")["position"] < target-.05:
                    pass
                row["seek"] = (now()-t)*1000
            yield row
        send("close")
        read("closed")
    except RuntimeError as e:
        yield dict(row, error=str(e))
    finally:
        p.stdin.close()
        try:
            p.wait(timeout=4)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
        timer.cancel()
        release()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--adapter", type=lambda x: int(x, 0), required=True)
    parser.add_argument("--repeat", type=int, default=5)
    parser.add_argument("--switches", type=int, default=4)
    parser.add_argument("--engine", action="append", choices=engines+["libde265"],
                        help="Limit the comparison to these engines (repeatable)")
    parser.add_argument("--compare-scaling", action="store_true",
                        help="Alternate source size and 640x360 for both HEVC fixtures")
    args = parser.parse_args()
    selected = args.engine or engines
    d = args.directory.resolve()
    if not (d/"data").is_dir() or ct.sizeof(ct.c_size_t) != 8:
        parser.error("Requires portable test directory and 64-bit Python")
    choice = d/"data/Labs/video-engine.txt"
    scale = d/"data/Labs/de265-scale.txt"
    old_scale = scale.read_bytes() if scale.exists() else None
    previous = choice.read_bytes() if choice.exists() else None
    try:
        with (d/"timings.jsonl").open("w", encoding="utf8") as out:
            if args.compare_scaling:
                for n in range(args.repeat):
                    for codec in ("hevc", "uhd"):
                        for enabled in ((False, True) if n % 2 == 0 else (True, False)):
                            for row in run(d, "libde265", codec, args.adapter, args.switches,
                                           n, enabled):
                                print(json.dumps(row), file=out, flush=True)
                                if "error" in row:
                                    raise RuntimeError(row["error"])
                            print(n, codec, enabled, flush=True)
                return
            for n in range(args.repeat):
                for codec in ("avc", "hevc"):
                    for i in range(len(selected)):
                        name = selected[(i+n)%len(selected)]
                        rows = []
                        for row in run(d, name, codec, args.adapter, args.switches, n):
                            print(json.dumps(row), file=out, flush=True)
                            rows.append(row)
                        print(n, codec, name, [round(r.get("ms",0)) for r in rows],
                              rows[-1].get("error",""), flush=True)
    finally:
        if args.compare_scaling:
            if old_scale is None:
                scale.unlink(missing_ok=True)
            else:
                scale.write_bytes(old_scale)
        if previous is None:
            choice.unlink(missing_ok=True)
        else:
            choice.write_bytes(previous)


if __name__ == "__main__":
    main()
