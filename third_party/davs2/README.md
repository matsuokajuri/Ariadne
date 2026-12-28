# davs2 (AVS2 video)

The decoder of [davs2](https://github.com/pkuvcl/davs2) 1.7, which `app/ariadne-decoders` compiles
into Ariadne. Like FFmpeg it only runs in the helper process, which has no access to files, the
network or other programs.

- Source: <https://github.com/pkuvcl/davs2/archive/refs/tags/1.7.tar.gz>,
  SHA-256 `b697d0b376a1c7f7eda3a4cc6d29707c8154c4774358303653f0a9727f923cc8`.
- Licence: GPL-2.0-or-later ([COPYING](COPYING)). Whatever is linked with it, FFmpeg included,
  is therefore under the GPL as a whole.
- Left out: the assembly (it needs NASM), the test program and the build files.

## Changes

Marked in the source with “Changed for Ariadne, 2026-12-28”.

- `source/davs2.h`, `source/common/{davs2,decoder,header}.cc`, `common.h`, `defines.h`: pictures in
  the order of the stream. `davs2_decoder_start` takes a packet in without waiting for a picture,
  `davs2_decoder_take` waits for the picture of one packet, `davs2_decoder_restart` forgets
  everything before a jump; a picture also says how many pictures late it may be shown. Several
  pictures are decoded side by side as before.
- `source/common/{common,header}.h`, `header.cc`, `davs2.cc`: when the size changes in the middle
  of a stream, the old pictures stay until they have been taken; they were freed while still in use.
- `source/common/{aec,alf,header}.cc`, `quant.h`, `vlc.h`: damaged headers no longer write or read
  outside the tables. Found by decoding damaged streams with AddressSanitizer.
- `source/common/header.cc`: the background pictures of surveillance video, which never worked (the
  original says so itself), 12 bits per sample and pictures without a needed reference are an error
  instead of a wrong picture.
- `source/common/decoder.cc`, `header.cc`: a damaged slice header or a picture without slices no
  longer leaves the decoder waiting for ever; the picture comes out marked as damaged.
- `source/common/defines.h`: smaller buffers for packets to begin with (they grow when needed).
- `source/configw.h`, `source/common/{cpu,memory,pixel,quant,sao,transform}.cc`: builds with MSVC and
  without the assembly; the SIMD code written with intrinsics stays on.
- `source/common/frame.cc`: a pointer cast MSVC needs.
