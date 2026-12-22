//! Warpzone fork: the game prepares its own files (no Horizon launcher). Started without
//! prepared resources, it finds the player's own Minecraft: Java Edition 26.3 (the folder the
//! Warpzone launcher hands over as `WARPZONE_DATA_MINECRAFT`, `HORIZON_MINECRAFT_DIR`, else the
//! official launcher's folder), runs the bundled `horizon-prepare` with its progress on screen,
//! and starts again on the prepared files. Nothing of Mojang's leaves the player's machine.
//!
//! Prepared files live in the game's home (`HORIZON_HOME`, else the platform data folder's
//! `horizon/`): `prepared/` is horizon-prepare's root (research-lock.json and the exporters,
//! copied from the release), its resources go to `prepared/resources/26.3`.
use super::*;
use horizon_client::ui_theme::{self, Face, color};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use winit::event::MouseButton;

/// Where prepared resources of this build go.
pub(super) fn prepared_dir() -> PathBuf {
    horizon_client::logging::game_home()
        .join("prepared")
        .join("resources")
        .join(horizon_core::VANILLA_VERSION)
}

/// The preparer this build ships: a resource folder made by another one is prepared again
/// (a repeat run with nothing changed starts no JVM).
fn stamp() -> String {
    format!(
        "{} {}",
        horizon_warpzone::version(),
        horizon_core::VANILLA_VERSION
    )
}

/// The prepared folder, when it is complete and this build's preparer made it.
pub(super) fn ready() -> Option<PathBuf> {
    let dir = prepared_dir();
    let current = std::fs::read_to_string(dir.join(".warpzone-prepared")).ok()?;
    (current.trim() == stamp() && dir.join("horizon-resources.json").is_file()).then_some(dir)
}

/// The player's Minecraft folder: one with the pinned version's json and jar.
fn minecraft_dir() -> Option<PathBuf> {
    let v = horizon_core::VANILLA_VERSION;
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
    };
    let home = env("HOME").or_else(|| env("USERPROFILE"));
    let mut candidates: Vec<PathBuf> = Vec::new();
    candidates.extend(env("WARPZONE_DATA_MINECRAFT"));
    candidates.extend(env("HORIZON_MINECRAFT_DIR"));
    if cfg!(windows) {
        candidates.extend(env("APPDATA").map(|a| a.join(".minecraft")));
    } else if cfg!(target_os = "macos") {
        candidates.extend(
            home.as_ref()
                .map(|h| h.join("Library/Application Support/minecraft")),
        );
    } else if let Some(h) = &home {
        candidates.push(h.join(".minecraft"));
        candidates.push(h.join(".var/app/com.mojang.Minecraft/.minecraft"));
    }
    candidates.into_iter().find(|d| {
        let ver = d.join("versions").join(v);
        ver.join(format!("{v}.json")).is_file() && ver.join(format!("{v}.jar")).is_file()
    })
}

/// A Java runtime in the Minecraft folder: the official launcher's `runtime/` or a `java/`
/// folder beside it (portable installs). horizon-prepare also tries JAVA_HOME and the PATH.
fn java_home(minecraft: &Path) -> Option<PathBuf> {
    let has_java = |d: &Path| {
        d.join("bin")
            .join(if cfg!(windows) { "java.exe" } else { "java" })
            .is_file()
    };
    let mut found = horizon_prepare::java::minecraft_runtimes(&minecraft.join("runtime"));
    if let Ok(entries) = std::fs::read_dir(minecraft.join("java")) {
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        found.extend(dirs.into_iter().filter(|d| has_java(d)));
    }
    found.into_iter().next()
}

