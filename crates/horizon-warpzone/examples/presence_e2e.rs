//! Warpzone fork: friends presence against a local warpzone-server
//! (`WARPZONE_SERVER=http://127.0.0.1:3298`, `WARPZONE_HOME` a scratch folder): two accounts
//! become friends, both play; each sees the other online in Horizon, and no longer playing it after leaving.
use horizon_warpzone::{accounts, presence::Presence};
use std::time::{Duration, Instant};

fn main() {
    let server = warpzone_core::server_url();
    let n = std::process::id() % 100000;
    let (a, b) = (format!("Pa{n}"), format!("Pb{n}"));
    let accs = warpzone_core::accounts::Accounts::open();
    let ida = accounts::create(&a).unwrap().id;
    let idb = accounts::create(&b).unwrap().id;
    println!("register {a}: {:?}", accs.register(&ida, &server));
    println!("register {b}: {:?}", accs.register(&idb, &server));
    let (api_a, api_b) = (
        accs.api(&ida, &server).unwrap(),
        accs.api(&idb, &server).unwrap(),
    );
    api_a.friend_request(&b).unwrap();
    let req = api_b
        .friends()
        .unwrap()
        .incoming
        .into_iter()
        .find(|r| r.username == a)
        .unwrap();
    api_b.answer_friend_request(req.id, true).unwrap();
    println!("{a} and {b} are friends");

    let pa = Presence::start(Some(a.clone())).unwrap();
    let pb = Presence::start(Some(b.clone())).unwrap();
    let sees = |p: &Presence, who: &str, online: bool| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            if p.friends().iter().any(|f| {
                f.name == who
                    && f.online == online
                    && (!online || f.game.as_deref() == Some("horizon"))
            }) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    };
    assert!(
        sees(&pa, &b, true),
        "{a} sees {b} playing Horizon: {:?}",
        pa.friends()
    );
    assert!(
        sees(&pb, &a, true),
        "{b} sees {a} playing Horizon: {:?}",
        pb.friends()
    );
    println!("both see each other playing Horizon");
    drop(pb);
    // Leaving clears the game at once; "offline" follows with the server's timeout.
    let t = Instant::now();
    while pa.friends().iter().any(|f| f.name == b && f.game.is_some()) {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "{a} sees {b} leave: {:?}",
            pa.friends()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("{a} sees {b} leave: ok");
}
