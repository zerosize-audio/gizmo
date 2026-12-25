//! The library of preset banks: the two of the instrument and any number imported from
//! `.syx` files.
//!
//! An imported bank is a file of its own in the data folder (`banks/bank-<n>.syx`, the preset
//! dumps one after another). `banks/library.json` holds the names and the order of all banks.
//! The instrument's banks have no file here: their presets come from the operating system and
//! the user's Save button, and taking one out of the library only hides it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::files::Store;

const FOLDER: &str = "banks";
const INDEX: &str = "library.json";

/// Banks of the instrument, and presets in each.
pub const OWN_BANKS: u8 = 2;
pub const OWN_PRESETS: usize = 32;

/// Longest name of a bank, in characters.
pub const NAME_LEN: usize = 24;
/// Longest name of a preset.
pub const PRESET_NAME_LEN: usize = 16;
/// What a bank made for a saved preset is called.
const NEW_BANK: &str = "MY BANK";
/// The bank that collects presets imported one by one.
const SINGLES: &str = "SINGLES";

/// A dump has about 3 kB; a file far larger than a few banks is not read.
const MAX_FILE_LEN: u64 = 8 << 20;

/// A preset as the instrument sends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
}

impl Dump {
    /// Where the 16 characters of the name begin.
    const NAME: usize = 24;
    /// Where the data begins that the checksum covers.
    const DATA: usize = 14;
    /// Bytes of a preset and of one of its four sounds.
    const PRESET: usize = 0x19E;
    const SOUND: usize = 0x200;
    /// Bytes of the message.
    const LEN: usize = Self::DATA + (Self::PRESET + 4 * Self::SOUND).div_ceil(4) * 5 + 3;

    fn new(message: Vec<u8>) -> Self {
        let name: String = unpack(&message[Self::NAME..Self::NAME + 20])
            .into_iter()
            .take_while(|&c| c != 0)
            .map(|c| if c.is_ascii_graphic() { c.into() } else { ' ' })
            .collect();
        let name = name.trim();
        Self {
            name: if name.is_empty() { "NO NAME" } else { name }.to_owned(),
            bytes: Arc::new(message),
        }
    }

    /// The dump in a message, if it is one of a preset with its sounds.
    fn read(mut m: Vec<u8>) -> Option<Self> {
        // An instrument asked for its preset answers with 0x41 in place of 2.
        if m.len() != Self::LEN || !matches!(m[5], 0x02 | 0x41) || m[6] != 0x17 {
            return None;
        }
        m[5] = 0x02;
        // Sent with the number of a place in memory it would be stored there and not played.
        m[7..9].fill(0x7F);
        Some(Self::new(m))
    }

    /// The dump the instrument would send of a preset and its sounds.
    fn of(preset: &[u8], sounds: [&[u8]; 4]) -> Self {
        let data = [preset, &sounds.concat()].concat();
        let mut m = vec![0xF0, 0x0F, 0x11, 0x01, 0, 0x02, 0x17, 0x7F, 0x7F];
        m.extend(pack(&(data.len() as u32).to_be_bytes()));
        m.extend(pack(&data));
        m.extend(sum(&m[Self::DATA..]));
        m.push(0xF7);
        Self::new(m)
    }

    /// The same preset under another name, of which the first 16 characters count.
    #[must_use]
    pub fn named(&self, name: &str) -> Self {
        let mut text = [b' '; PRESET_NAME_LEN];
        for (to, c) in text.iter_mut().zip(name.trim().chars()) {
            *to = if c.is_ascii_graphic() { c as u8 } else { b' ' };
        }
        let mut m = self.bytes.to_vec();
        m[Self::NAME..Self::NAME + 20].copy_from_slice(&pack(&text));
        let end = m.len() - 3;
        let sum = sum(&m[Self::DATA..end]);
        m[end..end + 2].copy_from_slice(&sum);
        Self::new(m)
    }
}

/// Words of 32 bits as they travel: five groups of seven bits each, the lowest first.
fn pack(data: &[u8]) -> Vec<u8> {
    data.chunks(4)
        .flat_map(|c| {
            let mut word = [0; 4];
            word[..c.len()].copy_from_slice(c);
            let word = u32::from_be_bytes(word);
            (0..5).map(move |i| (word >> (7 * i)) as u8 & 0x7F)
        })
        .collect()
}

fn unpack(groups: &[u8]) -> Vec<u8> {
    let word = |g: &[u8; 5]| g.iter().rev().fold(0, |w: u32, &b| w << 7 | u32::from(b));
    let groups = groups.as_chunks().0;
    groups.iter().flat_map(|g| word(g).to_be_bytes()).collect()
}

/// The sum that stands before the end of a message, its low seven bits first.
fn sum(data: &[u8]) -> [u8; 2] {
    let sum: u32 = data.iter().map(|&b| u32::from(b)).sum();
    [sum as u8 & 0x7F, (sum >> 7) as u8 & 0x7F]
}

