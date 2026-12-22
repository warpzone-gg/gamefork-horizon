//! Warpzone fork: P1's worlds follow their Warpzone account (horizon_warpzone::worlds). The
//! title screen asks the questions ("Upload your world?", "Download the newer world?"); the
//! world P1 leaves is packed for its account.

use horizon_client::lang::{get_or, tr};
use horizon_client::title::{Question, Title};
use horizon_warpzone::accounts::{Account, Failure, Job};
use horizon_warpzone::worlds::{Answer, Event, Flow, Kind, Prompt};
use std::cell::RefCell;

thread_local! {
    /// P1's flow (the window's thread), started with the first title screen.
    static FLOW: RefCell<Option<Flow>> = const { RefCell::new(None) };
    static STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The world P1 plays, and the question on screen.
    static WORLD: RefCell<Option<String>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<Prompt>> = const { RefCell::new(None) };
    /// P1's name: the claim (or rename) on its way, and the other name offered on screen.
    static NAME: RefCell<NameState> = const { RefCell::new(NameState::Start) };
}

enum NameState {
    Start,
    Asking(Job<Result<Account, Failure>>),
    /// The name was taken: offer this one (`Some`: on screen).
    Offer(String, bool),
    Done,
}

fn saves() -> std::path::PathBuf {
    std::env::current_dir().unwrap_or_default().join("saves")
}

/// P1 opens the world `folder`.
pub(super) fn opened(folder: &str) {
    WORLD.set(Some(folder.to_owned()));
}

/// The flow of `player`, started the first time it is needed.
/// Warpzone fork (2026-11-20): the flow is that of the account whose game folder this is
/// (another seat's when warp plays the set's world there), not always P1's.
fn ensure(player: &str) {
    if !STARTED.get() {
        STARTED.set(true);
        let owner = horizon_warpzone::saves::folder_player(player);
        FLOW.set(Flow::start(&owner, &saves()));
    }
}

/// P1 (`player`) left their world, saved and closed: it goes to the account (asked first).
pub(super) fn closed(player: &str) {
    ensure(player);
    let Some(folder) = WORLD.take() else { return };
    let title = horizon_client::title::list_worlds(&saves())
        .into_iter()
        .find(|w| w.folder == folder)
        .map_or_else(|| folder.clone(), |w| w.name);
    FLOW.with_borrow_mut(|f| {
        if let Some(f) = f {
            f.closed(&folder, &title);
        }
    });
}

/// The question in the title's words: title, message, buttons and what each answers.
fn question(p: &Prompt, player: &str) -> (Question, Vec<Answer>) {
    let device = p
        .device
        .clone()
        .unwrap_or_else(|| get_or("horizon.warpzone.other_device", "another device"));
    let (title, message, buttons) = match p.kind {
        Kind::Upload => (
            get_or("horizon.warpzone.upload_title", "Upload your world?"),
            tr("horizon.warpzone.upload_message", &[&p.title, &player]),
            vec![
                (get_or("horizon.warpzone.upload", "Upload"), Answer::Yes),
                (get_or("horizon.warpzone.not_now", "Not Now"), Answer::No),
                (get_or("horizon.warpzone.always", "Always"), Answer::Always),
            ],
        ),
        Kind::Download => (
            get_or(
                "horizon.warpzone.download_title",
                "Download the newer world?",
            ),
            tr("horizon.warpzone.download_message", &[&p.title, &device]),
            vec![
                (get_or("horizon.warpzone.download", "Download"), Answer::Yes),
                (get_or("horizon.warpzone.not_now", "Not Now"), Answer::No),
                (get_or("horizon.warpzone.always", "Always"), Answer::Always),
            ],
        ),
        Kind::Conflict => (
            get_or(
                "horizon.warpzone.conflict_title",
                "Which world do you keep?",
            ),
            tr("horizon.warpzone.conflict_message", &[&p.title, &device]),
            vec![
                (tr("horizon.warpzone.use_other", &[&device]), Answer::Yes),
                (
                    get_or("horizon.warpzone.keep_this", "Keep This One"),
                    Answer::Keep,
                ),
            ],
        ),
    };
    let (labels, answers) = buttons.into_iter().unzip();
    (
        Question {
            title,
            message,
            buttons: labels,
        },
        answers,
    )
}

