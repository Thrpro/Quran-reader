//! Isolated, bounded Slint-preview preferences. Native profiles and Quran
//! resources never pass through this module. The caller explicitly selects
//! an app-owned profile directory and may use session-only defaults on error.
use crate::{
    data::{Result, Surah, valid_reference},
    owned_file::{self, FileIdentity, PinnedDirectory},
    profile_file,
};
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::Read,
    marker::PhantomData,
    path::{Component, Path, PathBuf},
    rc::Rc,
};
#[cfg(windows)]
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, SetLastError,
            WAIT_ABANDONED, WAIT_OBJECT_0,
        },
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    core::HSTRING,
};

const STATE_FILE: &str = "slint-reader-state-v1.json";
/// The previous saved settings, kept on every save for recovery.
const BACKUP_FILE: &str = "slint-reader-state-v1.backup.json";
/// Where damaged settings are kept, untouched, when the backup is used instead.
const UNREADABLE_PREFIX: &str = "slint-reader-state-v1.unreadable";
const SCHEMA: &str = "quran-mushaf-slint-profile-v1";
const MAX_STATE_BYTES: usize = 64 * 1024;
pub const MAX_BOOKMARKS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bookmark {
    pub surah: u32,
    pub ayah: u32,
    pub page: u32,
}
impl Bookmark {
    pub fn key(self) -> (u32, u32) {
        (self.surah, self.ayah)
    }
}

// Unknown fields are kept rather than rejected: a newer version's settings
// load in this one, and this one writes them back unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub arabic: bool,
    #[serde(default = "legacy_onboarding_complete")]
    pub onboarding_complete: bool,
    /// 0: dark gray, 1: light, 2: sepia, 3: pure black, 4: navy night.
    /// There is one source of theme truth.
    pub theme: u32,
    pub contextual: bool,
    pub show_clock: bool,
    pub clock_24: bool,
    pub single_page: bool,
    pub follow_recitation: bool,
    /// Opt in to opening the explanation with a primary pointer click.
    pub open_tafsir_on_click: bool,
    pub search_shortcut: u32,
    pub listen_shortcut: u32,
    pub options_shortcut: u32,
    /// None follows the current OS preference until an intentional UI choice.
    pub motion: Option<bool>,
    /// 0: bundled Al-Mukhtasar, 1: Al-Saadi, 2: Saheeh International.
    pub study_source: u32,
    pub study_text_size: u32,
    pub current_page: u32,
    pub volume: f64,
    pub remember_speed: bool,
    pub playback_rate: f64,
    /// How many times a listening range plays: 1, 2, 3, 5 or 10; 0 repeats until stopped.
    pub repeat_plays: u32,
    /// Recite (beta) is off until the reader turns it on in Options.
    pub recite_enabled: bool,
    /// Where the Recite controls sit: 0 in the toolbar (floating at the bottom
    /// when the window is too narrow), 1 in a strip at the side, 2 floating at
    /// the bottom.
    pub recite_bar: u32,
    /// The UI additionally checks this against its actual reciter catalogue.
    pub reciter: usize,
    pub bookmarks: Vec<Bookmark>,
    /// Applies at the next launch, because the renderer is chosen before the window exists.
    pub software_rendering: bool,
    /// Changed keyboard shortcuts by action name; see shortcuts.rs.
    pub shortcuts: std::collections::BTreeMap<String, String>,
    /// Settings this version does not know, kept for the version that wrote them.
    #[serde(flatten)]
    pub newer: serde_json::Map<String, serde_json::Value>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            arabic: true,
            theme: 0,
            onboarding_complete: false,
            contextual: true,
            show_clock: true,
            clock_24: false,
            single_page: false,
            follow_recitation: false,
            open_tafsir_on_click: false,
            search_shortcut: 0,
            listen_shortcut: 0,
            options_shortcut: 0,
            motion: None,
            study_source: 0,
            study_text_size: 18,
            current_page: 1,
            volume: 80.,
            remember_speed: false,
            playback_rate: 1.,
            repeat_plays: 1,
            recite_enabled: false,
            recite_bar: 0,
            reciter: 0,
            bookmarks: Vec::new(),
            software_rendering: false,
            shortcuts: std::collections::BTreeMap::new(),
            newer: serde_json::Map::new(),
        }
    }
}
/// The Listen panel's repeat choices, in order; 0 means until stopped.
pub const REPEAT_PLAYS: [u32; 6] = [1, 2, 3, 5, 10, 0];