/// A bank as the instrument sends it when "bAn1" or "bAn2" is chosen for MIDI Dump: its
/// memory for 32 presets and that for their 128 sounds, in one message.
mod whole {
    use super::{Dump, OWN_PRESETS, sum, unpack};

    /// Bytes from one preset or sound to the next.
    const STEP: usize = 0x200;
    const PRESETS: usize = OWN_PRESETS * STEP;
    const SOUNDS: usize = 4 * PRESETS;
    /// Where the presets begin, after their length, and the same for the sounds.
    const FIRST: usize = 7;
    const SECOND: usize = FIRST + 5 + PRESETS / 4 * 5;
    const END: usize = SECOND + 5 + SOUNDS / 4 * 5;

    /// The presets saved in the bank; `None` if the message is something else or damaged.
    /// A place nobody has saved to is blank, and the instrument plays its own preset there.
    pub fn read(m: &[u8]) -> Option<Vec<Dump>> {
        if m.len() != END + 3 || m[5] != 0x0D || m[6] > 1 || m[END..END + 2] != sum(&m[FIRST..END])
        {
            return None;
        }
        let presets = unpack(&m[FIRST + 5..SECOND]);
        let sounds = unpack(&m[SECOND + 5..END]);
        // Sounds are numbered through both banks.
        let first = usize::from(m[6]) * SOUNDS / STEP;
        let sound = |preset: &[u8], i: usize| {
            let at = 0x20 + 8 * i;
            let n = usize::from(u16::from_be_bytes([preset[at], preset[at + 1]]));
            let sound = sounds.as_chunks::<STEP>().0.get(n.checked_sub(first)?)?;
            (&sound[4..8] == b"PRG1").then_some(&sound[..])
        };
        let dumps = presets.as_chunks::<STEP>().0.iter().filter_map(|p| {
            let p = (&p[4..8] == b"PST1").then_some(&p[..Dump::PRESET])?;
            Some(Dump::of(
                p,
                [sound(p, 0)?, sound(p, 1)?, sound(p, 2)?, sound(p, 3)?],
            ))
        });
        Some(dumps.collect())
    }
}

/// The presets in a `.syx` or MIDI file, sent one by one or as a bank.
#[must_use]
pub fn parse(file: &[u8]) -> Vec<Dump> {
    read(file).0
}

/// The presets in a file, and how many places of its banks nobody has saved to. Anything
/// else is left out, OS updates in particular.
fn read(file: &[u8]) -> (Vec<Dump>, usize) {
    let mut unused = 0;
    let dumps = messages(file)
        .flat_map(|m| {
            if let Some(bank) = whole::read(&m) {
                unused += OWN_PRESETS - bank.len();
                bank
            } else {
                Dump::read(m).into_iter().collect()
            }
        })
        .collect();
    (dumps, unused)
}

/// The Fizmo's messages in a `.syx` or MIDI file.
fn messages(file: &[u8]) -> impl Iterator<Item = Vec<u8>> {
    file.split_inclusive(|&b| b == 0xF7)
        .filter_map(|m| {
            // The last start: one before it began a message that was cut short.
            let start = m.iter().rposition(|&b| b == 0xF0)?;
            let mut body = &m[start + 1..];
            // A MIDI file has the length there: bytes from 0x80 up, then one below.
            if body.first()? & 0x80 != 0 {
                let end = body.iter().position(|b| b & 0x80 == 0)?;
                body = &body[end + 1..];
            }
            Some([&[0xF0], body].concat())
        })
        .filter(|m| {
            m.len() > 8
                && m.starts_with(&[0xF0, 0x0F, 0x11, 0x01])
                && m[m.len() - 1] == 0xF7
                && m[1..m.len() - 1].iter().all(|b| b & 0x80 == 0)
        })
}

/// Which bank: it stays the same while banks are renamed and moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Id {
    /// Bank 0 or 1 of the instrument.
    Own(u8),
    /// The bank in `bank-<n>.syx`.
    Imported(u32),
}

