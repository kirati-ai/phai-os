"""Makes testdata/formats/: what the reference compressors write (zlib, Python 3.14's
compression.zstd = libzstd 1.5.7, the brotli module = Google's brotli), for phai-gzip's tests.
Run from crates/phai-gzip:  python testdata/make.py [path/to/docs]   (needs no download: the modules
are already on this machine). bench=MB also writes 10 MB bench inputs to a folder given after it."""
import sys, os, zlib, brotli, random
from compression import zstd
from compression.zstd import CompressionParameter as P

out = 'testdata/formats'
docs = sys.argv[1] if len(sys.argv) > 1 else '../../docs'
os.makedirs(out, exist_ok=True)

def w(name, data):
    open(os.path.join(out, name), 'wb').write(data)

# a text of English and Thai (Phai OS's own documents), and binary records
text = open(os.path.join(docs, 'editions.md'), 'rb').read()[:24000] + open(os.path.join(docs, 'blueprint.md'), 'rb').read()[:40000]
rnd = random.Random(7)
binary = bytearray()
while len(binary) < 32768:
    k = rnd.randrange(6)
    if k < 3:
        binary += rnd.randbytes(rnd.randrange(1, 40))
    else:
        binary += (rnd.randrange(1 << 32)).to_bytes(4, 'little') * rnd.randrange(1, 9)
binary = bytes(binary[:32768])
w('text.txt', text)
w('bin.dat', binary)

for q in (0, 1, 5, 9, 11):
    w(f'text.q{q}.br', brotli.compress(text, quality=q))
w('text.q11w10.br', brotli.compress(text, quality=11, lgwin=10))
w('text.q5w24.br', brotli.compress(text, quality=5, lgwin=24))
w('text.q11font.br', brotli.compress(text, quality=11, mode=brotli.MODE_FONT))
w('bin.q11.br', brotli.compress(binary, quality=11))
w('bin.q2.br', brotli.compress(binary, quality=2))
w('empty.br', brotli.compress(b''))

for lv in (1, 3, 9, 19):
    w(f'text.l{lv}.zst', zstd.compress(text, options={P.compression_level: lv, P.checksum_flag: 1}))
w('text.plain.zst', zstd.compress(text, options={P.checksum_flag: 0, P.content_size_flag: 0}))
w('text.w10.zst', zstd.compress(text, options={P.window_log: 10, P.checksum_flag: 1}))
w('bin.l3.zst', zstd.compress(binary, options={P.checksum_flag: 1}))
w('empty.zst', zstd.compress(b''))
# two frames with a skippable frame between them
skip = (0x184D2A53).to_bytes(4, 'little') + (5).to_bytes(4, 'little') + b'phai!'
w('multi.zst', zstd.compress(text[:1000]) + skip + zstd.compress(binary, options={P.checksum_flag: 1}))

for lv in (1, 9):
    w(f'text.l{lv}.zz', zlib.compress(text, lv))
c = zlib.compressobj(6, zlib.DEFLATED, 15, zdict=b'Phai OS')
w('fdict.zz', c.compress(text[:100]) + c.flush())

# bombs: 64 MiB of zeros, a few kilobytes compressed
zeros = bytes(64 << 20)
w('zeros64m.br', brotli.compress(zeros, quality=1))
w('zeros64m.zst', zstd.compress(zeros, level=3))

if len(sys.argv) > 3 and sys.argv[2] == 'bench':
    # 10 MB of spreadsheet-like XML, as examples/bench.rs makes it, in each format
    d = sys.argv[3]
    os.makedirs(d, exist_ok=True)
    s = ['<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n<worksheet><sheetData>']
    x, r, n = 7, 1, 0
    M = (1 << 64) - 1
    while n < 10 << 20:
        row = [f'<row r="{r}" spans="1:10">']
        for c in range(10):
            x = (x * 6364136223846793005 + 1442695040888963407) & M
            col = chr(65 + c)
            if c % 3 == 0: row.append(f'<c r="{col}{r}" s="1"><v>{(x >> 40) % 100000}</v></c>')
            elif c % 3 == 1: row.append(f'<c r="{col}{r}" t="s"><v>{(x >> 40) % 500}</v></c>')
            else: row.append(f'<c r="{col}{r}" s="2"><v>{(x >> 44) % 9999}.{(x >> 20) % 100:02}</v></c>')
        row.append('</row>')
        t = ''.join(row); s.append(t); n += len(t); r += 1
    data = ''.join(s).encode()[:10 << 20]
    open(os.path.join(d, 'xml10m.raw'), 'wb').write(data)
    open(os.path.join(d, 'xml10m.gz'), 'wb').write(__import__('gzip').compress(data, 6))
    open(os.path.join(d, 'xml10m.zz'), 'wb').write(zlib.compress(data, 6))
    open(os.path.join(d, 'xml10m.br'), 'wb').write(brotli.compress(data, quality=9, lgwin=22))
    open(os.path.join(d, 'xml10m.q11.br'), 'wb').write(brotli.compress(data, quality=11, lgwin=24))
    open(os.path.join(d, 'xml10m.zst'), 'wb').write(zstd.compress(data, level=3))
    open(os.path.join(d, 'xml10m.l19.zst'), 'wb').write(zstd.compress(data, level=19))
