//! Reads the audio of a WAV file for the voice command and brings it to the format the TV is
//! told: PCM, 16-bit, mono, at the chosen sample rate.
//!
//! The file must be PCM with 16-bit samples, mono or stereo. Stereo is mixed to mono, and a sample
//! rate that differs from the chosen one by an integer factor is converted: down by averaging
//! each group of samples, up by linear interpolation. Anything else is refused with a message
//! that shows how to convert the file. No new dependency.
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

/// How to make a file the voice command accepts.
pub(crate) const CONVERT_HINT: &str = "create one with, for example,\n  \
    macOS:   say -o search.wav --data-format=LEI16@16000 \"YouTube\"\n  \
    ffmpeg:  ffmpeg -i in.m4a -ar 16000 -ac 1 -c:a pcm_s16le search.wav\n  \
    sox:     sox in.wav -r 16000 -c 1 -b 16 -e signed-integer search.wav";

const PCM: u16 = 1;

/// The audio of a WAV file: 16-bit samples, interleaved when there are two channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wav {
    /// Samples per second.
    pub rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// The samples, interleaved.
    pub samples: Vec<i16>,
}

/// Audio ready for the TV, and what was done to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prepared {
    /// 16-bit little-endian mono samples at the chosen rate.
    pub bytes: Vec<u8>,
    /// What the file was and what was done, for the report.
    pub note: String,
}

/// Reads a WAV file of PCM with 16-bit samples, mono or stereo.
///
/// # Errors
///
/// A message that says what is wrong with the file.
pub(crate) fn read(file: &[u8]) -> Result<Wav, String> {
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
                if encoding != PCM || bits != 16 || !(1..=2).contains(&channels) || rate == 0 {
                    let kind = if encoding == PCM {
                        "PCM"
                    } else {
                        "compressed, float or extensible"
                    };
                    return Err(format!(
                        "the WAV file is {kind}, {bits}-bit, {rate} Hz, {channels} channel(s); \
                         voice takes PCM, 16-bit, mono or stereo"
                    ));
                }
                let samples = body
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| i16::from_le_bytes(*pair))
                    .collect();
                return Ok(Wav {
                    rate,
                    channels,
                    samples,
                });
            }
            _ => {}
        }
        // Chunks are padded to an even length.
        let next = 8 + size + (size & 1);
        rest = rest.get(next..).unwrap_or_default();
    }
    Err("the WAV file has no audio data".to_owned())
}

/// Mixes interleaved stereo to mono by the average of the two channels; mono stays as it is.
pub(crate) fn to_mono(wav: &Wav) -> Vec<i16> {
    if wav.channels == 1 {
        return wav.samples.clone();
    }
    wav.samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[left, right]| {
            let mean = (i32::from(*left) + i32::from(*right)) / 2;
            // The mean of two i16 is an i16.
            i16::try_from(mean).unwrap_or_default()
        })
        .collect()
}

/// Converts mono samples from `from` Hz to `to` Hz when one is an integer multiple of the other:
/// down by the average of each group, up by linear interpolation.
///
/// # Errors
///
/// A message when the rates are not an integer factor apart.
pub(crate) fn resample(samples: &[i16], from: u32, to: u32) -> Result<Vec<i16>, String> {
    if from == to {
        return Ok(samples.to_vec());
    }
    if from > to && from.is_multiple_of(to) {
        let factor = (from / to) as usize;
        return Ok(samples
            .chunks(factor)
            .map(|group| {
                let sum: i64 = group.iter().copied().map(i64::from).sum();
                // The mean of i16 values is an i16; the length is at most `factor`.
                let len = i64::try_from(group.len()).unwrap_or(1);
                i16::try_from(sum / len).unwrap_or_default()
            })
            .collect());
    }
    if to > from && to.is_multiple_of(from) {
        let factor = i32::try_from(to / from).map_err(|_| "factor too large".to_owned())?;
        let mut out = Vec::with_capacity(samples.len() * factor.unsigned_abs() as usize);
        for (i, &sample) in samples.iter().enumerate() {
            let next = samples.get(i + 1).copied().unwrap_or(sample);
            let (a, b) = (i32::from(sample), i32::from(next));
            for step in 0..factor {
                // Between two i16 values, so an i16.
                out.push(i16::try_from(a + (b - a) * step / factor).unwrap_or_default());
            }
        }
        return Ok(out);
    }
    Err(format!(
        "the WAV file has {from} Hz, which is not an integer factor of {to} Hz"
    ))
}

