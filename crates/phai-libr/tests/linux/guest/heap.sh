# In the trial's machine only: Phai's malloc right under hard use, and stopped at each misuse.
case "$(uname -s)" in Linux*) ;; *) exit 1;; esac
export PATH=/bin:/bb HOME=/root
for p in musl phai; do echo "== $p"; timeout 40 /bin/heap-$p 2>&1; echo "rc $?"; done
for m in twice twice-later twice-large twice-middle over-small over-exact over-middle over-large over-large-near after after-large inside stack wild run-on table; do
  for p in phai musl; do o=$(timeout 10 /bin/heap-$p $m 2>&1); echo "$m, $p: rc $? $(echo "$o" | head -1)"; done
done
