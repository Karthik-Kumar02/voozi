#!/usr/bin/env python3
"""sampler.py PID OUT.tsv : every 250 ms record physical footprint and RSS (MB) of PID.
On SIGTERM or when PID exits, append a line 'PEAK footprint_mb rss_mb samples'."""
import re, subprocess, sys, time, signal
pid, out = sys.argv[1], sys.argv[2]
U = {"B": 1/1048576, "KB": 1/1024, "MB": 1, "GB": 1024}
stop = False
def h(*a):
    global stop; stop = True
signal.signal(signal.SIGTERM, h); signal.signal(signal.SIGINT, h)
def fp():
    r = subprocess.run(["footprint", "-p", pid], capture_output=True, text=True).stdout
    m = re.search(r"Footprint:\s*([\d.]+)\s*(B|KB|MB|GB)", r)
    return float(m.group(1)) * U[m.group(2)] if m else None
def rss():
    r = subprocess.run(["ps", "-o", "rss=", "-p", pid], capture_output=True, text=True).stdout.strip()
    return int(r) / 1024 if r else None
t0 = time.time(); pf = pr = 0.0; n = 0
with open(out, "w") as f:
    while not stop:
        a, b = fp(), rss()
        if a is None and b is None: break
        if a is not None: pf = max(pf, a)
        if b is not None: pr = max(pr, b)
        n += 1
        f.write(f"{time.time()-t0:.2f}\t{a or 0:.1f}\t{b or 0:.1f}\n"); f.flush()
        time.sleep(0.25)
    f.write(f"PEAK\t{pf:.1f}\t{pr:.1f}\t{n}\n")
