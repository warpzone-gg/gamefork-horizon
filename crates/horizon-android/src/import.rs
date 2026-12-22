//! Warpzone fork: importing the game files on Android. The zip holds one prepared folder
//! (`horizon-resources.json` at its top, written by `horizon-client --export-android` or sent
//! by the Warpzone launcher with `android_zip`); it is read as a stream, so a `content://` URI
//! from the Files app needs no copy first, and unpacked into the app's own folder.
use std::{
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};

use android_activity::AndroidApp;

use crate::say;

#[derive(Debug)]
pub(crate) enum Source {
    Uri(String),
    File(PathBuf),
}

/// Where imported files live: the same folder the desktop game prepares into.
pub(crate) fn target(home: &Path) -> PathBuf {
    home.join("prepared")
        .join("resources")
        .join(horizon_core::VANILLA_VERSION)
}

/// A zip an `adb push` (or a USB copy) put into the app's external folder.
pub(crate) fn pushed_zip(external: &Path) -> Option<PathBuf> {
    std::fs::read_dir(external)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")) && p.is_file())
}

/// How far the import is, read by the screen.
#[derive(Default)]
pub(crate) struct Progress {
    pub bytes: AtomicU64,
    /// The zip's size when known (a file), else 0.
    pub total: AtomicU64,
    pub files: AtomicUsize,
    pub done: AtomicBool,
    pub failed: Mutex<Option<String>>,
}

pub(crate) fn start(app: AndroidApp, source: Source, target: PathBuf) -> Arc<Progress> {
    let progress = Arc::new(Progress::default());
    let shared = progress.clone();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let result = run(&app, &source, &target, &shared);
        match &result {
            Ok(()) => {
                say(&format!(
                    "Horizon: imported {} files ({} MiB) in {:.1}s",
                    shared.files.load(Ordering::Relaxed),
                    shared.bytes.load(Ordering::Relaxed) >> 20,
                    started.elapsed().as_secs_f32()
                ));
                if let Source::File(path) = &source {
                    // Ours to remove: the external folder belongs to the app.
                    let _ = std::fs::remove_file(path);
                }
            }
            Err(e) => {
                say(&format!("Horizon: import failed: {e}"));
                if let Ok(mut slot) = shared.failed.lock() {
                    *slot = Some(e.clone());
                }
            }
        }
        shared.done.store(true, Ordering::Release);
    });
    progress
}

/// Counts what passes through.
struct Counting<R> {
    inner: R,
    progress: Arc<Progress>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.progress.bytes.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn run(
    app: &AndroidApp,
    source: &Source,
    target: &Path,
    progress: &Arc<Progress>,
) -> Result<(), String> {
    let reader: Box<dyn Read> = match source {
        Source::Uri(uri) => Box::new(crate::intent::UriReader::open(app, uri)?),
        Source::File(path) => {
            let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if let Ok(meta) = file.metadata() {
                progress.total.store(meta.len(), Ordering::Relaxed);
            }
            Box::new(file)
        }
    };
    let parent = target.parent().ok_or("no parent folder")?;
    let staging = parent.join(".importing");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let mut stream = BufReader::with_capacity(
        1 << 20,
        Counting {
            inner: reader,
            progress: progress.clone(),
        },
    );
    loop {
        let entry = zip::read::read_zipfile_from_stream(&mut stream)
            .map_err(|e| format!("not a readable zip: {e}"))?;
        let Some(mut entry) = entry else { break };
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let out = staging.join(&name);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut file =
            std::fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        std::io::copy(&mut entry, &mut file).map_err(|e| format!("{}: {e}", name.display()))?;
        progress.files.fetch_add(1, Ordering::Relaxed);
    }
    let root = find_root(&staging, 3).ok_or(
        "this zip does not hold Horizon's game files (no horizon-resources.json)".to_string(),
    )?;
    let _ = std::fs::remove_dir_all(target);
    std::fs::rename(&root, target).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

/// The folder holding `horizon-resources.json`, at most `depth` levels down.
fn find_root(dir: &Path, depth: usize) -> Option<PathBuf> {
    if dir.join("horizon-resources.json").is_file() {
        return Some(dir.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .find_map(|e| find_root(&e.path(), depth - 1))
}