/// A bank as the index lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    id: Id,
    name: String,
    /// It collects presets imported one by one.
    #[serde(default)]
    singles: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Index {
    banks: Vec<Entry>,
    /// Banks of the instrument taken out of the library.
    hidden: Vec<u8>,
    /// Above every imported bank there has been, so that no number is used twice.
    next: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bank {
    pub id: Id,
    pub name: String,
    /// Empty for a bank of the instrument, which has its presets itself.
    pub dumps: Vec<Dump>,
    singles: bool,
}

impl Bank {
    /// Number of presets.
    #[must_use]
    pub const fn len(&self) -> usize {
        match self.id {
            Id::Own(_) => OWN_PRESETS,
            Id::Imported(_) => self.dumps.len(),
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Where to save a preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveTo {
    NewBank,
    /// At the end of an imported bank.
    EndOf(Id),
    /// In place of a preset of an imported bank, which must still be this dump.
    Over(Id, usize, Arc<Vec<u8>>),
}

/// The banks, in the user's order.
#[derive(Clone, Debug, Default)]
pub struct Library {
    pub banks: Vec<Bank>,
    index: Index,
}

/// Held while the library changes: instances of the plugin share it.
static LOCK: Mutex<()> = Mutex::new(());
static CHANGES: AtomicU64 = AtomicU64::new(1);

/// How often this process has changed a library: every open editor watches it.
pub fn changes() -> u64 {
    CHANGES.load(Ordering::Acquire)
}

impl Store {
    fn bank_folder(&self) -> PathBuf {
        self.dir().join(FOLDER)
    }

    fn bank_file(&self, n: u32) -> PathBuf {
        self.bank_folder().join(format!("bank-{n}.syx"))
    }

    /// The numbers of the imported banks' files, in order.
    fn bank_files(&self) -> Vec<u32> {
        let mut found: Vec<u32> = fs::read_dir(self.bank_folder())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                let n = name.to_str()?.strip_prefix("bank-")?;
                n.strip_suffix(".syx")?.parse().ok()
            })
            .collect();
        found.sort_unstable();
        found
    }

    #[must_use]
    pub fn library(&self) -> Library {
        let mut index: Index = fs::read(self.bank_folder().join(INDEX))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        // A bank of the instrument not listed yet goes after the one before it, or first.
        for n in 0..OWN_BANKS {
            if index.hidden.contains(&n) || index.banks.iter().any(|e| e.id == Id::Own(n)) {
                continue;
            }
            let before = |e: &Entry| matches!(e.id, Id::Own(k) if k < n);
            let at = index.banks.iter().rposition(before).map_or(0, |i| i + 1);
            let entry = Entry {
                id: Id::Own(n),
                name: format!("FIZMO {}", n + 1),
                singles: false,
            };
            index.banks.insert(at, entry);
        }
        // A bank whose place in the index was lost is still listed.
        for n in self.bank_files() {
            index.next = index.next.max(n + 1);
            if !index.banks.iter().any(|e| e.id == Id::Imported(n)) {
                index.banks.push(Entry {
                    id: Id::Imported(n),
                    name: format!("BANK {}", n + 1),
                    singles: false,
                });
            }
        }
        let banks = index
            .banks
            .iter()
            .map(|e| Bank {
                id: e.id,
                name: e.name.clone(),
                dumps: match e.id {
                    Id::Own(_) => vec![],
                    Id::Imported(n) => {
                        fs::read(self.bank_file(n)).map_or_else(|_| vec![], |b| parse(&b))
                    }
                },
                singles: e.singles,
            })
            .filter(|b| !b.is_empty())
            .collect();
        Library { banks, index }
    }

    /// Reads the library, lets `change` work on it and saves its index.
    fn change<T>(
        &self,
        change: impl FnOnce(&mut Library) -> Result<T, String>,
    ) -> Result<T, String> {
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut library = self.library();
        let done = change(&mut library)?;
        let text = serde_json::to_vec_pretty(&library.index).map_err(|e| e.to_string())?;
        self.write(&self.bank_folder().join(INDEX), &text)?;
        CHANGES.fetch_add(1, Ordering::AcqRel);
        Ok(done)
    }

    /// Adds the presets in `picked` to the library. A file becomes a bank named after it; a
    /// file with one preset adds it to the singles. What is already here is left out.
    #[must_use]
    pub fn import_banks(&self, picked: &[PathBuf]) -> Report {
        let mut report = Report::default();
        let mut files = vec![];
        for path in picked {
            let read = match fs::metadata(path) {
                Ok(m) if m.len() > MAX_FILE_LEN => Ok(vec![]),
                Ok(_) => fs::read(path),
                Err(e) => Err(e),
            };
            match read.map(|bytes| self::read(&bytes)) {
                Ok((dumps, 0)) if dumps.is_empty() => report.unknown += 1,
                Ok((dumps, _)) if dumps.is_empty() => report.unsaved += 1,
                Ok((dumps, unused)) => {
                    report.unused += unused;
                    files.push((file_name(path), dumps));
                }
                Err(e) => report.error = Some(e.to_string()),
            }
        }
        if files.is_empty() {
            return report;
        }
        let done = self.change(|library| {
            for (name, dumps) in files {
                let added = if let [single] = &dumps[..] {
                    self.add_single(library, single, &mut report)
                } else if let Some(b) = library.banks.iter().find(|b| b.dumps == dumps) {
                    report.known += 1;
                    report.show.get_or_insert((b.id, 0));
                    Ok(())
                } else {
                    self.add(library, &name, dumps, false).map(|(id, name)| {
                        report.show.get_or_insert((id, 0));
                        report.added.push(name);
                    })
                };
                // What was added before an error stays: its files are written.
                if let Err(e) = added {
                    report.error = Some(e);
                    break;
                }
            }
            Ok(())
        });
        if let Err(e) = done {
            report.error = Some(e);
        }
        report
    }

    fn add_single(
        &self,
        library: &mut Library,
        dump: &Dump,
        report: &mut Report,
    ) -> Result<(), String> {
        let place = if let Some(bank) = library.banks.iter_mut().find(|b| b.singles)
            && let Id::Imported(n) = bank.id
        {
            if let Some(i) = bank.dumps.iter().position(|d| d == dump) {
                report.known_singles += 1;
                report.show.get_or_insert((bank.id, i));
                return Ok(());
            }
            let mut dumps = bank.dumps.clone();
            dumps.push(dump.clone());
            self.write(&self.bank_file(n), &syx(&dumps))?;
            bank.dumps = dumps;
            (bank.id, bank.dumps.len() - 1)
        } else {
            (self.add(library, SINGLES, vec![dump.clone()], true)?.0, 0)
        };
        report.singles += 1;
        report.show.get_or_insert(place);
        Ok(())
    }

    /// Saves a preset; gives its place and the name of its bank.
    ///
    /// # Errors
    ///
    /// If the bank or the preset to replace is gone, or the data folder cannot be written.
    pub fn save_preset(&self, dump: &Dump, to: &SaveTo) -> Result<((Id, usize), String), String> {
        self.change(|library| {
            let (id, over) = match to {
                SaveTo::NewBank => {
                    let (id, name) = self.add(library, NEW_BANK, vec![dump.clone()], false)?;
                    return Ok(((id, 0), name));
                }
                SaveTo::EndOf(id) => (*id, None),
                SaveTo::Over(id, i, old) => (*id, Some((*i, old))),
            };
            let bank = library.banks.iter_mut().find(|b| b.id == id);
            let (Id::Imported(n), Some(bank)) = (id, bank) else {
                return Err("The bank is gone".to_owned());
            };
            let mut dumps = bank.dumps.clone();
            let i = if let Some((i, old)) = over {
                let place = dumps.get_mut(i).filter(|d| d.bytes == *old);
                *place.ok_or("The preset to replace is gone")? = dump.clone();
                i
            } else {
                dumps.push(dump.clone());
                dumps.len() - 1
            };
            self.write(&self.bank_file(n), &syx(&dumps))?;
            Ok(((id, i), bank.name.clone()))
        })
    }

    /// Writes a new bank and lists it last, under `name` or the nearest free one.
    fn add(
        &self,
        library: &mut Library,
        name: &str,
        dumps: Vec<Dump>,
        singles: bool,
    ) -> Result<(Id, String), String> {
        let n = library.index.next;
        self.write(&self.bank_file(n), &syx(&dumps))?;
        library.index.next = n + 1;
        let (id, name) = (Id::Imported(n), library.free_name(name, None));
        library.index.banks.push(Entry {
            id,
            name: name.clone(),
            singles,
        });
        library.banks.push(Bank {
            id,
            name: name.clone(),
            dumps,
            singles,
        });
        Ok((id, name))
    }

    /// Takes a bank out of the library. An imported bank's file is deleted; a bank of the
    /// instrument can be put back with [`Store::restore_own_banks`].
    ///
    /// # Errors
    ///
    /// If the data folder cannot be written.
    pub fn remove_bank(&self, id: Id) -> Result<(), String> {
        self.change(|library| {
            match id {
                Id::Own(n) => library.index.hidden.push(n),
                Id::Imported(n) => match fs::remove_file(self.bank_file(n)) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => {
                        return Err(format!("Cannot delete the bank: {e}"));
                    }
                    _ => {}
                },
            }
            library.index.banks.retain(|e| e.id != id);
            Ok(())
        })
    }

    /// Puts the banks of the instrument back that were taken out.
    ///
    /// # Errors
    ///
    /// If the data folder cannot be written.
    pub fn restore_own_banks(&self) -> Result<(), String> {
        self.change(|library| {
            library.index.hidden.clear();
            Ok(())
        })
    }

    /// Names a bank; a name another bank has gets a number. A blank name changes nothing.
    ///
    /// # Errors
    ///
    /// If the data folder cannot be written.
    pub fn rename_bank(&self, id: Id, name: &str) -> Result<(), String> {
        if name.trim().is_empty() {
            return Ok(());
        }
        self.change(|library| {
            let name = library.free_name(name, Some(id));
            if let Some(e) = library.index.banks.iter_mut().find(|e| e.id == id) {
                e.name = name;
            }
            Ok(())
        })
    }

    /// Moves a bank one place up or down the list.
    ///
    /// # Errors
    ///
    /// If the data folder cannot be written.
    pub fn move_bank(&self, id: Id, up: bool) -> Result<(), String> {
        self.change(|library| {
            // Its neighbour on screen: the index may also hold banks that cannot be read.
            let shown = &library.banks;
            let other = shown.iter().position(|b| b.id == id).and_then(|i| {
                let other = if up { i.checked_sub(1)? } else { i + 1 };
                Some(shown.get(other)?.id)
            });
            let at = |id: Id| library.index.banks.iter().position(|e| e.id == id);
            if let (Some(a), Some(b)) = (at(id), other.and_then(at)) {
                library.index.banks.swap(a, b);
            }
            Ok(())
        })
    }
}

impl Library {
    /// Whether a bank of the instrument was taken out.
    #[must_use]
    pub const fn hides_own(&self) -> bool {
        !self.index.hidden.is_empty()
    }

    #[must_use]
    pub fn position(&self, id: Id) -> Option<usize> {
        self.banks.iter().position(|b| b.id == id)
    }

    /// Where a dump is, at `likely` if it is there too.
    #[must_use]
    pub fn find(&self, dump: &[u8], likely: Option<(Id, usize)>) -> Option<(Id, usize)> {
        let places = || {
            self.banks.iter().flat_map(|b| {
                let same = move |(i, d): (usize, &Dump)| (**d.bytes == *dump).then_some((b.id, i));
                b.dumps.iter().enumerate().filter_map(same)
            })
        };
        places()
            .find(|&p| Some(p) == likely)
            .or_else(|| places().next())
    }

    /// The preset `by` places after `from` through all banks, around the end. Without a
    /// place to start from, the first or the last one.
    #[must_use]
    pub fn step(&self, from: Option<(Id, usize)>, by: isize) -> Option<(Id, usize)> {
        let all: Vec<_> = self
            .banks
            .iter()
            .flat_map(|b| (0..b.len()).map(|i| (b.id, i)))
            .collect();
        let now = from.and_then(|f| all.iter().position(|&p| p == f));
        let to = match now {
            Some(i) => i.checked_add_signed(by).unwrap_or(all.len() - 1),
            None if by < 0 => all.len().checked_sub(1)?,
            None => 0,
        };
        all.get(to).or_else(|| all.first()).copied()
    }

    /// `name`, cut to [`NAME_LEN`], with a number after it if a bank other than `own` has it.
    fn free_name(&self, name: &str, own: Option<Id>) -> String {
        let cut = |len: usize| {
            let cut: String = name.trim().chars().take(len).collect();
            cut.trim_end().to_owned()
        };
        let taken = |n: &str| {
            let same = |e: &Entry| Some(e.id) != own && e.name.eq_ignore_ascii_case(n);
            self.index.banks.iter().any(same)
        };
        let numbered = (2..).map(|k| {
            let k = format!(" {k}");
            cut(NAME_LEN - k.len()) + &k
        });
        std::iter::once(cut(NAME_LEN))
            .chain(numbered)
            .find(|n| !taken(n))
            .unwrap_or_default()
    }
}

/// The bank name a file gives: its own without the ending.
fn file_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let stem: String = stem
        .chars()
        .map(|c| if c == '_' || c.is_control() { ' ' } else { c })
        .collect();
    let stem = stem.trim();
    if stem.is_empty() { "BANK" } else { stem }.to_owned()
}

