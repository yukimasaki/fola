"""Summarize measurements in ms and MiB; one CSV row per configuration."""
from statistics import median
from itertools import groupby
from pathlib import Path
import json
import sys
import csv
import math

root = Path(sys.argv[1])
data = [json.loads(x) for x in (root / 'results.jsonl').read_text().splitlines()]
def key(r):
    return (r['n'], r['mode'], r['step'])
with (root / 'summary.csv').open('w', newline='', encoding='utf-8-sig') as fp:
    writer = csv.writer(fp)
    writer.writerow("rows mode batch open folder lookup sort first256 search save_p50 save_p95 save60 write_MiB file_MiB wal_MiB private_loaded private_viewed private_paged private_idle private_peak ws_idle ws_peak close".split())
    for (n, m, s), g in groupby(sorted(data, key=key), key):
        runs = list(g)
        assert len(runs) == 3
        def md(f):
            return round(median(f(r) for r in runs), 4)
        def delta(k, v='private'):
            base = 'ws' if 'ws' in v else 'private'
            return md(lambda r: (r[k][v] - r['before'][base]) / 1048576)
        t = sorted(x for r in runs for x in r['times'])
        writer.writerow([n, m, s, md(lambda r: r['open']),
            *(md(lambda r: median(r[k])) for k in ['folder','lookup','sort','page','search']),
            round(median(t),4), round(t[math.ceil(len(t)*.95)-1],4),
            md(lambda r: sum(r['times'])),
            *(md(lambda r: r[k]/1048576) for k in ['write_bytes','final_bytes','wal']),
            *(delta(k) for k in ['loaded','viewed','paged','idle']),
            delta('idle','peak_commit'),delta('idle','ws'),delta('idle','peak_ws'),
            md(lambda r:r['close'])])
