//! Reads the operating system file the user supplies.
//!
//! Ensoniq distributed Fizmo OS updates as a Standard MIDI File whose SysEx
//! events carry the flash image. This unpacks that file (or a `.zip` holding
//! it, or an already unpacked 1 MB image) and verifies every block checksum.

use std::fmt;
use std::io::{Cursor, Read};

use crate::machine::{FLASH_SIZE, OS_START};

/// Part of the flash that holds the user's presets, sounds and settings. The
/// operating system file leaves it blank.
pub const USER_AREA: std::ops::Range<usize> = 0xC_0000..FLASH_SIZE;

/// `0F` Ensoniq, `11` product family, `01` Fizmo, `00` device.
const HEADER: [u8; 4] = [0x0F, 0x11, 0x01, 0x00];
const DATA: u8 = 0x17;
/// Largest file worth reading out of an archive.
const MAX_ENTRY: u64 = 8 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OsError {
    /// Neither a MIDI file, an archive nor a flash image.
    Unrecognised,
    /// The archive could not be read.
    Archive(String),
    /// The archive holds no Fizmo OS file.
    NotInArchive,
    /// The MIDI file ends early or is malformed.
    Truncated,
    /// The MIDI file carries no Fizmo flash blocks.
    NoBlocks,
    /// A block does not match its checksum.
    Checksum { address: u32 },
    /// A block lies outside the flash device.
    Range { address: u32 },
}

impl fmt::Display for OsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unrecognised => write!(
                f,
                "not a Fizmo OS file (expected the .mid update, a .zip of it, or a 1 MB image)"
            ),
            Self::Archive(e) => write!(f, "cannot read the archive: {e}"),
            Self::NotInArchive => write!(f, "the archive contains no Fizmo OS file"),
            Self::Truncated => write!(f, "the MIDI file is damaged or incomplete"),
            Self::NoBlocks => write!(f, "the MIDI file carries no Fizmo OS data"),
            Self::Checksum { address } => {
                write!(f, "checksum mismatch in the block at {address:#07x}")
            }
            Self::Range { address } => write!(f, "block address {address:#x} is outside the flash"),
        }
    }
}

impl std::error::Error for OsError {}

/// Unpacks an OS file into a 1 MB flash image. The boot sector is left blank.
///
/// # Errors
/// Returns an [`OsError`] when the file is not a complete, intact Fizmo OS.
pub fn load(bytes: &[u8]) -> Result<Box<[u8]>, OsError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return from_zip(bytes);
    }
    if bytes.starts_with(b"MThd") {
        return from_midi(bytes);
    }
    if bytes.len() == FLASH_SIZE && looks_like_os(bytes) {
        return Ok(bytes.into());
    }
    Err(OsError::Unrecognised)
}

/// The entry vector at 0x4004 must point into the image.
fn looks_like_os(image: &[u8]) -> bool {
    let entry = u32::from_be_bytes([
        image[OS_START + 4],
        image[OS_START + 5],
        image[OS_START + 6],
        image[OS_START + 7],
    ]);
    (OS_START as u32..FLASH_SIZE as u32).contains(&entry) && entry & 1 == 0
}

fn from_zip(bytes: &[u8]) -> Result<Box<[u8]>, OsError> {
    let bad = |e: zip::result::ZipError| OsError::Archive(e.to_string());
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    let mut failure = OsError::NotInArchive;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(bad)?;
        if entry.is_dir() || entry.size() > MAX_ENTRY {
            continue;
        }
        let mut data = Vec::new();
        entry
            .take(MAX_ENTRY)
            .read_to_end(&mut data)
            .map_err(|e| OsError::Archive(e.to_string()))?;
        if data.starts_with(b"PK") {
            continue;
        }
        match load(&data) {
            Ok(image) => return Ok(image),
            Err(OsError::Unrecognised) => {}
            Err(e) => failure = e,
        }
    }
    Err(failure)
}

/// Cursor over a MIDI file; every read is bounds-checked.
struct Smf<'a>(&'a [u8]);

impl<'a> Smf<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], OsError> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(OsError::Truncated)?;
        self.0 = rest;
        Ok(head)
    }

    fn byte(&mut self) -> Result<u8, OsError> {
        self.take(1).map(|b| b[0])
    }

    fn long(&mut self) -> Result<usize, OsError> {
        self.take(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }

    fn varlen(&mut self) -> Result<usize, OsError> {
        let mut v = 0;
        for _ in 0..4 {
            let b = self.byte()?;
            v = v << 7 | usize::from(b & 0x7F);
            if b < 0x80 {
                return Ok(v);
            }
        }
        Err(OsError::Truncated)
    }
}

