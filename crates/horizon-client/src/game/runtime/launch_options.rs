//! The command line the game starts with (`Options`): what it asks for, read once at start,
//! then the game folder and the account it names.
use super::*;

/// Warpzone fork: the launcher's Warpzone arguments, taken out of the command line by
/// [`Options::warpzone_args`] for [`Options::read`].
#[derive(Default)]
struct WarpzoneArgs {
    launch: horizon_warpzone::Launch,
    warp: horizon_warpzone::warp::WarpLaunch,
    explicit_game_dir: bool,
}
static WARPZONE_ARGS: std::sync::Mutex<Option<WarpzoneArgs>> = std::sync::Mutex::new(None);

#[derive(Clone)]
pub(crate) struct Options {
    pub(super) resources: PathBuf,
    pub(super) distance: i32,
    pub(super) distance_override: Option<i32>,
    pub(super) seed: i64,
    pub(super) developer_single_player: bool,
    pub(super) creative: bool,
    pub(super) test_terrain: bool,
    /// `--pregen`: enable the command even when the saved Extras switch is off.
    pub(super) pregen: bool,
    /// `--warm-cache`: load what a start loads, write its cache files and quit.
    pub(super) prepare_caches: bool,
    pub(super) frames: Option<u64>,
    /// A splitscreen player: the split window paces every player's frames, not each its own.
    pub(super) paced_by_split: bool,
    /// A splitscreen player other than P1: its windows are the split's (P1 alone decides
    /// fullscreen; this game neither asks for it nor adopts it into its options).
    pub(super) split_guest: bool,
    /// A splitscreen guest drawn in Window 1, the game's own window: its F11 leaves that
    /// window to P1.
    pub(super) split_in_main_window: bool,
    /// `--world-frames N`: exit after N frames drawn in the world (smoke runs; the world may load slowly).
    pub(super) world_frames: Option<u64>,
    pub(super) screenshot_after: Option<u64>,
    pub(super) timeout: Option<Duration>,
    pub(super) report: Option<PathBuf>,
    pub(super) world: Option<String>,
    pub(super) look: Option<(f32, f32)>,
    pub(super) time: Option<i64>,
    pub(super) weather: Option<String>,
    pub(super) dimension: Option<String>,
    /// Options.pauseOnLostFocus off (F3+P), for scripted testing.
    pub(super) no_pause: bool,
    /// Control socket path (`--control`), for `horizon-ctl`.
    pub(super) control: Option<PathBuf>,
    /// `HORIZON_SPIKES=MS`: the slow ring's threshold, with spans on every thread; nothing is logged.
    pub(super) spikes: Option<f32>,
    /// Render into a texture instead of the window (`--offscreen`), so a
    /// GPU the display cannot present from can still be benchmarked. The
    /// window stays hidden and never grabs the system pointer.
    pub(super) offscreen: bool,
    /// `--headless` (#4951): no display, no window and no renderer. The game runs its own
    /// loop (`game/runtime/headless.rs`) instead of winit's, so it starts where no display server
    /// is (an SSH session, a server). It counts as `offscreen` for everything else (an
    /// automated run that never shows a window or grabs the pointer).
    pub(super) headless: bool,
    /// `--width` and `--height` (vanilla's own arguments): the window's
    /// starting size, 1280x720 by default.
    pub(super) window_size: [u32; 2],
    /// Multiplayer: `--server HOST[:PORT]` joins at start; `--name` is the offline player name.
    pub(super) server: Option<String>,
    /// Warpzone fork: `--warpzone-host`: share the first world P1 enters as a Warpzone room.
    pub(super) warpzone_host: bool,
    /// Warpzone fork: warp mode (`--warpzone-warp`, the title's Warp, "start games in warp
    /// mode"): straight into the players' last world, ESC opens the warp menu.
    pub(super) warp: bool,
    /// Warpzone fork: the players' local account ids in seat order (the launcher's, else
    /// P1's), the key of their warp state.
    pub(super) warp_ids: Vec<String>,
    /// Warpzone fork: the launcher's party (`WARPZONE_PARTY`): each seat's account id and
    /// controller.
    pub(super) warpzone_party: Vec<horizon_warpzone::party::Seat>,
    /// `--name`, `HORIZON_PLAYER_NAME` or the signed-in account's name; else
    /// [`Options::player_name`] uses the kept offline name.
    pub(super) player_name: Option<String>,
    /// `--dedicated`: run as a dedicated server; vanilla's server arguments
    /// (`--nogui`, `--port`, `--world`, `--universe`, `--initSettings`) follow.
    pub(super) dedicated: Option<Vec<String>>,
    /// `--transfers SETTINGS`: a dedicated server takes a proxy's hand-over requests
    /// (`server.toml`'s `[transfer]`, which horizon-server passes; lan/arrivals.rs).
    pub(super) transfers: Option<horizon_client::lan::arrivals::Settings>,
    /// `--benchmark SCENARIO`: run the benchmark, write its report and quit.
    pub(super) benchmark: Option<String>,
    /// `--benchmark-set SWITCH=VALUE`: a graphics choice for the travel benchmark.
    pub(super) benchmark_set: Option<(String, String)>,
    /// `--profile`: capture the benchmark run in a .hzperf file.
    pub(super) benchmark_profile: bool,
    /// Content selection and the compiled native runtime shared with resource loaders.
    pub(super) mods: mods::ModsState,
    /// What this Game executes; independent of its current server connection.
    pub(super) execution_role: execution_role::ExecutionRole,
    /// `--fullscreen` (vanilla's): the window opens fullscreen whatever options.txt says,
    /// as vanilla's DisplayData does, without saving it there.
    pub(super) fullscreen: bool,
    /// `--game-dir DIR`: the folder `read` makes the working directory (saves, options.txt...);
    /// none for a splitscreen player's game, which shares P1's working directory.
    pub(super) game_dir: Option<PathBuf>,
    /// `--quickPlaySingleplayer`, checked once the game folder is known.
    pub(super) quick_play: Option<String>,
    pub(super) session_file: Option<String>,
    /// `--session-stdin`: the session file's JSON comes on standard input instead.
    pub(super) session_stdin: bool,
}

