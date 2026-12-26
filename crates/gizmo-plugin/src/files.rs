//! The user's operating system file, wave ROM, saved presets and preferences.
//!
//! Nothing copyrighted ships with the plugin. Files the user picks are copied
//! into a per-user data folder, so that moving the originals breaks nothing.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gizmo_core::os_image::{self, USER_AREA};
use gizmo_core::rom_set;
use gizmo_core::tables::Tables;
use gizmo_core::wave_rom::{self, Recording};
use gizmo_core::{params::WAVES, wav};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RomKind {
    /// Generated from the wave directory in the operating system.
    #[default]
    BuiltIn,
    /// The built-in ROM with the user's recordings in some places.
    Custom,
    /// A dump of the user's own instrument.
    Dump,
    /// Rebuilt from a set of wavetables of the instrument.
    Tables,
    /// An exported ROM, with the user's changes.
    Zip,
}

impl RomKind {
    pub const ALL: [Self; 5] = [
        Self::BuiltIn,
        Self::Custom,
        Self::Tables,
        Self::Dump,
        Self::Zip,
    ];
    pub const LABELS: [&'static str; 5] =
        ["BUILT-IN", "CUSTOM", "WAVETABLES", "OWN DUMP", "OWN ZIP"];

    /// The place in [`Self::ALL`].
    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }
}

/// Preferences of this computer, not of a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub rom: RomKind,
    /// File name in the data folder's `waves`, by panel number.
    pub waves: BTreeMap<usize, String>,
    /// How many files of the exported ROM the user had changed.
    pub changed: usize,
    pub backdrop: bool,
    /// Whether the output goes through the instrument's converter.
    pub dac: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            rom: RomKind::BuiltIn,
            waves: BTreeMap::new(),
            changed: 0,
            backdrop: true,
            dac: false,
        }
    }
}

/// The plugin's folder for this user.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Default for Store {
    fn default() -> Self {
        let var = |name| std::env::var_os(name).map(PathBuf::from);
        let dir = if let Some(own) = var("GIZMO_DATA_DIR") {
            Some(own)
        } else if cfg!(target_os = "macos") {
            var("HOME").map(|h| h.join("Library/Application Support/Gizmo"))
        } else if cfg!(target_os = "windows") {
            var("APPDATA").map(|a| a.join("Gizmo"))
        } else {
            var("XDG_DATA_HOME")
                .or_else(|| var("HOME").map(|h| h.join(".local/share")))
                .map(|d| d.join("gizmo"))
        };
        Self::at(dir.unwrap_or_else(|| std::env::temp_dir().join("gizmo")))
    }
}

/// Everything needed to start the instrument.
pub struct Images {
    pub flash: Box<[u8]>,
    pub rom: Box<[i16]>,
    pub rom_label: String,
    /// Something the user should know, though the instrument starts.
    pub warning: Option<String>,
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))
}