/// The free server jar of the pinned version: in the Minecraft folder (`server-jars/`,
/// `versions/<v>/server.jar`), `HORIZON_SERVER_JAR`, a copy kept from an earlier preparation,
/// else Mojang's own download (its URL is in the player's version file).
fn server_jar(
    minecraft: &Path,
    keep: &Path,
    log: &dyn Fn(String),
) -> std::result::Result<PathBuf, String> {
    let v = horizon_core::VANILLA_VERSION;
    let env = std::env::var_os("HORIZON_SERVER_JAR").map(PathBuf::from);
    for jar in env.into_iter().chain([
        minecraft.join("server-jars").join(format!("{v}.jar")),
        minecraft.join("versions").join(v).join("server.jar"),
        keep.to_path_buf(),
    ]) {
        if jar.is_file() {
            return Ok(jar);
        }
    }
    let json: serde_json::Value = serde_json::from_slice(
        &std::fs::read(minecraft.join("versions").join(v).join(format!("{v}.json")))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let url = json["downloads"]["server"]["url"]
        .as_str()
        .ok_or("the version file names no server download")?;
    log(format!("Downloading the {v} server jar from Mojang"));
    let mut body = Vec::new();
    std::io::Read::read_to_end(
        &mut ureq::get(url)
            .call()
            .map_err(|e| format!("the server jar: {e}"))?
            .into_reader(),
        &mut body,
    )
    .map_err(|e| e.to_string())?;
    if let Some(parent) = keep.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let partial = keep.with_extension("partial");
    std::fs::write(&partial, body)
        .and_then(|()| std::fs::rename(&partial, keep))
        .map_err(|e| e.to_string())?;
    Ok(keep.to_path_buf())
}

/// What the release (or the checkout) gives horizon-prepare: its binary and the folder with
/// research-lock.json and the precompiled exporters.
fn preparer() -> std::result::Result<(PathBuf, PathBuf), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("no executable folder")?.to_path_buf();
    let binary = dir.join(if cfg!(windows) {
        "horizon-prepare.exe"
    } else {
        "horizon-prepare"
    });
    if !binary.is_file() {
        return Err(format!("{} is missing", binary.display()));
    }
    let source = dir
        .ancestors()
        .find(|d| d.join("research-lock.json").is_file())
        .ok_or("research-lock.json is missing beside the game")?
        .to_path_buf();
    Ok((binary, source))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &target)?;
        } else {
            std::fs::copy(e.path(), target)?;
        }
    }
    Ok(())
}

/// Shared between the preparing thread and the window.
#[derive(Default)]
struct Progress {
    fraction: f32,
    line: String,
    /// Done: Ok(the resources), or why not.
    result: Option<std::result::Result<PathBuf, String>>,
}

