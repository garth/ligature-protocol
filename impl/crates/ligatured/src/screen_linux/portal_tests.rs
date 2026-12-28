//! The capture against a portal of the test's own: a private bus, a fake
//! screen-cast portal and notification server on it, and stand-ins for
//! GStreamer and ffmpeg. It runs in a process of its own, whose environment
//! names that bus and those tools, so it never reaches the session's.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use futures_util::StreamExt as _;
use zbus::wire::{ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

use super::*;

const DIR_ENV: &str = "LP_PORTAL_TEST_DIR";
/// The stand-in for the daemon's screen helper.
const HELPER: &str = "helper";
const SESSIONS: &str = "/org/freedesktop/portal/desktop/session";
const REQUESTS: &str = "/org/freedesktop/portal/desktop/request";

/// What the fake portal was asked, and how it answers.
#[derive(Default)]
struct Desk {
    /// The sessions made and not closed.
    open: Mutex<HashSet<String>>,
    /// Whether the picker is dismissed.
    dismiss: AtomicBool,
    /// How many PipeWire remotes were asked for.
    remotes: Mutex<usize>,
    /// Held to keep every remote after the first waiting.
    gate: tokio::sync::Mutex<()>,
}

impl Desk {
    fn open(&self) -> usize {
        lock(&self.open).len()
    }

    /// Answers one call to the portal or to the notification server.
    async fn answer(&self, conn: &zbus::Connection, call: &zbus::Message) -> zbus::Result<()> {
        type Options = HashMap<String, OwnedVariant>;
        let header = call.header();
        let sender = header.sender().map(ToString::to_string).unwrap_or_default();
        let unique = sender.trim_start_matches(':').replace('.', "_");
        let text = |options: &Options, key: &str| {
            options
                .get(key)
                .and_then(|v| String::try_from(v.clone()).ok())
                .unwrap_or_default()
        };
        let body = call.body();
        let (options, results, code): (Options, HashMap<&str, Variant<'_>>, u32) =
            match header.member().map(|m| m.as_str()).unwrap_or_default() {
                "CreateSession" => {
                    let options: Options = body.deserialize()?;
                    let session = format!(
                        "{SESSIONS}/{unique}/{}",
                        text(&options, "session_handle_token")
                    );
                    lock(&self.open).insert(session.clone());
                    let results = HashMap::from([("session_handle", Variant::from(session))]);
                    (options, results, 0)
                }
                "SelectSources" => {
                    let (_, options): (OwnedObjectPath, Options) = body.deserialize()?;
                    (options, HashMap::new(), 0)
                }
                "Start" => {
                    let (_, _, options): (OwnedObjectPath, String, Options) = body.deserialize()?;
                    let code = u32::from(self.dismiss.load(Ordering::SeqCst));
                    let streams = vec![(42u32, HashMap::<&str, Variant<'_>>::new())];
                    let results = HashMap::from([("streams", Variant::from(streams))]);
                    (options, results, code)
                }
                "OpenPipeWireRemote" => {
                    let n = {
                        let mut remotes = lock(&self.remotes);
                        *remotes += 1;
                        *remotes
                    };
                    if n > 1 {
                        drop(self.gate.lock().await);
                    }
                    let null = std::fs::File::open("/dev/null").expect("/dev/null opens");
                    let fd = zbus::wire::OwnedFd::from(OwnedFd::from(null));
                    return conn.reply(&header, &fd).await;
                }
                "Close" => {
                    let session = header.path().map(ToString::to_string).unwrap_or_default();
                    lock(&self.open).remove(&session);
                    return conn.reply(&header, &()).await;
                }
                "Notify" => return conn.reply(&header, &7u32).await,
                "Get" => return conn.reply(&header, &Variant::from(4u32)).await,
                "GetAll" => {
                    let all = HashMap::from([("version", Variant::from(4u32))]);
                    return conn.reply(&header, &all).await;
                }
                _ => return conn.reply(&header, &()).await,
            };
        let request = format!("{REQUESTS}/{unique}/{}", text(&options, "handle_token"));
        let request = ObjectPath::try_from(request)?;
        conn.reply(&header, &request).await?;
        conn.emit_signal(
            Some(sender.as_str()),
            &request,
            "org.freedesktop.portal.Request",
            "Response",
            &(code, results),
        )
        .await
    }
}

async fn desk() -> Arc<Desk> {
    let conn = zbus::Connection::session().await.expect("the private bus");
    let calls = zbus::MessageStream::from(&conn);
    for name in [
        "org.freedesktop.portal.Desktop",
        "org.freedesktop.Notifications",
    ] {
        conn.request_name(name).await.expect("the name is free");
    }
    let desk = Arc::new(Desk::default());
    let answering = desk.clone();
    tokio::spawn(async move {
        let mut calls = calls;
        while let Some(Ok(call)) = calls.next().await {
            if call.message_type() == zbus::message::Type::MethodCall {
                let (conn, desk) = (conn.clone(), answering.clone());
                tokio::spawn(async move {
                    desk.answer(&conn, &call).await.expect("an answer");
                });
            }
        }
    });
    desk
}

async fn until(what: &str, mut check: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(10), async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "{what}");
}

/// The stand-ins for `name` that were started, and those still there.
fn processes(dir: &Path, name: &str) -> (usize, usize) {
    let pids: Vec<String> = std::fs::read_dir(dir)
        .expect("the test's directory")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|f| Some(f.strip_prefix(name)?.strip_prefix('.')?.to_owned()))
        .collect();
    let alive = pids
        .iter()
        .filter(|pid| Path::new("/proc").join(pid).exists())
        .count();
    (pids.len(), alive)
}

#[test]
fn a_picked_window_and_its_producers_end_with_the_share() {
    let dir = tempfile::tempdir().expect("a directory");
    let config = dir.path().join("bus.conf");
    std::fs::write(
        &config,
        r#"<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>
<policy context="default"><allow send_destination="*" eavesdrop="true"/>
<allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
    )
    .expect("the bus's configuration");
    let bus = Command::new("dbus-daemon")
        .arg(format!("--config-file={}", config.display()))
        .args(["--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .spawn();
    let mut bus = match bus {
        Ok(bus) => Owned(bus),
        Err(e) => {
            eprintln!("skipped: dbus-daemon does not start here: {e}");
            return;
        }
    };
    let mut address = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(bus.0.stdout.take().expect("piped")),
        &mut address,
    )
    .expect("the bus's address");
    // Each says that it runs, and then does nothing until it is ended.
    for tool in ["gst-launch-1.0", "ffmpeg"] {
        let path = dir.path().join(tool);
        std::fs::write(
            &path,
            format!("#!/bin/sh\n: > \"${DIR_ENV}/{tool}.$$\"\nexec sleep 60\n"),
        )
        .expect("a stand-in");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("its mode");
    }
    // This one says what it captures first, unless it is to be silent.
    let path = dir.path().join(HELPER);
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\n: > \"${DIR_ENV}/{HELPER}.$$\"\n\
             [ -e \"${DIR_ENV}/silent\" ] || echo 'LPRAW 64 64 bgr0'\nexec sleep 60\n"
        ),
    )
    .expect("a stand-in");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("its mode");
    let path = std::env::var("PATH").unwrap_or_default();
    let ran = Command::new(std::env::current_exe().expect("this binary"))
        .args(["--ignored", "--exact", "--nocapture"])
        .arg("screen_linux::portal_tests::on_the_private_bus")
        .env("DBUS_SESSION_BUS_ADDRESS", address.trim())
        .env("PATH", format!("{}:{path}", dir.path().display()))
        .env(DIR_ENV, dir.path())
        .spawn()
        .expect("this binary runs");
    let mut ran = Owned(ran);
    let deadline = Instant::now() + Duration::from_secs(60);
    let ended = loop {
        match ran.0.try_wait().expect("its state") {
            Some(status) => break status.success(),
            None if Instant::now() > deadline => break false,
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    assert!(ended, "see the output above");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run by a_picked_window_and_its_producers_end_with_the_share, on a bus of its own"]
async fn on_the_private_bus() {
    let Some(dir) = std::env::var_os(DIR_ENV).map(PathBuf::from) else {
        return;
    };
    let desk = desk().await;
    let screen = Arc::new(LinuxScreen {
        handle: tokio::runtime::Handle::current(),
        store: Arc::new(
            TrustStore::open(&lp_core::paths::Locations::resolve(Some(&dir), None))
                .expect("a store"),
        ),
        probe: Arc::new(Mutex::new(Probe {
            encoder: Some(Encoder::X264),
            pipewiresrc: true,
            portal: true,
            ..Probe::default()
        })),
        runtime_dir: dir.clone(),
        env_display: None,
        helper_exe: PathBuf::from("false"),
        force_screencopy: false,
        picked: Arc::default(),
    });
    let pick = || {
        let screen = screen.clone();
        async move {
            tokio::task::spawn_blocking(move || screen.pick(SourceKind::Window))
                .await
                .expect("the picker returns")
        }
    };

    // Dismissed, nothing stays shared; picked and not cast, the same.
    desk.dismiss.store(true, Ordering::SeqCst);
    assert_eq!(pick().await, Err(RefuseReason::Consent));
    until("the dismissed session is closed", || desk.open() == 0).await;
    desk.dismiss.store(false, Ordering::SeqCst);
    let window = pick().await.expect("a window");
    assert_eq!(desk.open(), 1);
    screen.unpick(&window.id).await;
    assert_eq!(desk.open(), 0, "the unused session is closed");
    let window = pick().await.expect("a window");
    drop(screen.unpick(&window.id));
    until("a session given up on is closed", || desk.open() == 0).await;

    // Cast: the stand-in gives no picture, so the capture is started again,
    // and the stop comes while the portal is still being asked.
    let window = pick().await.expect("a window");
    let settings = Settings {
        display: window.id.clone(),
        kind: SourceKind::Window,
        format: lp_core::screen::Format::H264,
        audio: None,
        width: 640,
        height: 480,
        frame_rate: 30,
        viewer: "the other device".to_owned(),
        cast: true,
    };
    let gate = desk.gate.lock().await;
    let starting = screen.clone();
    let asked = settings.clone();
    let share = tokio::task::spawn_blocking(move || starting.start(&asked))
        .await
        .expect("the start returns")
        .expect("a share");
    until("the producer runs", || {
        processes(&dir, "gst-launch-1.0") == (1, 1)
    })
    .await;
    until("the capture is started again", || *lock(&desk.remotes) == 4).await;
    share.control.send(ShareControl::Stop).expect("it runs");
    let early = tokio::time::timeout(Duration::from_millis(300), share.control.closed()).await;
    drop(gate);
    tokio::time::timeout(Duration::from_secs(5), share.control.closed())
        .await
        .expect("the capture ends");
    // A stand-in takes a moment to say that it runs.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(processes(&dir, "gst-launch-1.0").1, 0, "a producer is left");
    assert_eq!(processes(&dir, "ffmpeg").1, 0, "an encoder is left");
    assert_eq!(desk.open(), 0, "the session is left open");
    assert!(early.is_err(), "it said it had ended while it was starting");

    a_helper_that_says_nothing_is_ended(&dir, &screen, settings).await;
}

/// On the screencopy path, whose helper says what it captures before its
/// first picture: one that never does is waited for a while, and not at all
/// once the share is stopped.
async fn a_helper_that_says_nothing_is_ended(dir: &Path, screen: &LinuxScreen, settings: Settings) {
    let silent = dir.join("silent");
    let screen = LinuxScreen {
        env_display: Some("wayland-of-the-test".into()),
        helper_exe: dir.join(HELPER),
        force_screencopy: true,
        ..screen.clone()
    };
    let settings = Settings {
        display: "DP-1".to_owned(),
        kind: SourceKind::Display,
        ..settings
    };
    let start = || {
        let (screen, settings) = (screen.clone(), settings.clone());
        tokio::task::spawn_blocking(move || screen.start(&settings))
    };

    // The first start: refused in less time than a stop waits.
    std::fs::write(&silent, "").expect("a file");
    let refused = tokio::time::timeout(Duration::from_secs(5), start())
        .await
        .expect("the start gives up")
        .expect("the start returns");
    assert_eq!(refused.map(|_| ()), Err(RefuseReason::NoDisplay));
    assert_eq!(processes(dir, HELPER), (1, 0), "the helper is left");

    // A restart: the stop ends the helper it waits for.
    std::fs::remove_file(&silent).expect("the file goes");
    let share = start().await.expect("the start returns").expect("a share");
    std::fs::write(&silent, "").expect("a file");
    until("the capture is started again", || {
        processes(dir, HELPER) == (3, 1)
    })
    .await;
    share.control.send(ShareControl::Stop).expect("it runs");
    tokio::time::timeout(Duration::from_secs(1), share.control.closed())
        .await
        .expect("the capture ends at once");
    assert_eq!(processes(dir, HELPER), (3, 0), "a helper is left");
    assert_eq!(processes(dir, "ffmpeg").1, 0, "an encoder is left");
}