fn legacy_onboarding_complete() -> bool {
    true
}
impl Preferences {
    pub fn is_dark(&self) -> bool {
        matches!(self.theme, 0 | 3 | 4)
    }
    pub fn sanitize(&mut self, surahs: &[Surah]) -> bool {
        let before = self.clone();
        if self.theme > 4 {
            self.theme = 0;
        }
        // Arabic: the two included tafsirs or a downloaded Arabic book (3 to 6);
        // English: the included translation or a downloaded English book (7 to 9).
        if self.arabic && !matches!(self.study_source, 0 | 1 | 3..=6) {
            self.study_source = 0;
        } else if !self.arabic && !matches!(self.study_source, 2 | 7..=9) {
            self.study_source = 2;
        }
        self.study_text_size = self.study_text_size.clamp(14, 26);
        self.search_shortcut = self.search_shortcut.min(2);
        self.listen_shortcut = self.listen_shortcut.min(1);
        self.options_shortcut = self.options_shortcut.min(1);
        crate::shortcuts::sanitize(&mut self.shortcuts);
        self.current_page = self.current_page.clamp(1, 604);
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0., 100.)
        } else {
            80.
        };
        self.playback_rate = if self.playback_rate.is_finite() {
            self.playback_rate.clamp(0.5, 2.)
        } else {
            1.
        };
        if !REPEAT_PLAYS.contains(&self.repeat_plays) {
            self.repeat_plays = 1;
        }
        self.recite_bar = self.recite_bar.min(2);
        if self.reciter >= 64 {
            self.reciter = 0;
        }
        let mut seen = BTreeSet::new();
        self.bookmarks.retain(|bookmark| {
            (1..=604).contains(&bookmark.page)
                && valid_reference(surahs, bookmark.surah, bookmark.ayah)
                && seen.insert(bookmark.key())
        });
        self.bookmarks.truncate(MAX_BOOKMARKS);
        *self != before
    }
    #[cfg(test)]
    fn contains_bookmark(&self, key: (u32, u32)) -> bool {
        self.bookmarks.iter().any(|bookmark| bookmark.key() == key)
    }
}

