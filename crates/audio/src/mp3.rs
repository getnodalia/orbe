// SPDX-License-Identifier: MIT
//! MP3 (MPEG audio layers I to III), through the `nanomp3` crate.

use crate::{AudioError, Sound, MAX_FRAMES};
use nanomp3::SliceReader;

/// Samples taken from the decoder at a time.
const BLOCK: usize = 4096;

/// Whether the file starts like MPEG audio: an ID3 tag or a frame header.
pub fn looks_like(data: &[u8]) -> bool {
    data.starts_with(b"ID3") || matches!(data.get(..2), Some(&[0xff, b]) if b & 0xe0 == 0xe0)
}

/// Decodes a whole file.
pub fn decode(data: &[u8]) -> Result<Sound, AudioError> {
    let broken = |_| AudioError::Malformed("not readable MPEG audio");
    let mut reader = SliceReader::<f32>::new(data);
    let channels = reader
        .channels()
        .ok_or(AudioError::Malformed("no MPEG audio in the file"))?;
    let rate = reader.sample_rate();
    let width = usize::from(channels.num());
    let limit = MAX_FRAMES.saturating_mul(width);
    let mut samples = Vec::new();
    let mut block = [0f32; BLOCK];
    loop {
        let n = reader.read(&mut block).map_err(broken)?;
        if n == 0 {
            break;
        }
        if samples.len().saturating_add(n) > limit {
            return Err(AudioError::TooLong);
        }
        samples.extend_from_slice(block.get(..n).unwrap_or_default());
    }
    if samples.is_empty() {
        return Err(AudioError::Malformed("no MPEG audio in the file"));
    }
    Sound::new(rate, channels.num(), samples)
        .ok_or(AudioError::Unsupported("this kind of MPEG audio"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tenth of a second of a 440 Hz tone, mono at 22050 Hz, written by LAME.
    const TONE: [u8; 697] = [
        73, 68, 51, 4, 0, 0, 0, 0, 0, 35, 84, 83, 83, 69, 0, 0, 0, 15, 0, 0, 3, 76, 97, 118, 102,
        54, 48, 46, 49, 54, 46, 49, 48, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 243, 112, 192, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 73, 110, 102, 111, 0, 0, 0, 15, 0, 0, 0, 6, 0, 0, 2, 140, 0, 102,
        102, 102, 102, 102, 102, 102, 102, 102, 102, 102, 102, 102, 102, 102, 102, 133, 133, 133,
        133, 133, 133, 133, 133, 133, 133, 133, 133, 133, 133, 133, 133, 133, 163, 163, 163, 163,
        163, 163, 163, 163, 163, 163, 163, 163, 163, 163, 163, 163, 194, 194, 194, 194, 194, 194,
        194, 194, 194, 194, 194, 194, 194, 194, 194, 194, 194, 225, 225, 225, 225, 225, 225, 225,
        225, 225, 225, 225, 225, 225, 225, 225, 225, 225, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0, 76, 97, 118, 99, 54, 48, 46, 51, 49, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 36, 2, 163, 0, 0, 0, 0, 0, 0, 2, 140, 82, 77, 189, 26, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 243, 48, 196, 0, 14, 96, 94, 140, 95, 79, 24, 0,
        1, 167, 219, 110, 0, 87, 167, 208, 244, 61, 15, 87, 199, 128, 172, 52, 200, 56, 133, 131,
        156, 36, 98, 102, 92, 212, 111, 226, 82, 143, 34, 2, 1, 136, 62, 31, 63, 148, 229, 207,
        242, 142, 156, 233, 243, 156, 191, 156, 229, 252, 231, 79, 187, 40, 9, 131, 225, 245, 70,
        226, 209, 105, 89, 123, 0, 255, 243, 50, 196, 7, 16, 144, 218, 128, 1, 156, 128, 0, 152,
        156, 80, 96, 102, 203, 88, 50, 16, 144, 160, 24, 98, 8, 97, 161, 192, 198, 7, 4, 11, 77,
        150, 225, 143, 65, 78, 200, 142, 68, 162, 33, 95, 200, 112, 231, 14, 119, 229, 18, 116,
        138, 153, 127, 151, 139, 200, 162, 99, 242, 192, 208, 148, 37, 252, 26, 18, 157, 6, 149,
        198, 133, 174, 187, 36, 128, 255, 243, 48, 196, 6, 14, 240, 90, 44, 1, 222, 0, 0, 4, 96,
        74, 5, 134, 5, 226, 136, 96, 218, 30, 70, 31, 160, 176, 97, 114, 60, 134, 88, 100, 172,
        127, 194, 187, 38, 92, 4, 90, 68, 57, 134, 2, 160, 24, 96, 106, 7, 193, 0, 94, 96, 16, 0,
        101, 222, 105, 108, 151, 159, 255, 255, 255, 169, 127, 231, 152, 98, 228, 68, 67, 0, 76, 2,
        211, 255, 243, 50, 196, 11, 17, 56, 90, 36, 1, 95, 16, 0, 0, 112, 24, 211, 0, 188, 17, 83,
        6, 4, 18, 147, 7, 88, 43, 35, 12, 48, 21, 195, 78, 224, 64, 3, 12, 132, 27, 51, 0, 152, 12,
        195, 2, 48, 5, 163, 1, 136, 4, 98, 64, 5, 85, 137, 209, 81, 149, 209, 73, 255, 255, 209,
        255, 169, 255, 255, 255, 214, 219, 193, 109, 170, 33, 104, 208, 114, 255, 243, 48, 196, 8,
        15, 200, 246, 136, 1, 155, 104, 0, 145, 49, 26, 39, 28, 204, 77, 204, 0, 40, 207, 30, 65,
        83, 142, 56, 183, 10, 255, 53, 96, 114, 96, 110, 111, 76, 9, 32, 184, 141, 221, 238, 38,
        67, 212, 165, 239, 199, 177, 117, 34, 247, 254, 98, 145, 144, 75, 248, 84, 68, 44, 207,
        245, 138, 11, 85, 24, 168, 5, 49, 164, 117, 71, 63, 78, 255, 243, 48, 196, 9, 12, 88, 114,
        96, 21, 207, 16, 2, 150, 193, 188, 17, 226, 227, 17, 137, 92, 205, 182, 19, 148, 209, 140,
        194, 173, 101, 165, 183, 5, 90, 40, 74, 227, 192, 169, 231, 86, 27, 235, 243, 189, 127,
        255, 255, 191, 150, 243, 221, 42, 76, 65, 77, 69, 51, 46, 49, 48, 48, 170, 170, 170, 170,
        170, 170, 170, 170, 170, 170, 170, 170, 170, 170, 170,
    ];

    #[test]
    fn a_tone_is_read_with_its_rate_and_length() {
        let sound = Sound::decode(&TONE).unwrap();
        assert_eq!((sound.sample_rate(), sound.channels()), (22050, 1));
        let loud = (0..2000)
            .map(|i| sound.frame(i).0.abs())
            .fold(0.0, f32::max);
        assert!(loud > 0.1 && loud <= 1.0, "{loud}");
    }

    #[test]
    fn a_cut_or_wrong_file_is_an_error_not_a_crash() {
        for n in 0..TONE.len() {
            let _ = decode(&TONE[..n]);
        }
        assert!(decode(b"ID3 and nothing else").is_err());
        assert!(decode(&[0xff, 0xfb, 0, 0]).is_err());
    }
}