fn run_preparation(state: &Mutex<Progress>) -> std::result::Result<PathBuf, String> {
    let log = |line: String| {
        log::info!("Horizon: prepare: {line}");
        state.lock().unwrap().line = line;
    };
    let minecraft = minecraft_dir().ok_or_else(|| {
        format!(
            "No Minecraft: Java Edition {v} was found. Play {v} once in the official Minecraft \
             launcher, or pick your Minecraft folder for Horizon in the Warpzone launcher.",
            v = horizon_core::VANILLA_VERSION
        )
    })?;
    log(format!("Your Minecraft: {}", minecraft.display()));
    let (binary, source) = preparer()?;
    let home = horizon_client::logging::game_home().join("prepared");
    let root = home.join("root");
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    std::fs::copy(
        source.join("research-lock.json"),
        root.join("research-lock.json"),
    )
    .map_err(|e| e.to_string())?;
    // What the exporters' key covers, and the bundle (xtask package puts them in a release).
    for tree in [
        "exporters",
        "mods/horizon/src/test/java",
        "crates/horizon-prepare/src",
    ] {
        if source.join(tree).is_dir() {
            let _ = std::fs::remove_dir_all(root.join(tree));
            copy_tree(&source.join(tree), &root.join(tree)).map_err(|e| e.to_string())?;
        }
    }
    let jar = server_jar(
        &minecraft,
        &home
            .join("server-jars")
            .join(format!("{}.jar", horizon_core::VANILLA_VERSION)),
        &log,
    )?;
    let out = prepared_dir();
    let mut cmd = std::process::Command::new(&binary);
    cmd.arg("--root")
        .arg(&root)
        .args(["--prepare", "--complete", "--progress", "json"])
        .arg("--minecraft-dir")
        .arg(&minecraft)
        .arg("--server-jar")
        .arg(&jar)
        .arg("--output")
        .arg(&out)
        .current_dir(&root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(java) = java_home(&minecraft) {
        cmd.arg("--java-home").arg(java);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{}: {e}", binary.display()))?;
    let stderr = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut e) = stderr {
            let _ = std::io::Read::read_to_string(&mut e, &mut text);
        }
        text
    });
    let mut error = None;
    if let Some(stdout) = child.stdout.take() {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(|l| l.ok())
        {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                log(line);
                continue;
            };
            if let Some(f) = v.get("fraction").and_then(serde_json::Value::as_f64) {
                state.lock().unwrap().fraction = f as f32;
            }
            if let Some(m) = v.get("message").and_then(serde_json::Value::as_str) {
                log(m.to_owned());
            }
            if let Some(e) = v.get("error").and_then(serde_json::Value::as_str) {
                error = Some(e.to_owned());
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let stderr = errors.join().unwrap_or_default();
    if !status.success() {
        return Err(error.unwrap_or_else(|| {
            stderr
                .lines()
                .last()
                .unwrap_or("horizon-prepare failed")
                .trim_start_matches("error: ")
                .to_owned()
        }));
    }
    std::fs::write(out.join(".warpzone-prepared"), stamp()).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Start the game again, on the prepared files.
pub(super) fn restart(resources: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--resources") {
        args.drain(i..(i + 2).min(args.len()));
    }
    let mut cmd = std::process::Command::new(exe);
    cmd.args(&args).arg("--resources").arg(resources);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(cmd.exec().into())
    }
    #[cfg(not(unix))]
    {
        cmd.spawn()?;
        std::process::exit(0);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Retry,
    Quit,
}

struct Preparing {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    gui: UiResources,
    pointer: (f64, f64),
    api: horizon_client::graphics::GraphicsApi,
    settings: Settings,
    error: Option<Box<dyn std::error::Error>>,
    state: Arc<Mutex<Progress>>,
    done: Option<PathBuf>,
    /// The buttons as last drawn, in dp: clicks hit exactly what is on screen.
    hits: Vec<([f32; 4], Action)>,
}

fn start_thread(state: &Arc<Mutex<Progress>>) {
    *state.lock().unwrap() = Progress::default();
    let st = state.clone();
    std::thread::spawn(move || {
        let r = run_preparation(&st);
        if let Err(e) = &r {
            log::error!("Horizon: preparing the game files: {e}");
        }
        st.lock().unwrap().result = Some(r);
    });
}

/// Prepare with a window showing how far it got; on success the game starts again on the
/// prepared files (this call does not return then).
pub(super) fn show(looked_in: &Path, settings: &Settings) -> Result<()> {
    let state = Arc::new(Mutex::new(Progress::default()));
    start_thread(&state);
    let mut app = Preparing {
        window: None,
        renderer: None,
        gui: UiResources {
            atlas: HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
                looked_in.to_path_buf(),
            ))?,
            panorama: Arc::new(horizon_client::gfx::panorama::Faces::colour([0; 4])),
            splashes: Arc::from(""),
        },
        pointer: (0.0, 0.0),
        api: settings.horizon.effective_api(),
        settings: settings.clone(),
        error: None,
        state,
        done: None,
        hits: Vec::new(),
    };
    super::event_loop()?.run_app(&mut app)?;
    if let Some(e) = app.error {
        return Err(e);
    }
    match app.done {
        Some(resources) => restart(&resources),
        None => Ok(()),
    }
}

/// Without a window (`--offscreen` runs, scripts): prepare in this thread, printing progress.
pub(super) fn prepare_now() -> std::result::Result<PathBuf, String> {
    let state = Mutex::new(Progress::default());
    run_preparation(&state)
}

