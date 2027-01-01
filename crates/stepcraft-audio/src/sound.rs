//! Decoded sounds and the background loader.
//!
//! Every [`Sound`] is stereo, interleaved, at the output device's sample rate,
//! so the mixer never resamples anything while playing. A whole song stays in
//! memory, in 16 bits a sample: half of what `f32` takes (a three minute song
//! is 35 MB instead of 69), and what the files hold to begin with.

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

use symphonia::core::codecs::audio::well_known::{CODEC_ID_OPUS, CODEC_ID_VORBIS};
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::FORMAT_ID_MP3;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, Timestamp};

use crate::error::{AudioError, Result};
use crate::resample::{resample_interleaved, Resampler};

/// A fully decoded, stereo, interleaved sound at a fixed sample rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// In steps of `step`: the loudest sample is 32767, so one above 1.0
    /// (loud MP3s have them) isn't cut off.
    samples: Vec<i16>,
    step: f32,
    sample_rate: u32,
}

impl Sound {
    /// Wrap interleaved stereo samples. A trailing odd sample is dropped.
    pub fn from_stereo(samples: Vec<f32>, sample_rate: u32) -> Self {
        const MOST: f32 = i16::MAX as f32;
        let samples = &samples[..samples.len() & !1];
        let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let peak = if peak > 0.0 && peak.is_finite() {
            peak
        } else {
            1.0
        };
        let scale = MOST / peak;
        Self {
            samples: samples.iter().map(|s| (s * scale).round() as i16).collect(),
            step: peak / MOST,
            sample_rate,
        }
    }

    /// Build from interleaved samples with any channel count (mono is duplicated,
    /// more than two channels are folded down to stereo), resampled to `target_rate`.
    pub fn from_interleaved(samples: &[f32], channels: usize, rate: u32, target_rate: u32) -> Self {
        let mut stereo = to_stereo(samples, channels);
        if rate != target_rate {
            stereo = resample_interleaved(&stereo, 2, rate, target_rate);
        }
        Self::from_stereo(stereo, target_rate)
    }

    /// Decode a whole file (OGG Vorbis/Opus, MP3, FLAC, WAV, AIFF, M4A/AAC/ALAC,
    /// WebM/MKV, CAF, MP1/MP2) at `target_rate`. Blocking.
    pub fn decode_file(path: impl AsRef<Path>, target_rate: u32) -> Result<Self> {
        Self::decode_range(path, target_rate, 0.0, None)
    }

    /// Decode `length` seconds starting at `start` seconds (song-wheel previews).
    /// `length: None` decodes to the end. Blocking.
    pub fn decode_range(
        path: impl AsRef<Path>,
        target_rate: u32,
        start: f64,
        length: Option<f64>,
    ) -> Result<Self> {
        Self::decode_while(path.as_ref(), target_rate, start, length, || true)
    }

    /// [`decode_range`](Self::decode_range) for as long as `wanted` says so;
    /// after that, what there is.
    pub(crate) fn decode_while(
        path: &Path,
        target_rate: u32,
        start: f64,
        length: Option<f64>,
        wanted: impl Fn() -> bool,
    ) -> Result<Self> {
        // Never the whole song in `f32`: that takes four times the memory of
        // what is kept, and a computer with 1 GB hasn't got it.
        let mut out = Growing::default();
        let mut resampler: Option<Resampler> = None;
        let mut put = |f: &[f32]| out.push(f);
        decode_pieces(path, start.max(0.0), length, |piece, ch, rate| {
            resampler
                .get_or_insert_with(|| Resampler::new(2, rate, target_rate))
                .push(&to_stereo(piece, ch), &mut put);
            wanted()
        })?;
        if let Some(r) = resampler {
            r.finish(&mut put);
        }
        Ok(out.done(target_rate))
    }

    /// Exactly `length` seconds from `start`, with silence where the file has
    /// nothing (before 0, past its end). Decodes from the top of the file,
    /// so unlike [`decode_range`](Self::decode_range) it can't be an encoder
    /// delay off: for music played along with steps. Blocking.
    pub fn decode_clip(
        path: impl AsRef<Path>,
        target_rate: u32,
        start: f64,
        length: f64,
    ) -> Result<Self> {
        let length = length.max(0.0);
        let end = (start + length).max(0.0);
        // Only the clip is kept, not all before it.
        let mut clip: Vec<f32> = Vec::new();
        let mut at = 0i64;
        let (ch, rate) = decode_pieces(path.as_ref(), 0.0, Some(end), |piece, ch, rate| {
            let from = (start * f64::from(rate)).round() as i64;
            for f in piece.chunks_exact(ch) {
                if at >= from {
                    if clip.is_empty() {
                        // Before 0.
                        clip.resize((at - from) as usize * ch, 0.0);
                    }
                    clip.extend_from_slice(f);
                }
                at += 1;
            }
            true
        })?;
        clip.resize((length * f64::from(rate)).round() as usize * ch, 0.0);
        Ok(Self::from_interleaved(&clip, ch, rate, target_rate))
    }