/// `dumps` as a file.
#[must_use]
pub fn syx(dumps: &[Dump]) -> Vec<u8> {
    dumps.iter().flat_map(|d| d.bytes.iter().copied()).collect()
}

/// `n` of `what`, for the status line.
#[must_use]
pub fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "S" })
}

/// The outcome of an import.
#[derive(Debug, Default)]
pub struct Report {
    /// The names of the banks added.
    added: Vec<String>,
    /// Presets added to the singles.
    singles: usize,
    /// Banks and singles that were already here.
    known: usize,
    known_singles: usize,
    /// The first preset of the import.
    pub show: Option<(Id, usize)>,
    /// Files that hold no presets.
    unknown: usize,
    /// Banks of an instrument in which nothing was saved.
    unsaved: usize,
    /// Places left out of the others, because nothing was saved there.
    unused: usize,
    error: Option<String>,
}

impl Report {
    /// The preset, when the import was of a single one.
    #[must_use]
    pub fn single(&self) -> Option<(Id, usize)> {
        let one = self.singles + self.known_singles == 1 && self.added.is_empty();
        self.show.filter(|_| one && self.known == 0)
    }

    /// One line for the editor.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = vec![];
        if let Some(e) = &self.error {
            parts.push(format!("IMPORT FAILED: {e}"));
        }
        match &self.added[..] {
            [] => {}
            [name] => parts.push(format!("ADDED {name}")),
            all => parts.push(format!("ADDED {}", count(all.len(), "BANK"))),
        }
        if self.singles > 0 {
            parts.push(format!("ADDED {}", count(self.singles, "SINGLE PRESET")));
        }
        for (n, what) in [(self.known, "BANK"), (self.known_singles, "PRESET")] {
            if n > 0 {
                parts.push(format!("{} ALREADY HERE", count(n, what)));
            }
        }
        if self.unused > 0 {
            parts.push(format!("{} NEVER SAVED TO", count(self.unused, "PLACE")));
        }
        if self.unsaved > 0 {
            let files = count(self.unsaved, "FILE");
            parts.push(format!("{files} WITH ONLY THE FIZMO'S OWN PRESETS"));
        }
        if self.unknown > 0 {
            let files = count(self.unknown, "FILE");
            parts.push(format!("{files} WITHOUT FIZMO PRESETS"));
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dump with a name of up to 16 characters.
    fn dump(name: &str) -> Vec<u8> {
        let mut m = vec![0xF0, 0x0F, 0x11, 0x01, 0, 0x02, 0x17, 0x7F, 0x7F];
        m.resize(Dump::NAME, 0);
        m.extend(pack(format!("{name:16}").as_bytes()));
        m.resize(Dump::LEN - 1, 1);
        m.push(0xF7);
        m
    }

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("gizmo-banks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Store::at(dir)
    }

    impl Store {
        fn file(&self, name: &str, presets: &[&str]) -> PathBuf {
            let path = self.dir().join(name);
            let dumps: Vec<_> = presets.iter().map(|p| dump(p)).collect();
            fs::write(&path, dumps.concat()).unwrap();
            path
        }

        fn take(&self, name: &str, presets: &[&str]) -> String {
            self.import_banks(&[self.file(name, presets)]).summary()
        }

        fn names(&self) -> Vec<String> {
            self.library().banks.into_iter().map(|b| b.name).collect()
        }

        fn presets(&self, bank: &str) -> Vec<String> {
            let banks = self.library().banks;
            let bank = banks.into_iter().find(|b| b.name == bank).unwrap();
            bank.dumps.into_iter().map(|d| d.name).collect()
        }

        fn id(&self, bank: &str) -> Id {
            let banks = self.library().banks;
            banks.iter().find(|b| b.name == bank).unwrap().id
        }

        fn done(self) {
            fs::remove_dir_all(self.dir()).unwrap();
        }
    }

    #[test]
    fn a_file_gives_its_presets_and_nothing_else() {
        let mut f = vec![0, 0xF0, 0x41, 0x10, 0xF7];
        f.extend(dump("Big Pad"));
        // An update of the OS, a dump cut short, and one with a note in it.
        let mut update = dump("Update");
        update[5] = 0x17;
        f.extend(update);
        f.extend(&dump("Cut")[..30]);
        let mut broken = dump("Broken");
        broken[40] = 0x90;
        f.extend(broken);
        f.extend(dump("Sixteen letters!"));
        f.extend(dump(""));
        let names: Vec<_> = parse(&f).into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["Big Pad", "Sixteen letters!", "NO NAME"]);
        assert_eq!(parse(&f)[0].bytes[..], dump("Big Pad"));
        // In a MIDI file the length follows the first byte.
        let mut midi = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\x0C\x20\0".to_vec();
        midi.extend([0xF0, 0x98, 0x18]);
        midi.extend(&dump("Big Pad")[1..]);
        midi.extend([0, 0xFF, 0x2F, 0]);
        assert_eq!(parse(&midi), parse(&dump("Big Pad")));
    }

