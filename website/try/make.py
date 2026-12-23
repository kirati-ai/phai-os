# The page people get the test release from (www.monrak.net/phai-os/):
#   python website/try/make.py DESKTOP_ISO SERVER_ISO OUT_DIR      (the pictures: pics.py, into OUT_DIR/shots)
# writes OUT_DIR/index.html and SHA256SUMS with the CDs' real names, sizes and hashes. Putting it up is the owner's word.
import hashlib, os, sys, time

desktop, server, out = sys.argv[1], sys.argv[2], sys.argv[3]
assert "desktop" in os.path.basename(desktop) and "server" in os.path.basename(server), "DESKTOP_ISO first, then SERVER_ISO"
words, sums = {}, ""
for iso, end in ((desktop, "_D"), (server, "")):
    h = hashlib.sha256()
    with open(iso, "rb") as f:
        while b := f.read(1 << 22):
            h.update(b)
    name = os.path.basename(iso)
    words |= {"{{ISO%s}}" % end: name, "{{SIZE%s}}" % end: f"{os.path.getsize(iso) / 1e9:.2f} GB", "{{SHA%s}}" % end: h.hexdigest()}
    sums += f"{h.hexdigest()}  {name}\n"
months = "ม.ค. ก.พ. มี.ค. เม.ย. พ.ค. มิ.ย. ก.ค. ส.ค. ก.ย. ต.ค. พ.ย. ธ.ค.".split()
t = time.localtime(max(os.path.getmtime(desktop), os.path.getmtime(server)))
words["{{DAY}}"] = f"{t.tm_mday} {months[t.tm_mon - 1]} {t.tm_year + 543}"
page = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "page.html"), encoding="utf-8").read()
for k, v in words.items():
    assert k in page, k
    page = page.replace(k, v)
assert "{{" not in page
os.makedirs(out, exist_ok=True)
open(os.path.join(out, "index.html"), "w", encoding="utf-8", newline="\n").write(page)
open(os.path.join(out, "SHA256SUMS"), "w", encoding="utf-8", newline="\n").write(sums)
