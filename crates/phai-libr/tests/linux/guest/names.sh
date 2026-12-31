# getaddrinfo of both libraries against our own answerer, in order, each saying the same or not.
case "$(uname -s)" in Linux*) ;; *) exit 1;; esac
export PATH=/bin:/bb
ifconfig lo 127.0.0.1 up; cd /tmp
printf '127.0.0.1 localhost\n10.0.0.7\tprinter  Printer.lan # not.this\n10.0.0.8 printer\n::7 sixer\n10.0.0.9 long.test %s last.test\n' "$(printf 'n%0900d' 1)" > /etc/hosts
names-phai serve & sleep 1
conf() { printf "$1" > /etc/resolv.conf; }
both() { # what it is, then what names is told
  w=$1; shift
  names-musl "$@" > m 2>&1 & names-phai "$@" > p 2>&1; wait $!
  if cmp -s m p; then echo "SAME $w: $(wc -l < p) lines"; else echo "DIFFERENT $w"; diff m p | grep '^[-+][^-+]' | sed 's,^-,  musl ,; s,^+,  phai ,' | cut -c1-330; fi

}
# one after the other: 64 threads at once are more than the one answerer keeps up with, and its lateness is not theirs; first of all, before it has a backlog
conf 'nameserver 127.0.0.1\n'; for x in musl phai; do echo "$x: $(names-$x many 32 2>&1)"; done
L63=$(printf 'a%062d' 1)
conf 'nameserver 127.0.0.1\n'
both "every kind of answer" ask ok.test OK.Test. four.test six.test empty.test alias.test evil.test none.test many.test half.test
both "files" ask localhost a.localhost printer PRINTER.lan not.this sixer last.test printer.
both "no names at all" ask '' . .. a..b .a "${L63}a" "$L63.$L63.$L63.$L63.$L63" 'a b' 'x_y.test'
both "an alias of itself" ask round.test
both "getaddrinfo itself" raw
conf 'nameserver 127.0.0.1\nsearch lan.test other.test\n'; both "search list" ask ok two.words ok. none
conf 'nameserver 127.0.0.1\nsearch lan.test\noptions ndots:2\n'; both "ndots 2" ask two.words ok.test
conf 'nameserver 127.0.0.6\n'; both "lies first" ask ok.test alias.test many.test
conf 'nameserver 127.0.0.2\nnameserver 127.0.0.3\n'; both "first server silent" ask ok.test
conf 'nameserver 127.0.0.4\nnameserver 127.0.0.3\n'; both "first server not there" ask ok.test
conf 'nameserver 127.0.0.5\nnameserver 127.0.0.3\n'; both "first server cannot" ask ok.test
conf 'nameserver 127.0.0.2\noptions timeout:2 attempts:2\n'; both "all silent" ask ok.test
conf 'nameserver 127.0.0.4\noptions timeout:2 attempts:2\n'; both "nobody there" ask ok.test
conf 'nameserver 127.0.0.5\noptions timeout:2 attempts:2\n'; both "all cannot" ask ok.test
conf 'nameserver 127.0.0.1\noptions timeout:1 attempts:2\n'; both "a server that never stops" ask flood.test
conf ''; both "no server named" ask ok.test
rm /etc/resolv.conf; both "no file" ask ok.test
rm /etc/hosts; both "no hosts" ask localhost