    /// Bank `bank` as an instrument sends it, with these places saved to.
    fn whole_bank(bank: u8, saved: &[(usize, &str)]) -> Vec<u8> {
        let mut presets = vec![0xFF; OWN_PRESETS * Dump::SOUND];
        let mut sounds = vec![0xFF; 4 * OWN_PRESETS * Dump::SOUND];
        for &(n, name) in saved {
            let p = &mut presets[n * Dump::SOUND..][..Dump::PRESET];
            p[4..8].copy_from_slice(b"PST1");
            p[8..24].copy_from_slice(format!("{name:16}").as_bytes());
            for i in 0..4 {
                let s = 4 * n + i;
                let number = (usize::from(bank) * 128 + s) as u16;
                p[0x20 + 8 * i..][..2].copy_from_slice(&number.to_be_bytes());
                sounds[s * Dump::SOUND..][4..9].copy_from_slice(&[b'P', b'R', b'G', b'1', s as u8]);
            }
        }
        let mut m = vec![0xF0, 0x0F, 0x11, 0x01, 5, 0x0D, bank];
        for part in [presets, sounds] {
            m.extend(pack(&(part.len() as u32).to_be_bytes()));
            m.extend(pack(&part));
        }
        m.extend(sum(&m[7..]));
        m.push(0xF7);
        m
    }

