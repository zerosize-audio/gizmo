//! Reads the user's own WAV files for the ROM builder.

/// Longest recording kept, in samples.
const LIMIT: usize = 1 << 21;

/// Reads a PCM or float WAV file as mono audio at its own rate.
///
/// # Errors
///
/// Says in a few words what is wrong with the file.
pub fn read(bytes: &[u8]) -> Result<(Vec<f32>, u32), &'static str> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err("not a WAV file");
    }
    let (mut format, mut data) = (None, None);
    let mut rest = &bytes[12..];
    while let Some((head, tail)) = rest.split_first_chunk::<8>() {
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = &tail[..len.min(tail.len())];
        match &head[..4] {
            b"fmt " => format = Some(body),
            b"data" => data = Some(body),
            _ => {}
        }
        rest = tail.get(len + len % 2..).unwrap_or_default();
    }
    let f = format.filter(|f| f.len() >= 16).ok_or("no format chunk")?;
    let data = data.ok_or("no audio data")?;
    let word = |i: usize| u16::from_le_bytes([f[i], f[i + 1]]);
    let kind = match word(0) {
        // WAVE_FORMAT_EXTENSIBLE keeps the real format in its GUID.
        0xFFFE if f.len() >= 26 => word(24),
        k => k,
    };
    let (channels, bits) = (usize::from(word(2)), usize::from(word(14)));
    let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
    if channels == 0 || !(4000..=768_000).contains(&rate) {
        return Err("unusable format");
    }
    let sample: fn(&[u8]) -> f32 = match (kind, bits) {
        (1, 8) => |b| (f32::from(b[0]) - 128.0) / 128.0,
        (1, 16) => |b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0,
        (1, 24) => |b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        (1, 32) => |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        (3, 32) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => return Err("unsupported sample format"),
    };
    let size = bits / 8;
    let audio: Vec<f32> = data
        .chunks_exact(size * channels)
        .take(LIMIT)
        .map(|frame| frame.chunks_exact(size).map(sample).sum::<f32>() / channels as f32)
        .map(|x| {
            if x.is_finite() {
                x.clamp(-8.0, 8.0)
            } else {
                0.0
            }
        })
        .collect();
    if audio.is_empty() {
        return Err("no audio data");
    }
    Ok((audio, rate))
}

/// A mono file with 16 bits a sample.
#[must_use]
pub fn write(audio: &[i16], rate: u32) -> Vec<u8> {
    let len = 2 * audio.len() as u32;
    let mut f = Vec::with_capacity(44 + 2 * audio.len());
    f.extend(b"RIFF");
    f.extend((36 + len).to_le_bytes());
    f.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    f.extend(rate.to_le_bytes());
    f.extend((2 * rate).to_le_bytes());
    f.extend(b"\x02\0\x10\0data");
    f.extend(len.to_le_bytes());
    f.extend(audio.iter().flat_map(|x| x.to_le_bytes()));
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: u16, bits: u16, channels: u16, data: &[u8]) -> Vec<u8> {
        let mut f = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        f.extend(kind.to_le_bytes());
        f.extend(channels.to_le_bytes());
        f.extend(48_000u32.to_le_bytes());
        f.extend([0; 6]);
        f.extend(bits.to_le_bytes());
        f.extend(b"data");
        f.extend((data.len() as u32).to_le_bytes());
        f.extend(data);
        f
    }

    #[test]
    fn reads_every_supported_format() {
        let half = [
            file(1, 8, 1, &[192]),
            file(1, 16, 1, &0x4000i16.to_le_bytes()),
            file(1, 24, 1, &[0, 0, 0x40]),
            file(1, 32, 1, &0x4000_0000i32.to_le_bytes()),
            file(3, 32, 1, &0.5f32.to_le_bytes()),
            // Two channels are averaged.
            file(
                3,
                32,
                2,
                &[0.25f32.to_le_bytes(), 0.75f32.to_le_bytes()].concat(),
            ),
        ];
        for f in half {
            assert_eq!(read(&f), Ok((vec![0.5], 48_000)));
        }
    }

    #[test]
    fn a_written_file_comes_back() {
        let audio = [0, i16::MIN, 16_384];
        assert_eq!(
            read(&write(&audio, 44_100)),
            Ok((vec![0.0, -1.0, 0.5], 44_100))
        );
    }

    #[test]
    fn refuses_damaged_files() {
        assert!(read(b"").is_err());
        assert!(read(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(read(&file(1, 12, 1, &[0; 8])).is_err());
        assert!(read(&file(1, 16, 1, &[])).is_err());
        let whole = file(1, 16, 1, &[1; 64]);
        for cut in 0..whole.len() {
            let _ = read(&whole[..cut]);
        }
    }
}