impl Options {
    /// Whether this `Game` is the process's client start: not a dedicated server, and not
    /// a splitscreen guest, whose `run` is another local player joining the same process.
    pub(super) fn is_client_start(&self) -> bool {
        self.execution_role.is_client() && !self.split_guest
    }
    /// The name to join servers with: the one given, else the offline name kept
    /// next to options.txt (created on first use).
    pub(super) fn player_name(&self) -> String {
        let name = self.player_name.clone().unwrap_or_else(|| {
            std::env::current_dir().map_or_else(
                |_| horizon_client::offline_name::generate(0),
                |_| {
                    horizon_client::offline_name::load_or_create(
                        &horizon_client::logging::player_dir(),
                    )
                },
            )
        });
        // A name that could not be saved still has to stay out of a crash report.
        horizon_client::telemetry::note_player(&name);
        name
    }
    /// Warpzone fork: whether this run keeps P1's files in their Warpzone account's save folder:
    /// a player's game, not a server, a test run (offscreen, a frame count, a benchmark) or one
    /// told where its files are (`--game-dir`, `--player-dir`). `HORIZON_WARPZONE_SAVES=1`/`0`
    /// forces it either way.
    fn per_account_saves(&self, explicit_dir: bool) -> bool {
        match std::env::var("HORIZON_WARPZONE_SAVES").as_deref() {
            Ok("1") => return true,
            Ok("0") => return false,
            _ => {}
        }
        !explicit_dir
            && horizon_client::logging::player_dir_override().is_none()
            && self.dedicated.is_none()
            && !self.split_guest
            && !self.offscreen
            && self.frames.is_none()
            && self.world_frames.is_none()
            && self.benchmark.is_none()
    }
    /// Warpzone fork: the game folder becomes `player`'s save folder (the working directory);
    /// paths given relative to the old one keep pointing where they did.
    fn enter_account_dir(&mut self, player: &str) -> Result<()> {
        let here = std::env::current_dir()?;
        let dir = horizon_warpzone::saves::enter(player, &here)?;
        self.resources = std::path::absolute(&self.resources)?;
        self.report = self.report.take().map(std::path::absolute).transpose()?;
        self.control = self.control.take().map(std::path::absolute).transpose()?;
        std::env::set_current_dir(&dir)
            .map_err(|e| format!("save folder {}: {e}", dir.display()))?;
        warpzone_player::arrived(&dir, None);
        log::info!("Warpzone: {player}'s save folder {}", dir.display());
        Ok(())
    }
    /// Warpzone fork: the game's arguments (Android: `HORIZON_ARGS`, `process_args`) without
    /// the launcher's Warpzone ones, which Horizon's parser would misread; those wait for
    /// [`Options::read`]. `--export-android` and `--import-files` run here and end the process.
    pub(crate) fn warpzone_args() -> Vec<String> {
        let raw_args = process_args();
        let done = |result: Result<String>| -> ! {
            match result {
                Ok(line) => {
                    println!("{line}");
                    std::process::exit(0)
                }
                Err(e) => {
                    eprintln!("Horizon: {e}");
                    std::process::exit(super::exit_code::USAGE)
                }
            }
        };
        // `--export-android [ZIP]` writes the prepared game files for the Android app.
        if let Some(i) = raw_args.iter().position(|a| a == "--export-android") {
            let dest = raw_args
                .get(i + 1)
                .filter(|a| !a.starts_with("--"))
                .map(PathBuf::from);
            done(warpzone_prepare::export_android(dest).map(|written| {
                format!(
                    "Horizon: wrote {}\nOpen it with Minecraft (Horizon) on the phone or tablet: Files app, or share it.",
                    written.display()
                )
            }));
        }
        // `--import-files ZIP DIR` unpacks such a zip (PortMaster's launch script).
        if let Some(i) = raw_args.iter().position(|a| a == "--import-files") {
            let (Some(zip), Some(dir)) = (raw_args.get(i + 1), raw_args.get(i + 2)) else {
                done(Err("--import-files needs a value: ZIP DIR".into()));
            };
            done(
                warpzone_prepare::import_files(std::path::Path::new(zip), std::path::Path::new(dir))
                    .map(|n| format!("Horizon: unpacked {n} files into {dir}")),
            );
        }
        let warp = horizon_warpzone::warp::launch(&raw_args);
        let explicit_game_dir = raw_args
            .iter()
            .any(|a| matches!(a.as_str(), "--game-dir" | "--gameDir"));
        let (args, launch) = horizon_warpzone::Launch::split_args(raw_args);
        if let Ok(mut stash) = WARPZONE_ARGS.lock() {
            *stash = Some(WarpzoneArgs {
                launch,
                warp,
                explicit_game_dir,
            });
        }
        args
    }
    /// The command line, then what it asks of the process: the game folder, the account.
    /// A bad command line is a [`launch_api::UsageError`] (exit code 2, no crash report).
    pub(super) fn read(mut o: Self) -> Result<Self> {
        // Warpzone fork: the launcher's --warpzone-join/--warpzone-code/--warpzone-host, taken
        // out of the command line before Horizon read it (`warpzone_args`).
        let WarpzoneArgs {
            launch: mut warpzone,
            warp: mut warp_launch,
            explicit_game_dir,
        } = WARPZONE_ARGS
            .lock()
            .ok()
            .and_then(|mut l| l.take())
            .unwrap_or_default();
        // Warpzone fork: the launcher's party (`WARPZONE_PARTY`): who plays, when the command
        // line doesn't say, and each seat's controller (`split`).
        let party = horizon_warpzone::party::from_env();
        let party_players: Vec<String> = party
            .iter()
            .filter(|s| !s.account.is_empty())
            .map(|s| s.account.clone())
            .collect();
        if warpzone.players.is_empty() {
            warpzone.players = party_players.clone();
        }
        if warp_launch.players.is_empty() {
            warp_launch.players = party_players;
        }
        o.warpzone_party = party;
        if o.pregen {
            horizon_client::command::vanilla::set_horizon_commands(true);
        }
        // The launcher's account: online-mode servers need it. A bad file
        // only leaves the game offline.
        let session = if o.developer_single_player {
            Ok(None)
        } else if o.session_stdin {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                .map_err(|e| e.to_string())
                .and_then(|_| horizon_client::auth::AuthSession::parse(&text))
                .map(Some)
        } else {
            o.session_file
                .take()
                .filter(|p| !p.is_empty())
                .map(|path| horizon_client::auth::AuthSession::load(path.as_ref()))
                .transpose()
        };
        match session {
            Ok(Some(session)) => {
                o.player_name = Some(session.name.clone());
                horizon_client::auth::set_current(session);
                // The chat key pair, ready before the first join.
                horizon_client::auth::prepare_chat_keys(true);
            }
            Ok(None) => {}
            Err(e) => eprintln!("Horizon: not signed in: {e}"),
        }
        if let Some(name) = &o.player_name {
            horizon_client::telemetry::note_player(name);
        }
        if !o.developer_single_player {
            split::launcher::read_now();
        }
        // Warpzone fork: a game folder given on the command line is used as it is.
        let explicit_dir = explicit_game_dir;
        if let Some(dir) = o.game_dir.take() {
            std::fs::create_dir_all(&dir)
                .and_then(|()| std::env::set_current_dir(&dir))
                .map_err(|e| format!("game folder {}: {e}", dir.display()))?;
        }
        if let Some(address) = warpzone.join_address() {
            o.server = Some(address);
        }
        o.warpzone_host = warpzone.host;
        // Warpzone fork: P1 plays as a Warpzone account. `--name` picks it (and makes it the
        // first time); without one, the account used last; with no account at all, one is
        // made from the name this game folder had (horizon-player.txt).
        if horizon_warpzone::enabled() {
            // The launcher's main player (the first of `--warpzone-players`, `WARPZONE_PARTY`
            // or a warp hand-off, `WarpLaunch::main_player`) is seat 1, not the account this
            // game used last (an explicit `--name` still wins).
            if o.player_name.is_none()
                && let Some(n) = warpzone.first_player().or_else(|| {
                    warp_launch
                        .main_player()
                        .and_then(horizon_warpzone::accounts::player_of)
                })
            {
                o.player_name = Some(n);
            }
            let wanted = o.player_name.clone();
            let name = match &wanted {
                Some(n) => Some(n.clone()),
                None => {
                    horizon_warpzone::accounts::default_player().or_else(|| Some(o.player_name()))
                }
            };
            match name {
                Some(n) if horizon_warpzone::accounts::find(&n).is_some() => {
                    o.player_name = Some(n);
                }
                Some(n) if wanted.is_some() || horizon_warpzone::accounts::list().is_empty() => {
                    if let Err(e) = horizon_warpzone::accounts::create(&n) {
                        log::warn!("Warpzone: no account for {n}: {e}");
                    }
                    o.player_name = Some(n);
                }
                Some(n) => o.player_name = Some(n),
                None => {}
            }
            // Warpzone fork (save data per account): P1's account is the primary one; the game
            // runs in its own save folder (worlds, options...), adopting the old shared one once.
            if let Some(n) = o.player_name.clone()
                && o.per_account_saves(explicit_dir)
            {
                o.enter_account_dir(&n)?;
            }
            if let Some(n) = &o.player_name {
                horizon_warpzone::accounts::touch(n);
                // The account's own options from its other devices, before they are read.
                horizon_warpzone::options::pull(
                    n,
                    &Game::options_path(),
                    std::time::Duration::from_secs(2),
                );
                eprintln!(
                    "Warpzone: P1 plays as {n} (launcher seats: {:?})",
                    warpzone.players
                );
            }
            horizon_warpzone::accounts::reconcile_in_background();
            // Warpzone fork: the players' set, and warp mode.
            o.warp_ids = if warp_launch.players.is_empty() {
                horizon_warpzone::warp::ids_of(&[o.player_name()])
            } else {
                warp_launch.players.clone()
            };
            if warp_launch.warp
                && o.world.is_none()
                && o.quick_play.is_none()
                && o.server.is_none()
                && o.dedicated.is_none()
                && o.benchmark.is_none()
            {
                o.warp = true;
                o.warp_into_world()?;
            }
        }
        // Vanilla's quick play (Main, QuickPlay.joinSingleplayerWorld): only a
        // world that exists opens; else the title screen. --world also creates one.
        if let Some(world) = o.quick_play.take() {
            if std::env::current_dir()?
                .join("saves")
                .join(&world)
                .join("level.dat")
                .is_file()
            {
                o.world = Some(world);
            } else {
                eprintln!("Quick play: there is no world {world} in saves/");
            }
        }
        Ok(o)
    }
    /// Explicit timeouts apply to every run; only frame-limited runs get a default.
    pub(super) fn time_limit(&self) -> Option<Duration> {
        self.timeout
            .or(self.frames.map(|_| Duration::from_secs(120)))
    }
    /// Warpzone fork: warp mode's world: the one these players played last, from the seat's
    /// game folder that holds it (any seat's, whatever the seat order), else the newest world
    /// in a seat's folder that holds every seat's character, else P1's own record or P1's
    /// latest world, and only then a new one in P1's folder (2026-11-20: the player in seat 1 got a
    /// new world of their own while the pair's lived in the other seat's folder).
    fn warp_into_world(&mut self) -> Result<()> {
        // Warpzone fork (2026-11-22, Warpzone 0.3.56): the main player (the launcher's first
        // account, P1, whose folder this is) decides: their record with these players, else
        // the world they played last, else a new one. No world from another seat's folder.
        use horizon_warpzone::warp;
        let saves = std::env::current_dir()?.join("saves");
        let exists = |w: &str| saves.join(w).join("level.dat").is_file();
        let last = warp::load(&self.warp_ids);
        let recorded = last.as_ref().and_then(|r| {
            let world = r.world.as_deref()?;
            // Newer in the main player's cloud (played on another device) or only there: down first.
            horizon_warpzone::worlds::download_before_warp(&self.player_name(), &saves, world);
            exists(world).then(|| world.to_owned())
        });
        match recorded.or_else(|| self.warp_latest_world(&saves)) {
            Some(world) => {
                eprintln!("Warpzone: warp: continuing {world}");
                self.world = Some(world);
            }
            None => {
                let world = warp::new_world_name(|w| saves.join(w).exists());
                self.creative = last.is_some_and(|r| r.mode == "creative");
                // A world of its own: a fresh seed, as Create New World picks one.
                self.seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos() as i64 ^ 0x5DEE_CE66_D);
                eprintln!("Warpzone: warp: a new world {world}");
                self.world = Some(world);
            }
        }
        Ok(())
    }
    /// Warpzone fork: the world in `saves` played last (its level.dat written last).
    fn warp_latest_world(&self, saves: &std::path::Path) -> Option<String> {
        std::fs::read_dir(saves)
            .ok()?
            .flatten()
            .filter_map(|e| {
                let played = std::fs::metadata(e.path().join("level.dat"))
                    .ok()?
                    .modified()
                    .ok()?;
                Some((played, e.file_name().into_string().ok()?))
            })
            .max()
            .map(|(_, name)| name)
    }
    /// The command line alone: no file is read and nothing changes. `None` for `--help` and
    /// `--launch-api`, which print and end the run.
    #[cfg(test)]
    pub(super) fn parse(args: impl Iterator<Item = String>) -> Result<Option<Self>> {
        Self::from_launch(LaunchArguments::parse(
            args,
            &std::env::current_dir()?,
            &horizon_client::logging::game_home(),
            std::env::var_os("HORIZON_HOME").as_deref(),
        )?)
    }
    pub(super) fn from_launch(launch: LaunchArguments) -> Result<Option<Self>> {
        let installation_side = launch.installation_side();
        let jar_side = launch.jar_side();
        let LaunchArguments { context, rest } = launch;
        let sibling = std::env::current_exe()?
            .parent()
            .ok_or("missing executable directory")?
            .join("resources");
        let mut o = Self {
            // Warpzone fork: `HORIZON_RESOURCES` first, for a platform with no command line of
            // its own (Android: crates/horizon-android sets it to the imported game files).
            resources: if let Some(dir) =
                std::env::var_os("HORIZON_RESOURCES").filter(|d| !d.is_empty())
            {
                PathBuf::from(dir)
            } else if sibling.join("horizon-resources.json").exists() {
                sibling
            } else if let Some(prepared) = warpzone_prepare::ready() {
                prepared
            } else if horizon_warpzone::enabled()
                && !std::path::Path::new(".local/horizon-client")
                    .join(horizon_core::VANILLA_VERSION)
                    .join("horizon-resources.json")
                    .is_file()
            {
                // Not prepared yet: the preparation screen fills this folder.
                warpzone_prepare::prepared_dir()
            } else {
                std::path::Path::new(".local/horizon-client").join(horizon_core::VANILLA_VERSION)
            },
            distance: 12,
            distance_override: None,
            seed: 0,
            developer_single_player: false,
            creative: false,
            test_terrain: false,
            pregen: false,
            prepare_caches: false,
            frames: None,
            paced_by_split: false,
            split_guest: false,
            split_in_main_window: false,
            world_frames: None,
            screenshot_after: None,
            timeout: None,
            report: None,
            world: None,
            look: None,
            time: None,
            weather: None,
            dimension: None,
            no_pause: false,
            control: None,
            offscreen: false,
            headless: false,
            window_size: [1280, 720],
            spikes: std::env::var("HORIZON_SPIKES")
                .ok()
                .and_then(|v| v.parse().ok()),
            server: None,
            warpzone_host: false,
            warp: false,
            warp_ids: Vec::new(),
            warpzone_party: Vec::new(),
            player_name: std::env::var("HORIZON_PLAYER_NAME")
                .ok()
                .filter(|n| !n.is_empty()),
            dedicated: None,
            transfers: None,
            benchmark: None,
            benchmark_set: None,
            benchmark_profile: false,
            mods: mods::ModsState {
                installation_side,
                jar_side,
                overrides_dir: context.game_dir.join(horizon_mod_package::mod_list::DIR),
                // Warpzone fork: the mods the launcher made active from the Warpzone archive (or a
                // room's set, horizon_warpzone::mods) are on, after the game folder's own.
                dev: context
                    .dev_mods
                    .into_iter()
                    .chain(horizon_warpzone::mods::loaded().paths.iter().cloned())
                    .collect(),
                ..Default::default()
            },
            execution_role: execution_role::ExecutionRole::Client,
            fullscreen: false,
            game_dir: Some(context.game_dir),
            quick_play: None,
            session_file: std::env::var("HORIZON_SESSION_FILE").ok(),
            session_stdin: false,
        };
        for argument in rest {
            match argument {
                Argument::Switch(arg) => match arg.as_str() {
                    "--help" | "-h" => {
                        println!(
                            "Horizon — Minecraft Java Edition {} in Rust\n\n  --resources PATH        Prepared resources (horizon-prepare)\n  --render-distance N     Chunks, 2..128 (default 12)\n  --world NAME            World folder under saves/ (default \"New World\")\n  --seed N                World seed for new worlds (default 0)\n  --width N, --height N   Window size (default 1280 x 720)\n  --creative              Creative mode (default survival)\n  --test-terrain          Simple test terrain instead of vanilla generation\n  --game-tests            Enable test-only mod content (or HORIZON_GAME_TESTS=1/true)\n  --frames N              Exit after N frames (testing)\n  --world-frames N        Exit after N frames drawn in the world (testing)\n  --smoke-report PATH     Write a JSON report on exit\n  --benchmark SCENARIO    Run a benchmark (standard, village, forest, ocean, mountain, travel, ab:SWITCH), write its report to benchmarks/ and quit\n  --profile               With --benchmark: also write a performance capture that embeds the report\n  --benchmark-set S=V     With --benchmark travel: set gpu-culling, section-cull, section-sides or section-draws\n  --control               Accept horizon-ctl commands on a local socket\n  --control-socket PATH   Control socket path (default $XDG_RUNTIME_DIR/horizon-control.sock)\n  --server HOST[:PORT]    Join a multiplayer server (offline mode) at start\n  --quickPlaySingleplayer WORLD  Open this world of saves/ at start, only if it exists (vanilla's)\n  --quickPlayMultiplayer HOST[:PORT]  The same as --server (vanilla's name)\n  --name NAME             Player name for multiplayer (default: generated once, kept in horizon-player.txt)\n  --session-file PATH     Signed-in account from the launcher (read once, then deleted)\n  --session-stdin         The same account as JSON on standard input\n  --game-dir DIR          Game folder: saves, options.txt, packs, mods (default: the working directory)\n  --home DIR              Logs and crash reports (default $HORIZON_HOME, else the platform data folder)\n  --player-dir DIR        This player's own files when several play in one game folder: options.txt, logs, horizon-player.txt, servers.dat, screenshots\n  --fullscreen            Open the window fullscreen\n  --launch-api            Print the Launch API version and options as JSON (docs/api/launch.md)\n  --gpu-diag              Print GPU/backend diagnostics as JSON and exit\n  --dev-mod PATH          A content mod (.hmod or folder) to develop: always on\n  --pregen                Add Horizon's /pregen command (docs/pregeneration.md)\n  --warm-cache        Write the startup caches in the game folder (.horizon-cache) and quit\n\nControls: mouse look, WASD move, Space jump, Left Shift sneak, Left Ctrl sprint,\nleft click break, right click place/use, 1-9/scroll hotbar, E inventory,\nQ drop, F3 debug, Esc pause.",
                            horizon_core::VANILLA_VERSION
                        );
                        return Ok(None);
                    }
                    "--gpu-diag" => {
                        println!("{}", horizon_client::gfx::gpu_diag_json());
                        return Ok(None);
                    }
                    "--launch-api" => {
                        println!("{}", launch_api::reply(&horizon_client::crash::version()));
                        return Ok(None);
                    }
                    "--fullscreen" => o.fullscreen = true,
                    "--profile" => o.benchmark_profile = true,
                    "--session-stdin" => o.session_stdin = true,
                    "--developer-single-player" => o.developer_single_player = true,
                    "--creative" => o.creative = true,
                    "--test-terrain" => o.test_terrain = true,
                    "--no-pause" => o.no_pause = true,
                    "--offscreen" => o.offscreen = true,
                    "--headless" => {
                        o.headless = true;
                        o.offscreen = true;
                    }
                    "--control" => o.control = Some(horizon_client::control::default_path()),
                    // Single player always runs on its server thread: a launcher's saved arguments
                    // may still name the old switches.
                    "--server-thread" | "--game-tests" => {}
                    "--in-frame" | "--no-server-thread" => eprintln!(
                        "Horizon: {arg} was removed: single player runs on its server thread."
                    ),
                    // Horizon's own commands (/pregen), off by default as on vanilla.
                    "--pregen" => {
                        o.pregen = true;
                    }
                    // The launcher's, after an install or an update: no window, no account.
                    "--warm-cache" => {
                        o.prepare_caches = true;
                        o.headless = true;
                        o.offscreen = true;
                    }
                    _ => return Err(format!("{arg}: unknown option").into()),
                },
                Argument::Dedicated(args) => {
                    o.execution_role = execution_role::ExecutionRole::DedicatedServer;
                    o.dedicated = Some(args);
                    break;
                }
                Argument::Value(arg, value) => {
                    // A launcher shows the error to the player: it names the option.
                    let read = || -> Result<()> {
                        match arg.as_str() {
                            "--resources" => o.resources = value.into(),
                            "--render-distance" | "--radius" => {
                                o.distance = value.parse()?;
                                o.distance_override = Some(o.distance);
                                let max = horizon_client::options_file::MAX_RENDER_DISTANCE;
                                if !(2..=max).contains(&o.distance) {
                                    return Err(format!("render distance must be 2..{max}").into());
                                }
                            }
                            "--seed" => {
                                o.seed = value.parse().unwrap_or_else(|_| {
                                    // Text seeds hash like String.hashCode.
                                    value
                                        .encode_utf16()
                                        .fold(0i32, |h, c| {
                                            h.wrapping_mul(31).wrapping_add(i32::from(c))
                                        })
                                        .into()
                                })
                            }
                            "--frames" => o.frames = Some(value.parse()?),
                            "--world-frames" => {
                                o.world_frames = Some(value.parse()?);
                                o.frames.get_or_insert(u64::MAX);
                            }
                            "--timeout-seconds" => {
                                o.timeout = Some(Duration::from_secs(value.parse()?))
                            }
                            "--smoke-report" => o.report = Some(value.into()),
                            "--screenshot-after" => o.screenshot_after = Some(value.parse()?),
                            "--width" => o.window_size[0] = value.parse::<u32>()?.max(1),
                            "--height" => o.window_size[1] = value.parse::<u32>()?.max(1),
                            // Vanilla opens only a level id that is one folder of saves/. --world, for
                            // harnesses, also takes a path (tools/bundle_tooltip_e2e.py).
                            "--world" => o.world = Some(value),
                            "--quickPlaySingleplayer" => {
                                let mut parts = std::path::Path::new(&value).components();
                                if !matches!(
                                    (parts.next(), parts.next()),
                                    (Some(std::path::Component::Normal(_)), None)
                                ) {
                                    return Err("not a folder name of saves/".into());
                                }
                                o.quick_play = Some(value);
                            }
                            // main has set this player's own folder (logging::set_player_dir).
                            "--player-dir" => {}

                            "--benchmark" => {
                                horizon_client::benchmark::Scenario::parse(&value)?;
                                o.benchmark = Some(value);
                            }
                            "--benchmark-set" => {
                                o.benchmark_set =
                                    Some(horizon_client::benchmark::parse_set(&value)?)
                            }
                            "--server" | "--quickPlayMultiplayer" => o.server = Some(value),
                            "--name" => o.player_name = Some(value),
                            "--session-file" => o.session_file = Some(value),
                            "--control-socket" => o.control = Some(value.into()),
                            "--transfers" => {
                                o.transfers =
                                    Some(horizon_client::lan::arrivals::Settings::parse(&value)?)
                            }
                            "--time" => o.time = Some(value.parse()?),
                            "--weather" => o.weather = Some(value),
                            "--dimension" => {
                                o.dimension = Some(if value.contains(':') {
                                    value
                                } else {
                                    format!("minecraft:{value}")
                                })
                            }
                            "--look" => {
                                let (y, p) =
                                    value.split_once(',').ok_or("--look takes YAW,PITCH")?;
                                o.look = Some((y.parse()?, p.parse()?));
                            }
                            _ => return Err("unknown option".into()),
                        }
                        Ok(())
                    };
                    read().map_err(|e| format!("{arg}: {e}"))?;
                }
            }
        }
        if o.benchmark_set.is_some() && o.benchmark.as_deref() != Some("travel") {
            return Err("--benchmark-set needs --benchmark travel".into());
        }
        if o.benchmark_profile && o.benchmark.is_none() {
            return Err("--profile needs --benchmark".into());
        }
        o.validate_developer_single_player()?;
        Ok(Some(o))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(args: &[&str]) -> Option<Duration> {
        Options::parse(args.iter().map(|arg| arg.to_string()))
            .unwrap()
            .unwrap()
            .time_limit()
    }

    /// Upstream's regression: a control-socket run must not outlive its explicit deadline.
    #[test]
    fn timeout_seconds_limits_every_run() {
        let secs = |n| Some(Duration::from_secs(n));
        assert_eq!(limit(&[]), None);
        assert_eq!(limit(&["--control-socket", "c.sock"]), None);
        assert_eq!(
            limit(&["--control-socket", "c.sock", "--timeout-seconds", "5"]),
            secs(5)
        );
        assert_eq!(limit(&["--timeout-seconds", "600"]), secs(600));
        assert_eq!(limit(&["--frames", "10"]), secs(120));
        assert_eq!(limit(&["--world-frames", "10"]), secs(120));
        assert_eq!(
            limit(&["--frames", "10", "--timeout-seconds", "30"]),
            secs(30)
        );
    }
}