/// Warpzone fork: this screen's text in our six languages (it shows before Minecraft's own
/// language files exist). Chinese stays English here: the theme's font has no CJK glyphs.
const PREPARE_FTL: [(&str, &str); 5] = [
    (
        "en",
        "hz-prepare-title = Preparing Minecraft's files\nhz-prepare-intro = Horizon plays from your own copy of Minecraft: Java Edition. It is building its game files from it now, once; this takes a minute or two.\nhz-prepare-failed = Horizon could not prepare its files: { $error }\nhz-prepare-quit = Quit\nhz-prepare-retry = Try again\n",
    ),
    (
        "de",
        "hz-prepare-title = Minecrafts Dateien werden vorbereitet\nhz-prepare-intro = Horizon spielt mit deiner eigenen Kopie von Minecraft: Java Edition. Daraus baut es jetzt einmalig seine Spieldateien; das dauert ein, zwei Minuten.\nhz-prepare-failed = Horizon konnte seine Dateien nicht vorbereiten: { $error }\nhz-prepare-quit = Beenden\nhz-prepare-retry = Erneut versuchen\n",
    ),
    (
        "fr",
        "hz-prepare-title = Préparation des fichiers de Minecraft\nhz-prepare-intro = Horizon joue à partir de votre propre copie de Minecraft: Java Edition. Il en construit maintenant ses fichiers de jeu, une seule fois ; cela prend une minute ou deux.\nhz-prepare-failed = Horizon n'a pas pu préparer ses fichiers : { $error }\nhz-prepare-quit = Quitter\nhz-prepare-retry = Réessayer\n",
    ),
    (
        "es",
        "hz-prepare-title = Preparando los archivos de Minecraft\nhz-prepare-intro = Horizon se juega con tu propia copia de Minecraft: Java Edition. Ahora crea sus archivos de juego a partir de ella, una sola vez; tarda uno o dos minutos.\nhz-prepare-failed = Horizon no pudo preparar sus archivos: { $error }\nhz-prepare-quit = Salir\nhz-prepare-retry = Reintentar\n",
    ),
    (
        "ru",
        "hz-prepare-title = Подготовка файлов Minecraft\nhz-prepare-intro = Horizon работает с вашей собственной копией Minecraft: Java Edition. Сейчас он один раз создаёт из неё свои игровые файлы; это займёт минуту-другую.\nhz-prepare-failed = Horizon не смог подготовить свои файлы: { $error }\nhz-prepare-quit = Выйти\nhz-prepare-retry = Повторить\n",
    ),
];

fn prepare_text(id: &str) -> String {
    prepare_text_with(id, "")
}

fn prepare_text_with(id: &str, error: &str) -> String {
    use horizon_warpzone::warpzone_kit::i18n;
    static ADDED: std::sync::Once = std::sync::Once::new();
    ADDED.call_once(|| {
        for (lang, ftl) in PREPARE_FTL {
            if let Err(e) = i18n::add_catalog(lang, ftl) {
                log::warn!("Warpzone: prepare texts ({lang}): {e}");
            }
        }
    });
    if i18n::language().starts_with("zh") {
        let prefix = format!("{id} = ");
        return PREPARE_FTL[0]
            .1
            .lines()
            .find_map(|l| l.strip_prefix(prefix.as_str()))
            .unwrap_or(id)
            .replace("{ $error }", error);
    }
    i18n::format(id, &[("error", i18n::Arg::from(error))])
}

impl Preparing {
    fn size(&self) -> [u32; 2] {
        self.renderer
            .as_ref()
            .map_or([1280, 720], |r| [r.config.width, r.config.height])
    }

    fn buttons(&self, ui: &ui_theme::Ui, y: f32) -> Vec<([f32; 4], String, Action)> {
        let failed = matches!(self.state.lock().unwrap().result, Some(Err(_)));
        let mut list = Vec::new();
        let mut x = ((ui.w - 560.0_f32.min(ui.w - 64.0)) / 2.0).round();
        let mut items = vec![(prepare_text("hz-prepare-quit"), Action::Quit)];
        if failed {
            items.insert(0, (prepare_text("hz-prepare-retry"), Action::Retry));
        }
        for (label, action) in items {
            let w = (ui.measure(Face::Medium, sizes().ui, &label) + 40.0).round();
            list.push(([x, y, w, sizes().control_large], label, action));
            x += w + 12.0;
        }
        list
    }