    /// Interleaved stereo samples.
    pub fn samples(&self) -> impl ExactSizeIterator<Item = f32> + '_ {
        self.samples.iter().map(|s| f32::from(*s) * self.step)
    }

    /// Sample rate in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Number of stereo frames.
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    /// Length in seconds.
    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.sample_rate.max(1) as f64
    }

    /// The stereo frame at `index`, or silence outside the sound.
    #[inline]
    pub fn frame(&self, index: i64) -> (f32, f32) {
        if index < 0 {
            return (0.0, 0.0);
        }
        let i = index as usize * 2;
        match self.samples.get(i..i + 2) {
            Some(f) => (f32::from(f[0]) * self.step, f32::from(f[1]) * self.step),
            None => (0.0, 0.0),
        }
    }
}

/// A [`Sound`]'s samples while they come in, before the loudest is known.
pub(crate) struct Growing {
    samples: Vec<i16>,
    /// What 32767 stands for.
    peak: f32,
}

impl Default for Growing {
    fn default() -> Self {
        Self {
            samples: Vec::new(),
            peak: 1.0,
        }
    }
}

impl Growing {
    /// With room for this many samples.
    pub(crate) fn with_room(samples: usize) -> Self {
        Self {
            samples: Vec::with_capacity(samples),
            ..Self::default()
        }
    }

    /// What is there so far.
    pub(crate) fn samples(&self) -> impl Iterator<Item = f32> + '_ {
        let step = self.peak / f32::from(i16::MAX);
        self.samples.iter().map(move |s| f32::from(*s) * step)
    }

    pub(crate) fn push(&mut self, new: &[f32]) {
        const MOST: f32 = i16::MAX as f32;
        let loudest = new.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        if loudest > self.peak && loudest.is_finite() {
            // Louder than anything so far: a bit of room, so that this is rare.
            let peak = loudest * 1.05;
            let k = self.peak / peak;
            for s in &mut self.samples {
                *s = (f32::from(*s) * k).round() as i16;
            }
            self.peak = peak;
        }
        let scale = MOST / self.peak;
        self.samples
            .extend(new.iter().map(|s| (s * scale).round() as i16));
    }

    pub(crate) fn done(mut self, sample_rate: u32) -> Sound {
        self.samples.truncate(self.samples.len() & !1);
        self.samples.shrink_to_fit();
        Sound {
            samples: self.samples,
            step: self.peak / f32::from(i16::MAX),
            sample_rate,
        }
    }
}

/// Fold any channel layout to interleaved stereo.
fn to_stereo(samples: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        2 => samples.to_vec(),
        n => samples
            .chunks_exact(n)
            .flat_map(|f| {
                // Odd channels go left, even go right; centre-ish channels feed both.
                let (mut l, mut r) = (f[0], f[1]);
                for (i, s) in f.iter().enumerate().skip(2) {
                    if i % 2 == 0 {
                        l += s * 0.5;
                        r += s * 0.5;
                    } else {
                        l += s * 0.5;
                    }
                }
                [l, r]
            })
            .collect(),
    }
}

