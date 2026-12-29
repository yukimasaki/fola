# Windows Labs video engines

This experiment uses the regular Flutto video-host IPC and the same three D3D11 shared
textures as Media Foundation. The optional engines transfer BGRA pixels via a single reusable D3D11 staging texture.
The host waits for the previous copy before mapping that buffer again.
The selection applies to video files in hover and Quick Look. Audio files continue to
use Media Foundation. The host reads the shared Labs/video-engine.txt on each open.
Media Foundation is the default. Select the button in Settings → Labs to cycle through
installed engines. No system codec registration is required.

## Local developer setup (Windows x64)

Build arke-app with --features labs. Run the following from the repository root with
64-bit Python 3.11+ and 7-Zip installed. Use a fresh directory for the portable copy.

```powershell
$d = 'target/video-lab-test'
New-Item -ItemType Directory "$d/data"
Copy-Item target/release/flutto.exe $d
python tools/setup-video-labs.py $d
```

The setup helper downloads version-pinned, SHA-256 checked GStreamer wheels from PyPI
and libmpv from shinchiro/mpv-winbuild-cmake. It stages VideoLabs beside flutto.exe for
private testing only. Do not package these binaries in release artifacts. libmpv uses
FFmpeg internally. HEVC availability with GStreamer depends on the decoder plugins and
GPU/driver. The initial GStreamer plugin registry scan can slow the first launch.

## Benchmark

Use two files per codec with identical encoded content. Create 5-second 1080p30 clips
with a silent AAC track using FFmpeg in PowerShell.

```powershell
$sourceArgs = @('-f','lavfi','-i','testsrc2=size=1920x1080:rate=30:duration=5','-f','lavfi','-i','anullsrc=r=48000:cl=stereo','-t','5','-c:a','aac')
ffmpeg @sourceArgs -c:v libx264 -g 30 -preset ultrafast -pix_fmt yuv420p "$d/a-avc.mp4"
ffmpeg @sourceArgs -c:v libx265 -x265-params log-level=error:pools=4:keyint=30 -tag:v hvc1 -preset ultrafast -pix_fmt yuv420p "$d/a-hevc.mp4"
Copy-Item "$d/a-avc.mp4" "$d/b-avc.mp4"
Copy-Item "$d/a-hevc.mp4" "$d/b-hevc.mp4"
python tools/bench-video-labs.py $d --adapter $adapterLuid
```

Supply the current DXGI adapter LUID used by the UI as $adapterLuid. Close the portable
copy first. Use a separate warmup run (--repeat 1 --switches 1) to cache plugin discovery.
The script replaces timings.jsonl in the test directory. It restores the original selection.
Startup includes process creation through the first frame report. Switch includes close,
acknowledgment, handle release and opening the other path in the same host. Seek measures
the wait for a frame reported at or above 2.95s after requesting 3s. These figures exclude
hover delay, UI painting and display latency. Record working set (rss, MiB), private commit
(private, MiB), CPU time as a percentage of one logical core and frame reports/s over
one second after 300ms playback, on first and last files. Dedicated GPU memory and the
main process are excluded. Use the medians across runs. Do not equate IPC frame count
with verified visual smoothness.

## libde265 experiment

From a VS 2022 x64 developer prompt with CMake, Ninja and Python 3.11.4+ installed,
run the following in the repository root. The destination below contains the Labs
executable, the portable data directory and the test videos described above.

```powershell
python tools/de265/setup.py $d
python tools/bench-video-labs.py $d --adapter $adapterLuid --engine libde265
# With all three runtimes installed, compare all four selections.
python tools/bench-video-labs.py $d --adapter $adapterLuid --engine "Media Foundation" --engine GStreamer --engine libmpv --engine libde265
```

This engine can be installed independently. Build the private bridge and pinned
libde265 DLL locally. The application only loads them in the Windows video host.
Selecting libde265 delegates non-HEVC video streams to Media Foundation. The AVC
benchmark in this mode tests that delegation. Source Reader must be able to demux
the file and supply Annex B HEVC. The bridge supports 8/10-bit 4:2:0 software
decoding, downconverts to 8-bit BGRA without HDR tone mapping, and uses a second
Source Reader for PCM and XAudio2 playback. Audio can be absent when Windows lacks
the required audio decoder. Speed changes alter pitch. Seeking decodes forward
from a random access point. The CPU and memory cost depends on encoded resolution,
not the displayed preview size. Rotation metadata and adaptive stream changes
are outside this experiment.

## Comparing preview sizes

Rebuild the bridge together with the host. Under Labs select libde265, then toggle
preview scaling before opening the next video (default off). The hover stage or
Quick Look card in physical pixels bounds the initial output. The fullscreen and
theater modes request the original HEVC resolution. The decoder keeps running
while new shared textures replace the old ones on the first new frame. Native
decoding and the reference frame pool stay at source resolution. Scaling samples
YUV directly during BGRA conversion and can soften fine detail in a small preview.

Add the UHD fixture to the portable experiment above, then run:

```powershell
ffmpeg -f lavfi -i testsrc2=size=3840x2160:rate=30:duration=3 -c:v libx265 -x265-params log-level=error:pools=4:keyint=30 -preset ultrafast -tag:v hvc1 -pix_fmt yuv420p "$d/a-uhd.mp4"
Copy-Item "$d/a-uhd.mp4" "$d/b-uhd.mp4"
python tools/bench-video-labs.py $d --adapter $adapterLuid --compare-scaling
```

The comparison alternates enabled/disabled order on successive repeats, validates
the output dimensions, and uses a 640×360 viewport. The 1080p clip has silent AAC,
the UHD clip has no audio. Seek targets are 3 s and 1.9 s respectively. Compare
the two modes within each fixture. The Windows host exits after five idle seconds.