impl Store {
    #[must_use]
    pub const fn at(dir: PathBuf) -> Self {
        Self { dir }
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    #[must_use]
    pub fn os_path(&self) -> PathBuf {
        self.dir.join("fizmo-os.bin")
    }

    pub(crate) fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        // Through a second file, so that a crash cannot leave half of one.
        let part = path.with_extension("part");
        let folder = path.parent().unwrap_or(&self.dir);
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(&part, bytes))
            .and_then(|()| fs::rename(&part, path))
            .map_err(|e| format!("Cannot write {}: {e}", path.display()))
    }

    #[must_use]
    pub fn settings(&self) -> Settings {
        fs::read(self.dir.join("settings.json"))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    /// # Errors
    ///
    /// If the data folder cannot be written.
    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
        self.write(&self.dir.join("settings.json"), &text)
    }

    /// Checks an operating system file and keeps an unpacked copy.
    ///
    /// # Errors
    ///
    /// If the file is not a complete Fizmo operating system.
    pub fn import_os(&self, from: &Path) -> Result<(), String> {
        let flash = os_image::load(&read(from)?).map_err(|e| e.to_string())?;
        wave_rom::directory(&flash).ok_or("This is not Fizmo OS 1.10")?;
        self.write(&self.os_path(), &flash)
    }

    /// Checks a 4 MB ROM dump and keeps a copy.
    ///
    /// # Errors
    ///
    /// If the file does not have the size of the Fizmo's wave ROM.
    pub fn import_dump(&self, from: &Path) -> Result<(), String> {
        let bytes = read(from)?;
        wave_rom::from_dump(&bytes)
            .ok_or_else(|| format!("A wave ROM dump has 4 MB, this file has {}", bytes.len()))?;
        self.write(&self.dir.join("wave-rom.bin"), &bytes)
    }

    /// Checks a zip archive of wavetables and keeps a copy.
    ///
    /// # Errors
    ///
    /// If the archive has no table of a Fizmo wave.
    pub fn import_tables(&self, from: &Path) -> Result<(), String> {
        let bytes = read(from)?;
        Tables::read(&bytes)?;
        self.write(&self.dir.join("wavetables.zip"), &bytes)
    }

    /// Reads an exported ROM and keeps it with the changes made to its files. Gives the
    /// number of those.
    ///
    /// # Errors
    ///
    /// If there is no operating system yet, or a file in the archive cannot be used.
    pub fn import_zip(&self, from: &Path) -> Result<usize, String> {
        let flash = os_image::load(&read(&self.os_path())?).map_err(|e| e.to_string())?;
        let (rom, changed) = rom_set::import(&flash, &read(from)?)?;
        let bytes: Vec<u8> = rom.iter().flat_map(|w| w.to_be_bytes()).collect();
        self.write(&self.dir.join("own-zip.bin"), &bytes)?;
        Ok(changed)
    }

    /// Checks a WAV file and keeps a copy for panel wave `number`.
    ///
    /// # Errors
    ///
    /// If the file is not a readable WAV.
    pub fn import_wave(&self, number: usize, from: &Path) -> Result<String, String> {
        let bytes = read(from)?;
        wav::read(&bytes)?;
        let stem: String = from
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || "-_".contains(*c))
            .take(32)
            .collect();
        let name = format!("{number:02}_{stem}.wav");
        self.write(&self.dir.join("waves").join(&name), &bytes)?;
        Ok(name)
    }

    /// Presets saved with the panel's Save button.
    ///
    /// # Errors
    ///
    /// If the data folder cannot be written.
    pub fn save_user_area(&self, flash: &[u8]) -> Result<(), String> {
        self.write(&self.dir.join("saved-presets.bin"), &flash[USER_AREA])
    }

    /// Reads what the instrument needs; `None` without an operating system.
    ///
    /// # Errors
    ///
    /// If the stored operating system file is damaged.
    pub fn images(&self, settings: &Settings) -> Result<Option<Images>, String> {
        let file = match fs::read(self.os_path()) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Cannot read the OS file: {e}")),
        };
        let mut flash = os_image::load(&file).map_err(|e| e.to_string())?;
        if let Ok(user) = fs::read(self.dir.join("saved-presets.bin"))
            && user.len() == USER_AREA.len()
        {
            flash[USER_AREA].copy_from_slice(&user);
        }
        let mut warning = None;
        let built_in = || wave_rom::synthesize(&flash).ok_or("This is not Fizmo OS 1.10");
        let (rom, rom_label) = match settings.rom {
            RomKind::BuiltIn => (built_in()?, "BUILT-IN".into()),
            RomKind::Custom => {
                let mut own = BTreeMap::new();
                for (&n, name) in &settings.waves {
                    let file = read(&self.dir.join("waves").join(name));
                    match file.and_then(|f| Ok(wav::read(&f)?)) {
                        Ok((audio, rate)) => {
                            own.insert(n, Recording::new(&audio, rate));
                        }
                        Err(e) => warning = Some(format!("{}: {e}", WAVES[n - 1])),
                    }
                }
                let rom = wave_rom::synthesize_with(&flash, &own);
                let label = format!("CUSTOM · {} OWN WAVES", own.len());
                (rom.ok_or("This is not Fizmo OS 1.10")?, label)
            }
            RomKind::Tables => {
                let set = fs::read(self.dir.join("wavetables.zip")).ok();
                if let Some(set) = set.and_then(|f| Tables::read(&f).ok()) {
                    let rom = wave_rom::synthesize_from(&flash, &set);
                    let label = format!("WAVETABLES · {} WAVES", set.len());
                    (rom.ok_or("This is not Fizmo OS 1.10")?, label)
                } else {
                    warning = Some("No wavetables chosen yet; using the built-in ROM".into());
                    (built_in()?, "BUILT-IN".into())
                }
            }
            RomKind::Dump | RomKind::Zip => {
                let (file, label, what) = if settings.rom == RomKind::Dump {
                    ("wave-rom.bin", "OWN DUMP".into(), "ROM dump")
                } else {
                    let label = format!("OWN ZIP · {} CHANGED", settings.changed);
                    ("own-zip.bin", label, "zip")
                };
                let dump = fs::read(self.dir.join(file)).ok();
                if let Some(rom) = dump.and_then(|d| wave_rom::from_dump(&d)) {
                    (rom, label)
                } else {
                    warning = Some(format!("No {what} chosen yet; using the built-in ROM"));
                    (built_in()?, "BUILT-IN".into())
                }
            }
        };
        Ok(Some(Images {
            flash,
            rom,
            rom_label,
            warning,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("gizmo-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::at(dir)
    }

    #[test]
    fn a_new_folder_has_defaults_and_no_instrument() {
        let s = store("empty");
        assert_eq!(s.settings(), Settings::default());
        assert!(matches!(s.images(&s.settings()), Ok(None)));
    }

    #[test]
    fn settings_come_back_and_old_files_still_load() {
        let s = store("settings");
        let mut set = Settings::default();
        set.waves.insert(3, "03_kick.wav".into());
        set.rom = RomKind::Custom;
        set.dac = true;
        s.save_settings(&set).unwrap();
        assert_eq!(s.settings(), set);
        fs::write(s.dir().join("settings.json"), "{}").unwrap();
        assert_eq!(s.settings(), Settings::default());
        // As version 0.1.7 wrote it.
        let old = r#"{ "rom": "Tables", "waves": {}, "changed": 2, "backdrop": false }"#;
        fs::write(s.dir().join("settings.json"), old).unwrap();
        let set = s.settings();
        assert_eq!(
            (set.rom, set.changed, set.backdrop),
            (RomKind::Tables, 2, false)
        );
        assert!(!set.dac);
        fs::remove_dir_all(s.dir()).unwrap();
    }

    #[test]
    fn wrong_files_are_refused() {
        let s = store("wrong");
        fs::create_dir_all(s.dir()).unwrap();
        let junk = s.dir().join("junk");
        fs::write(&junk, [0; 100]).unwrap();
        assert!(s.import_os(&junk).is_err());
        assert!(s.import_dump(&junk).is_err());
        assert!(s.import_tables(&junk).is_err());
        assert!(s.import_zip(&junk).is_err());
        assert!(s.import_wave(1, &junk).is_err());
        assert!(!s.os_path().exists());
        fs::remove_dir_all(s.dir()).unwrap();
    }
}