/// Decode to interleaved `f32` at the file's own rate, in pieces of a packet
/// or so: `out` gets the samples, the channels and the rate, and says whether
/// to go on. Returns the channels and the rate.
fn decode_pieces(
    path: &Path,
    start: f64,
    length: Option<f64>,
    mut out: impl FnMut(&[f32], usize, u32) -> bool,
) -> Result<(usize, u32)> {
    let err = |message: String| AudioError::Decode {
        path: path.to_path_buf(),
        message,
    };
    let io = |source| AudioError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut file = File::open(path).map_err(io)?;
    let inside = mp3_in_wav(&mut file).map_err(io)?;
    let silent = match &inside {
        Some(mp3) => silent_frame(&mut Cursor::new(mp3)),
        None => silent_frame(&mut file),
    }
    .map_err(io)?;
    file.rewind().map_err(io)?;
    let source: Box<dyn MediaSource> = match inside {
        Some(mp3) => Box::new(Cursor::new(mp3)),
        None => Box::new(file),
    };
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| err(e.to_string()))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| err("no audio track".into()))?;
    let track_id = track.id;
    let time_base = track.time_base;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| err("no audio codec parameters".into()))?;
    let mut decoder = PacketDecoder::new(params).map_err(err)?;
    // Charts are synced to how StepMania plays an MP3: with the encoder's
    // delay at the start (most players cut it), and with silence for a frame
    // that holds an "Info" or "VBRI" tag instead of music.
    let is_mp3 = format.format_info().format == FORMAT_ID_MP3;
    let silent = if is_mp3 { silent } else { 0 };
    // What to take off a timestamp to get the frame's place in the song.
    let pts_offset = if is_mp3 {
        -i64::from(track.delay.unwrap_or(0)) - silent as i64
    } else if decoder.is_opus() {
        // Opus timestamps count the encoder pre-skip, which is not part of the song.
        i64::from(track.delay.unwrap_or(0))
    } else {
        0
    };

    // Seek near the start for previews; fall back to decoding from 0 and skipping.
    let mut from_top = true;
    if start > 0.0 {
        // The reader counts an MP3's time without what goes before the music.
        let before = if is_mp3 {
            time_base
                .and_then(|tb| tb.calc_time(Timestamp::new(-pts_offset)))
                .map_or(0.0, |t| t.as_secs_f64())
        } else {
            0.0
        };
        if let Some(time) = Time::try_from_secs_f64(start - before).filter(|_| start > before) {
            from_top = format
                .seek(
                    SeekMode::Accurate,
                    SeekTo::Time {
                        time,
                        track_id: Some(track_id),
                    },
                )
                .is_err();
            decoder.reset();
        }
    }

    // What may still turn out to be padding at the end.
    let mut held: Vec<f32> = Vec::new();
    let mut scratch: Vec<f32> = Vec::new();
    let mut channels = 0usize;
    let mut rate = 0u32;
    // Number of frames still to drop before `start`, and frames still wanted.
    let mut skip: Option<u64> = None;
    let mut want: Option<u64> = None;
    // Frames at the end of `held` the container marks as padding. That only
    // counts at the end of the stream: FFmpeg's Ogg files have pages a few
    // hundred samples "short" in the middle of a song, and cutting there
    // makes the music run ahead of the steps, a little more each time.
    let mut padding = 0usize;

    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::ResetRequired) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(err(e.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }
        let pts_secs = time_base
            .and_then(|tb| tb.calc_time(Timestamp::new(packet.pts.get() - pts_offset)))
            .map(|t| t.as_secs_f64());
        let (ch, rt) = match decoder.decode(&packet, &mut scratch) {
            Ok(spec) => spec,
            // A corrupt packet is silent and takes its time, so the music
            // after it stays on the steps. MP3s cut out of a longer one start
            // with some.
            Err(SymError::DecodeError(_)) if channels > 0 => {
                scratch.clear();
                scratch.resize(packet.dur.get() as usize * channels, 0.0);
                (channels, rate)
            }
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(err(e.to_string())),
        };
        if scratch.is_empty() {
            continue;
        }
        if channels == 0 {
            channels = ch.max(1);
            rate = rt;
            // A negative first timestamp (Opus pre-skip) means those frames are dropped.
            let frames_to_skip = |t: f64| ((start - t).max(0.0) * rate as f64).round() as u64;
            skip = Some(if from_top && is_mp3 {
                let first = vec![0.0; silent * channels];
                scratch.splice(..0, first);
                frames_to_skip(0.0)
            } else if start <= 0.0 && pts_offset > 0 {
                // From the top, exactly the Opus pre-skip goes. The first
                // page's timestamp can be off by it in FFmpeg's files.
                pts_offset as u64
            } else {
                frames_to_skip(pts_secs.unwrap_or(0.0))
            });
            want = length.map(|l| (l.max(0.0) * rate as f64).round() as u64);
        }
        // Container-signalled end padding (Ogg end trim, e.g. Opus/Vorbis tails).
        let decoded = scratch.len() / channels;
        let trim_end = (packet.trim_end.get() as usize).min(decoded);
        padding = if trim_end == decoded {
            padding + decoded
        } else {
            trim_end
        };
        let mut frames = &scratch[..];
        if let Some(s) = skip.as_mut() {
            let n = (*s as usize).min(frames.len() / channels);
            frames = &frames[n * channels..];
            *s -= n as u64;
        }
        if let Some(w) = want.as_mut() {
            let n = (*w as usize).min(frames.len() / channels);
            padding = padding.saturating_sub(frames.len() / channels - n);
            frames = &frames[..n * channels];
            *w -= n as u64;
        }
        held.extend_from_slice(frames);
        if want == Some(0) {
            break;
        }
        let sure = held.len().saturating_sub(padding * channels);
        if sure > 0 {
            if !out(&held[..sure], channels, rate) {
                break;
            }
            held.drain(..sure);
        }
    }
    if channels == 0 {
        return Err(err("no audio decoded".into()));
    }
    // Cut at the wanted length, nothing of it is padding.
    if want == Some(0) {
        out(&held, channels, rate);
    }
    Ok((channels, rate))
}

/// The MP3 inside a WAV file (format 0x55), which is how some old packs hide one.
fn mp3_in_wav(file: &mut File) -> std::io::Result<Option<Vec<u8>>> {
    let mut head = Vec::new();
    file.rewind()?;
    file.take(64 * 1024).read_to_end(&mut head)?;
    if !head.starts_with(b"RIFF") || head.get(8..12) != Some(b"WAVE") {
        return Ok(None);
    }
    let (mut at, mut is_mp3) = (12, false);
    while let Some(chunk) = head.get(at..at + 8) {
        let size = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        let body = at + 8;
        match &chunk[..4] {
            b"fmt " => is_mp3 = head.get(body..body + 2) == Some(&[0x55, 0]),
            b"data" if is_mp3 => {
                let mut mp3 = Vec::new();
                file.seek(SeekFrom::Start(body as u64))?;
                file.take(u64::from(size)).read_to_end(&mut mp3)?;
                return Ok(Some(mp3));
            }
            b"data" => break,
            _ => {}
        }
        at = body.saturating_add(size as usize + (size & 1) as usize);
    }
    Ok(None)
}