    fn draw(&mut self) {
        let mut batch = HudBatch::new(self.size(), self.settings.gui_scale_inputs());
        let cursor = (
            self.pointer.0 as f32 / batch.scale,
            self.pointer.1 as f32 / batch.scale,
        );
        {
            let mut ui = ui_theme::Ui::new(&self.gui.atlas, &mut batch, cursor);
            let (fraction, line, result) = {
                let s = self.state.lock().unwrap();
                (s.fraction, s.line.clone(), s.result.clone())
            };
            let width = 560.0_f32.min(ui.w - 64.0).max(160.0);
            let x = ((ui.w - width) / 2.0).round();
            let mut y = (ui.h / 2.0 - 120.0).max(24.0).round();
            ui.rounded(0.0, 0.0, ui.w, ui.h, 0.0, color::bg());
            ui.text_line(
                Face::Medium,
                sizes().title,
                40.0,
                x,
                y,
                color::text(),
                &prepare_text("hz-prepare-title"),
            );
            y += 56.0;
            let body = match &result {
                Some(Err(e)) => prepare_text_with("hz-prepare-failed", &e.to_string()),
                _ => prepare_text("hz-prepare-intro"),
            };
            for l in wrap(&ui, Face::Regular, sizes().body, &body, width) {
                ui.text_line(
                    Face::Regular,
                    sizes().body,
                    24.0,
                    x,
                    y,
                    color::text(),
                    &l,
                );
                y += 24.0;
            }
            y += 16.0;
            if !matches!(result, Some(Err(_))) {
                ui.rounded(x, y, width, 8.0, 4.0, color::raised());
                ui.rounded(
                    x,
                    y,
                    (width * fraction.clamp(0.0, 1.0)).max(8.0),
                    8.0,
                    4.0,
                    color::accent(),
                );
                y += 24.0;
                for l in wrap(&ui, Face::Regular, ui_theme::small(), &line, width)
                    .iter()
                    .take(2)
                {
                    ui.text_line(Face::Regular, ui_theme::small(), 18.0, x, y, color::muted(), l);
                    y += 18.0;
                }
            }
            y += 16.0;
            let buttons = self.buttons(&ui, y);
            self.hits = buttons.iter().map(|(r, _, a)| (*r, *a)).collect();
            for (r, label, action) in buttons {
                let hovered = cursor.0 >= r[0]
                    && cursor.0 < r[0] + r[2]
                    && cursor.1 >= r[1]
                    && cursor.1 < r[1] + r[3];
                let (plate, ink) = match (action, hovered) {
                    (Action::Retry, false) => (color::accent(), color::on_accent()),
                    (Action::Retry, true) => {
                        (color::with_alpha(color::accent(), 0.85), color::on_accent())
                    }
                    (Action::Quit, false) => (color::raised(), color::text()),
                    (Action::Quit, true) => (color::hover(), color::text()),
                };
                ui.rounded(r[0], r[1], r[2], r[3], r[3] / 2.0, plate);
                let lw = ui.measure(Face::Medium, sizes().ui, &label);
                ui.text_line(
                    Face::Medium,
                    sizes().ui,
                    r[3],
                    r[0] + ((r[2] - lw) / 2.0).round(),
                    r[1],
                    ink,
                    &label,
                );
            }
            ui.finish();
        }
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        match renderer.render(&loading_frame(&batch)) {
            Ok(true) => {}
            Ok(false) => horizon_client::ui_theme::reset_atlas(),
            Err(e) => log::warn!("Horizon: frame failed: {e}"),
        }
    }

