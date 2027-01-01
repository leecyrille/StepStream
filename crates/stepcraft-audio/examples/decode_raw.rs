//! Decodes sound files the way a song is, to raw 32-bit float stereo at
//! 48 kHz beside each (`<file>.raw`), to compare with another decoder.
//! `scripts/check-audio-formats.py` runs it.

fn main() {
    for path in std::env::args().skip(1) {
        match stepcraft_audio::Sound::decode_file(&path, 48_000) {
            Ok(sound) => {
                let raw: Vec<u8> = sound.samples().flat_map(f32::to_le_bytes).collect();
                std::fs::write(format!("{path}.raw"), raw).expect("the folder can be written");
            }
            Err(e) => println!("{e}"),
        }
    }
}