/// How long the first frame of an MP3 is, in samples, if it holds an "Info" or
/// "VBRI" tag: the reader leaves those out, StepMania plays them as silence.
/// ("Xing" tags it leaves out too.)
fn silent_frame(file: &mut (impl Read + Seek)) -> std::io::Result<usize> {
    let mut at = 0u64;
    let mut buf = Vec::new();
    loop {
        file.seek(SeekFrom::Start(at))?;
        buf.clear();
        file.take(64 * 1024).read_to_end(&mut buf)?;
        match buf.get(..10) {
            Some(tag) if tag.starts_with(b"ID3") => {
                let size = tag[6..]
                    .iter()
                    .fold(0, |n, b| (n << 7) | u64::from(b & 0x7f));
                at += 10 + size + if tag[5] & 0x10 != 0 { 10 } else { 0 };
            }
            _ => break,
        }
    }
    let found = buf.windows(40).find_map(|f| {
        // Frame sync, then layer III.
        if f[0] != 0xff || f[1] & 0xe6 != 0xe2 {
            return None;
        }
        let (mpeg1, mono) = (f[1] & 0x18 == 0x18, f[3] >> 6 == 3);
        let tag = match (mpeg1, mono) {
            (true, false) => 36,
            (true, true) | (false, false) => 21,
            (false, true) => 13,
        };
        let silent = &f[tag..tag + 4] == b"Info" || &f[36..] == b"VBRI";
        silent.then_some(if mpeg1 { 1152 } else { 576 })
    });
    Ok(found.unwrap_or(0))
}

/// Either one of symphonia's decoders, or libopus for Opus streams (which
/// symphonia demuxes from Ogg, WebM and Matroska but cannot decode).
enum PacketDecoder {
    Symphonia {
        inner: Box<dyn AudioDecoder>,
        /// The next packet only prepares the one after it (Vorbis).
        warm_up: bool,
    },
    #[cfg(feature = "opus")]
    Opus(OpusDecoder),
}

impl PacketDecoder {
    fn new(params: &AudioCodecParameters) -> std::result::Result<Self, String> {
        #[cfg(feature = "opus")]
        if params.codec == CODEC_ID_OPUS {
            return OpusDecoder::new(params).map(Self::Opus);
        }
        // `decode_pieces` cuts the padding itself, once.
        let options = AudioDecoderOptions::default().gapless(false);
        symphonia::default::get_codecs()
            .make_audio_decoder(params, &options)
            .map(|inner| Self::Symphonia {
                inner,
                warm_up: params.codec == CODEC_ID_VORBIS,
            })
            .map_err(|e| e.to_string())
    }

    fn is_opus(&self) -> bool {
        #[cfg(feature = "opus")]
        if let Self::Opus(_) = self {
            return true;
        }
        false
    }

    fn reset(&mut self) {
        match self {
            Self::Symphonia { inner, warm_up } => {
                inner.reset();
                *warm_up = inner.codec_params().codec == CODEC_ID_VORBIS;
            }
            #[cfg(feature = "opus")]
            Self::Opus(d) => d.reset(),
        }
    }

    /// Decode one packet into `out` (interleaved). Returns (channels, rate).
    fn decode(
        &mut self,
        packet: &Packet,
        out: &mut Vec<f32>,
    ) -> std::result::Result<(usize, u32), SymError> {
        match self {
            Self::Symphonia { inner, warm_up } => {
                let buf = inner.decode(packet)?;
                let spec = (buf.spec().channels().count(), buf.spec().rate());
                if std::mem::take(warm_up) {
                    out.clear();
                    return Ok(spec);
                }
                out.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut out[..]);
                Ok(spec)
            }
            #[cfg(feature = "opus")]
            Self::Opus(d) => d.decode(&packet.data, out),
        }
    }
}

/// libopus decoding of mono and stereo Opus streams at 48 kHz.
#[cfg(feature = "opus")]
struct OpusDecoder {
    inner: opus::Decoder,
    channels: usize,
}

#[cfg(feature = "opus")]
impl OpusDecoder {
    /// The longest Opus packet is 120 ms.
    const MAX_FRAMES: usize = 5760;