/// Read before the window and profile owner exist, so nothing is written or
/// locked. Any problem with the file leaves the default for `Profile::load` to report.
pub fn saved_software_rendering(directory: &Path) -> bool {
    let path = directory.join(STATE_FILE);
    if fs::metadata(&path).map_or(true, |file| file.len() > 64 * 1024) {
        return false;
    }
    fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Envelope>(&bytes).ok())
        .is_some_and(|envelope| {
            envelope.schema == SCHEMA && envelope.preferences.software_rendering
        })
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    schema: String,
    preferences: Preferences,
}
#[derive(Clone)]
struct Saved {
    identity: FileIdentity,
    bytes: Vec<u8>,
}
/// Mutex ownership belongs to a Windows thread. The marker prevents moving or
/// sharing the profile to another thread and accidentally releasing elsewhere.
#[cfg(windows)]
struct ProfileOwner {
    handle: HANDLE,
    _thread_bound: PhantomData<Rc<()>>,
}
#[cfg(windows)]
impl ProfileOwner {
    fn acquire(directory: &PinnedDirectory) -> Result<Self> {
        let mut identity = Vec::new();
        // GetFinalPathNameByHandleW already supplied this canonical, pinned
        // directory name; hash UTF-16 bytes without lossy Unicode conversion.
        for unit in directory.path().as_os_str().encode_wide() {
            identity.extend_from_slice(&unit.to_le_bytes());
        }
        let digest = crate::audio_cache::sha256(&identity)?;
        let name = HSTRING::from(format!("Local\\QuranMushafSlintProfile-{digest}"));
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let handle = CreateMutexW(None, false, &name)?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // Windows mutex acquisition is recursive on the same thread;
                // rejecting an existing object also excludes a second Profile
                // in this process, not just another running app instance.
                let _ = CloseHandle(handle);
                return Err("This Slint preview profile is already open in another owner".into());
            }
            let acquired = WaitForSingleObject(handle, 0);
            if acquired != WAIT_OBJECT_0 && acquired != WAIT_ABANDONED {
                let _ = CloseHandle(handle);
                return Err("The Slint preview profile could not be owned exclusively".into());
            }
            Ok(Self {
                handle,
                _thread_bound: PhantomData,
            })
        }
    }
}
#[cfg(windows)]
impl Drop for ProfileOwner {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.handle);
            let _ = CloseHandle(self.handle);
        }
    }
}
/// Linux and macOS: an exclusive lock on the profile folder itself, released
/// when the profile closes or the app exits. A second open of the folder
/// conflicts even within this process, like the Windows mutex.
#[cfg(not(windows))]
struct ProfileOwner {
    _lock: File,
    _thread_bound: PhantomData<Rc<()>>,
}
#[cfg(not(windows))]
impl ProfileOwner {
    fn acquire(directory: &PinnedDirectory) -> Result<Self> {
        let lock = File::open(directory.path())?;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                _lock: lock,
                _thread_bound: PhantomData,
            }),
            Err(std::fs::TryLockError::WouldBlock) => {
                Err("This Slint preview profile is already open in another owner".into())
            }
            Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
        }
    }
}
pub struct Profile {
    preferences: Preferences,
    directory: PinnedDirectory,
    saved: Option<Saved>,
    /// Set when damaged settings were replaced by the backup: where they were kept.
    recovered: Option<PathBuf>,
    _owner: ProfileOwner,
}

fn parse_envelope(bytes: &[u8]) -> Result<Preferences> {
    let envelope: Envelope = serde_json::from_slice(bytes)?;
    if envelope.schema != SCHEMA {
        return Err("This is not a supported Slint-preview profile".into());
    }
    Ok(envelope.preferences)
}

