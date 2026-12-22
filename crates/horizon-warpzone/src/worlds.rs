//! Progress sync: a Minecraft player's progress is their worlds. P1's single-player worlds
//! follow their Warpzone account as cloud saves: the world's small files packed in one save
//! (`world-…`), each region file (`*.mca`) a save of its own (`wr-…`, listed in the pack's
//! [`MANIFEST`]), so a session uploads only the regions it changed and no transfer is large
//! (Warpzone 0.3.51: 512 MB a save, 1 GB an account). After a session the world is packed and, once the player agrees ("Upload
//! your world?" / always), uploaded; when the game starts, worlds that are newer in the cloud
//! (played on another device) or only there are offered for download ("always" again
//! downloads by itself). A world replaced by a download is kept as a backup zip in
//! `backups/`, as vanilla's Make Backup names them.
//!
//! The game drives [`Flow`] from its title screen: [`Flow::start`] once, [`Flow::closed`]
//! after a world, [`Flow::poll`] every frame (a [`Prompt`] to show, worlds that arrived), and
//! [`Flow::answer`] with the player's choice. All network and file work runs on threads.

use crate::accounts::Job;
use std::collections::VecDeque;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use warpzone_core::accounts::Accounts;
use warpzone_core::protocol::sync::{Ask, BlobMeta};
use warpzone_core::sync::{Choice, SaveInfo, SaveState, Store};

/// The server's limit for one savegame (Warpzone 0.3.51's `[sync] blob_max_mb`).
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// The server's limit for all of an account's savegames (`blob_quota_mb`).
pub const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
/// The list of a world's region saves inside its pack.
pub const MANIFEST: &str = "warpzone-regions.json";

/// One region file of a world, synced as a save of its own.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Region {
    /// Its path in the world folder (`/` separated): `region/r.0.0.mca`, `DIM-1/entities/…`.
    pub path: String,
    /// The save it travels as ([`region_blob`]).
    pub blob: String,
    /// SHA-256 of its bytes, hex.
    pub sha256: String,
    pub size: u64,
}

/// What the player is asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Prompt {
    pub kind: Kind,
    /// The world's folder in `saves/`, and its name.
    pub folder: String,
    pub title: String,
    /// The other device (download, conflict).
    pub device: Option<String>,
    blob: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// "Upload your world?" [Upload] [Not now] [Always]
    Upload,
    /// "Download the newer world from …?" [Download] [Not now] [Always]
    Download,
    /// Changed here and on another device: [Use the other] [Keep this one]
    Conflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Upload, Download, or (conflict) use the other device's.
    Yes,
    /// Not now.
    No,
    Always,
    /// Conflict: keep this device's and upload it.
    Keep,
}

/// What the game hears from [`Flow::poll`].
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Ask(Prompt),
    /// This world came from the cloud: the world list reloads.
    Downloaded(String),
    /// A world was uploaded.
    Uploaded(String),
    /// A world is too large to sync.
    TooLarge(String),
}

/// The save name of a world folder: `world-<letters>-<hash>` (folders may hold any
/// character; save names 1-64 of `A-Z a-z 0-9 . _ -`).
pub fn blob_name(folder: &str) -> String {
    let safe: String = folder
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    // FNV-1a: stable everywhere.
    format!("world-{safe}-{:08x}", fnv(folder))
}

fn fnv(text: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in text.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h
}

/// The prefix of every region save of the world `folder`.
fn region_prefix(folder: &str) -> String {
    format!("wr-{:08x}-", fnv(folder))
}

/// The save name of the region file `path` of the world `folder`.
pub fn region_blob(folder: &str, path: &str) -> String {
    format!("{}{:08x}", region_prefix(folder), fnv(path))
}

fn is_region(rel: &str) -> bool {
    rel.ends_with(".mca")
}

/// Every file of the world (not `session.lock`), sorted, with its own time: an unchanged
/// world packs to the same bytes.
pub fn pack(world: &Path, out: impl Write + Seek) -> std::io::Result<()> {
    pack_files(world, out, |_| true, None)
}