    fn new(params: &AudioCodecParameters) -> std::result::Result<Self, String> {
        let channels = params
            .channels
            .as_ref()
            .map(|c| c.count())
            // OpusHead byte 9 is the channel count.
            .or_else(|| {
                params
                    .extra_data
                    .as_ref()
                    .and_then(|d| d.get(9))
                    .map(|&c| c as usize)
            })
            .unwrap_or(2);
        let layout = match channels {
            1 => opus::Channels::Mono,
            2 => opus::Channels::Stereo,
            n => {
                return Err(format!(
                    "Opus with {n} channels is not supported (mono or stereo only)"
                ))
            }
        };
        let inner = opus::Decoder::new(48_000, layout).map_err(|e| format!("opus: {e}"))?;
        Ok(Self { inner, channels })
    }

    fn reset(&mut self) {
        let _ = self.inner.reset_state();
    }

    fn decode(
        &mut self,
        data: &[u8],
        out: &mut Vec<f32>,
    ) -> std::result::Result<(usize, u32), SymError> {
        out.resize(Self::MAX_FRAMES * self.channels, 0.0);
        match self.inner.decode_float(data, out, false) {
            Ok(frames) => {
                out.truncate(frames * self.channels);
                Ok((self.channels, 48_000))
            }
            Err(_) => Err(SymError::DecodeError("opus: corrupt packet")),
        }
    }
}

/// A sound being decoded on a background thread.
///
/// Created by [`load_async`]. Poll with [`LoadHandle::try_take`] each frame, or
/// block with [`LoadHandle::wait`].
#[derive(Debug)]
pub struct LoadHandle {
    rx: mpsc::Receiver<Result<Sound>>,
    path: PathBuf,
}

impl LoadHandle {
    /// The file being loaded.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The finished sound if decoding is done, `None` while still working.
    /// After it returns `Some` once, later calls return `Some(Err(LoaderGone))`.
    pub fn try_take(&mut self) -> Option<Result<Arc<Sound>>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r.map(Arc::new)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(AudioError::LoaderGone)),
        }
    }

    /// Block until decoding is done.
    pub fn wait(self) -> Result<Arc<Sound>> {
        self.rx
            .recv()
            .map_err(|_| AudioError::LoaderGone)?
            .map(Arc::new)
    }
}

/// Runs `work` on a new decoder thread.
fn spawn_load(
    path: PathBuf,
    work: impl FnOnce(&Path) -> Result<Sound> + Send + 'static,
) -> LoadHandle {
    let (tx, rx) = mpsc::channel();
    let p = path.clone();
    let spawn = thread::Builder::new()
        .name("stepcraft-audio-decode".into())
        .spawn(move || {
            let _ = tx.send(work(&p));
        });
    if let Err(e) = spawn {
        log::error!("cannot spawn decoder thread: {e}");
    }
    LoadHandle { rx, path }
}

/// [`Sound::decode_clip`] on a background thread.
pub fn load_clip(
    path: impl Into<PathBuf>,
    target_rate: u32,
    start: f64,
    length: f64,
) -> LoadHandle {
    spawn_load(path.into(), move |p| {
        Sound::decode_clip(p, target_rate, start, length)
    })
}

/// [`Sound::time_stretched`] on a background thread.
pub fn stretch_async(sound: Arc<Sound>, music_rate: f64) -> LoadHandle {
    spawn_load(
        PathBuf::new(),
        move |_| Ok(sound.time_stretched(music_rate)),
    )
}

/// Decode a file (or a range of it, see [`Sound::decode_range`]) on a new
/// background thread, so the game never stalls while a song loads.
pub fn load_async(
    path: impl Into<PathBuf>,
    target_rate: u32,
    start: f64,
    length: Option<f64>,
) -> LoadHandle {
    load_async_at_rate(path, target_rate, start, length, 1.0)
}

