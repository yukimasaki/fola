"""From the repository root: python tools/bench-ratings/run.py"""
import sys, json, random, shutil, subprocess, tempfile, time
from pathlib import Path
root = Path(__file__).resolve().parents[2] / "target" / "bench-ratings"
exe = root / "release" / "flutto-rating-bench.exe"
out = root / time.strftime("rating-%Y%m%d-%H%M%S")
out.mkdir()
rng = random.Random(73)
print(out,flush=True)

def invoke(folder,*args):
    (folder/".synthetic-flutto-bench").touch()
    return subprocess.check_output([str(exe),*map(str,args)], cwd=folder, text=True)

three = "--logs" in sys.argv
density = int(sys.argv[1]) if len(sys.argv)>1 else 1000
for n in ([1000,10000,50000,100000] if density == 1000 else [50000]):
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        seed = Path(tmp)
        invoke(seed,"seed3" if three else "seed",n,density)
        sizes={f.name:f.stat().st_size for f in seed.glob("*") if not f.name.startswith(".")}
        print(n,sizes,flush=True)
        with (out/"sizes.jsonl").open("a") as fp:
            print(json.dumps(dict(n=n,density=density,**sizes)),file=fp)
        jobs=[(mode,step) for mode in (["text","bin","small"] if three else ["json","small","normal","compact"]) for step in ([1,10] if density==1000 else [1])
              if mode!="json" or sizes["data.json"]<=8388608]
        for rep in range(3):
            rng.shuffle(jobs)
            for mode,step in jobs:
                with tempfile.TemporaryDirectory(dir=root) as target:
                    work=Path(target)
                    fname="data.json" if mode=="json" else "compact.db" if mode=="compact" else "ratings.db"
                    if three:
                        fname = {"text":"ratings.txt","bin":"ratings.bin","small":"ratings.db"}[mode]
                    shutil.copyfile(seed/fname,work/fname)
                    record=json.loads(invoke(work,mode,n,density,step))
                    record["rep"]=rep
                    record["final_bytes"]=(work/fname).stat().st_size
                    with (out/"results.jsonl").open("a") as fp:
                        print(json.dumps(record),file=fp)
            print(n,rep+1,flush=True)