/// Reads `file` and brings it to 16-bit mono at `rate` Hz.
///
/// # Errors
///
/// A message that says what is wrong with the file.
pub(crate) fn prepare(file: &[u8], rate: u32) -> Result<Prepared, String> {
    let wav = read(file)?;
    let mono = to_mono(&wav);
    let converted = resample(&mono, wav.rate, rate)?;
    let seconds = mono.len() as f64 / f64::from(wav.rate);
    let mut steps = Vec::new();
    if wav.channels == 2 {
        steps.push("mixed to mono".to_owned());
    }
    if wav.rate != rate {
        steps.push(format!("converted to {rate} Hz"));
    }
    let channels = if wav.channels == 1 { "mono" } else { "stereo" };
    let done = if steps.is_empty() {
        "used as it is".to_owned()
    } else {
        steps.join(", ")
    };
    Ok(Prepared {
        bytes: converted.iter().flat_map(|s| s.to_le_bytes()).collect(),
        note: format!(
            "{} Hz, {channels}, 16-bit, {seconds:.2} s; {done}",
            wav.rate
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV file, generated for the tests.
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

    fn bytes(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    /// 0.1 s of a 400 Hz tone at `rate`, 16-bit.
    fn tone(rate: u32) -> Vec<i16> {
        (0..rate / 10)
            .map(|i| {
                let phase = f64::from(i) * 400.0 * 2.0 * std::f64::consts::PI / f64::from(rate);
                // In range by construction.
                #[allow(clippy::cast_possible_truncation)]
                let sample = (phase.sin() * 8000.0) as i16;
                sample
            })
            .collect()
    }

    #[test]
    fn pcm_16_bit_mono_at_the_chosen_rate_is_used_as_it_is() {
        let samples = tone(16_000);
        let file = wav(1, 1, 16_000, 16, &bytes(&samples));
        let prepared = prepare(&file, 16_000).expect("accepted");
        assert_eq!(prepared.bytes, bytes(&samples));
        assert_eq!(
            prepared.note,
            "16000 Hz, mono, 16-bit, 0.10 s; used as it is"
        );
    }

    #[test]
    fn stereo_is_mixed_to_mono() {
        let file = wav(1, 2, 8_000, 16, &bytes(&[100, 300, -50, -150, 7, 8]));
        let prepared = prepare(&file, 8_000).expect("accepted");
        assert_eq!(prepared.bytes, bytes(&[200, -100, 7]));
        assert!(prepared.note.contains("stereo"), "{}", prepared.note);
        assert!(prepared.note.contains("mixed to mono"), "{}", prepared.note);
    }

    #[test]
    fn a_rate_an_integer_factor_apart_is_converted() {
        // Up by linear interpolation; the last sample is held.
        assert_eq!(
            resample(&[0, 100, 200], 8_000, 16_000),
            Ok(vec![0, 50, 100, 150, 200, 200])
        );
        assert_eq!(
            resample(&[0, 90], 16_000, 48_000),
            Ok(vec![0, 30, 60, 90, 90, 90])
        );
        // Down by the average of each group; a short last group too.
        assert_eq!(
            resample(&[10, 20, 30, 40, 50], 48_000, 24_000),
            Ok(vec![15, 35, 50])
        );
        // A tone keeps its length in time.
        let up = resample(&tone(8_000), 8_000, 16_000).expect("×2");
        assert_eq!(up.len(), tone(16_000).len());
        let down = resample(&tone(48_000), 48_000, 16_000).expect("÷3");
        assert_eq!(down.len(), tone(16_000).len());
        let file = wav(1, 1, 8_000, 16, &bytes(&tone(8_000)));
        let prepared = prepare(&file, 16_000).expect("accepted");
        assert_eq!(prepared.bytes.len(), 2 * 1_600);
        assert!(
            prepared.note.contains("converted to 16000 Hz"),
            "{}",
            prepared.note
        );
    }

    #[test]
    fn extreme_samples_do_not_overflow() {
        assert_eq!(
            resample(&[i16::MAX, i16::MIN], 8_000, 16_000),
            Ok(vec![i16::MAX, 0, i16::MIN, i16::MIN])
        );
        assert_eq!(resample(&[i16::MAX; 3], 24_000, 8_000), Ok(vec![i16::MAX]));
        let loud = Wav {
            rate: 8_000,
            channels: 2,
            samples: vec![i16::MIN, i16::MIN],
        };
        assert_eq!(to_mono(&loud), [i16::MIN]);
    }

    #[test]
    fn a_rate_without_an_integer_factor_is_refused() {
        for (from, to) in [(44_100, 16_000), (22_050, 16_000), (16_000, 24_000)] {
            let error = resample(&[0; 10], from, to).expect_err("refused");
            assert!(error.contains("not an integer factor"), "{error}");
        }
    }

    #[test]
    fn other_formats_are_refused() {
        let data = bytes(&tone(8_000));
        for (what, file) in [
            ("three channels", wav(1, 3, 8_000, 16, &data)),
            ("8-bit", wav(1, 1, 8_000, 8, &data)),
            ("24-bit", wav(1, 1, 8_000, 24, &data)),
            ("compressed (A-law)", wav(6, 1, 8_000, 8, &data)),
            ("float", wav(3, 1, 8_000, 32, &data)),
            ("extensible", wav(0xfffe, 1, 8_000, 16, &data)),
        ] {
            let error = prepare(&file, 16_000).expect_err(what);
            assert!(
                error.contains("voice takes PCM, 16-bit, mono or stereo"),
                "{what}: {error}"
            );
        }
    }

    #[test]
    fn a_truncated_or_foreign_file_is_refused() {
        let file = wav(1, 1, 8_000, 16, &bytes(&tone(8_000)));
        assert!(read(&file[..10]).is_err());
        assert!(
            read(&file[..30]).is_err(),
            "cut off inside the format chunk"
        );
        assert!(
            read(&file[..file.len() - 100]).is_err(),
            "cut off inside the data"
        );
        assert!(read(b"ID3\x04 not a wave file").is_err());
    }
}
