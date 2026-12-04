Test sounds for phai-audio, written with libsndfile (Python soundfile): tones with noise in one
channel, at several rates, sizes and channel counts, and steps of silence. Each `NAME.pcm` is what
libsndfile decoded `NAME.flac` to: 32-bit little-endian integers at the file's own bit depth,
channels interleaved - the reference program's answer. FLAC is lossless: they must match exactly.