/// The world's pack without its region files, which [`MANIFEST`] lists instead (the world
/// `folder`'s region saves); returns them.
pub fn pack_split(
    world: &Path,
    folder: &str,
    out: impl Write + Seek,
) -> std::io::Result<Vec<Region>> {
    use sha2::Digest;
    let mut files = Vec::new();
    walk(world, world, &mut files)?;
    files.sort();
    let mut regions = Vec::new();
    for rel in files
        .iter()
        .map(|r| r.replace('\\', "/"))
        .filter(|r| is_region(r))
    {
        let data = std::fs::read(world.join(&rel))?;
        regions.push(Region {
            blob: region_blob(folder, &rel),
            sha256: hex::encode(sha2::Sha256::digest(&data)),
            size: data.len() as u64,
            path: rel,
        });
    }
    let manifest = serde_json::to_vec_pretty(&regions).map_err(std::io::Error::other)?;
    pack_files(world, out, |rel| !is_region(rel), Some(&manifest))?;
    Ok(regions)
}

fn pack_files(
    world: &Path,
    out: impl Write + Seek,
    keep: impl Fn(&str) -> bool,
    manifest: Option<&[u8]>,
) -> std::io::Result<()> {
    let mut files = Vec::new();
    walk(world, world, &mut files)?;
    files.sort();
    let mut zip = zip::ZipWriter::new(out);
    if let Some(m) = manifest {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        zip.start_file(MANIFEST, options)
            .map_err(std::io::Error::other)?;
        zip.write_all(m)?;
    }
    for rel in files.into_iter().filter(|r| keep(&r.replace('\\', "/"))) {
        let path = world.join(&rel);
        let mut options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        if let Some(t) = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(zip_time)
        {
            options = options.last_modified_time(t);
        }
        zip.start_file(rel.replace('\\', "/"), options)
            .map_err(std::io::Error::other)?;
        std::io::copy(&mut std::fs::File::open(path)?, &mut zip)?;
    }
    zip.finish().map_err(std::io::Error::other)?;
    Ok(())
}

