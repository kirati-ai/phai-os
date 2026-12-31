# In the trial's machine only, and with nothing else at work on the computer.
case "$(uname -s)" in Linux*) ;; *) exit 1;; esac
export PATH=/bin:/bb HOME=/root
for p in musl phai; do echo "== $p"; timeout 40 /bin/heap-$p speed; done