    fn click(&mut self, event_loop: &ActiveEventLoop) {
        let scale = HudBatch::new(self.size(), self.settings.gui_scale_inputs()).scale;
        let c = (self.pointer.0 as f32 / scale, self.pointer.1 as f32 / scale);
        let action = self
            .hits
            .iter()
            .find(|(r, _)| c.0 >= r[0] && c.0 < r[0] + r[2] && c.1 >= r[1] && c.1 < r[1] + r[3])
            .map(|(_, a)| *a);
        match action {
            Some(Action::Quit) => event_loop.exit(),
            Some(Action::Retry) => start_thread(&self.state),
            None => {}
        }
    }
}

/// The menus' type scale and shapes, in dp.
fn sizes() -> &'static horizon_client_render::menu_style::Sizes {
    &horizon_client_render::menu_style::get().sizes
}

fn wrap(ui: &ui_theme::Ui, face: Face, size: f32, text: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && ui.measure(face, size, &candidate) > width {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

impl ApplicationHandler for Preparing {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes =
            horizon_client::window::with_icon(Window::default_attributes().with_title("Horizon"))
                .with_inner_size(winit::dpi::LogicalSize::new(1040.0, 700.0));
        let made = event_loop
            .create_window(attributes)
            .map_err(Into::into)
            .and_then(|window| {
                let window = Arc::new(window);
                let renderer = loading_renderer(
                    window.clone(),
                    false,
                    Some(&self.gui.atlas),
                    Some(&self.gui.panorama),
                    None,
                    self.api,
                    false,
                    horizon_client::graphics::RayTracingMode::Auto,
                )?;
                Ok((window, renderer))
            });
        match made {
            Ok((window, renderer)) => {
                window.request_redraw();
                self.window = Some(window);
                self.renderer = Some(renderer);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone().filter(|w| w.id() == id) else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
                window.request_redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x, position.y);
                window.request_redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.click(event_loop),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && event.physical_key == PhysicalKey::Code(KeyCode::Escape) =>
            {
                event_loop.exit()
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if horizon_threads::stop_requests() > 0 {
            event_loop.exit();
            return;
        }
        if let Some(Ok(dir)) = self.state.lock().unwrap().result.clone() {
            self.done = Some(dir);
            event_loop.exit();
            return;
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + Duration::from_millis(100),
        ));
    }
}

/// Warpzone fork: the prepared game files as one zip for the Android app (which cannot prepare
/// them: no Java there). Prepares first when needed. Entries sit under `<version>/`, stored (the
/// files are mostly compressed already, and the phone unpacks it as a stream).
pub(super) fn export_android(dest: Option<PathBuf>) -> Result<PathBuf> {
    let source = match ready() {
        Some(dir) => dir,
        None => {
            let dev = Path::new(".local/horizon-client").join(horizon_core::VANILLA_VERSION);
            if dev.join("horizon-resources.json").is_file() {
                dev
            } else {
                prepare_now()?
            }
        }
    };
    let dest = dest.unwrap_or_else(|| {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_default();
        home.join("Downloads").join(format!(
            "Horizon-{}-android.zip",
            horizon_core::VANILLA_VERSION
        ))
    });
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = dest.with_extension("zip.part");
    let file = std::fs::File::create(&partial)?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(false);
    let mut stack = vec![source.clone()];
    let mut files = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_none_or(|e| e != "log" && e != "lock") {
                files.push(path);
            }
        }
    }
    files.sort();
    for path in files {
        let relative = path.strip_prefix(&source)?;
        let name = format!(
            "{}/{}",
            horizon_core::VANILLA_VERSION,
            relative.to_string_lossy().replace('\\', "/")
        );
        zip.start_file(name, options)?;
        std::io::copy(&mut std::fs::File::open(&path)?, &mut zip)?;
    }
    zip.finish()?;
    std::fs::rename(&partial, &dest)?;
    Ok(dest)
}

