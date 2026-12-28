# FFmpeg (decoders and demuxers)

The part of [FFmpeg](https://ffmpeg.org) 9.1 that `app/ariadne-ffmpeg` compiles into Ariadne:
all decoders and demuxers of the default LGPL build that need no outside library, zlib apart
(from the `libz-sys` crate). AVS2, AVS3 and EVC video, which FFmpeg only reads from the file, go to
[davs2](../davs2), [uavs3d](../uavs3d) and [xevd](../xevd). No encoders, muxers, filters, network code, protocols, hardware
decoders or command line tools; nothing in it opens a file or a connection.

Ariadne only turns to it for what its own readers can't do, except for RealVideo, RealAudio and
Avid DNxHD / DNxHR, which always go through it.

It never runs in Ariadne's main process: a helper process without access to files, the network or
other programs does the work (`app/ariadne-codecs/src/helper.rs`).

- Source: <https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz>,
  SHA-256 `1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433`.
- Licence: LGPL-2.1-or-later ([COPYING.LGPLv2.1](COPYING.LGPLv2.1)). Nothing here needs FFmpeg's
  `--enable-gpl` or `--enable-nonfree`; linked with davs2, as Ariadne does, the whole is under the
  GPL. Some files have terms of their own, kept in their headers:
  `libavcodec/jrevdct.c` and `libavcodec/jfdctint_template.c` (Independent JPEG Group; this software
  is based in part on the work of the Independent JPEG Group), `libavutil/avsscanf.c` (musl, MIT),
  and a number of files under MIT, ISC or BSD-style licences.
- `sources.txt` lists the files that are compiled; the headers are the ones they include.
- `config.h`, `config_components.h`, `libavcodec/bsf_list.c`, `libavcodec/codec_list.c`,
  `libavutil/avconfig.h` and `libavutil/ffversion.h` are what this command wrote:

  ```
  ./configure --toolchain=msvc --arch=c --disable-autodetect --enable-zlib \
    --disable-programs --disable-doc --disable-avdevice --disable-avfilter --disable-swscale \
    --disable-swresample --disable-network --disable-x86asm --disable-inline-asm \
    --disable-debug --enable-w32threads --disable-encoders --disable-muxers \
    --disable-protocols --disable-filters --disable-hwaccels --disable-indevs \
    --disable-outdevs --disable-bsfs \
    --disable-demuxer=tty,bintext,adf,concat,dash,hls,imf,image2,image2_brender_pix,rtsp,rtp,sdp,sap,rtp_mpegts,webm_dash_manifest,ffmetadata,data,vobsub,aqtitle,jacosub,microdvd,mpl2,mpsub,pjs,realtext,sami,scc,srt,stl,subviewer,subviewer1,vplayer,webvtt,ass,lrc,tedcaptions
  ```

  (The bitstream filters the demuxers need stay on. The demuxers left out open other files or
  addresses, or take plain text for something else.)

## Changes

Marked in the source with “Changed for Ariadne, 2026-12-24”. All of them only act when the caller
sets `AV_CODEC_FLAG_LOW_DELAY`; the pictures themselves are the same.

- `libavcodec/rv34.c`, `rv10.c`, `rv60dec.c`, `svq3.c`, `cavsdec.c`, `diracdec.c`, `vvc/refs.c`,
  `h264_slice.c`, `hevc/refs.c`, `mpeg12dec.c`, `h263dec.c`, `vc1dec.c`: every picture comes out as
  soon as it is decoded, in coded order, instead of later in display order. The player orders
  pictures by their times itself.
- `libavcodec/vvc/dec.c`: one frame at a time also when the caller sets `has_b_frames`.
- `libavcodec/rv34.c`: a picture whose slices end early is concealed and comes out at once.

Marked with “Changed for Ariadne, 2026-12-28”:

- `libavcodec/codec_list.c`: the decoders for AVS2, AVS3 and EVC. They are in
  `app/ariadne-ffmpeg/src/decoders.c`, written for Ariadne in place of FFmpeg's own `libdavs2.c`,
  `libuavs3d.c` and `libxevd.c`.
- `libavcodec/evc_ps.c`: takes the larger picture buffers that the encoder xeve asks for.

## Updating

Unpack the new release, make the changes above, run the command, copy the files listed in
`sources.txt` with the headers they include, and run `cargo test -p ariadne-codecs`: the tests
compare the decoded pictures with FFmpeg's own output.
