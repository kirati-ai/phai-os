"""The outside crates Phai Studio's and PHS's libraries are built with, put in one folder for the disc, so a new
program or site builds on the machine with no network (server/tools/cargo-offline.sh gives them to cargo).

  python crates-offline.py OVERLAY WORK STUDIO_LOCK PHS_LOCK

Run by server/tools/family.sh once both are in OVERLAY. Nothing is downloaded: the versions are those Studio and
PHS are built with (their Cargo.lock), from this computer's own cargo cache. What is for Windows or the web alone
is kept as a name with no code: cargo asks for it when it works out the versions, and never builds it on Linux.
Made in WORK/crates, made again only when a library or a lock changed."""
import hashlib, json, os, re, shutil, subprocess, sys

overlay, work, studio_lock, phs_lock = (os.path.abspath(a).replace("\\", "/") for a in sys.argv[1:5])
out, stamp = f"{work}/crates", f"{work}/crates.stamp"
ELSEWHERE = re.compile(r"(windows|winapi|web-sys|js-sys|wasm)")


def cargo(*args, cwd):
    r = subprocess.run(["cargo", *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if r.returncode:
        sys.exit(f"crates-offline: cargo {' '.join(args)}:\n{r.stderr[-3000:]}")


studio, phs = f"{overlay}/opt/phai-studio", f"{overlay}/usr/local/share/phs/src/crates"
libraries = [l.strip() for l in open(f"{studio}/libraries", encoding="utf-8") if l.strip()]
sets = {
    "studio": ({n: f"{studio}/{n}" for n in libraries}, studio_lock),
    "phs": ({n: f"{phs}/{n}" for n in ("phs", "phs-db", "phs-form")}, phs_lock),
}
seen = hashlib.sha256(open(__file__, "rb").read())
for top in (studio, os.path.dirname(phs)):
    for d, dirs, files in os.walk(top):
        dirs.sort()
        if "Cargo.toml" in files:
            seen.update(d[len(top):].encode() + open(f"{d}/Cargo.toml", "rb").read())
for _, lock in sets.values():
    seen.update(open(lock, "rb").read())
if os.path.isfile(stamp) and open(stamp).read() == seen.hexdigest() and os.path.isdir(out):
    print(f">>> the crates to build with offline: as the last disc's ({len(os.listdir(out))})")
else:
    if os.path.isfile(stamp):
        os.remove(stamp)
    if os.path.isdir(out):
        shutil.rmtree(out)
    for name, (deps, lock) in sets.items():
        d = f"{work}/{name}"
        os.makedirs(f"{d}/src", exist_ok=True)
        open(f"{d}/src/lib.rs", "w").close()
        with open(f"{d}/Cargo.toml", "w", encoding="utf-8", newline="\n") as f:
            f.write(f'[package]\nname = "for-{name}"\nversion = "0.0.0"\nedition = "2021"\npublish = false\n\n[workspace]\n\n[dependencies]\n')
            f.writelines(f'{n} = {{ path = "{p}" }}\n' for n, p in deps.items())
        shutil.copyfile(lock, f"{d}/Cargo.lock")
        cargo("metadata", "--offline", "--format-version", "1", cwd=d)
    cargo("vendor", "--offline", "--versioned-dirs", "--sync", f"{work}/phs/Cargo.toml", out, cwd=f"{work}/studio")
    for c in os.listdir(out):
        if not ELSEWHERE.match(c):
            continue
        p = f"{out}/{c}"
        package = json.load(open(f"{p}/.cargo-checksum.json"))["package"]
        for f in os.listdir(p):
            if f == "Cargo.toml" or re.match(r"(?i)(licen|copying|notice)", f):
                continue
            shutil.rmtree(f"{p}/{f}") if os.path.isdir(f"{p}/{f}") else os.remove(f"{p}/{f}")
        os.mkdir(f"{p}/src")
        open(f"{p}/src/lib.rs", "w").close()
        json.dump({"files": {}, "package": package}, open(f"{p}/.cargo-checksum.json", "w"))
    open(stamp, "w").write(seen.hexdigest())
    print(f">>> the crates to build with offline: {len(os.listdir(out))} made")
to = f"{overlay}/usr/local/share/phai-crates"
if os.path.isdir(to):
    shutil.rmtree(to)
shutil.copytree(out, to)