/// [`load_async`], then time-stretched to play `music_rate` times as fast
/// with the pitch kept ([`Sound::time_stretched`]), still on the decoder
/// thread.
pub fn load_async_at_rate(
    path: impl Into<PathBuf>,
    target_rate: u32,
    start: f64,
    length: Option<f64>,
    music_rate: f64,
) -> LoadHandle {
    spawn_load(path.into(), move |p| {
        let sound = Sound::decode_range(p, target_rate, start, length)?;
        if (music_rate - 1.0).abs() <= 1e-6 {
            return Ok(sound);
        }
        let t = std::time::Instant::now();
        let stretched = sound.time_stretched(music_rate);
        log::info!(
            "music rate {music_rate:.2}: stretched {:.1} s of audio in {} ms",
            sound.duration(),
            t.elapsed().as_millis()
        );
        Ok(stretched)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Write a 16-bit PCM WAV file.
    pub(crate) fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[i16]) {
        let data_len = (samples.len() * 2) as u32;
        let mut f = File::create(path).unwrap();
        let block = channels * 2;
        f.write_all(b"RIFF").unwrap();
        f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&channels.to_le_bytes()).unwrap();
        f.write_all(&rate.to_le_bytes()).unwrap();
        f.write_all(&(rate * block as u32).to_le_bytes()).unwrap();
        f.write_all(&block.to_le_bytes()).unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_len.to_le_bytes()).unwrap();
        for s in samples {
            f.write_all(&s.to_le_bytes()).unwrap();
        }
    }

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("stepcraft-audio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn a_clip_is_exact_and_padded_with_silence() {
        let path = std::env::temp_dir().join(format!("stepcraft-clip-{}.wav", std::process::id()));
        // Two seconds at 1 kHz: each frame's value is its number.
        let ramp: Vec<i16> = (0..2000).collect();
        write_wav(&path, 1000, 1, &ramp);
        let clip = |start, length| Sound::decode_clip(&path, 1000, start, length).unwrap();
        let at = |s: &Sound, i| (s.frame(i).0 * 32768.0).round() as i32;
        let mid = clip(0.5, 1.0);
        assert_eq!(
            (mid.frames(), at(&mid, 0), at(&mid, 999)),
            (1000, 500, 1499)
        );
        let early = clip(-0.25, 1.0);
        assert_eq!((early.frames(), at(&early, 249)), (1000, 0));
        assert_eq!(at(&early, 251), 1);
        let late = clip(1.5, 1.0);
        assert_eq!(
            (late.frames(), at(&late, 499), at(&late, 500)),
            (1000, 1999, 0)
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn decodes_mono_wav_to_stereo() {
        let path = temp_path("mono.wav");
        // 0.5 s ramp at 22050 Hz mono.
        let samples: Vec<i16> = (0..11_025).map(|i| (i % 1000) as i16 * 16).collect();
        write_wav(&path, 22_050, 1, &samples);
        let sound = Sound::decode_file(&path, 22_050).unwrap();
        assert_eq!(sound.sample_rate(), 22_050);
        assert_eq!(sound.frames(), 11_025);
        let (l, r) = sound.frame(500);
        assert_eq!(l, r);
        assert!((l - 500.0 * 16.0 / 32768.0).abs() < 1e-4, "got {l}");
    }

    #[test]
    fn decodes_stereo_wav_with_resample() {
        let path = temp_path("stereo.wav");
        let mut samples = Vec::new();
        for _ in 0..44_100 {
            samples.push(8192i16);
            samples.push(-8192i16);
        }
        write_wav(&path, 44_100, 2, &samples);
        let sound = Sound::decode_file(&path, 48_000).unwrap();
        assert_eq!(sound.frames(), 48_000);
        assert!((sound.duration() - 1.0).abs() < 1e-6);
        let (l, r) = sound.frame(24_000);
        assert!(
            (l - 0.25).abs() < 0.01 && (r + 0.25).abs() < 0.01,
            "{l} {r}"
        );
    }

    #[test]
    fn decode_range_and_async_loader() {
        let path = temp_path("range.wav");
        // 1 s at 8 kHz mono, value encodes the time in tenths of a second.
        let samples: Vec<i16> = (0..8000).map(|i| (i / 800) as i16 * 1000).collect();
        write_wav(&path, 8000, 1, &samples);
        let sound = Sound::decode_range(&path, 8000, 0.5, Some(0.2)).unwrap();
        assert_eq!(sound.frames(), 1600);
        assert!((sound.frame(10).0 - 5000.0 / 32768.0).abs() < 1e-4);
        let mut h = load_async(&path, 8000, 0.0, None);
        let loaded = loop {
            if let Some(r) = h.try_take() {
                break r.unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert_eq!(loaded.frames(), 8000);
    }

    #[test]
    fn loud_parts_keep_their_level_and_the_quiet_ones_theirs() {
        let x: Vec<f32> = (0..40_000)
            .map(|i| (i as f32 * 0.01).sin() * if i < 20_000 { 0.4 } else { 1.7 })
            .collect();
        let mut g = Growing::default();
        x.chunks(1000).for_each(|c| g.push(c));
        let s = g.done(48_000);
        assert_eq!(s.frames(), 20_000);
        let off = s.samples().zip(&x).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0.0f32, f32::max) < 1e-4);
    }

    #[test]
    fn missing_file_is_io_error() {
        assert!(matches!(
            Sound::decode_file("/definitely/not/here.ogg", 48_000),
            Err(AudioError::Io { .. })
        ));
    }

    /// Ogg page CRC (polynomial 0x04c11db7, no reflection, zero init).
    #[cfg(feature = "opus")]
    fn ogg_crc(data: &[u8]) -> u32 {
        let mut crc = 0u32;
        for &b in data {
            crc ^= (b as u32) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04c1_1db7
                } else {
                    crc << 1
                };
            }
        }
        crc
    }

    /// One packet per Ogg page; `flags` 2 = first page, 4 = last page.
    #[cfg(feature = "opus")]
    fn ogg_page(out: &mut Vec<u8>, seq: u32, flags: u8, granule: i64, packet: &[u8]) {
        let start = out.len();
        out.extend_from_slice(b"OggS\0");
        out.push(flags);
        out.extend_from_slice(&granule.to_le_bytes());
        out.extend_from_slice(&0x5354_4550u32.to_le_bytes()); // serial
        out.extend_from_slice(&seq.to_le_bytes());
        out.extend_from_slice(&[0; 4]); // CRC, filled below
        let mut lacing = vec![255u8; packet.len() / 255];
        lacing.push((packet.len() % 255) as u8);
        out.push(lacing.len() as u8);
        out.extend_from_slice(&lacing);
        out.extend_from_slice(packet);
        let crc = ogg_crc(&out[start..]);
        out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
    }

    /// Encode `secs` of a stereo 440 Hz tone (left) and silence (right) to
    /// Ogg Opus with libopus, with `(page, samples)` in `off` stamped that much late.
    /// Returns the pre-skip.
    #[cfg(feature = "opus")]
    fn write_ogg_opus(path: &Path, secs: f64, off: &[(usize, i64)]) -> u16 {
        const FRAME: usize = 960; // 20 ms at 48 kHz
        let mut enc =
            opus::Encoder::new(48_000, opus::Channels::Stereo, opus::Application::Audio).unwrap();
        let pre_skip = enc.get_lookahead().unwrap() as u16;
        let valid = (secs * 48_000.0) as usize;
        let total = valid + pre_skip as usize;
        let packets = total.div_ceil(FRAME);
        let pcm: Vec<f32> = (0..packets * FRAME)
            .flat_map(|i| {
                let t = i as f32 / 48_000.0;
                [(t * 440.0 * std::f32::consts::TAU).sin() * 0.5, 0.0]
            })
            .collect();

        let mut head = b"OpusHead".to_vec();
        head.push(1);
        head.push(2);
        head.extend_from_slice(&pre_skip.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0]); // gain, mapping family 0
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&9u32.to_le_bytes());
        tags.extend_from_slice(b"stepcraft");
        tags.extend_from_slice(&0u32.to_le_bytes());

        let mut ogg = Vec::new();
        ogg_page(&mut ogg, 0, 2, 0, &head);
        ogg_page(&mut ogg, 1, 0, 0, &tags);
        for p in 0..packets {
            let data = enc
                .encode_vec_float(&pcm[p * FRAME * 2..(p + 1) * FRAME * 2], 4000)
                .unwrap();
            let last = p + 1 == packets;
            let late: i64 = off.iter().filter(|o| o.0 == p).map(|o| o.1).sum();
            let granule = if last { total } else { (p + 1) * FRAME } as i64 + late;
            ogg_page(
                &mut ogg,
                2 + p as u32,
                if last { 4 } else { 0 },
                granule,
                &data,
            );
        }
        std::fs::write(path, ogg).unwrap();
        pre_skip
    }

    #[cfg(feature = "opus")]
    #[test]
    fn decodes_ogg_opus() {
        let path = temp_path("tone.opus");
        let pre_skip = write_ogg_opus(&path, 1.0, &[]);
        assert!(pre_skip > 0);
        let sound = Sound::decode_file(&path, 48_000).unwrap();
        // Pre-skip dropped from the front, padding trimmed from the end.
        assert!(
            (sound.frames() as i64 - 48_000).abs() <= 2,
            "{} frames",
            sound.frames()
        );
        // Left is a 0.5 amplitude tone (RMS ~0.354), right is (near) silent.
        let mid: Vec<f32> = sound.samples().skip(20_000 * 2).take(10_000 * 2).collect();
        let rms = |ch: usize| {
            (mid.iter().skip(ch).step_by(2).map(|s| s * s).sum::<f32>() / 10_000.0).sqrt()
        };
        assert!((rms(0) - 0.354).abs() < 0.05, "left rms {}", rms(0));
        assert!(rms(1) < 0.05, "right rms {}", rms(1));
        // Previews seek into Opus too.
        let preview = Sound::decode_range(&path, 48_000, 0.5, Some(0.25)).unwrap();
        assert!((preview.frames() as i64 - 12_000).abs() <= 2);
    }

    /// Pages stamped a little off (FFmpeg writes them) don't cost any music
    /// or shift it; the end is still trimmed.
    #[cfg(feature = "opus")]
    #[test]
    fn pages_stamped_off_keep_every_sample() {
        let (plain, short) = (temp_path("plain.opus"), temp_path("short.opus"));
        write_ogg_opus(&plain, 2.0, &[]);
        write_ogg_opus(
            &short,
            2.0,
            &[(0, 488), (20, -400), (40, -400), (41, -400), (60, 300)],
        );
        let a = Sound::decode_file(&plain, 48_000).unwrap();
        let b = Sound::decode_file(&short, 48_000).unwrap();
        assert_eq!(a.frames(), b.frames());
        assert!(a == b);
    }

    #[test]
    fn finds_the_silent_frame_of_an_mp3() {
        // MPEG 1 and 2, layer III, stereo, after an ID3 tag of 300 bytes.
        let mp3 = |version: u8, tag: &[u8; 4], at: usize| {
            let mut f = b"ID3\x03\0\0\0\0\x02\x2c".to_vec();
            f.extend([0xff; 300]);
            f.extend([0xff, 0xe3 | version << 3, 0x90, 0]);
            f.resize(f.len() + at - 4, 0);
            f.extend(tag);
            f.resize(2000, 0);
            silent_frame(&mut Cursor::new(f)).unwrap()
        };
        assert_eq!(mp3(3, b"Info", 36), 1152);
        assert_eq!(mp3(2, b"Info", 21), 576);
        assert_eq!(mp3(3, b"VBRI", 36), 1152);
        assert_eq!(mp3(3, b"Xing", 36), 0);
        assert_eq!(silent_frame(&mut Cursor::new(b"RIFF")).unwrap(), 0);
    }

    /// Steps are synced to StepMania, which plays an MP3 from the encoder's
    /// delay on, and an "Info" frame as silence. Needs ffmpeg, as below.
    #[test]
    fn songs_start_when_stepmania_starts_them() {
        const DELAY: f64 = 1105.0 / 44_100.0;
        const INFO: f64 = 1152.0 / 44_100.0;
        let src = temp_path("click-src.wav");
        let mut samples = vec![0i16; 44_100 * 3];
        for (i, s) in samples[44_100..44_500].iter_mut().enumerate() {
            *s = if i / 20 % 2 == 0 { 20_000 } else { -20_000 };
        }
        write_wav(&src, 44_100, 1, &samples);
        for (name, late, opts) in [
            ("cbr.mp3", DELAY + INFO, &["-b:a", "128k"][..]),
            ("vbr.mp3", DELAY, &["-q:a", "2"]),
            ("plain.mp3", DELAY, &["-write_xing", "0"]),
            ("inside.wav", DELAY, &["-c:a", "libmp3lame"]),
            ("click.ogg", 0.0, &["-c:a", "libvorbis"]),
            ("click.flac", 0.0, &[]),
        ] {
            let out = temp_path(name);
            let made = std::process::Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(&src)
                .args(opts)
                .arg(&out)
                .status()
                .is_ok_and(|s| s.success());
            if !made {
                eprintln!("no ffmpeg that writes {name}: skipped");
                continue;
            }
            let click = |s: Sound| {
                let at = s.samples().step_by(2).position(|v| v.abs() > 0.3);
                at.unwrap_or_else(|| panic!("{name}: no click")) as f64 / 44_100.0
            };
            for start in [0.0, 0.01, 0.04, 0.5] {
                let s = Sound::decode_range(&out, 44_100, start, Some(2.0)).unwrap();
                let at = click(s) + start;
                assert!((at - 1.0 - late).abs() < 0.002, "{name} from {start}: {at}");
            }
            let clip = Sound::decode_clip(&out, 44_100, 0.5, 1.0).unwrap();
            assert!((click(clip) - 0.5 - late).abs() < 0.002, "{name}: clip");
        }
    }

    /// Other containers and codecs, encoded with ffmpeg when it is installed.
    /// Lengths allow for encoder padding: AAC in MP4 keeps its ~1024-frame
    /// priming because symphonia ignores the MP4 edit list (see SPEC).
    #[test]
    fn decodes_formats_made_by_ffmpeg() {
        let ffmpeg_ok = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !ffmpeg_ok {
            eprintln!("ffmpeg not found: skipping the AAC/ALAC/WebM/MKV/AIFF/CAF/MP2 checks");
            return;
        }
        let src = temp_path("ff-src.wav");
        let samples: Vec<i16> = (0..44_100 * 2)
            .map(|i| {
                (((i / 2) as f32 / 44_100.0 * 440.0 * std::f32::consts::TAU).sin() * 12_000.0)
                    as i16
            })
            .collect();
        write_wav(&src, 44_100, 2, &samples);
        let mut cases = vec![
            ("m4a", vec!["-c:a", "aac"]),
            ("alac.m4a", vec!["-c:a", "alac"]),
            ("aiff", vec![]),
            ("caf", vec!["-c:a", "pcm_s16le"]),
            ("mp2", vec!["-c:a", "mp2"]),
            ("adpcm.wav", vec!["-c:a", "adpcm_ms"]),
            ("mka", vec!["-c:a", "flac"]),
        ];
        if cfg!(feature = "opus") {
            cases.push(("webm", vec!["-c:a", "libopus"]));
            cases.push(("opus.mkv", vec!["-c:a", "libopus"]));
        }
        for (ext, codec) in cases {
            let out = temp_path(&format!("ff.{ext}"));
            let made = std::process::Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(&src)
                .args(&codec)
                .arg(&out)
                .status()
                .is_ok_and(|s| s.success());
            if !made {
                eprintln!("ffmpeg cannot write {ext}: skipped");
                continue;
            }
            let sound = Sound::decode_file(&out, 44_100).unwrap_or_else(|e| panic!("{ext}: {e}"));
            assert!(
                (sound.duration() - 1.0).abs() < 0.06,
                "{ext}: {} s",
                sound.duration()
            );
            let peak = sound.samples().fold(0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.2, "{ext}: peak {peak}");
        }
    }
}