fn zip_time(t: std::time::SystemTime) -> Option<zip::DateTime> {
    let secs = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil from days (Howard Hinnant's algorithm), UTC.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let y = (yoe + era * 400 + i64::from(m <= 2)) as u16;
    zip::DateTime::from_date_and_time(
        y,
        m,
        d,
        (rem / 3600) as u8,
        (rem % 3600 / 60) as u8,
        (rem % 60) as u8,
    )
    .ok()
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            walk(root, &path, out)?;
        } else if kind.is_file() && entry.file_name() != "session.lock" {
            let rel = path.strip_prefix(root).map_err(std::io::Error::other)?;
            out.push(rel.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// The region saves a pack lists ([`MANIFEST`]); none in a pack of an older version, which
/// holds its regions itself.
pub fn manifest(zip: impl Read + Seek) -> std::io::Result<Vec<Region>> {
    let mut archive = zip::ZipArchive::new(zip).map_err(std::io::Error::other)?;
    let Ok(mut f) = archive.by_name(MANIFEST) else {
        return Ok(Vec::new());
    };
    let mut text = Vec::new();
    f.read_to_end(&mut text)?;
    serde_json::from_slice(&text).map_err(std::io::Error::other)
}

/// The world in `zip` becomes `saves/<folder>`; a world there already is zipped into
/// `backups/` first and replaced.
pub fn unpack(zip: impl Read + Seek, saves: &Path, folder: &str) -> std::io::Result<()> {
    unpack_with(zip, saves, folder, &[])
}

/// [`unpack`], with the region files the pack lists copied in from `regions` (each region's
/// path in the world and the file holding it).
pub fn unpack_with(
    zip: impl Read + Seek,
    saves: &Path,
    folder: &str,
    regions: &[(String, PathBuf)],
) -> std::io::Result<()> {
    let mut archive = zip::ZipArchive::new(zip).map_err(std::io::Error::other)?;
    let tmp = saves.join(format!(".warpzone-{folder}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(std::io::Error::other)?;
        let Some(rel) = f.enclosed_name() else {
            continue;
        };
        let dest = tmp.join(rel);
        if f.is_dir() {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::io::copy(&mut f, &mut std::fs::File::create(&dest)?)?;
    }
    let _ = std::fs::remove_file(tmp.join(MANIFEST));
    for (rel, file) in regions {
        // Only a plain relative path inside the world.
        let rel = Path::new(rel);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            continue;
        }
        let dest = tmp.join(rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::copy(file, &dest)?;
    }
    let world = saves.join(folder);
    if world.exists() {
        let backups = saves.parent().unwrap_or(saves).join("backups");
        std::fs::create_dir_all(&backups)?;
        let stamp = warpzone_core::protocol::now();
        let file =
            std::fs::File::create(backups.join(format!("{folder}-before-warpzone-{stamp}.zip")))?;
        pack(&world, file)?;
        std::fs::remove_dir_all(&world)?;
    }
    std::fs::rename(&tmp, &world)
}

/// A world's name from its level.dat would need NBT here: the game passes it in.
fn meta(folder: &str, title: &str) -> BlobMeta {
    let mut m = BlobMeta {
        title: Some(title.to_owned()),
        ..Default::default()
    };
    m.extra.insert("folder".into(), folder.into());
    m
}

fn folder_of(s: &SaveInfo) -> Option<String> {
    s.meta.extra.get("folder")?.as_str().map(str::to_owned)
}

type Work = Job<Result<Vec<Event>, String>>;

/// The sync of P1's worlds.
pub struct Flow {
    account: String,
    registered: bool,
    saves: PathBuf,
    jobs: Vec<Work>,
    asked: VecDeque<Prompt>,
}

fn store(account: &str) -> Result<Store, String> {
    Accounts::open()
        .sync(account, crate::GAME_ID)
        .map_err(|e| e.to_string())
}

fn api(account: &str) -> Result<warpzone_core::api::Api, String> {
    Accounts::open()
        .api(account, &warpzone_core::server_url())
        .map_err(|e| e.to_string())
}

/// After a fetch: what the cloud has that is newer, as downloads or questions.
fn offers(store: &Store, saves: &Path) -> Result<Vec<Event>, String> {
    let prefs = store.prefs().map_err(|e| e.to_string())?;
    let mut events = Vec::new();
    for s in store.saves().map_err(|e| e.to_string())? {
        let Some(folder) = folder_of(&s) else {
            continue;
        };
        if !s.name.starts_with("world-") {
            continue;
        }
        let kind = match s.state {
            SaveState::Cloud | SaveState::CloudNewer => Kind::Download,
            SaveState::Conflict => Kind::Conflict,
            _ => continue,
        };
        let prompt = Prompt {
            kind,
            title: s.meta.title.clone().unwrap_or_else(|| folder.clone()),
            device: s.cloud.as_ref().and_then(|c| c.device.clone()),
            folder,
            blob: s.name.clone(),
        };
        if kind == Kind::Download && prefs.download == Ask::Always {
            events.extend(download(store, &prompt, saves, Choice::UseRemote)?);
        } else {
            events.push(Event::Ask(prompt));
        }
    }
    Ok(events)
}

fn download(store: &Store, p: &Prompt, saves: &Path, choice: Choice) -> Result<Vec<Event>, String> {
    let api = api(store.account())?;
    store
        .resolve_save(&api, &p.blob, choice)
        .map_err(|e| e.to_string())?;
    if choice == Choice::KeepLocal {
        upload_world(store, &api, &p.folder, &p.blob)?;
        return Ok(vec![Event::Uploaded(p.folder.clone())]);
    }
    let zip = store
        .blob_path(&p.blob)
        .map_err(|e| e.to_string())?
        .ok_or("the download is missing")?;
    let regions = manifest(std::fs::File::open(&zip).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    // Each region the pack lists, downloaded unless this device has that one already.
    let info = store.saves().map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for r in &regions {
        let s = info.iter().find(|s| s.name == r.blob);
        let have = s.is_some_and(|s| s.local.is_some() && s.state == SaveState::Synced);
        let file = if have {
            store.blob_path(&r.blob).map_err(|e| e.to_string())?
        } else {
            Some(
                store
                    .download_blob(&api, &r.blob)
                    .map_err(|e| format!("region {}: {e}", r.path))?,
            )
        };
        files.push((
            r.path.clone(),
            file.ok_or_else(|| format!("region {} is missing", r.path))?,
        ));
    }
    let file = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    unpack_with(file, saves, &p.folder, &files).map_err(|e| e.to_string())?;
    log::info!(
        "Warpzone: world {} downloaded ({} regions)",
        p.folder,
        regions.len()
    );
    Ok(vec![Event::Downloaded(p.folder.clone())])
}

/// Upload the world `folder`: its region saves that changed here, then its pack `blob`.
fn upload_world(
    store: &Store,
    api: &warpzone_core::api::Api,
    folder: &str,
    blob: &str,
) -> Result<(), String> {
    let prefix = region_prefix(folder);
    for s in store.saves().map_err(|e| e.to_string())? {
        if s.name.starts_with(&prefix)
            && matches!(
                s.state,
                SaveState::Local | SaveState::LocalNewer | SaveState::Conflict
            )
        {
            if s.state == SaveState::Conflict {
                store
                    .resolve_save(api, &s.name, Choice::KeepLocal)
                    .map_err(|e| e.to_string())?;
            }
            store
                .upload_blob(api, &s.name)
                .map_err(|e| format!("region save {}: {e}", s.name))?;
        }
    }
    store.upload_blob(api, blob).map_err(|e| e.to_string())?;
    store.flush(api).map_err(|e| e.to_string())?;
    Ok(())
}

/// Warpzone fork: before a warp into `folder`: when the account's cloud has a newer copy of it
/// and this device has none (or an unchanged older one), download it now. Waits for it; true
/// when the world came from the cloud.
pub fn download_before_warp(player: &str, saves: &Path, folder: &str) -> bool {
    if !crate::enabled() {
        return false;
    }
    let Some(a) = crate::accounts::find(player).filter(|a| a.registered) else {
        return false;
    };
    let run = || -> Result<bool, String> {
        let store = store(&a.id)?;
        store.fetch(&api(&a.id)?).map_err(|e| e.to_string())?;
        let blob = blob_name(folder);
        let Some(s) = store
            .saves()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|s| s.name == blob)
        else {
            return Ok(false);
        };
        let missing = !saves.join(folder).join("level.dat").is_file();
        let newer = s.state == SaveState::CloudNewer || (s.state == SaveState::Cloud && missing);
        if !newer {
            return Ok(false);
        }
        eprintln!("Warpzone: warp: downloading {folder} from the cloud");
        let prompt = Prompt {
            kind: Kind::Download,
            folder: folder.to_owned(),
            title: folder.to_owned(),
            device: None,
            blob,
        };
        download(&store, &prompt, saves, Choice::UseRemote)?;
        Ok(true)
    };
    match run() {
        Ok(done) => done,
        Err(e) => {
            log::warn!("Warpzone: warp: {folder} not downloaded: {e}");
            false
        }
    }
}

impl Flow {
    /// P1 plays as `player`; `saves` is the game folder's `saves/`. Fetches the account's
    /// cloud worlds in the background. `None` without a Warpzone account.
    pub fn start(player: &str, saves: &Path) -> Option<Flow> {
        if !crate::enabled() {
            return None;
        }
        let a = crate::accounts::find(player)?;
        let mut flow = Flow {
            account: a.id.clone(),
            registered: a.registered,
            saves: saves.to_path_buf(),
            jobs: Vec::new(),
            asked: VecDeque::new(),
        };
        if a.registered {
            let (id, saves) = (a.id, saves.to_path_buf());
            flow.jobs.push(Job::spawn("Warpzone worlds", move || {
                let store = store(&id)?;
                store.fetch(&api(&id)?).map_err(|e| e.to_string())?;
                offers(&store, &saves)
            }));
        }
        Some(flow)
    }

    /// The account (now `player`) was registered or renamed: fetch its cloud worlds again,
    /// keeping the work and questions still pending.
    pub fn refresh(&mut self, player: &str) {
        let Some(a) = crate::accounts::find(player) else {
            return;
        };
        self.account = a.id.clone();
        self.registered = a.registered;
        if a.registered {
            let (id, saves) = (a.id, self.saves.clone());
            self.jobs.push(Job::spawn("Warpzone worlds", move || {
                let store = store(&id)?;
                store.fetch(&api(&id)?).map_err(|e| e.to_string())?;
                offers(&store, &saves)
            }));
        }
    }

    /// P1 left the world `folder` (named `title`), saved and closed: pack it and ask to upload
    /// it (or upload at once after "always").
    pub fn closed(&mut self, folder: &str, title: &str) {
        let (id, world, registered) = (
            self.account.clone(),
            self.saves.join(folder),
            self.registered,
        );
        let (folder, title) = (folder.to_owned(), title.to_owned());
        self.jobs.push(Job::spawn("Warpzone world upload", move || {
            let store = store(&id)?;
            let name = blob_name(&folder);
            let mut buf = std::io::Cursor::new(Vec::new());
            let regions = pack_split(&world, &folder, &mut buf).map_err(|e| e.to_string())?;
            let bytes = buf.into_inner();
            let total = bytes.len() as u64 + regions.iter().map(|r| r.size).sum::<u64>();
            if bytes.len() as u64 > MAX_BYTES
                || regions.iter().any(|r| r.size > MAX_BYTES)
                || total > MAX_TOTAL
            {
                log::info!("Warpzone: world {folder} is too large to sync ({total} bytes)");
                return Ok(vec![Event::TooLarge(folder)]);
            }
            // The regions first, each a save of its own: one that did not change is the same
            // save as before (its time is the file's), so only changed ones upload.
            for r in &regions {
                let file = world.join(&r.path);
                let data = std::fs::read(&file).map_err(|e| e.to_string())?;
                let mut m = BlobMeta {
                    title: Some(format!("{title}: {}", r.path)),
                    updated_at: std::fs::metadata(&file)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(1, |d| d.as_secs() as i64),
                    ..Default::default()
                };
                m.extra.insert("folder".into(), folder.clone().into());
                m.extra.insert("region".into(), r.path.clone().into());
                store
                    .put_blob(&r.blob, &data, m)
                    .map_err(|e| e.to_string())?;
            }
            store
                .put_blob(&name, &bytes, meta(&folder, &title))
                .map_err(|e| e.to_string())?;
            let info = store.saves().map_err(|e| e.to_string())?;
            let Some(s) = info.iter().find(|s| s.name == name) else {
                return Ok(Vec::new());
            };
            if s.queued {
                // "Always": on its way.
                if registered {
                    store.flush(&api(&id)?).map_err(|e| e.to_string())?;
                }
                return Ok(vec![Event::Uploaded(folder)]);
            }
            Ok(match s.state {
                SaveState::Local | SaveState::LocalNewer | SaveState::Conflict => {
                    vec![Event::Ask(Prompt {
                        kind: if s.state == SaveState::Conflict {
                            Kind::Conflict
                        } else {
                            Kind::Upload
                        },
                        device: s.cloud.as_ref().and_then(|c| c.device.clone()),
                        folder,
                        title,
                        blob: name,
                    })]
                }
                _ => Vec::new(),
            })
        }));
    }

    /// The next thing to show: a question (kept until [`Flow::answer`]), or what happened.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        self.jobs.retain(|j| match j.poll() {
            Some(Ok(events)) => {
                out.extend(events);
                false
            }
            Some(Err(e)) => {
                log::info!("Warpzone: world sync: {e}");
                false
            }
            None => true,
        });
        for e in &out {
            if let Event::Ask(p) = e
                && !self.asked.contains(p)
            {
                self.asked.push_back(p.clone());
            }
        }
        out.retain(|e| !matches!(e, Event::Ask(_)));
        out
    }

    /// The question to show now, if any.
    pub fn question(&self) -> Option<&Prompt> {
        self.asked.front()
    }

    /// The player answered the question shown.
    pub fn answer(&mut self, answer: Answer) {
        let Some(p) = self.asked.pop_front() else {
            return;
        };
        if answer == Answer::No {
            return;
        }
        let (id, saves) = (self.account.clone(), self.saves.clone());
        self.jobs.push(Job::spawn("Warpzone world sync", move || {
            let store = store(&id)?;
            if answer == Answer::Always {
                let mut prefs = store.prefs().map_err(|e| e.to_string())?;
                match p.kind {
                    Kind::Upload => prefs.upload = Ask::Always,
                    Kind::Download => prefs.download = Ask::Always,
                    Kind::Conflict => {}
                }
                store.set_prefs(prefs).map_err(|e| e.to_string())?;
            }
            match (p.kind, answer) {
                (Kind::Upload, _) => {
                    upload_world(&store, &api(&id)?, &p.folder, &p.blob)?;
                    Ok(vec![Event::Uploaded(p.folder)])
                }
                (Kind::Download, _) => download(&store, &p, &saves, Choice::UseRemote),
                (Kind::Conflict, Answer::Keep) => download(&store, &p, &saves, Choice::KeepLocal),
                (Kind::Conflict, _) => download(&store, &p, &saves, Choice::UseRemote),
            }
        }));
    }

    /// Something still runs (a test waits for it).
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worlds_pack_and_unpack_and_keep_what_they_replace() {
        let root = std::env::temp_dir().join(format!("hz-wz-worlds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let saves = root.join("saves");
        let w = saves.join("My World");
        std::fs::create_dir_all(w.join("region")).unwrap();
        std::fs::write(w.join("level.dat"), b"level").unwrap();
        std::fs::write(w.join("region/r.0.0.mca"), b"chunks").unwrap();
        std::fs::write(w.join("session.lock"), b"x").unwrap();
        let mut a = std::io::Cursor::new(Vec::new());
        pack(&w, &mut a).unwrap();
        let mut b = std::io::Cursor::new(Vec::new());
        pack(&w, &mut b).unwrap();
        assert_eq!(a.get_ref(), b.get_ref(), "the same world, the same bytes");
        std::fs::write(w.join("level.dat"), b"older").unwrap();
        a.set_position(0);
        unpack(a, &saves, "My World").unwrap();
        assert_eq!(std::fs::read(w.join("level.dat")).unwrap(), b"level");
        assert_eq!(
            std::fs::read(w.join("region/r.0.0.mca")).unwrap(),
            b"chunks"
        );
        assert!(!w.join("session.lock").exists());
        let backups: Vec<_> = std::fs::read_dir(root.join("backups")).unwrap().collect();
        assert_eq!(backups.len(), 1, "the replaced world is kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn regions_travel_apart_and_come_back_into_the_world() {
        let root = std::env::temp_dir().join(format!("hz-wz-regions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let saves = root.join("saves");
        let w = saves.join("Steve und Alex");
        std::fs::create_dir_all(w.join("region")).unwrap();
        std::fs::create_dir_all(w.join("DIM-1/region")).unwrap();
        std::fs::write(w.join("level.dat"), b"level").unwrap();
        std::fs::write(w.join("region/r.0.0.mca"), b"overworld").unwrap();
        std::fs::write(w.join("DIM-1/region/r.1.-1.mca"), b"nether").unwrap();
        let mut pack = std::io::Cursor::new(Vec::new());
        let regions = pack_split(&w, "Steve und Alex", &mut pack).unwrap();
        let paths: Vec<_> = regions.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["DIM-1/region/r.1.-1.mca", "region/r.0.0.mca"]);
        assert_ne!(regions[0].blob, regions[1].blob);
        for r in &regions {
            assert!(
                warpzone_core::protocol::sync::valid_blob_name(&r.blob),
                "{}",
                r.blob
            );
        }
        // The pack holds no region, only their list.
        pack.set_position(0);
        let names: Vec<String> = zip::ZipArchive::new(&mut pack)
            .unwrap()
            .file_names()
            .map(|n| n.unwrap().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with(".mca")), "{names:?}");
        pack.set_position(0);
        assert_eq!(manifest(&mut pack).unwrap(), regions);
        // Unpacked elsewhere from the pack and the region saves (as downloaded).
        let blobs = root.join("blobs");
        std::fs::create_dir_all(&blobs).unwrap();
        let files: Vec<_> = regions
            .iter()
            .map(|r| {
                let f = blobs.join(&r.blob);
                std::fs::copy(w.join(&r.path), &f).unwrap();
                (r.path.clone(), f)
            })
            .collect();
        let other = root.join("other");
        pack.set_position(0);
        unpack_with(pack, &other, "Steve und Alex", &files).unwrap();
        let back = other.join("Steve und Alex");
        assert_eq!(std::fs::read(back.join("level.dat")).unwrap(), b"level");
        assert_eq!(
            std::fs::read(back.join("DIM-1/region/r.1.-1.mca")).unwrap(),
            b"nether"
        );
        assert_eq!(
            std::fs::read(back.join("region/r.0.0.mca")).unwrap(),
            b"overworld"
        );
        assert!(!back.join(MANIFEST).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn save_names_are_valid_and_distinct() {
        let a = blob_name("New World");
        let b = blob_name("New_World");
        assert_ne!(a, b);
        for n in [a, b, blob_name(&"ü".repeat(80))] {
            assert!(warpzone_core::protocol::sync::valid_blob_name(&n), "{n}");
        }
    }
}
