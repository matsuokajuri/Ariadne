#!/bin/sh
# Three sound tracks (mono, stereo, mono; English, Japanese, Chinese) beside a grey picture,
# in containers that name their tracks each in their own way.
set -e
cd "$(dirname "$0")"
gen() {
    size=$1 out=$2
    shift 2
    ffmpeg -v error -y -f lavfi -i "color=c=gray:s=$size:r=25:d=0.2" \
        -f lavfi -i sine=440:r=48000:d=0.2 -f lavfi -i sine=880:r=48000:d=0.2 \
        -f lavfi -i sine=1320:r=48000:d=0.2 -map 0 -map 1 -map 2 -map 3 \
        -bitexact -fflags +bitexact "$@" -ac:a:0 1 -ac:a:1 2 -ac:a:2 1 \
        -metadata:s:a:0 language=eng -metadata:s:a:0 title=First \
        -metadata:s:a:1 language=jpn -metadata:s:a:1 title=Second \
        -metadata:s:a:2 language=chi -metadata:s:a:2 title=Third "$out"
}
gen 32x32 three-tracks.avi -c:v mpeg4 -c:a mp3 -b:a 32k
gen 32x32 three-tracks.wmv -c:v wmv2 -c:a wmav2 -b:a 32k
gen 32x32 three-tracks.ogv -c:v libtheora -c:a libopus -b:a 16k
gen 64x64 three-tracks.mxf -c:v mpeg2video -c:a pcm_s16le