/// Warpzone fork: a handheld Linux build (PortMaster's launch script sets `HORIZON_HANDHELD=1`)
/// starts with the phone's lighter settings (`Settings::apply_handheld_defaults`), once per
/// profile: what the player changes later stays. Handheld screens are small (640×480 to
/// 1280×720), so the world is drawn at full size there.
pub(super) fn handheld_defaults() {
    if std::env::var_os("HORIZON_HANDHELD").is_none_or(|v| v.is_empty() || v == "0") {
        return;
    }
    let path = Game::options_path();
    let marker = path.with_file_name("warpzone-handheld-defaults.txt");
    if std::fs::read_to_string(&marker).is_ok_and(|v| v.trim() == "1") {
        return;
    }
    let mut settings = Settings::load(&path);
    settings.apply_handheld_defaults();
    settings.horizon.resolution_scale = 100;
    settings.render_distance = 5;
    settings.save(&path);
    match std::fs::write(&marker, "1") {
        Ok(()) => log::info!("Horizon: handheld graphics defaults applied"),
        Err(e) => log::warn!("Horizon: handheld defaults marker not written: {e}"),
    }
}

/// Warpzone fork: the launcher's common settings (display mode, vsync, volumes, language),
/// put into options.txt when they changed since the last start
/// (`horizon_warpzone::common`): what the player changes in Minecraft's own Options stays
/// until the launcher's value changes again.
pub(super) fn common_settings() {
    let path = Game::options_path();
    let marker = path.with_file_name("warpzone-common-settings.json");
    let changes = horizon_warpzone::common::changes(&marker, path.is_file());
    if changes.is_empty() {
        return;
    }
    let mut settings = Settings::load(&path);
    apply_common(&mut settings, &changes);
    settings.save(&path);
    log::info!("Warpzone: common settings applied: {changes:?}");
}

fn apply_common(settings: &mut Settings, c: &horizon_warpzone::common::Changes) {
    if let Some((fullscreen, exclusive)) = c.fullscreen {
        settings.fullscreen = fullscreen;
        settings.file.set(
            "exclusiveFullscreen",
            horizon_client::options_file::V::Bool(exclusive),
        );
    }
    if let Some(v) = c.vsync {
        settings.vsync = v;
    }
    if let Some(v) = c.master {
        settings.master_volume = v;
    }
    let music = horizon_client::settings::SOUND_SOURCES
        .iter()
        .position(|s| *s == "music");
    for (i, source) in horizon_client::settings::SOUND_SOURCES.iter().enumerate() {
        let v = if Some(i) == music { c.music } else { c.effects };
        if let Some(v) = v
            && *source != "master"
            && let Some(slot) = settings.volumes.get_mut(i)
        {
            *slot = v;
        }
    }
    if let Some(lang) = &c.language {
        settings.language = lang.clone();
    }
}

/// Warpzone fork: unpacks a zip of `export_android` into `dir` (entries under `26.3/`), for a
/// handheld without `unzip`. Entries that would leave `dir` are refused.
pub(super) fn import_files(zip: &Path, dir: &Path) -> Result<usize> {
    let file = std::fs::File::open(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut n = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(relative) = entry.enclosed_name() else {
            return Err(format!("{}: unsafe entry {i}", zip.display()).into());
        };
        let path = dir.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::io::copy(&mut entry, &mut std::fs::File::create(&path)?)?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod prepare_text_tests {
    use super::PREPARE_FTL;

    /// Warpzone fork: every language of the prepare screen parses and says all five things.
    #[test]
    fn every_language_has_every_text() {
        let ids = |ftl: &str| -> Vec<String> {
            ftl.lines()
                .filter_map(|l| l.split_once(" = ").map(|(k, _)| k.to_owned()))
                .collect()
        };
        let english = ids(PREPARE_FTL[0].1);
        assert_eq!(english.len(), 5);
        for (lang, ftl) in PREPARE_FTL {
            horizon_warpzone::warpzone_kit::i18n::add_catalog(lang, ftl).expect(lang);
            assert_eq!(ids(ftl), english, "{lang}");
        }
    }
}
