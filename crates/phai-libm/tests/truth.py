# Who is nearer to the true value: reads "beside truth NAMES" (lines "T name x y ours musl", doubles in hexadecimal), works each out with 80
# digits by Python's decimal, and says the greatest and the mean error of both in units of the last place.
import struct, sys
from decimal import Decimal as D, getcontext, Overflow
getcontext().prec = 80
getcontext().traps[Overflow] = False
num = lambda h: struct.unpack('>d', bytes.fromhex(h))[0]
F = {
    'sinh': lambda x, y: (x.exp() - (-x).exp()) / 2, 'cosh': lambda x, y: (x.exp() + (-x).exp()) / 2,
    'tanh': lambda x, y: (x.exp() - (-x).exp()) / (x.exp() + (-x).exp()), 'exp': lambda x, y: x.exp(), 'exp2': lambda x, y: (x * D(2).ln()).exp(),
    'expm1': lambda x, y: x.exp() - 1, 'log': lambda x, y: x.ln(), 'log2': lambda x, y: x.ln() / D(2).ln(), 'log10': lambda x, y: x.log10(),
    'log1p': lambda x, y: (1 + x).ln(), 'pow': lambda x, y: (y * x.ln()).exp(),
    'asinh': lambda x, y: (abs(x) + (x * x + 1).sqrt()).ln().copy_sign(x), 'acosh': lambda x, y: (x + (x * x - 1).sqrt()).ln(),
    'atanh': lambda x, y: ((1 + x) / (1 - x)).ln() / 2,
}
def ulp(v):
    import math
    return D(math.ulp(float(v)))
seen = {}
for l in open(sys.argv[1], encoding='utf-8', errors='replace'):
    p = l.split()
    if len(p) != 6 or p[0] != 'T': continue
    x, y, o, m = num(p[2]), (0.0 if p[3] == '0' else num(p[3])), num(p[4]), num(p[5])
    if (p[1] == 'acosh' and x < 1) or (p[1] == 'atanh' and abs(x) >= 1): continue
    if p[1].startswith('log') and x <= (-1 if p[1] == 'log1p' else 0): continue
    t = F[p[1]](D(x), D(y))
    if not (1e-300 < abs(t) < D('1.7e308')) or o in (float('inf'), float('-inf')): continue
    e = seen.setdefault(p[1], [0, [0, 0, None], [0, 0, None]]); e[0] += 1
    for who, v in ((1, o), (2, m)):
        d = abs(D(v) - t) / ulp(t); e[who][1] += d
        if d > e[who][0]: e[who][0] = d; e[who][2] = (x, y)
for n, (c, o, m) in seen.items():
    print(f'{n}: {c} numbers; ours at most {o[0]:.3f} (mean {o[1]/c:.3f}), musl at most {m[0]:.3f} (mean {m[1]/c:.3f}); ours worst at {o[2]}')
