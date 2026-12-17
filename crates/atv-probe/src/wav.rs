//! Reads the audio of a WAV file for the voice command: PCM, 16-bit, 8 kHz, mono only, the format
//! the voice-assistant entity of the driver states. No conversion: another format is refused with
//! a message that shows how to convert the file.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

/// How to make a file the voice command accepts.
pub(crate) const CONVERT_HINT: &str = "create one with, for example,\n  \
    macOS:   say -o search.wav --data-format=LEI16@8000 \"YouTube\"\n  \
    ffmpeg:  ffmpeg -i in.m4a -ar 8000 -ac 1 -c:a pcm_s16le search.wav\n  \
    sox:     sox in.wav -r 8000 -c 1 -b 16 -e signed-integer search.wav";

const PCM: u16 = 1;

/// Returns the samples of a WAV file of PCM, 16-bit, 8 kHz, mono: the bytes of its data chunk.
///
/// # Errors
///
/// A message that says what is wrong with the file.
pub(crate) fn samples(file: &[u8]) -> Result<&[u8], String> {
    if file.len() < 12 || &file[0..4] != b"RIFF" || &file[8..12] != b"WAVE" {
        return Err("not a WAV file (no RIFF/WAVE header)".to_owned());
    }
    let mut format = None;
    let mut rest = &file[12..];
    while rest.len() >= 8 {
        let id = &rest[0..4];
        let size = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        let body = rest.get(8..8 + size).ok_or_else(|| {
            format!(
                "the WAV file is cut off inside its {:?} chunk",
                String::from_utf8_lossy(id)
            )
        })?;
        match id {
            b"fmt " => {
                if body.len() < 16 {
                    return Err("the format chunk of the WAV file is too short".to_owned());
                }
                let word = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
                let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                format = Some((word(0), word(2), rate, word(14)));
            }
            b"data" => {
                let Some((encoding, channels, rate, bits)) = format else {
                    return Err("the WAV file has its data before its format".to_owned());
                };
                if (encoding, channels, rate, bits) != (PCM, 1, 8000, 16) {
                    let kind = if encoding == PCM {
                        "PCM"
                    } else {
                        "compressed or float"
                    };
                    return Err(format!(
                        "the WAV file is {kind}, {bits}-bit, {rate} Hz, {channels} channel(s); \
                         the TV takes PCM, 16-bit, 8000 Hz, mono"
                    ));
                }
                return Ok(body);
            }
            _ => {}
        }
        // Chunks are padded to an even length.
        let next = 8 + size + (size & 1);
        rest = rest.get(next..).unwrap_or_default();
    }
    Err("the WAV file has no audio data".to_owned())
}

#[cfg(test)]
mod tests {
    use super::samples;

    /// A WAV file with one tone, generated for the tests.
    fn wav(encoding: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&encoding.to_le_bytes());
        fmt.extend_from_slice(&channels.to_le_bytes());
        fmt.extend_from_slice(&rate.to_le_bytes());
        let block = channels * bits / 8;
        fmt.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
        fmt.extend_from_slice(&block.to_le_bytes());
        fmt.extend_from_slice(&bits.to_le_bytes());
        let mut body = b"WAVE".to_vec();
        for (id, chunk) in [
            (b"fmt ", fmt.as_slice()),
            (b"LIST", b"xx".as_slice()),
            (b"data", data),
        ] {
            body.extend_from_slice(id);
            body.extend_from_slice(&u32::try_from(chunk.len()).expect("small").to_le_bytes());
            body.extend_from_slice(chunk);
            if chunk.len() % 2 == 1 {
                body.push(0);
            }
        }
        let mut file = b"RIFF".to_vec();
        file.extend_from_slice(&u32::try_from(body.len()).expect("small").to_le_bytes());
        file.extend_from_slice(&body);
        file
    }

    /// 0.1 s of a 400 Hz tone, 16-bit little-endian.
    fn tone() -> Vec<u8> {
        (0..800u32)
            .flat_map(|i| {
                let phase = f64::from(i) * 400.0 * 2.0 * std::f64::consts::PI / 8000.0;
                // In range by construction.
                #[allow(clippy::cast_possible_truncation)]
                let sample = (phase.sin() * 8000.0) as i16;
                sample.to_le_bytes()
            })
            .collect()
    }

    #[test]
    fn pcm_16_bit_8_khz_mono_is_accepted() {
        let data = tone();
        let file = wav(1, 1, 8000, 16, &data);
        assert_eq!(samples(&file), Ok(data.as_slice()));
    }

    #[test]
    fn other_formats_are_refused() {
        let data = tone();
        for (what, file) in [
            ("stereo", wav(1, 2, 8000, 16, &data)),
            ("16 kHz", wav(1, 1, 16000, 16, &data)),
            ("8-bit", wav(1, 1, 8000, 8, &data)),
            ("compressed (A-law)", wav(6, 1, 8000, 8, &data)),
            ("float", wav(3, 1, 8000, 32, &data)),
        ] {
            let error = samples(&file).expect_err(what);
            assert!(
                error.contains("the TV takes PCM, 16-bit, 8000 Hz, mono"),
                "{what}: {error}"
            );
        }
    }

    #[test]
    fn a_truncated_or_foreign_file_is_refused() {
        let file = wav(1, 1, 8000, 16, &tone());
        assert!(samples(&file[..10]).is_err());
        assert!(
            samples(&file[..30]).is_err(),
            "cut off inside the format chunk"
        );
        assert!(
            samples(&file[..file.len() - 100]).is_err(),
            "cut off inside the data"
        );
        assert!(samples(b"ID3\x04 not a wave file").is_err());
    }
}
