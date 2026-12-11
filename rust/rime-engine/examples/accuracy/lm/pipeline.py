"""Build gram variants in parallel and score each on the dev set as soon as it is built.

usage: pipeline.py <variants.json> [builders] [corpus.tsv] [keys typed after each clause, default "<" for ，]
Results append to results.tsv; a model file is deleted after scoring.
At most one model per workspace waits on disk, so builders never run far ahead.
"""
import json, math, os, pickle, queue, re, subprocess, sys, threading, time
from concurrent.futures import ProcessPoolExecutor
import numpy as np

LAB = os.path.dirname(os.path.abspath(__file__))
CORPUS = sys.argv[3] if len(sys.argv) > 3 else os.path.join(LAB, "..", "dev.tsv")
AFTER = sys.argv[4] if len(sys.argv) > 4 else "<"


def build(spec):
    import fast_build
    t = time.time()
    path = f"{LAB}/m/{spec['name']}.gram"
    fast_build.build(spec, path)
    return spec, path, 0, round(time.time() - t, 1)


def main():
    specs = json.load(open(sys.argv[1]))
    builders = int(sys.argv[2]) if len(sys.argv) > 2 else 2
    slots = queue.Queue()
    for i in range(1, 21):
        slots.put(i)
    lock = threading.Lock()
    threads = []
    on_disk = threading.BoundedSemaphore(slots.qsize() + builders)

    def evaluate(spec, path, nkeys, secs):
        t0 = time.time()
        ws = slots.get()
        log = f"{LAB}/logs/{spec['name']}.log"
        subprocess.run([r"C:/Program Files/Git/usr/bin/bash.exe", f"{LAB}/eval.sh", str(ws), path, CORPUS, log, AFTER], capture_output=True)
        slots.put(ws)
        line = open(log, encoding="utf-8").read()
        m = re.search(r"char accuracy ([\d.]+)% \((\d+)/(\d+)\), exact clauses (\d+)", line)
        with lock:
            with open(f"{LAB}/results.tsv", "a", encoding="utf-8") as f:
                f.write(f"{spec['name']}\t{m.group(1)}\t{m.group(4)}\t{os.path.basename(CORPUS)}\t{json.dumps(spec)}\n")
            print(f"{spec['name']}: {m.group(1)}% exact {m.group(4)} (built {secs}s, scored {round(time.time() - t0, 1)}s after build)", flush=True)
        if not spec.get("keep"):
            os.remove(path)
        on_disk.release()

    os.makedirs(f"{LAB}/logs", exist_ok=True)
    with ProcessPoolExecutor(builders) as pool:
        def start(fut):
            t = threading.Thread(target=evaluate, args=fut.result())
            t.start()
            threads.append(t)

        for s in specs:
            on_disk.acquire()
            pool.submit(build, s).add_done_callback(start)
    for t in threads:
        t.join()


if __name__ == "__main__":
    main()