    #[test]
    fn a_whole_bank_gives_the_presets_saved_in_it() {
        for bank in [0, 1] {
            let file = whole_bank(bank, &[(0, "First"), (3, "Fourth"), (31, "Last")]);
            let (dumps, unused) = read(&file);
            let names: Vec<_> = dumps.iter().map(|d| &d.name[..]).collect();
            assert_eq!((&names[..], unused), (&["First", "Fourth", "Last"][..], 29));
            for (d, n) in dumps.iter().zip([0, 3, 31]) {
                assert_eq!(d.bytes.len(), Dump::LEN);
                assert_eq!(parse(&d.bytes), std::slice::from_ref(d));
                let data = unpack(&d.bytes[Dump::DATA..Dump::LEN - 3]);
                let sound = |i| data[Dump::PRESET + i * Dump::SOUND + 8];
                assert_eq!([0, 1, 2, 3].map(sound), [0, 1, 2, 3].map(|i| 4 * n + i));
            }
            let mut damaged = file;
            damaged[1000] ^= 1;
            assert_eq!(read(&damaged), (vec![], 0));
        }
        // A preset is left out if a sound of it is missing: here it names the other bank's.
        let mut other = whole_bank(0, &[(0, "First")]);
        other[6] = 1;
        assert_eq!(read(&other), (vec![], OWN_PRESETS));

        let store = store("whole");
        let import = |name: &str, bytes: &[u8]| {
            let path = store.dir().join(name);
            fs::write(&path, bytes).unwrap();
            store.import_banks(&[path]).summary()
        };
        let two = whole_bank(0, &[(0, "First"), (1, "Second")]);
        assert_eq!(
            import("Live.syx", &two),
            "ADDED Live · 30 PLACES NEVER SAVED TO"
        );
        assert_eq!(store.presets("Live"), ["First", "Second"]);
        assert_eq!(
            import("Blank.syx", &whole_bank(1, &[])),
            "1 FILE WITH ONLY THE FIZMO'S OWN PRESETS"
        );
        store.done();
    }