/// P1's name on Warpzone: claimed once; a taken one gets a question offering another name.
/// The new player name once P1 took it.
fn name(title: &mut Title, player: &str) -> Option<String> {
    NAME.with_borrow_mut(|state| {
        match state {
            NameState::Start => {
                if horizon_warpzone::accounts::find(player).is_none() {
                    *state = NameState::Done;
                } else {
                    *state = NameState::Asking(horizon_warpzone::accounts::claim(player));
                }
            }
            NameState::Asking(job) => match job.poll()? {
                Ok(a) => {
                    *state = NameState::Done;
                    // The world sync fetches again: the account may have been registered
                    // just now (its first fetch was skipped) or renamed. Its pending work (a
                    // world closed before the name was claimed: a start straight into a
                    // world, warp) stays.
                    FLOW.with_borrow_mut(|f| match f {
                        Some(f) => f.refresh(&horizon_warpzone::saves::folder_player(&a.player)),
                        None => STARTED.set(false),
                    });
                    if a.player != player {
                        log::info!("Warpzone: P1 plays as {} now", a.player);
                        return Some(a.player);
                    }
                }
                Err(Failure::Taken(_) | Failure::Refused(..)) => {
                    *state = NameState::Offer(horizon_warpzone::accounts::suggest(player), false);
                }
                Err(e) => {
                    log::info!("Warpzone: P1's name not claimed: {e:?}");
                    *state = NameState::Done;
                }
            },
            NameState::Offer(other, shown) => {
                if !*shown {
                    if SHOWN.with_borrow(Option::is_none)
                        && !title.asking()
                        && title.ask(Question {
                            title: get_or("horizon.warpzone.p1_taken_title", "Your name is taken"),
                            message: tr("horizon.warpzone.p1_taken_message", &[&player, &other]),
                            buttons: vec![
                                tr("horizon.warpzone.play_as", &[&other.as_str()]),
                                get_or("horizon.warpzone.not_now", "Not Now"),
                            ],
                        })
                    {
                        *shown = true;
                    }
                } else if let Some(answer) = title.take_answer() {
                    *state = if answer == Some(0) {
                        NameState::Asking(horizon_warpzone::accounts::rename(player, other))
                    } else {
                        NameState::Done
                    };
                }
            }
            NameState::Done => {}
        }
        None
    })
}

/// Every frame a title screen shows (P1's): P1's name first, then start the flow once, show
/// its questions, take the answers, reload the world list after a download. P1's new player
/// name when it changed (a taken name replaced).
pub(super) fn tick(title: &mut Title, player: &str) -> Option<String> {
    let renamed = name(title, player);
    if renamed.is_some() || NAME.with_borrow(|s| matches!(s, NameState::Offer(_, true))) {
        return renamed;
    }
    ensure(player);
    FLOW.with_borrow_mut(|flow| {
        let Some(flow) = flow else { return };
        for e in flow.poll() {
            match e {
                Event::Downloaded(folder) => {
                    log::info!("Warpzone: {folder} came from the account");
                    title.reload_worlds();
                }
                Event::Uploaded(folder) => log::info!("Warpzone: {folder} went to the account"),
                Event::TooLarge(folder) => log::info!("Warpzone: {folder} is too large to sync"),
                Event::Ask(_) => {}
            }
        }
        if let Some(answer) = title.take_answer()
            && let Some(p) = SHOWN.take()
        {
            let (_, answers) = question(&p, &horizon_warpzone::saves::folder_player(player));
            flow.answer(
                answer
                    .and_then(|i| answers.get(i).copied())
                    .unwrap_or(Answer::No),
            );
        }
        if SHOWN.with_borrow(Option::is_none)
            && !title.asking()
            && let Some(p) = flow.question().cloned()
            && title.ask(question(&p, &horizon_warpzone::saves::folder_player(player)).0)
        {
            SHOWN.set(Some(p));
        }
    });
    None
}

/// Warpzone fork (save data per account): P1 plays as another account now. The world sync
/// starts again for it (its own worlds), and its name is claimed afresh.
pub(super) fn reset() {
    STARTED.set(false);
    FLOW.set(None);
    WORLD.set(None);
    SHOWN.set(None);
    NAME.set(NameState::Start);
}
