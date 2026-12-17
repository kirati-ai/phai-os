import re, sys
src, out = sys.argv[1], sys.argv[2]
lines = open(src, encoding='ascii').read().split('\n')
# drop page breaks: footer "Thomson ... [Page N]", form feed, header "RFC 8448 ..."
clean = []
for l in lines:
    l = l.replace('\f', '')
    if re.match(r'^Thomson\s+Informational', l) or re.match(r'^RFC 8448\s+TLS 1.3 Traces', l):
        continue
    clean.append(l)
sec = None; step = None; items = []; seen = {}
cur = None
for l in clean:
    m = re.match(r'^(\d+)\.  (.*)', l)
    if m:
        sec = m.group(1); cur = None; continue
    m = re.match(r'^   \{(client|server)\}  (.*?):?$', l)
    if m:
        step = m.group(1) + ' ' + m.group(2).rstrip(':'); cur = None
        k = (sec, step); seen[k] = seen.get(k, 0) + 1
        if seen[k] > 1: step += ' #%d' % seen[k]
        continue
    m = re.match(r'^      ([A-Za-z][^:]*?) \((\d+) octets\):  (.*)$', l)
    if m and sec and step:
        v = m.group(3).strip()
        cur = [sec, step, m.group(1), int(m.group(2)), [] if v == '(empty)' else v.split()]
        items.append(cur); continue
    if cur is not None and re.match(r'^         [0-9a-f]{2}( [0-9a-f]{2})*\s*$', l):
        cur[4] += l.split(); continue
    if l.strip() == '':
        continue
    cur = None
# a step title may continue on the next line; keep as is (first line) - fine for lookup
with open(out, 'w', newline='\n') as f:
    f.write('# RFC 8448 (TLS 1.3 traces), every labelled octet string: section | step | label | hex\n')
    f.write('# extracted from https://www.rfc-editor.org/rfc/rfc8448.txt (sha256 6564d137...7fba) by tools/rfc8448.py\n')
    bad = 0
    for s, st, lab, n, hx in items:
        if len(hx) != n:
            bad += 1; print('length mismatch', s, st, lab, n, len(hx), file=sys.stderr)
        f.write(f'{s} | {st} | {lab} | {"".join(hx)}\n')
print(len(items), 'items', bad, 'bad')
