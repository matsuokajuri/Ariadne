# FFmpeg (a few decoders)

The part of [FFmpeg](https://ffmpeg.org) 9.1 that `app/ariadne-codecs` compiles into Ariadne:
RealVideo 1, G2, 8, 9/10 and HD, RealAudio (14.4, 28.8, Cook, Sipro, ATRAC3, Lossless) and
Avid DNxHD / DNxHR. No demuxers, encoders, filters, network code or command line tools.

- Source: <https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz>,
  SHA-256 `1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433`.
- Licence: LGPL-2.1-or-later ([COPYING.LGPLv2.1](COPYING.LGPLv2.1)). Nothing here needs FFmpeg's
  `--enable-gpl` or `--enable-nonfree`. Two files have terms of their own, kept in their headers:
  `libavcodec/jrevdct.c` (Independent JPEG Group; this software is based in part on the work of the
  Independent JPEG Group) and `libavutil/avsscanf.c` (musl, MIT).
- `sources.txt` lists the files that are compiled; the headers are the ones they include.
- `config.h`, `config_components.h`, `libavcodec/bsf_list.c`, `libavcodec/codec_list.c`,
  `libavutil/avconfig.h` and `libavutil/ffversion.h` are what this command wrote:

  ```
  ./configure --toolchain=msvc --arch=c --disable-everything --disable-autodetect \
    --disable-programs --disable-doc --disable-avdevice --disable-avfilter --disable-swscale \
    --disable-swresample --disable-avformat --disable-network --disable-x86asm \
    --disable-inline-asm --disable-debug --enable-w32threads \
    --enable-decoder=rv10,rv20,rv30,rv40,rv60,cook,sipr,ra_144,ra_288,atrac3,ralf,dnxhd
  ```

## Changes

Marked in the source with “Changed for Ariadne, 2026-12-24”. All of them only act when the caller
sets `AV_CODEC_FLAG_LOW_DELAY`; the pictures themselves are the same.

- `libavcodec/rv34.c`, `libavcodec/rv10.c`, `libavcodec/rv60dec.c`: every picture comes out as soon
  as it is decoded, in coded order, instead of one call later in display order. The player orders
  pictures by their times itself.
- `libavcodec/rv34.c`: a picture whose slices end early is concealed and comes out at once.

## Updating

Unpack the new release, make the changes above, run the command, copy the files listed in
`sources.txt` with the headers they include, and run `cargo test -p ariadne-codecs`: the tests
compare the decoded pictures with FFmpeg's own output.
