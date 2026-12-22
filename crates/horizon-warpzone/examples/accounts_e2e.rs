//! Warpzone fork: name conflict, another name, link code, against a local warpzone-server
//! (`WARPZONE_SERVER=http://127.0.0.1:3298`). Two machines are two Warpzone homes, run one
//! after the other in this process: `accounts_e2e <home-a> <home-b>`.
use horizon_warpzone::accounts::{self, Failure, Job};

fn wait<T: Send + 'static>(j: Job<T>) -> T {
    for _ in 0..200 {
        if let Some(v) = j.poll() {
            return v;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("no answer from the server");
}

fn home(dir: &str) {
    // SAFETY: single-threaded here; jobs finish before the next switch.
    unsafe { std::env::set_var("WARPZONE_HOME", dir) };
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (a, b) = (&args[1], &args[2]);
    let name = format!("Hz{}", std::process::id() % 100000);
    let server = warpzone_core::server_url();
    let accs = || warpzone_core::accounts::Accounts::open();

    home(a);
    let alpha = accounts::create(&name).unwrap();
    let r = accs().register(&alpha.id, &server).unwrap();
    println!("A registers {name}: {r:?}");

    home(b);
    let other = accounts::create(&name).unwrap();
    let r = accs().register(&other.id, &server).unwrap();
    println!("B claims the same name: {r:?}");
    let shown = accounts::find(&name).unwrap();
    assert!(
        shown.conflict && !shown.registered,
        "B's account shows the conflict"
    );
    let taken = wait(accounts::rename(&name, &name));
    assert_eq!(taken.unwrap_err(), Failure::Taken(name.clone()));
    let renamed = wait(accounts::rename(&name, &format!("{name}b"))).unwrap();
    println!("B renamed: {renamed:?}");
    assert!(renamed.registered && !renamed.conflict);

    home(a);
    let (code, secs) = wait(accounts::link_code(&name)).unwrap();
    println!("A's link code: {code} ({secs} s)");

    home(b);
    assert_eq!(
        wait(accounts::link("WRONG123")).unwrap_err(),
        Failure::BadCode
    );
    let linked = wait(accounts::link(&code)).unwrap();
    println!("B linked: {linked:?}");
    assert_eq!(linked.player, name);
    assert!(
        accounts::list()
            .iter()
            .any(|x| x.player == name && x.registered)
    );

    // Options: A's go to the account, B's file gets them, B's own machine options stay.
    let wait = std::time::Duration::from_secs(3);
    home(a);
    let fa = std::path::PathBuf::from(a).join("options.txt");
    std::fs::write(
        &fa,
        "fov:0.5\nrenderDistance:20\nkey_key.jump:key.keyboard.j\n",
    )
    .unwrap();
    horizon_warpzone::options::pull(&name, &fa, wait);
    std::thread::sleep(std::time::Duration::from_secs(1));
    horizon_warpzone::options::saved(
        &fa,
        "fov:0.75\nrenderDistance:20\nkey_key.jump:key.keyboard.j\n",
    );
    std::thread::sleep(std::time::Duration::from_secs(1));
    home(b);
    let fb = std::path::PathBuf::from(b).join("options.txt");
    std::fs::write(&fb, "fov:0.0\nrenderDistance:6\n").unwrap();
    assert!(horizon_warpzone::options::pull(&name, &fb, wait));
    let got = std::fs::read_to_string(&fb).unwrap();
    println!("B's options now: {got:?}");
    assert_eq!(
        got,
        "fov:0.75\nrenderDistance:6\nkey_key.jump:key.keyboard.j\n"
    );

    // Worlds: played on A, uploaded after "Always"; offered on B, downloaded.
    use horizon_warpzone::worlds::{Answer, Event, Flow, Kind};
    let run = |flow: &mut Flow| {
        let mut events = Vec::new();
        for _ in 0..200 {
            events.extend(flow.poll());
            if !flow.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        events
    };
    home(a);
    let saves_a = std::path::PathBuf::from(a).join("saves");
    std::fs::create_dir_all(saves_a.join("Big Base/region")).unwrap();
    std::fs::write(saves_a.join("Big Base/level.dat"), b"from A").unwrap();
    let mut flow = Flow::start(&name, &saves_a).unwrap();
    run(&mut flow);
    flow.closed("Big Base", "Big Base");
    run(&mut flow);
    let q = flow.question().cloned().expect("upload asked");
    assert_eq!(q.kind, Kind::Upload);
    flow.answer(Answer::Always);
    println!("A uploads: {:?}", run(&mut flow));
    // "Always": the next session goes up without a question.
    std::fs::write(saves_a.join("Big Base/level.dat"), b"from A, later").unwrap();
    flow.closed("Big Base", "Big Base");
    assert!(run(&mut flow).contains(&Event::Uploaded("Big Base".into())));
    assert!(flow.question().is_none());

    home(b);
    let saves_b = std::path::PathBuf::from(b).join("saves");
    let mut flow = Flow::start(&name, &saves_b).unwrap();
    run(&mut flow);
    let q = flow.question().cloned().expect("download offered");
    println!("B is asked: {q:?}");
    assert_eq!(q.kind, Kind::Download);
    flow.answer(Answer::Yes);
    assert!(run(&mut flow).contains(&Event::Downloaded("Big Base".into())));
    assert_eq!(
        std::fs::read(saves_b.join("Big Base/level.dat")).unwrap(),
        b"from A, later"
    );
    println!("ok");
}
