"""Fault injection only against fresh, synthetic files and this benchmark's child."""
from pathlib import Path
from statistics import median
import json, shutil, subprocess, tempfile, time

root = Path(__file__).resolve().parents[2] / "target" / "bench-ratings"
exe = root / "release" / "flutto-rating-bench.exe"
out = root / time.strftime("faults-%Y%m%d-%H%M%S")
out.mkdir()
print(out, flush=True)
files = {"text":"ratings.txt","bin":"ratings.bin","small":"ratings.db"}
with tempfile.TemporaryDirectory(dir=root) as tmp:
    seed = Path(tmp)
    (seed/".synthetic-flutto-bench").touch()
    subprocess.run([exe,"seed3","50000","1000"],cwd=seed,check=True)
    for mode,filename in files.items():
        def invoke(action):
            return [exe,mode,"50000","1000","1",action]
        for stage in ("partial","committed","maintenance","truncate","flip","stress"):
            samples=[]
            for rep in range(3):
                with tempfile.TemporaryDirectory(dir=root) as sub:
                    cwd=Path(sub)
                    (cwd/".synthetic-flutto-bench").touch()
                    shutil.copyfile(seed/filename,cwd/filename)
                    if stage=="stress":
                        r=json.loads(subprocess.check_output(invoke(stage),cwd=cwd))
                        r["p50"]=median(r["times"])
                        r["p95"]=sorted(r.pop("times"))[949]
                        samples.append(r)
                        continue
                    action="committed" if stage in ("truncate","flip") else stage
                    with subprocess.Popen(invoke(action),cwd=cwd,stdout=subprocess.PIPE) as child:
                        try:
                            assert child.stdout.readline().strip()==b"STOP"
                        finally:
                            if child.poll() is None:
                                child.kill()
                            child.wait()
                    target=cwd/("ratings.db-wal" if mode=="small" else filename)
                    if stage in ("truncate","flip"):
                        with target.open("r+b") as fp:
                            fp.seek(-1,2)
                            if stage=="truncate":
                                fp.truncate()
                            else:
                                v=fp.read(1)[0]
                                fp.seek(-1,2)
                                fp.write(bytes([v^1]))
                    state="verify-all" if stage=="committed" else "verify-prev"
                    result=subprocess.run(invoke(state),cwd=cwd,capture_output=True,timeout=30)
                    if stage=="flip" and mode!="small":
                        assert result.returncode and b"bad frame CRC" in result.stderr, result.stderr
                        samples.append("detected-refused")
                    else:
                        assert result.returncode==0 and result.stdout.strip()==b"ok", result.stderr
                        samples.append(state)
            row={"mode":mode,"test":stage,"samples":samples}
            print(mode,stage,samples[0],flush=True)
            with (out/"faults.jsonl").open("a") as f:
                print(json.dumps(row),file=f)
