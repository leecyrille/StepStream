#!/usr/bin/env python3
"""Makes the kinds of sound files that song packs hold, odd ones included, and
checks that the game decodes each in full and in time with FFmpeg's decoder.

    cargo build --release -p stepcraft-audio --example decode_raw
    python3 scripts/check-audio-formats.py [--keep DIR]

Needs ffmpeg and numpy. "late" is how much later the music is than it should be:
more than a few ms would put every step of the song off the beat. MP3s should
sound as StepMania plays them, because that is what steps are synced to: with the
encoder's delay, and with a frame of silence for an "Info" tag.
"""
import argparse, pathlib, subprocess, sys, tempfile
import numpy as np

RATE, SECONDS = 48_000, 12
# What the game doesn't do, see "Audio formats" in docs/SPEC.md.
KNOWN = {"OGG Speex", "Opus 5.1", "WMA", "AAC in M4A", "AAC in MP4", "M4A named .mp3"}
TOOL = pathlib.Path(__file__).parent.parent / "target/release/examples/decode_raw"


def ffmpeg(*args):
    cmd = ["ffmpeg", "-y", "-loglevel", "error", *map(str, args)]
    return subprocess.run(cmd, capture_output=True, text=True)


def music(path):
    """Noise hits over two tones, different left and right."""
    rng = np.random.default_rng(1)
    t = np.arange(RATE * SECONDS) / RATE
    hits = np.zeros_like(t)
    for at in np.cumsum(rng.uniform(0.15, 0.6, 60)):
        i = int(at * RATE)
        n = min(4000, len(t) - i)
        if n > 0:
            hits[i : i + n] += rng.normal(0, 0.25, n) * np.exp(-np.arange(n) / 700)
    left = hits + 0.1 * np.sin(t * 440 * 2 * np.pi)
    right = hits * 0.7 + 0.1 * np.sin(t * 660 * 2 * np.pi)
    np.stack([left, right], 1).astype("<f4").tofile(path)


def make(d):
    """{name: file}"""
    src = d / "src.f32"
    music(src)
    raw = ["-f", "f32le", "-ar", RATE, "-ac", 2, "-i", src]
    files = {}

    def add(name, file, *opts):
        r = ffmpeg(*raw, *opts, d / file)
        if r.returncode:
            print(f"(ffmpeg can't make {name}: {r.stderr.strip().splitlines()[-1]})")
        else:
            files[name] = d / file

    def bytes_of(name, file, data):
        (d / file).write_bytes(data)
        files[name] = d / file

    for rate in [48000, 44100, 32000, 24000, 22050, 16000, 11025, 8000]:
        add(f"MP3 {rate} Hz", f"r{rate}.mp3", "-ar", rate, "-b:a", "64k" if rate < 30000 else "128k")
    add("MP3 mono", "mono.mp3", "-ac", 1)
    add("MP3 320k", "k320.mp3", "-b:a", "320k")
    add("MP3 VBR", "vbr.mp3", "-q:a", 4)
    add("MP3 no Xing header", "noxing.mp3", "-write_xing", 0)
    add("MP2", "x.mp2")
    mp3 = (d / "r44100.mp3").read_bytes()
    plain = (d / "noxing.mp3").read_bytes()
    size = 300_000
    syncsafe = bytes((size >> s) & 127 for s in (21, 14, 7, 0))
    bytes_of("MP3 with a big ID3 picture", "art.mp3", b"ID3\x03\0\0" + syncsafe + b"\0" * size + mp3)
    bytes_of("MP3 with ID3v1 and APE tags", "tags.mp3",
             mp3 + b"APETAGEX" + b"\xd0\x07\0\0" + b"\x20\0\0\0" + b"\0" * 16 + b"TAG" + b" " * 125)
    bytes_of("MP3 after 3000 empty bytes", "zeros.mp3", b"\0" * 3000 + plain)
    bytes_of("MP3 cut out of a longer one", "cut.mp3", plain[20_123:-777])
    bytes_of("MP3 with broken bytes", "broken.mp3", plain[:60_000] + b"\x55" * 900 + plain[60_900:])
    for codec in ["u8", "s16le", "s24le", "s32le", "f32le", "f64le", "alaw", "mulaw"]:
        add(f"WAV {codec}", f"{codec}.wav", "-c:a", f"pcm_{codec}")
    add("WAV mono 22050 Hz", "m22.wav", "-ar", 22050, "-ac", 1)
    add("WAV MS ADPCM", "ms.wav", "-c:a", "adpcm_ms")
    add("WAV IMA ADPCM", "ima.wav", "-c:a", "adpcm_ima_wav")
    add("WAV with MP3 inside", "mp3.wav", "-c:a", "libmp3lame")
    add("WAV 5.1", "six.wav", "-ac", 6)
    add("OGG Vorbis", "v.ogg", "-c:a", "libvorbis")
    add("OGG Vorbis mono 22050 Hz", "vm.ogg", "-c:a", "libvorbis", "-ar", 22050, "-ac", 1)
    add("OGG Vorbis 5.1", "v6.ogg", "-c:a", "libvorbis", "-ac", 6)
    add("OGA", "v.oga", "-c:a", "libvorbis")
    add("OGG FLAC", "fl.ogg", "-c:a", "flac")
    add("OGG Speex", "sp.ogg", "-c:a", "libspeex", "-ar", 32000, "-ac", 1)
    add("Opus", "o.opus", "-c:a", "libopus")
    add("Opus mono", "om.opus", "-c:a", "libopus", "-ac", 1)
    add("Opus 5.1", "o6.opus", "-c:a", "libopus", "-ac", 6)
    add("FLAC", "f.flac")
    add("FLAC 24 bit 96 kHz", "f24.flac", "-ar", 96000, "-sample_fmt", "s32")
    add("AAC in M4A", "a.m4a", "-c:a", "aac")
    add("ALAC in M4A", "al.m4a", "-c:a", "alac")
    add("AAC in MP4", "a.mp4", "-c:a", "aac")
    add("AAC (ADTS)", "a.aac", "-c:a", "aac")
    add("AIFF", "a.aiff")
    add("AIFF-C", "a.aifc", "-c:a", "pcm_f32be", "-f", "aiff")
    add("CAF", "a.caf", "-c:a", "pcm_s16le")
    add("WebM Opus", "w.webm", "-c:a", "libopus")
    add("MKA Vorbis", "w.mka", "-c:a", "libvorbis")
    add("WMA", "a.wma", "-c:a", "wmav2")
    # Files with the wrong extension are common in packs.
    for name, have, ext in [("MP3 named .ogg", "r44100.mp3", "ogg"), ("OGG named .mp3", "v.ogg", "mp3"),
                            ("WAV named .mp3", "s16le.wav", "mp3"), ("MP3 named .wav", "r44100.mp3", "wav"),
                            ("M4A named .mp3", "a.m4a", "mp3"), ("Opus named .ogg", "o.opus", "ogg"),
                            ("FLAC named .ogg", "f.flac", "ogg"), ("AAC named .mp3", "a.aac", "mp3")]:
        if (d / have).exists():
            bytes_of(name, f"wrong-{have}.{ext}", (d / have).read_bytes())
    return files


