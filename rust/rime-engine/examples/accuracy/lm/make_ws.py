"""Clone ws1 into ws<first>..ws<last>: files over 2 MB are hardlinked, smaller
files copied, userdb folders skipped. usage: make_ws.py <first> <last>"""
import os, shutil, sys

for i in range(int(sys.argv[1]), int(sys.argv[2]) + 1):
    dst_root = f"ws{i}"
    if os.path.exists(dst_root):
        shutil.rmtree(dst_root)
    for dirpath, dirnames, filenames in os.walk("ws1"):
        dirnames[:] = [d for d in dirnames if not d.endswith(".userdb")]
        out = os.path.join(dst_root, os.path.relpath(dirpath, "ws1"))
        os.makedirs(out, exist_ok=True)
        for f in filenames:
            src = os.path.join(dirpath, f)
            if os.path.getsize(src) > 2 << 20:
                os.link(src, os.path.join(out, f))
            else:
                shutil.copy2(src, os.path.join(out, f))
    print(dst_root, flush=True)