/// Portable namespace, separate from the native application's profile.
#[cfg(windows)]
pub fn default_profile_directory() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .ok_or("The preview executable has no parent directory")?
        .join("SlintProfile"))
}
/// Linux and macOS install apps where users cannot write, so the profile goes
/// in the user's application data folder, unless a SlintProfile folder already
/// sits beside the app (a portable copy).
#[cfg(not(windows))]
pub fn default_profile_directory() -> Result<PathBuf> {
    let beside = std::env::current_exe()?
        .parent()
        .ok_or("The preview executable has no parent directory")?
        .join("SlintProfile");
    if beside.is_dir() {
        return Ok(beside);
    }
    let home = || -> Result<PathBuf> {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
        if !home.is_absolute() {
            return Err("HOME is not an absolute path".into());
        }
        Ok(home)
    };
    #[cfg(target_os = "macos")]
    let data = home()?.join("Library/Application Support/Quran Mushaf Reader");
    #[cfg(not(target_os = "macos"))]
    let data = match std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(data) if data.is_absolute() => data,
        _ => home()?.join(".local/share"),
    }
    .join("quran-mushaf-reader");
    Ok(data)
}
impl Profile {
    /// Missing state gives defaults without writing. Parse/schema/size/ownership
    /// errors preserve the old file and return an error, never auto-repair it.
    pub fn load(directory: &Path, surahs: &[Surah]) -> Result<Self> {
        let directory = create_and_pin_directory(directory)?;
        let owner = ProfileOwner::acquire(&directory)?;
        let saved = read_saved(&directory.path().join(STATE_FILE))?;
        let mut recovered = None;
        let mut preferences = match &saved {
            Some(saved) => match parse_envelope(&saved.bytes) {
                Ok(preferences) => preferences,
                // Damaged settings: use the backup from the last good save, after
                // keeping the damaged file under another name. Without a usable
                // backup nothing changes and the error is reported as before.
                Err(error) => {
                    let backup = read_saved(&directory.path().join(BACKUP_FILE))
                        .ok()
                        .flatten()
                        .and_then(|backup| parse_envelope(&backup.bytes).ok())
                        .ok_or(error)?;
                    recovered = Some(keep_unreadable(directory.path(), &saved.bytes)?);
                    backup
                }
            },
            None => Preferences::default(),
        };
        preferences.sanitize(surahs);
        Ok(Self {
            preferences,
            directory,
            saved,
            recovered,
            _owner: owner,
        })
    }
    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }
    /// Where damaged settings were kept, if the backup was used at load.
    pub fn recovered(&self) -> Option<&Path> {
        self.recovered.as_deref()
    }
    pub fn directory(&self) -> &Path {
        self.directory.path()
    }
    /// The in-memory value changes only after a successful bounded atomic save.
    pub fn replace(&mut self, next: Preferences, surahs: &[Surah]) -> Result<()> {
        let mut clean = next.clone();
        if clean.sanitize(surahs) {
            return Err("Preview preferences contain invalid values".into());
        }
        self.write_preferences(&next)?;
        self.preferences = next;
        Ok(())
    }
    #[cfg(test)]
    fn save(&mut self, surahs: &[Surah]) -> Result<()> {
        self.replace(self.preferences.clone(), surahs)
    }
    #[cfg(test)]
    fn toggle_bookmark(&mut self, key: (u32, u32), page: u32, surahs: &[Surah]) -> Result<bool> {
        if !valid_reference(surahs, key.0, key.1) || !(1..=604).contains(&page) {
            return Err("Cannot bookmark an invalid Quran reference".into());
        }
        let mut next = self.preferences.clone();
        let added = if let Some(index) = next.bookmarks.iter().position(|item| item.key() == key) {
            next.bookmarks.remove(index);
            false
        } else {
            if next.bookmarks.len() >= MAX_BOOKMARKS {
                return Err("The preview bookmark limit has been reached".into());
            }
            next.bookmarks.push(Bookmark {
                surah: key.0,
                ayah: key.1,
                page,
            });
            true
        };
        self.replace(next, surahs)?;
        Ok(added)
    }
    fn write_preferences(&mut self, next: &Preferences) -> Result<()> {
        let path = self.directory.path().join(STATE_FILE);
        // Refuse to clobber a changed/replaced profile or a new authored file
        // observed since load. The native replacement is pinned to this single
        // basename and cannot follow a redirect outside the owned directory.
        let current = read_saved(&path)?;
        let unchanged = match (&self.saved, &current) {
            (None, None) => true,
            (Some(expected), Some(current)) => {
                expected.identity == current.identity && expected.bytes == current.bytes
            }
            _ => false,
        };
        if !unchanged {
            return Err("Preview profile changed; reload before saving".into());
        }
        let bytes = serde_json::to_vec_pretty(&Envelope {
            schema: SCHEMA.into(),
            preferences: next.clone(),
        })?;
        if bytes.len() > MAX_STATE_BYTES {
            return Err("Preview preferences exceed their 64 KiB limit".into());
        }
        // Keep the last good settings before replacing them. A backup failure
        // does not block saving; the main file stays the source of truth.
        if let Some(current) = &current
            && parse_envelope(&current.bytes).is_ok()
        {
            let _ = profile_file::write_atomic(
                &self.directory.path().join(BACKUP_FILE),
                &current.bytes,
            );
        }
        profile_file::write_atomic(&path, &bytes)?;
        let published = read_saved(&path)?.ok_or("Published preview profile disappeared")?;
        if published.bytes != bytes {
            return Err("Published preview profile changed during verification".into());
        }
        self.saved = Some(published);
        Ok(())
    }
}

