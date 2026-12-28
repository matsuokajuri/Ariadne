# uavs3d (AVS3 video)

The decoder [uavs3d](https://github.com/uavs3/uavs3d) 1.2, which `app/ariadne-decoders` compiles
into Ariadne. Like FFmpeg it only runs in the helper process, which has no access to files, the
network or other programs.

- Source: the `master` branch as of 2026-12-28,
  <https://codeload.github.com/uavs3/uavs3d/tar.gz/refs/heads/master>,
  SHA-256 `f5288ffed9f540a0300fc040b971cb910bf676e2a8441c5aee6495280c0683e8`.
- Licence: BSD-3-Clause ([COPYING](COPYING)).
- Left out: the ARM code, the test program and the build files.

## Changes

Marked in the source with “Changed for Ariadne, 2026-12-28”, in `source/decoder/uavs3d.h`,
`uavs3d.c` and `parser.c`.

- With the new setting `coded_order`, `uavs3d_decode` only starts on a picture, and the new
  `uavs3d_take` waits for the oldest one started: pictures in the order of the stream, several
  decoded side by side as before.
- References are given back when a picture header turns out unusable or a reference is missing;
  they stayed taken until no picture buffer was left.
- After `uavs3d_reset` the last picture header from before is not used any more.
- An unknown profile, another chroma format or bit depth is an error; they were decoded as if they
  were the ones known here. So are block and patch sizes there is nothing for, which damaged data
  led to; there is room for all 64 lists of references a header may have.
- No version is printed, and nothing is exported from the program.
