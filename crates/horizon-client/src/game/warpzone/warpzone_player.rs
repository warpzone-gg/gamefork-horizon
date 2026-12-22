//! Warpzone fork (save data per account, 2026-11-06): P1 is seat 1, and seat 1's Warpzone
//! account decides whose worlds and options the game uses. The title screen's "Player: …"
//! button opens the profile page for P1; picking another account (or New Profile, or a linked
//! one) saves P1's options where they are, makes the account the machine's current player and
//! moves the game into its save folder (`horizon_warpzone::saves`): its worlds, options and
//! server list from then on. This machine's graphics, window and volumes stay as they were.

use super::*;
use horizon_client::options_ui::Page;
use horizon_warpzone::accounts::{Account, Failure, Job};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

enum Request {
    Account(Job<std::result::Result<Account, Failure>>),
    Code(Job<std::result::Result<(String, u64), Failure>>),
}

thread_local! {
    /// P1's profile page is open for this (the window's thread).
    static OPEN: Cell<bool> = const { Cell::new(false) };
    static REQUEST: RefCell<Option<Request>> = const { RefCell::new(None) };
}

/// The game folder P1 played in last on this machine (its machine options go on from there).
fn last_dir_file() -> PathBuf {
    horizon_client::logging::game_home().join("warpzone-last-save-dir.txt")
}

/// The game folder is now `dir`: this machine's options come along from the one played in
/// before (another account's, or the old shared folder at the first start).
pub(super) fn arrived(dir: &Path, before: Option<&Path>) {
    let last = std::fs::read_to_string(last_dir_file())
        .ok()
        .map(|t| PathBuf::from(t.trim()))
        .filter(|p| p.is_dir());
    if let Some(from) = before.map(Path::to_path_buf).or(last) {
        horizon_warpzone::options::carry_machine(&from, dir);
    }
    if let Err(e) = std::fs::write(last_dir_file(), dir.to_string_lossy().as_bytes()) {
        log::warn!("Warpzone: last save folder not written: {e}");
    }
}

impl Game<'_> {
    /// The title's account button: P1's profile page.
    pub(super) fn open_player_switch(&mut self) {
        self.open_options_at(true, Page::SplitProfiles);
        OPEN.set(true);
        REQUEST.set(None);
    }

    /// Every frame P1's options are open: the page filled, its requests, P1's pick.
    pub(super) fn tick_player_switch(&mut self) {
        if !OPEN.get() || self.options.split_guest {
            return;
        }
        if self.screen != Screen::Options || self.ui.options.page() != Page::SplitProfiles {
            OPEN.set(false);
            return;
        }
        let me = self.options.player_name();
        let page = &mut self.ui.options.split_profiles;
        if !page.filled {
            let accounts = horizon_warpzone::accounts::list();
            page.filled = true;
            page.names = accounts.iter().map(|a| a.player.clone()).collect();
            page.warpzone = page.names.clone();
            page.conflicts = accounts
                .iter()
                .filter(|a| a.conflict && !a.registered)
                .map(|a| a.player.clone())
                .collect();
            page.warpzone_on = true;
            page.taken = vec![me.clone()];
            page.current = Some(me.clone());
        }
        if let Some(request) = page.take_request() {
            use horizon_client::split_profiles::Request as R;
            page.refused = None;
            page.busy = Some(horizon_client::lang::get_or(
                "horizon.warpzone.asking",
                "Asking the Warpzone server…",
            ));
            REQUEST.set(Some(match request {
                R::Rename { player, name } => {
                    Request::Account(horizon_warpzone::accounts::rename(&player, &name))
                }
                R::Link(code) => Request::Account(horizon_warpzone::accounts::link(&code)),
                R::LinkCode(player) => {
                    Request::Code(horizon_warpzone::accounts::link_code(&player))
                }
            }));
        }
        let answered = REQUEST.with_borrow(|r| match r {
            Some(Request::Account(j)) => j.poll().map(|r| r.map(|a| Some(a.player))),
            Some(Request::Code(j)) => j.poll().map(|r| match r {
                Ok((code, _)) => {
                    page.show_code(code);
                    Ok(None)
                }
                Err(f) => Err(f),
            }),
            None => None,
        });
        if let Some(answer) = answered {
            REQUEST.set(None);
            page.busy = None;
            match answer {
                Ok(Some(player)) => {
                    page.renamed();
                    page.choice_of(player);
                }
                Ok(None) => {}
                Err(f) => page.refused = Some(super::split::failure_text(&f)),
            }
        }
        let Some(choice) = page.take_choice() else {
            return;
        };
        let Some(name) = choice else {
            return;
        };
        let switched = if name.eq_ignore_ascii_case(&me) {
            Ok(())
        } else {
            self.switch_player(&name)
        };
        match switched {
            Ok(()) => {
                OPEN.set(false);
                self.screen = Screen::Playing;
            }
            Err(e) => {
                log::warn!("Warpzone: P1 can't play as {name}: {e}");
                self.ui.options.split_profiles.refused = Some(e.to_string());
            }
        }
    }

    /// P1 plays as `name` (a Warpzone account, made if it is new) from now on, with its own
    /// worlds and options.
    fn switch_player(&mut self, name: &str) -> Result<()> {
        // Warpzone fork (2026-11-20): a run playing in another seat's game folder (warp)
        // keeps P1's files where they are for its whole life (`--player-dir`).
        if horizon_client::logging::player_dir_override().is_some() {
            return Err(
                "P1 can't switch accounts in this game; restart it to play as another".into(),
            );
        }
        if horizon_warpzone::accounts::find(name).is_none() {
            horizon_warpzone::accounts::create(name)?;
        }
        // What P1 had is saved where it belongs.
        self.settings.save(&Self::options_path());
        let before = std::env::current_dir()?;
        let dir = horizon_warpzone::saves::enter(name, &before)?;
        self.options.resources = std::path::absolute(&self.options.resources)?;
        std::env::set_current_dir(&dir)
            .map_err(|e| format!("save folder {}: {e}", dir.display()))?;
        arrived(&dir, Some(&before));
        log::info!("Warpzone: P1 plays as {name} now ({})", dir.display());
        self.options.player_name = Some(name.to_owned());
        horizon_warpzone::accounts::touch(name);
        horizon_warpzone::options::pull(
            name,
            &Self::options_path(),
            std::time::Duration::from_secs(2),
        );
        warpzone_prepare::handheld_defaults();
        warpzone_prepare::common_settings();
        let language = self.settings.file.string("lang");
        self.settings = Settings::load(&Self::options_path());
        self.apply_settings();
        let now = self.settings.file.string("lang");
        if now != language {
            self.load_language(&now);
        }
        self.reload_packs();
        self.options.warp_ids = horizon_warpzone::warp::ids_of(&[name.to_owned()]);
        horizon_warpzone::presence::ensure(name);
        super::warpzone_sync::reset();
        if let Some(title) = &mut self.title {
            title.saves = dir.join("saves");
            title.last_server = self.settings.file.string("lastServer");
            title.skip_multiplayer_warning = self.settings.file.bool("skipMultiplayerWarning");
            title.warpzone_player = Some(name.to_owned());
        }
        Ok(())
    }
}