def as_stepmania(f):
    """(ffmpeg options, seconds of silence first) for how StepMania plays a file"""
    data = f.read_bytes()
    probe = ["ffprobe", "-v", "error", "-show_entries", "stream=codec_name,sample_rate:format=format_name",
             "-of", "default=nw=1:nk=1", f]
    said = subprocess.run(probe, capture_output=True, text=True).stdout.split()
    if "mp3" not in said:
        return [], 0
    rate = int(next(w for w in said if w.isdigit()))
    at = data.find(b"Info")
    info = 0 <= at and data[:at].count(b"LAME") == 0 and data[:at].rfind(b"\xff") >= at - 40
    return ["-flags2", "+skip_manual"], (1152 if rate >= 32000 else 576) / rate if info else 0


def late(ours, theirs):
    """Milliseconds our decode is behind, by where the two match best."""
    n = min(len(ours), len(theirs), RATE * 10)
    a, b = ours[:n], theirs[:n]
    size = 1 << (2 * n - 1).bit_length()
    c = np.fft.irfft(np.fft.rfft(a, size) * np.conj(np.fft.rfft(b, size)), size)
    k = int(np.argmax(c))
    return (k - size if k > size // 2 else k) * 1000 / RATE


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--keep", type=pathlib.Path, help="make the files here and leave them")
    args = ap.parse_args()
    d = args.keep or pathlib.Path(tempfile.mkdtemp())
    d.mkdir(parents=True, exist_ok=True)
    bad = 0
    for name, f in make(d).items():
        said = subprocess.run([TOOL, f], capture_output=True, text=True)
        said = (said.stdout + said.stderr).strip().replace(str(f), "the file")
        raw = pathlib.Path(f"{f}.raw")
        if not raw.exists():
            print(f"{'known' if name in KNOWN else 'NO   '} {name}: {said}")
            bad += name not in KNOWN
            continue
        opts, silence = as_stepmania(f)
        ffmpeg(*opts, "-i", f, "-vn", "-f", "f32le", "-ar", RATE, "-ac", 2, f"{f}.ff")
        a, b = (np.fromfile(p, "<f4").reshape(-1, 2)[:, 0] for p in (raw, f"{f}.ff"))
        b = np.concatenate([np.zeros(round(silence * RATE), "<f4"), b])
        # Each decoder loses another bit at the damage.
        upto = int(3.5 * RATE) if name == "MP3 with broken bytes" else None
        ms, missing = late(a[:upto], b[:upto]), (len(b) - len(a)) * 1000 / RATE
        ok = abs(ms) < 5 and abs(missing) < 60
        bad += not ok and name not in KNOWN
        print(f"{'ok   ' if ok else 'known' if name in KNOWN else 'WRONG'} {name}: {ms:+.1f} ms late, {missing:+.0f} ms missing at the end")
    print(f"{bad} not right")
    return bad > 0


sys.exit(main())