    #[test]
    fn a_dump_for_a_place_in_memory_is_played_and_not_stored() {
        let plain = parse(&dump("Big Pad"));
        let mut answer = dump("Big Pad");
        answer[5..9].copy_from_slice(&[0x41, 0x17, 0x42, 0]);
        assert_eq!(parse(&answer), plain);
        // A sound alone is no preset.
        let mut sound = dump("Big Pad");
        sound[6] = 0x01;
        assert_eq!(parse(&sound), []);
    }

    #[test]
    fn imported_banks_are_added_and_never_replace_one() {
        let s = store("add");
        assert_eq!(s.names(), ["FIZMO 1", "FIZMO 2"]);
        assert_eq!(s.take("Night_Set.syx", &["A", "B"]), "ADDED Night Set");
        assert_eq!(s.take("Night Set.syx", &["C", "D"]), "ADDED Night Set 2");
        assert_eq!(s.names()[2..], ["Night Set", "Night Set 2"]);
        assert_eq!(s.presets("Night Set"), ["A", "B"]);
        assert_eq!(s.take("again.syx", &["A", "B"]), "1 BANK ALREADY HERE");
        assert_eq!(s.names().len(), 4);
        s.done();
    }

    #[test]
    fn single_presets_collect_in_one_bank() {
        let s = store("singles");
        let r = s.import_banks(&[s.file("a.syx", &["A"]), s.file("b.syx", &["B"])]);
        assert_eq!(r.summary(), "ADDED 2 SINGLE PRESETS");
        assert_eq!((r.show, r.single()), (Some((s.id("SINGLES"), 0)), None));
        // Renamed, it still collects them.
        s.rename_bank(s.id("SINGLES"), "Finds").unwrap();
        let r = s.import_banks(&[s.file("c.syx", &["C"])]);
        assert_eq!(r.single(), Some((s.id("Finds"), 2)));
        assert_eq!(s.presets("Finds"), ["A", "B", "C"]);
        let r = s.import_banks(&[s.file("d.syx", &["B"])]);
        assert_eq!(r.summary(), "1 PRESET ALREADY HERE");
        assert_eq!(r.single(), Some((s.id("Finds"), 1)));
        s.done();
    }

    #[test]
    fn a_dump_gets_another_name_and_a_new_sum() {
        let old = parse(&dump("Big Pad")).remove(0);
        let new = old.named("  Söft Pad with a long name ");
        assert_eq!(new.name, "S ft Pad with a");
        let (a, b) = (&old.bytes, &new.bytes);
        assert_eq!(a.len(), b.len());
        let end = a.len() - 3;
        assert_eq!(a[..Dump::NAME], b[..Dump::NAME]);
        assert_eq!(a[Dump::NAME + 20..end], b[Dump::NAME + 20..end]);
        let sum: usize = b[Dump::DATA..end].iter().map(|&b| usize::from(b)).sum();
        assert_eq!(
            usize::from(b[end]) | usize::from(b[end + 1]) << 7,
            sum & 0x3FFF
        );
        assert_eq!(old.named("Big Pad").named("Big Pad"), old.named("Big Pad"));
    }

