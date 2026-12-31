"""Makes the .xz files beside this one with Python's lzma (liblzma, the reference). The text is made by the same rule in tests/xz.rs."""
import lzma
from pathlib import Path


def text(n):
    x, out = 1, bytearray()
    while len(out) < n:
        x = (x * 1103515245 + 12345) & 0x7FFFFFFF
        out += b"line %d of phai %d\n" % (x >> 16 & 63, x >> 20 & 7) if x >> 12 & 3 else bytes([x >> 16 & 255])
    return bytes(out[:n])


HERE = Path(__file__).parent
WHOLE = text(300_000)
for name, check, filters in [
    ("crc64", lzma.CHECK_CRC64, {"dict_size": 1 << 20}),
    ("crc32-small", lzma.CHECK_CRC32, {"dict_size": 4096}),
    ("sha256-shape", lzma.CHECK_SHA256, {"dict_size": 1 << 16, "lc": 1, "lp": 2, "pb": 0}),
    ("none-lp", lzma.CHECK_NONE, {"dict_size": 1 << 16, "lc": 0, "lp": 4, "pb": 4}),
]:
    (HERE / f"{name}.xz").write_bytes(lzma.compress(WHOLE, check=check, filters=[{"id": lzma.FILTER_LZMA2, "preset": 6, **filters}]))
# Random bytes make chunks that are not packed; then text again, so the places' low bits must be counted over both kinds.
noise = bytes((i * i * 2654435761 >> 13 ^ i * 40503 >> 3) & 255 for i in range(70_001))
(HERE / "mixed.xz").write_bytes(lzma.compress(noise + WHOLE[:50_000] + noise[:9] + WHOLE[:50_000]))
(HERE / "empty.xz").write_bytes(lzma.compress(b""))
