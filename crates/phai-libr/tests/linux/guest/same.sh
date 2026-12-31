# In the trial's machine only: the same questions to a program with musl and to one with Phai's libr.
case "$(uname -s)" in Linux*) ;; *) exit 1;; esac
export PATH=/bin:/bb HOME=/root
for p in musl phai; do
  cp /bin/same-$p /tmp/same-prog; chmod 755 /tmp/same-prog # one name for both, for it is written in the answers
  timeout 60 /tmp/same-prog > /tmp/$p.o 2> /tmp/$p.e; echo "$p rc $? lines $(wc -l < /tmp/$p.o)"; tail -3 /tmp/$p.e
done
diff /tmp/musl.o /tmp/phai.o > /tmp/d && echo SAME ALL || { echo DIFFERENT; head -60 /tmp/d; }
for p in musl phai; do for m in all trace forced nobody abort-in-drop; do echo "== $m"; timeout 30 /bin/floors-$p $m 2>&1; echo "rc $?"; done | sed 's/main. ([0-9]*)/main/' > /tmp/$p.n; done
diff /tmp/musl.n /tmp/phai.n > /tmp/d && echo PANICS SAME || head -40 /tmp/d