    #[test]
    fn a_preset_is_saved_to_a_bank() {
        let s = store("save");
        let one = |name| parse(&dump(name)).remove(0);
        let (at, bank) = s.save_preset(&one("A"), &SaveTo::NewBank).unwrap();
        assert_eq!((at, &bank[..]), ((s.id("MY BANK"), 0), "MY BANK"));
        let id = at.0;
        let (at, _) = s.save_preset(&one("B"), &SaveTo::EndOf(id)).unwrap();
        assert_eq!(at, (id, 1));
        let over = SaveTo::Over(id, 0, one("A").bytes);
        assert_eq!(s.save_preset(&one("C"), &over).unwrap().0, (id, 0));
        assert_eq!(s.presets("MY BANK"), ["C", "B"]);
        // It is not there any more, and the instrument's banks are not written.
        assert!(s.save_preset(&one("D"), &over).is_err());
        assert!(
            s.save_preset(&one("D"), &SaveTo::EndOf(Id::Own(0)))
                .is_err()
        );
        assert_eq!(s.presets("MY BANK"), ["C", "B"]);
        s.save_preset(&one("E"), &SaveTo::NewBank).unwrap();
        assert_eq!(s.presets("MY BANK 2"), ["E"]);
        s.done();
    }

    #[test]
    fn removing_deletes_an_import_and_hides_a_bank_of_the_instrument() {
        let s = store("remove");
        s.take("Set.syx", &["A", "B"]);
        let Id::Imported(n) = s.id("Set") else {
            unreachable!()
        };
        assert!(s.bank_file(n).is_file());
        s.remove_bank(Id::Imported(n)).unwrap();
        assert!(!s.bank_file(n).exists());
        // Its number is not used again.
        s.take("Set.syx", &["A", "B"]);
        assert_eq!(s.id("Set"), Id::Imported(n + 1));
        assert!(!s.library().hides_own());
        s.remove_bank(Id::Own(0)).unwrap();
        assert_eq!(s.names(), ["FIZMO 2", "Set"]);
        assert!(s.library().hides_own());
        s.restore_own_banks().unwrap();
        assert_eq!(s.names(), ["FIZMO 1", "FIZMO 2", "Set"]);
        s.done();
    }

    #[test]
    fn banks_are_renamed_and_moved() {
        let s = store("order");
        s.take("Set.syx", &["A", "B"]);
        let id = s.id("Set");
        s.rename_bank(id, "  fizmo 1 ").unwrap();
        assert_eq!(s.names()[2], "fizmo 1 2");
        s.rename_bank(id, "   ").unwrap();
        assert_eq!(s.names()[2], "fizmo 1 2");
        s.rename_bank(id, &"x".repeat(40)).unwrap();
        assert_eq!(s.names()[2], "x".repeat(NAME_LEN));
        s.rename_bank(id, "Set").unwrap();
        s.move_bank(id, true).unwrap();
        s.move_bank(Id::Own(0), true).unwrap();
        assert_eq!(s.names(), ["FIZMO 1", "Set", "FIZMO 2"]);
        s.move_bank(id, false).unwrap();
        s.move_bank(id, false).unwrap();
        assert_eq!(s.names(), ["FIZMO 1", "FIZMO 2", "Set"]);
        s.done();
    }

    #[test]
    fn a_lost_index_loses_no_bank() {
        let s = store("index");
        s.take("Set.syx", &["A", "B"]);
        fs::write(s.bank_folder().join(INDEX), b"{broken").unwrap();
        assert_eq!(s.names(), ["FIZMO 1", "FIZMO 2", "BANK 1"]);
        assert_eq!(s.presets("BANK 1"), ["A", "B"]);
        s.done();
    }

    #[test]
    fn files_without_presets_change_nothing() {
        let s = store("none");
        let junk = s.take("junk.syx", &[]);
        assert_eq!(junk, "1 FILE WITHOUT FIZMO PRESETS");
        let r = s.import_banks(&[s.dir().join("missing.syx")]);
        assert!(r.summary().starts_with("IMPORT FAILED: "));
        assert!(!s.bank_folder().exists());
        s.done();
    }

    #[test]
    fn stepping_goes_through_all_banks_and_around() {
        let s = store("step");
        s.take("Set.syx", &["A", "B"]);
        let (l, set) = (s.library(), s.id("Set"));
        assert_eq!(l.step(Some((Id::Own(0), 31)), 1), Some((Id::Own(1), 0)));
        assert_eq!(l.step(Some((Id::Own(1), 31)), 1), Some((set, 0)));
        assert_eq!(l.step(Some((set, 1)), 1), Some((Id::Own(0), 0)));
        assert_eq!(l.step(Some((Id::Own(0), 0)), -1), Some((set, 1)));
        assert_eq!(l.step(None, 1), Some((Id::Own(0), 0)));
        assert_eq!(l.step(None, -1), Some((set, 1)));
        assert_eq!(Library::default().step(None, 1), None);
        assert_eq!(l.find(&dump("B"), None), Some((set, 1)));
        assert_eq!(l.find(&dump("C"), None), None);
        s.done();
    }
}
