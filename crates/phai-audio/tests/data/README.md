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

`opus-rfc-mono.bit` and `opus-rfc-stereo.bit` are Opus packets written by RFC 6716's own reference
encoder (appendix A: the source in the RFC's text, extracted as A.1 says and built with clang on
this machine), in its `opus_demo -e` format: for each packet a 32-bit big-endian length, the
encoder's final range, the packet. They are short pieces of a made speech-like sound (formants,
hiss, pauses), each piece written with other settings and the pieces put one after another, so the
decoder also changes mode between them. Mono: SILK NB 10 ms, SILK MB 20 ms, SILK MB 40 ms, SILK WB
60 ms, SILK WB 20 ms with in-band FEC (LBRR frames), hybrid SWB 10 ms, hybrid FB 20 ms, CELT 5 ms,
CELT 40 ms packets of two 20 ms frames (code 2). Stereo: SILK WB 20 ms stereo, SILK MB 40 ms
stereo, hybrid FB 20 ms stereo, CELT 10 ms stereo, then SILK WB packets coded mono. Each `.pcm` is
what the RFC's reference decoder (`opus_demo -d 48000 CH`) made of the whole stream: 16-bit
little-endian at 48 kHz, channels interleaved. SILK must match it exactly, CELT to within 16-bit
rounding; in hybrid the 2012 reference lacks RFC 8251's corrections.

`opus-hybrid-m.bit` and `opus-hybrid-s.bit` (same format) are 1 s of hybrid FB 20 ms by the same
encoder (mono 24 kbit/s, stereo 40 kbit/s) after two packets of CELT silence written by hand (no
final range: 0). `opus-hybrid-*.ref.wav` is what VLC 3.0.23 (libopus 1.3, with RFC 8251's
corrections) decoded them to, wrapped in Ogg (`transcode{acodec=s16l}`, `mux=wav`); VLC leaves out
the first packet's samples. Opus is lossy but its decoder is defined to the sample: ours agrees
within the 16-bit rounding of a float decoder.
