//! The Recite (beta) model: an optional download from this project's own
//! GitHub release, made only when the reader turns Recite on and asks for it.
//!
//! Each file has a pinned address, size and SHA-256. GitHub answers a release
//! download with one redirect to its file host; exactly that redirect is
//! followed, to the two hosts GitHub uses, and nothing else. A file is kept
//! only after its size and hash match, so an interrupted or altered download
//! never reaches the recognizer (recite.rs checks the hashes again on load).
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// The release that holds model r3. Assets cannot have folders, so each file
/// is listed with its place in the Recite folder.
const RELEASE: &str = "https://github.com/Thrpro/Quran-reader/releases/download/recite-model-r3/";

/// Hosts GitHub redirects release downloads to.
const FILE_HOSTS: [&str; 2] = [
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

pub struct ModelFile {
    /// The asset's name in the release.
    pub asset: &'static str,
    /// Where it goes in the Recite folder (as recite.rs expects it).
    pub path: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Model r3 and the word reference, matching recite.rs's `FILES`.
pub const FILES: [ModelFile; 3] = [
    ModelFile {
        asset: "model.onnx",
        path: "model/model.onnx",
        bytes: 67_755_820,
        sha256: "708e94991f40b84f8de67421c19712bd5c2b27825f5c3f574ebf673683981d28",
    },
    ModelFile {
        asset: "manifest.json",
        path: "model/manifest.json",
        bytes: 11_950,
        sha256: "fa528a070f90c95d53ea20418ea50ec735fe24c188ac9ef136f3c21a0fbccbed",
    },
    ModelFile {
        asset: "ref-v2.json",
        path: "reference/ref-v2.json",
        bytes: 4_749_281,
        sha256: "f236384ea91e81ad554ba2777bc4073c3ff41e34120343a8a474571c577b7727",
    },
];

/// The whole download, in bytes (about 72.5 MB).
pub const TOTAL_BYTES: u64 = FILES[0].bytes + FILES[1].bytes + FILES[2].bytes;

/// "72.5 MB": sizes are shown in decimal megabytes, as file managers do.
pub fn size_label(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.)
}

/// Where a download is kept: the profile's Recite folder.
pub fn folder(profile: &Path) -> PathBuf {
    profile.join("Recite")
}

/// Whether every file is present at its expected size. The hashes are checked
/// when the model is loaded, which reads the files anyway.
pub fn installed(root: &Path) -> bool {
    FILES.iter().all(|file| {
        fs::symlink_metadata(root.join(file.path))
            .is_ok_and(|m| m.is_file() && m.len() == file.bytes)
    })
}

/// Removes the downloaded files, then their folders if nothing else is in them.
pub fn remove(root: &Path) -> Result<()> {
    for file in &FILES {
        let path = root.join(file.path);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let _ = fs::remove_file(partial(&path));
    }
    // Only empty folders go; anything else a person put there stays.
    for dir in ["model", "reference", ""] {
        let _ = fs::remove_dir(root.join(dir));
    }
    Ok(())
}

fn partial(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        crate::fast_connect::agent(
            ureq::Agent::config_builder()
                .https_only(true)
                // The one redirect is checked and followed by hand below.
                .max_redirects(0)
                .max_redirects_will_error(false)
                .timeout_connect(Some(Duration::from_secs(15)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                .timeout_recv_body(Some(Duration::from_secs(120)))
                .user_agent(concat!("QuranMushafReader/", env!("CARGO_PKG_VERSION")))
                .build(),
        )
    })
}

/// Whether `url` is an HTTPS address on one of GitHub's file hosts.
fn file_host(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    FILE_HOSTS.contains(&host)
}

/// A download in progress, polled from the interface thread.
pub struct Download {
    cancel: Arc<AtomicBool>,
    done_bytes: Arc<AtomicU64>,
    result: Arc<Mutex<Option<std::result::Result<(), String>>>>,
}

impl Download {
    pub fn start(root: PathBuf) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let done_bytes = Arc::new(AtomicU64::new(0));
        let result = Arc::new(Mutex::new(None));
        let (c, d, r) = (cancel.clone(), done_bytes.clone(), result.clone());
        let spawned = thread::Builder::new()
            .name("recite-model".into())
            .spawn(move || {
                let outcome = download_all(&root, &c, &d).map_err(|e| e.to_string());
                if outcome.is_err() {
                    for file in &FILES {
                        let _ = fs::remove_file(partial(&root.join(file.path)));
                    }
                }
                *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
            });
        if let Err(error) = spawned {
            *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(error.to_string()));
        }
        Self {
            cancel,
            done_bytes,
            result,
        }
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    /// From 0 to 1.
    pub fn progress(&self) -> f32 {
        (self.done_bytes.load(Ordering::Acquire) as f64 / TOTAL_BYTES as f64).clamp(0., 1.) as f32
    }
    /// Some once finished: Ok, or why it failed or was cancelled.
    pub fn finished(&self) -> Option<std::result::Result<(), String>> {
        self.result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

fn download_all(root: &Path, cancel: &AtomicBool, done_bytes: &AtomicU64) -> Result<()> {
    let mut before = 0;
    for file in &FILES {
        let path = root.join(file.path);
        // A file already here and intact is not fetched again.
        let intact = fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == file.bytes)
            && crate::recitation::sha256(&fs::read(&path)?) == file.sha256;
        if !intact {
            let bytes = fetch(file, cancel, |n| {
                done_bytes.store(before + n, Ordering::Release)
            })?;
            if bytes.len() as u64 != file.bytes || crate::recitation::sha256(&bytes) != file.sha256
            {
                return Err(format!(
                    "{} did not match the expected file (size or SHA-256)",
                    file.asset
                )
                .into());
            }
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            let part = partial(&path);
            fs::write(&part, &bytes)?;
            if path.exists() {
                fs::remove_file(&path)?;
            }
            fs::rename(&part, &path)?;
        }
        before += file.bytes;
        done_bytes.store(before, Ordering::Release);
    }
    Ok(())
}

/// Fetches one asset into memory, following GitHub's one redirect.
fn fetch(file: &ModelFile, cancel: &AtomicBool, progress: impl Fn(u64)) -> Result<Vec<u8>> {
    let failed = |e: ureq::Error| -> Box<dyn std::error::Error + Send + Sync> {
        format!("The Recite model could not be downloaded: {e}").into()
    };
    let release = format!("{RELEASE}{}", file.asset);
    let first = agent().get(&release).call().map_err(failed)?;
    let mut response = if first.status().is_redirection() {
        let location = first
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        if !file_host(&location) {
            return Err("GitHub sent the Recite model download somewhere unexpected".into());
        }
        agent().get(&location).call().map_err(failed)?
    } else {
        first
    };
    if !response.status().is_success() {
        return Err(format!(
            "The Recite model download returned HTTP {}",
            response.status().as_u16()
        )
        .into());
    }
    if response
        .body()
        .content_length()
        .is_some_and(|n| n != file.bytes)
    {
        return Err(format!("{} is not the expected size", file.asset).into());
    }
    let mut reader = response.body_mut().with_config().limit(file.bytes).reader();
    let mut bytes = Vec::with_capacity(file.bytes as usize);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Download cancelled".into());
        }
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..n]);
        progress(bytes.len() as u64);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_files_match_the_recognizer_and_total_about_72_mb() {
        assert_eq!(TOTAL_BYTES, 72_517_051);
        assert_eq!(size_label(TOTAL_BYTES), "72.5 MB");
        for file in &FILES {
            assert_eq!(file.sha256.len(), 64);
            assert!(file.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(crate::recite::expected_hash(file.path) == Some(file.sha256));
        }
    }

    #[test]
    fn only_github_file_hosts_are_followed() {
        for good in [
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sp=r&sig=x",
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/1",
        ] {
            assert!(file_host(good), "{good}");
        }
        for bad in [
            "http://release-assets.githubusercontent.com/x",
            "https://release-assets.githubusercontent.com.example.com/x",
            "https://example.com/release-assets.githubusercontent.com/x",
            "https://evil.example/?https://objects.githubusercontent.com/",
            "",
        ] {
            assert!(!file_host(bad), "{bad}");
        }
    }

    #[test]
    fn install_check_and_removal_touch_only_the_model_files() {
        let root = std::env::temp_dir().join(format!("recite-model-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert!(!installed(&root));
        for file in &FILES {
            let path = root.join(file.path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, vec![0u8; file.bytes as usize]).unwrap();
        }
        assert!(installed(&root));
        fs::write(root.join("model/notes.txt"), b"mine").unwrap();
        remove(&root).unwrap();
        assert!(!installed(&root));
        // A file the person added keeps its folder.
        assert!(root.join("model/notes.txt").is_file());
        assert!(!root.join("reference").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