/// Keep damaged settings under a new name that nothing else writes, never
/// replacing an earlier kept copy.
fn keep_unreadable(directory: &Path, bytes: &[u8]) -> Result<PathBuf> {
    for n in 1..=20 {
        let path = directory.join(format!("{UNREADABLE_PREFIX}-{n}.json"));
        if fs::symlink_metadata(&path).is_err() {
            profile_file::write_atomic(&path, bytes)?;
            if fs::read(&path)? == bytes {
                return Ok(path);
            }
            return Err("The damaged settings file could not be kept".into());
        }
    }
    Err("Too many damaged settings files are kept already".into())
}

/// Opens the file itself, never a link's target.
fn open_unlinked(path: &Path) -> std::io::Result<File> {
    #[cfg(windows)]
    return OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x0020_0000) // FILE_FLAG_OPEN_REPARSE_POINT
        .open(path);
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
    }
}
fn read_saved(path: &Path) -> Result<Option<Saved>> {
    let mut file = match open_unlinked(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if file.metadata()?.len() > MAX_STATE_BYTES as u64 {
        return Err("Preview preferences exceed their 64 KiB read limit".into());
    }
    if file.metadata()?.permissions().readonly() {
        return Err("Preview preferences are read-only".into());
    }
    let identity = owned_file::identity_file(&file)?;
    let bytes = bounded_read(&mut file)?;
    if owned_file::identity_file(&file)? != identity {
        return Err("Preview profile identity changed during reading".into());
    }
    Ok(Some(Saved { identity, bytes }))
}
fn bounded_read(file: &mut File) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_STATE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_STATE_BYTES {
        return Err("Preview preferences grew beyond their read limit".into());
    }
    Ok(bytes)
}
fn valid_directory_path(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
        && path.components().all(|part| {
            let Component::Normal(name) = part else {
                return true;
            };
            name.to_str().is_some_and(|name| {
                !name.is_empty()
                    && !name.ends_with(['.', ' '])
                    && !name
                        .chars()
                        .any(|c| c.is_control() || "<>:\"|?*".contains(c))
            })
        })
}
fn create_and_pin_directory(path: &Path) -> Result<PinnedDirectory> {
    if !valid_directory_path(path) {
        return Err("Preview profile requires an absolute, unaliased directory".into());
    }
    let mut ancestor = path.to_path_buf();
    let mut missing: Vec<OsString> = Vec::new();
    loop {
        match fs::symlink_metadata(&ancestor) {
            Ok(_) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(
                    ancestor
                        .file_name()
                        .ok_or("Preview profile has no existing ancestor")?
                        .to_os_string(),
                );
                if !ancestor.pop() || missing.len() > 32 {
                    return Err("Preview profile ancestry exceeds its bound".into());
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
    let mut pin = PinnedDirectory::open(&ancestor)?;
    for name in missing.into_iter().rev() {
        let next = pin.path().join(name);
        match fs::create_dir(&next) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        // Existing and newly created entries alike must pass reparse/ancestry
        // validation. The previous pin stays live until the next one is ready.
        pin = PinnedDirectory::open(&next)?;
    }
    Ok(pin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    fn surahs() -> Vec<Surah> {
        vec![
            Surah {
                id: 1,
                name_simple: "Al-Fatihah".into(),
                name_arabic: "الفاتحة".into(),
                verses_count: 7,
            },
            Surah {
                id: 2,
                name_simple: "Al-Baqarah".into(),
                name_arabic: "البقرة".into(),
                verses_count: 286,
            },
        ]
    }
    fn folder() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "slint-preferences-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        root
    }
    fn encode(preferences: Preferences) -> Vec<u8> {
        serde_json::to_vec(&Envelope {
            schema: SCHEMA.into(),
            preferences,
        })
        .unwrap()
    }
    #[test]
    fn new_profiles_show_onboarding_but_existing_profiles_keep_their_choice() {
        let new = Preferences::default();
        assert!(!new.onboarding_complete && new.contextual);
        let legacy: Preferences = serde_json::from_str(r#"{"contextual":false}"#).unwrap();
        assert!(legacy.onboarding_complete);
        assert!(!legacy.contextual);
        let chosen: Preferences =
            serde_json::from_str(r#"{"onboardingComplete":false,"contextual":false}"#).unwrap();
        assert!(!chosen.onboarding_complete && !chosen.contextual);
    }
    #[test]
    fn defaults_match_native_and_validation_restores_safe_values() {
        let prefs = Preferences::default();
        assert!(prefs.contextual && prefs.show_clock && !prefs.clock_24);
        assert!(prefs.motion.is_none() && !prefs.remember_speed);
        assert!(!prefs.open_tafsir_on_click);
        assert_eq!((prefs.playback_rate, prefs.repeat_plays), (1., 1));
        let mut prefs = Preferences {
            arabic: false,
            theme: 99,
            current_page: 999,
            study_source: 1,
            study_text_size: 90,
            volume: f64::NAN,
            playback_rate: f64::INFINITY,
            reciter: 64,
            repeat_plays: 4,
            ..prefs
        };
        assert!(prefs.sanitize(&surahs()));
        assert_eq!(
            (
                prefs.theme,
                prefs.current_page,
                prefs.study_source,
                prefs.study_text_size
            ),
            (0, 604, 2, 26)
        );
        assert_eq!(
            (
                prefs.volume,
                prefs.playback_rate,
                prefs.reciter,
                prefs.repeat_plays
            ),
            (80., 1., 0, 1)
        );
        // Until stopped (0) and the listed counts are kept.
        for plays in REPEAT_PLAYS {
            let mut kept = Preferences {
                repeat_plays: plays,
                ..Preferences::default()
            };
            kept.sanitize(&surahs());
            assert_eq!(kept.repeat_plays, plays);
        }
    }
    #[test]
    fn invalid_duplicate_and_excessive_bookmarks_are_bounded() {
        let mut prefs = Preferences {
            bookmarks: (1..=200)
                .map(|ayah| Bookmark {
                    surah: 2,
                    ayah,
                    page: 42,
                })
                .collect(),
            ..Preferences::default()
        };
        prefs.bookmarks.insert(
            0,
            Bookmark {
                surah: 0,
                ayah: 1,
                page: 1,
            },
        );
        prefs.bookmarks.insert(
            1,
            Bookmark {
                surah: 1,
                ayah: 8,
                page: 1,
            },
        );
        prefs.bookmarks.insert(
            2,
            Bookmark {
                surah: 2,
                ayah: 1,
                page: 0,
            },
        );
        prefs.bookmarks.push(Bookmark {
            surah: 2,
            ayah: 10,
            page: 44,
        });
        assert!(prefs.sanitize(&surahs()));
        assert_eq!(prefs.bookmarks.len(), MAX_BOOKMARKS);
        assert_eq!(prefs.bookmarks[0].key(), (2, 1));
        assert_eq!(prefs.bookmarks.last().unwrap().key(), (2, 128));
    }
    #[test]
    fn missing_profile_round_trips_and_toggling_preserves_unrelated_files() {
        let root = folder();
        fs::write(root.join("authored.txt"), b"preserved").unwrap();
        let mut profile = Profile::load(&root, &surahs()).unwrap();
        assert!(!root.join(STATE_FILE).exists());
        assert!(profile.toggle_bookmark((2, 255), 42, &surahs()).unwrap());
        let mut next = profile.preferences().clone();
        next.current_page = 42;
        next.motion = Some(false);
        next.theme = 2;
        next.open_tafsir_on_click = true;
        next.search_shortcut = 1;
        next.listen_shortcut = 1;
        next.options_shortcut = 1;
        profile.replace(next, &surahs()).unwrap();
        drop(profile);
        let mut profile = Profile::load(&root, &surahs()).unwrap();
        assert_eq!(profile.preferences().current_page, 42);
        assert_eq!(profile.preferences().theme, 2);
        assert_eq!(profile.preferences().motion, Some(false));
        assert!(profile.preferences().open_tafsir_on_click);
        assert_eq!(
            (
                profile.preferences().search_shortcut,
                profile.preferences().listen_shortcut,
                profile.preferences().options_shortcut
            ),
            (1, 1, 1)
        );
        assert!(profile.preferences().contains_bookmark((2, 255)));
        assert!(!profile.toggle_bookmark((2, 255), 42, &surahs()).unwrap());
        assert_eq!(fs::read(root.join("authored.txt")).unwrap(), b"preserved");
        drop(profile);
        fs::remove_file(root.join(STATE_FILE)).unwrap();
        fs::remove_file(root.join("authored.txt")).unwrap();
        let _ = fs::remove_file(root.join(BACKUP_FILE));
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn downloaded_tafsir_choices_are_kept_for_their_language_only() {
        let mut prefs = Preferences {
            arabic: true,
            study_source: 4,
            ..Preferences::default()
        };
        prefs.sanitize(&surahs());
        assert_eq!(prefs.study_source, 4);
        prefs.study_source = 8;
        prefs.sanitize(&surahs());
        assert_eq!(prefs.study_source, 0);
        prefs.arabic = false;
        prefs.study_source = 8;
        prefs.sanitize(&surahs());
        assert_eq!(prefs.study_source, 8);
        prefs.study_source = 1;
        prefs.sanitize(&surahs());
        assert_eq!(prefs.study_source, 2);
    }
    #[test]
    fn older_and_newer_profiles_load_and_newer_fields_survive_a_save() {
        let root = folder();
        let path = root.join(STATE_FILE);
        // An older profile without recent fields gets their defaults.
        fs::write(
            &path,
            br#"{"schema":"quran-mushaf-slint-profile-v1","preferences":{"arabic":false,"theme":1}}"#,
        )
        .unwrap();
        let mut profile = Profile::load(&root, &surahs()).unwrap();
        assert!(!profile.preferences().arabic);
        assert_eq!(profile.preferences().theme, 1);
        assert!(profile.preferences().shortcuts.is_empty());
        drop(profile);
        // A newer profile with settings this version does not know still loads,
        // and saving here writes those settings back unchanged.
        fs::write(
            &path,
            br#"{"schema":"quran-mushaf-slint-profile-v1","preferences":{"arabic":true,"futureSetting":{"a":1}}}"#,
        )
        .unwrap();
        profile = Profile::load(&root, &surahs()).unwrap();
        let mut next = profile.preferences().clone();
        next.theme = 2;
        profile.replace(next, &surahs()).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["preferences"]["futureSetting"]["a"], 1);
        assert_eq!(written["preferences"]["theme"], 2);
        drop(profile);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn damaged_settings_recover_from_the_backup_and_are_kept() {
        let root = folder();
        let path = root.join(STATE_FILE);
        let mut profile = Profile::load(&root, &surahs()).unwrap();
        let mut first = profile.preferences().clone();
        first.theme = 1;
        profile.replace(first, &surahs()).unwrap();
        let mut second = profile.preferences().clone();
        second.theme = 2;
        profile.replace(second, &surahs()).unwrap();
        drop(profile);
        // The backup holds the save before the last one.
        assert!(root.join(BACKUP_FILE).exists());
        let damaged = b"{damaged".to_vec();
        fs::write(&path, &damaged).unwrap();
        let profile = Profile::load(&root, &surahs()).unwrap();
        assert_eq!(profile.preferences().theme, 1);
        let kept = profile.recovered().unwrap().to_path_buf();
        assert_eq!(fs::read(&kept).unwrap(), damaged);
        drop(profile);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn bad_json_oversize_and_unknown_schema_are_never_overwritten() {
        let root = folder();
        let path = root.join(STATE_FILE);
        for bytes in [
            b"{bad json".to_vec(),
            vec![b' '; MAX_STATE_BYTES + 1],
            b"{\"schema\":\"other-app\",\"preferences\":{}}".to_vec(),
        ] {
            fs::write(&path, &bytes).unwrap();
            assert!(Profile::load(&root, &surahs()).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn valid_schema_out_of_bound_values_are_normalized_without_rewriting() {
        let root = folder();
        let path = root.join(STATE_FILE);
        let original = encode(Preferences {
            current_page: 900,
            theme: 80,
            bookmarks: vec![Bookmark {
                surah: 2,
                ayah: 999,
                page: 42,
            }],
            ..Preferences::default()
        });
        fs::write(&path, &original).unwrap();
        let profile = Profile::load(&root, &surahs()).unwrap();
        assert_eq!(profile.preferences().current_page, 604);
        assert_eq!(profile.preferences().theme, 0);
        assert!(profile.preferences().bookmarks.is_empty());
        assert_eq!(fs::read(&path).unwrap(), original);
        drop(profile);
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn externally_changed_and_read_only_files_are_preserved() {
        let root = folder();
        let path = root.join(STATE_FILE);
        fs::write(&path, encode(Preferences::default())).unwrap();
        let mut profile = Profile::load(&root, &surahs()).unwrap();
        fs::write(&path, b"new authored contents").unwrap();
        assert!(profile.save(&surahs()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"new authored contents");
        drop(profile);
        let original_permissions = fs::metadata(&path).unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        assert!(Profile::load(&root, &surahs()).is_err());
        fs::set_permissions(&path, original_permissions).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    // Windows refuses to replace a file another program is reading.
    #[cfg(windows)]
    #[test]
    fn active_target_reader_prevents_replacement_and_keeps_in_memory_value() {
        let root = folder();
        let mut profile = Profile::load(&root, &surahs()).unwrap();
        profile.save(&surahs()).unwrap();
        let path = root.join(STATE_FILE);
        let original = fs::read(&path).unwrap();
        let reader = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let mut next = profile.preferences().clone();
        next.current_page = 50;
        assert!(profile.replace(next, &surahs()).is_err());
        assert_eq!(profile.preferences().current_page, 1);
        assert_eq!(fs::read(&path).unwrap(), original);
        // Only the settings and the backup of the last good save remain.
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        assert_eq!(fs::read(root.join(BACKUP_FILE)).unwrap(), original);
        drop(reader);
        drop(profile);
        fs::remove_file(path).unwrap();
        fs::remove_file(root.join(BACKUP_FILE)).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn hard_link_and_alternate_stream_targets_are_rejected() {
        let root = folder();
        let path = root.join(STATE_FILE);
        fs::write(&path, encode(Preferences::default())).unwrap();
        let link = root.join("linked.json");
        fs::hard_link(&path, &link).unwrap();
        assert!(Profile::load(&root, &surahs()).is_err());
        fs::remove_file(link).unwrap();
        // Alternate streams exist only on Windows (NTFS).
        #[cfg(windows)]
        {
            let stream = PathBuf::from(format!("{}:unknown", path.display()));
            let mut extra = File::create(&stream).unwrap();
            std::io::Write::write_all(&mut extra, b"authored stream").unwrap();
            drop(extra);
            assert!(Profile::load(&root, &surahs()).is_err());
            fs::remove_file(stream).unwrap();
        }
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn missing_child_directory_is_created_under_pinned_ancestry_only() {
        let root = folder();
        let child = root.join("SlintProfile");
        let profile = Profile::load(&child, &surahs()).unwrap();
        assert!(child.is_dir());
        assert!(Profile::load(&child.join(".."), &surahs()).is_err());
        assert!(Profile::load(&root.join("bad."), &surahs()).is_err());
        assert!(!root.join("bad.").exists());
        drop(profile);
        fs::remove_dir(child).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn same_thread_and_other_thread_owners_are_excluded_until_drop() {
        let root = folder();
        let owner = Profile::load(&root, &surahs()).unwrap();
        assert!(Profile::load(&root, &surahs()).is_err());
        let other_root = root.clone();
        let blocked = std::thread::spawn(move || Profile::load(&other_root, &surahs()).is_err())
            .join()
            .unwrap();
        assert!(blocked);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        drop(owner);
        let reopened = Profile::load(&root, &surahs()).unwrap();
        drop(reopened);
        fs::remove_dir(root).unwrap();
    }
}
