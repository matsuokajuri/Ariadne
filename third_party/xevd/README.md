# xevd (MPEG-5 EVC video)

The decoder [xevd](https://github.com/mpeg5/xevd) 0.8.0, baseline and main profile, which
`app/ariadne-decoders` compiles into Ariadne. Like FFmpeg it only runs in the helper process, which
has no access to files, the network or other programs.

- Source: <https://github.com/mpeg5/xevd/archive/refs/tags/v0.8.0.tar.gz>,
  SHA-256 `258d626fbb6c7ea1677b4fb0ffed3eaca2ec312810d6a76f67359fdc16068472`.
- Licence: BSD-3-Clause ([COPYING](COPYING)).
- Left out: the ARM code, the command line program, the entry points of the baseline-only library
  (`src_base/xevd.c`) and the build files. `inc/xevd_exports.h` stands in for a file CMake
  generates.

## Changes

Marked in the source with “Changed for Ariadne, 2026-12-28”.

`inc/xevd.h` and `src_main/xevdm.c`:

- The new `xevd_pull_coded` gives the picture just decoded instead of the next one to show, with
  its place in the order to show and the colours the stream describes.
- The same sequence header again no longer sets everything up anew, and a different one frees what
  was there: each of them leaked memory.
- The last row of a picture with fewer rows of blocks than there are threads is decoded too.
- A slice is read with its own picture parameter set, not with the last one that came.
- Coefficients of 4:2:2 and 4:4:4 pictures have room; there was only enough for 4:2:0.
- A tile that failed is reported, the threads no longer wait for ever for it, and the new
  `xevd_give_up` puts the buffer of an unfinished picture back.

Damaged data wrote and read outside the tables or went on for ever. What was found by decoding tens
of thousands of damaged streams with AddressSanitizer is fixed:

- `src_main/xevdm_eco.c`, `src_base/xevd_eco.c`: the values of the parameter sets, slice headers,
  filter parameters and SEI messages are checked, and codes without an end stop.
- `src_main/xevdm.c`: blocks have to lie inside the picture; sizes of tiles are checked.
- `src_main/xevdm_mc.c`: a picture copies only from inside itself.
- `src_base/xevd_tbl.c`: the points of the chroma quantiser table stay inside it.
- `src_base/xevd_def.h`: the arrays for the widths and the heights of tiles had each other's size.
- `src_base/sse/xevd_mc_sse.c`, `src_base/avx/xevd_mc_avx.c`: the chroma filters loaded eight
  coefficients from tables of four.
