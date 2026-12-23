# The page people get the test release from (www.monrak.net/phai-os/): python website/try/make.py ISO OUT_DIR
# (the pictures: pics.py, into OUT_DIR/shots) writes OUT_DIR/index.html and SHA256SUMS with the CD's real name, size and hash. Putting it up is the owner's word.
import hashlib, os, sys, time

iso, out = sys.argv[1], sys.argv[2]
h = hashlib.sha256()
with open(iso, "rb") as f:
    while b := f.read(1 << 22):
        h.update(b)
name, sha = os.path.basename(iso), h.hexdigest()
months = "ม.ค. ก.พ. มี.ค. เม.ย. พ.ค. มิ.ย. ก.ค. ส.ค. ก.ย. ต.ค. พ.ย. ธ.ค.".split()
t = time.localtime(os.path.getmtime(iso))
page = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "page.html"), encoding="utf-8").read()
for k, v in {"{{ISO}}": name, "{{SIZE}}": f"{os.path.getsize(iso) / 1e9:.2f} GB", "{{SHA}}": sha, "{{DAY}}": f"{t.tm_mday} {months[t.tm_mon - 1]} {t.tm_year + 543}"}.items():
    assert k in page, k
    page = page.replace(k, v)
assert "{{" not in page
os.makedirs(out, exist_ok=True)
open(os.path.join(out, "index.html"), "w", encoding="utf-8", newline="\n").write(page)
open(os.path.join(out, "SHA256SUMS"), "w", encoding="utf-8", newline="\n").write(f"{sha}  {name}\n")
