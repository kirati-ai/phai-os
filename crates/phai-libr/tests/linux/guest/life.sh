# In the trial's machine only: other addresses at every start, and forks beside threads at work.
case "$(uname -s)" in Linux*) ;; *) exit 1;; esac
export PATH=/bin:/bb HOME=/root
for p in musl phai; do
  i=0; : > /tmp/w; while [ $i -lt 100 ]; do /bin/million-$p where >> /tmp/w; i=$((i+1)); done
  for c in "1 code" "2 data" "3 heap" "4 stack" "5 large piece" "6 thread's stack"; do echo "$p, ${c#* }: $(cut -d' ' -f${c%% *} /tmp/w | sort -u | wc -l) different of 100 starts"; done
done
for p in musl phai; do echo "$p $(timeout 30 /bin/forks-$p 8 asleep)"; echo "$p $(timeout 30 /bin/forks-$p 6 signals)"; done
