# Test data

MP3 files made here (CC0), each a 440 Hz sine of 0.5 s at 1/8 of full scale, by ffmpeg 9.0 with libmp3lame, no ID3 tag:

```sh
s() { echo "-f lavfi -i sine=frequency=440:sample_rate=$1:duration=0.5"; }
ff() { out=${@: -1}; ffmpeg -y "${@:1:$#-1}" -bitexact -id3v2_version 0 "$out"; }
ff $(s 44100) -ac 1 -c:a libmp3lame -b:a 128k mono-44100-128k.mp3
ff $(s 44100) -ac 1 -c:a libmp3lame -b:a 128k -write_xing 0 mono-44100-128k-noheader.mp3
ff $(s 44100) -ac 2 -c:a libmp3lame -b:a 320k stereo-44100-320k.mp3
ff $(s 44100) -ac 2 -c:a libmp3lame -b:a 32k stereo-44100-32k.mp3
ff $(s 22050) -ac 1 -c:a libmp3lame -q:a 4 mono-22050-vbr.mp3
ff $(s 22050) -ac 1 -c:a libmp3lame -q:a 4 -write_xing 0 mono-22050-vbr-noheader.mp3
ff $(s 11025) -ac 1 -c:a libmp3lame -b:a 32k mono-11025-32k.mp3
```

`-write_xing 0` leaves out the Xing and LAME header. 44100 Hz is MPEG-1, 22050 Hz MPEG-2, 11025 Hz MPEG-2.5.
