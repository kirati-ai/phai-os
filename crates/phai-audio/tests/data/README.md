Test sounds for phai-audio, written with libsndfile (Python soundfile): tones with noise in one
channel, at several rates, sizes and channel counts, and steps of silence. Each `NAME.pcm` is what
libsndfile decoded `NAME.flac` to: 32-bit little-endian integers at the file's own bit depth,
channels interleaved - the reference program's answer. FLAC is lossless: they must match exactly.

`NAME.ogg` are Ogg Vorbis written by libsndfile (libvorbis underneath) at three qualities; each
`NAME.f32` is what libvorbis decoded it to, 32-bit floats interleaved. Vorbis is lossy: a decoder
from the specification agrees within float rounding.

`vlc-*.m4a` are AAC-LC in MP4 written by VLC 3.0.23 on this machine (its `transcode{acodec=mp4a}`
and `mux=mp4`) from made sounds (tones, a sweep, noise and clicks; 1 to 2 s): `st44` stereo 44.1 kHz
96 kbit/s, `mo48` mono 48 kHz 64 kbit/s, `st48` stereo 48 kHz 128 kbit/s, `mo44` mono 44.1 kHz 64
kbit/s. `vlc-mo44.ref.wav` is what VLC decoded `vlc-mo44.m4a` to (`transcode{acodec=s16l,channels=1}`,
`mux=wav`): the reference program's answer. AAC is lossy and PNS noise is each decoder's own: they
agree to within VLC's 16-bit rounding outside the units with noise.
