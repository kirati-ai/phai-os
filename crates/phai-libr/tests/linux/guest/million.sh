# In the trial's machine only: a million threads, and the memory no larger (some minutes: SECONDS_EACH=560).
case "$(uname -s)" in Linux*) ;; *) exit 1;; esac
export PATH=/bin:/bb HOME=/root
for n in 20000 1000000; do for p in musl phai; do [ $n$p = 1000000musl ] || echo "$p: $(timeout 480 /bin/million-$p $n)"; done; done