fn from_midi(bytes: &[u8]) -> Result<Box<[u8]>, OsError> {
    let mut image = vec![0xFF; FLASH_SIZE].into_boxed_slice();
    let mut blocks = 0;
    let mut file = Smf(bytes);
    while !file.0.is_empty() {
        let track = file.take(4)? == b"MTrk";
        let len = file.long()?;
        let mut t = Smf(file.take(len)?);
        let mut running = 0;
        while track && !t.0.is_empty() {
            t.varlen()?;
            if t.0.first().is_some_and(|b| b & 0x80 != 0) {
                running = t.byte()?;
            }
            match running {
                0xFF => {
                    t.byte()?;
                    let n = t.varlen()?;
                    t.take(n)?;
                }
                0xF0 | 0xF7 => {
                    let n = t.varlen()?;
                    let msg = t.take(n)?;
                    if let Some(body) = msg.strip_prefix(&HEADER)
                        && let Some((&DATA, body)) = body.split_first()
                    {
                        write_block(&mut image, body)?;
                        blocks += 1;
                    }
                }
                0xC0..=0xDF => drop(t.take(1)?),
                0x80.. => drop(t.take(2)?),
                _ => return Err(OsError::Truncated),
            }
        }
    }
    if blocks > 0 && looks_like_os(&image) {
        Ok(image)
    } else {
        Err(OsError::NoBlocks)
    }
}

/// Block layout: address, length (5 x 7 bits each, low bits first), data as an
/// LSB-first 7-bit stream, 32-bit byte sum in the same 5-byte form, `F7`.
fn write_block(image: &mut [u8], body: &[u8]) -> Result<(), OsError> {
    let number = |b: &[u8]| {
        b.iter()
            .rev()
            .fold(0u64, |v, &x| v << 7 | u64::from(x & 0x7F)) as u32
    };
    let body = body.strip_suffix(&[0xF7]).unwrap_or(body);
    if body.len() < 15 {
        return Err(OsError::Truncated);
    }
    let (address, length) = (number(&body[..5]), number(&body[5..10]) as usize);
    let (data, sum) = body[10..].split_at(body.len() - 15);
    if data.len() * 7 / 8 < length {
        return Err(OsError::Truncated);
    }
    let start = address as usize;
    let target = start
        .checked_add(length)
        .filter(|_| start >= OS_START)
        .and_then(|end| image.get_mut(start..end))
        .ok_or(OsError::Range { address })?;
    let (mut acc, mut bits, mut total) = (0u32, 0, 0u32);
    let mut packed = data.iter();
    for out in target {
        while bits < 8 {
            acc |= u32::from(packed.next().map_or(0, |b| b & 0x7F)) << bits;
            bits += 7;
        }
        *out = acc as u8;
        total = total.wrapping_add(u32::from(*out));
        acc >>= 8;
        bits -= 8;
    }
    if total == number(sum) {
        Ok(())
    } else {
        Err(OsError::Checksum { address })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seven(mut v: u32) -> Vec<u8> {
        (0..5)
            .map(|_| {
                let b = v as u8 & 0x7F;
                v >>= 7;
                b
            })
            .collect()
    }

    /// Builds a MIDI file with one block, as the vendor's packer would.
    fn midi(address: u32, data: &[u8], sum_error: u32) -> Vec<u8> {
        let mut msg = HEADER.to_vec();
        msg.push(DATA);
        msg.extend(seven(address));
        msg.extend(seven(data.len() as u32));
        let (mut acc, mut bits) = (0u32, 0);
        for &b in data {
            acc |= u32::from(b) << bits;
            bits += 8;
            while bits >= 7 {
                msg.push(acc as u8 & 0x7F);
                acc >>= 7;
                bits -= 7;
            }
        }
        if bits > 0 {
            msg.push(acc as u8 & 0x7F);
        }
        msg.extend(seven(
            data.iter().map(|&b| u32::from(b)).sum::<u32>() + sum_error,
        ));
        msg.push(0xF7);
        assert!(msg.len() < 128);
        let mut track = vec![0, 0xF0, msg.len() as u8];
        track.extend(msg);
        track.extend([0, 0xFF, 0x2F, 0]);
        let mut f = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
        f.extend((track.len() as u32).to_be_bytes());
        f.extend(track);
        f
    }

    const VECTORS: [u8; 10] = [0x0B, 0xE3, 0, 0, 0, 0, 0x40, 0x10, 0xAB, 0xCD];

    #[test]
    fn unpacks_a_block() {
        let image = load(&midi(0x4000, &VECTORS, 0)).unwrap();
        assert_eq!(&image[0x4000..0x400A], &VECTORS);
        assert_eq!(image[0x400A], 0xFF);
    }

    #[test]
    fn rejects_damage() {
        assert_eq!(
            load(&midi(0x4000, &VECTORS, 1)),
            Err(OsError::Checksum { address: 0x4000 })
        );
        assert_eq!(
            load(&midi(0x0, &VECTORS, 0)),
            Err(OsError::Range { address: 0 })
        );
        assert_eq!(
            load(&midi(0x10_0000 - 4, &VECTORS, 0)),
            Err(OsError::Range { address: 0xF_FFFC })
        );
        assert_eq!(load(b"hello"), Err(OsError::Unrecognised));
        let whole = midi(0x4000, &VECTORS, 0);
        for n in 4..whole.len() {
            assert!(
                load(&whole[..n]).is_err(),
                "accepted {n} of {} bytes",
                whole.len()
            );
        }
    }
}
