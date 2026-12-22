//! Warpzone fork: a test tool. Joins a Warpzone room as one guest (the identity of
//! `WARPZONE_HOME`) and prints the local port its tunnel listens on, so a bot
//! (`horizon-bots --server 127.0.0.1:PORT`) can play through it. Used to fill a
//! shared world with 16 players against the local warpzone-server.
//!
//!   tunnel_guest <code> <name> [seconds]
fn main() {
    let mut args = std::env::args().skip(1);
    let code = args
        .next()
        .expect("usage: tunnel_guest <code> <name> [seconds]");
    let name = args
        .next()
        .expect("usage: tunnel_guest <code> <name> [seconds]");
    if horizon_warpzone::accounts::find(&name).is_none() {
        horizon_warpzone::accounts::create(&name).expect("account");
    }
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(120);
    let guest = horizon_warpzone::tunnel::join(&code, Some(&name)).expect("join");
    println!("port {}", guest.port);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    let mut last = String::new();
    while std::time::Instant::now() < until {
        let now = format!("{:?}", *guest.status.lock().unwrap());
        if now != last {
            println!("status {now}");
            last = now;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}
