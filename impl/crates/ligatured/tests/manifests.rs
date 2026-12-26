//! Live capabilities: what A offers appears on B, changes follow, and a
//! disconnect withdraws everything. A changed offer replaces the old one in
//! one manifest, for every family.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ligatured::daemon::Daemon;
use ligatured::files::{DirectoryStore, FileStore, Landing};
use ligatured::files_sync::FilesConfig;
use ligatured::input::FakeInject;
use ligatured::notifications::FakeNotifications;
use ligatured::screen::{EncodedFrame, FakeCapture, Viewed};
use lp_core::Error;
use lp_core::camera::CAMERA_TYPE;
use lp_core::capability::{CLIPBOARD_TYPE, Descriptor, Manifest, NOTIFICATIONS_TYPE, Scope};
use lp_core::facts::Role;
use lp_core::files::{FILES_TYPE, FileDescriptor};
use lp_core::frame::StreamHeader;
use lp_core::input::{INPUT_TYPE, InputParams};
use lp_core::paths::Locations;
use lp_core::screen::{Format, SCREEN_TYPE, Start};
use lp_core::wire::Timestamp;
use lp_identity::cross_signing::PersonKeys;
use lp_identity::facts;
use lp_transport::manager::Event;

fn at(offset: i64) -> Timestamp {
    Timestamp::from_unix(1_760_000_000 + offset).unwrap()
}

async fn until(mut check: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn capabilities_appear_update_and_are_withdrawn() {
    let alice = PersonKeys::generate().unwrap();
    let person = facts::person_fact(&alice, "Alice", 1, at(0)).unwrap();
    let d1 = tempfile::tempdir().unwrap();
    let d2 = tempfile::tempdir().unwrap();
    let (a, mut a_events) = Daemon::open(
        Locations::resolve(Some(d1.path()), None),
        "127.0.0.1:0".parse().unwrap(),
        Some("a"),
    )
    .unwrap();
    a.manager().admit_all(); // this test drives the manager without the event loop (LP-121)
    let (b, mut b_events) = Daemon::open(
        Locations::resolve(Some(d2.path()), None),
        "127.0.0.1:0".parse().unwrap(),
        Some("b"),
    )
    .unwrap();
    b.manager().admit_all(); // this test drives the manager without the event loop (LP-121)
    for d in [&a, &b] {
        d.store().insert(&person).unwrap();
        d.update_keys(|k| k.set_joined(*alice.person(), Some(&alice.self_signing)))
            .unwrap();
    }
    for (i, d) in [&a, &b].iter().enumerate() {
        let role = facts::role_fact(
            &alice,
            Role::Binding,
            *d.binding().public(),
            true,
            at(1 + i as i64),
        )
        .unwrap();
        a.store().insert(&role).unwrap();
        b.store().insert(&role).unwrap();
    }

    // Drive both daemons' events with a loop of this test's own, which admits
    // every stream (`admit_all`) and only announces to trusted peers; `run`'s
    // loop also restricts strangers and notes addresses, which this test
    // does not need.
    for (d, mut events) in [
        (
            a.clone(),
            std::mem::replace(&mut a_events, tokio::sync::mpsc::channel(1).1),
        ),
        (
            b.clone(),
            std::mem::replace(&mut b_events, tokio::sync::mpsc::channel(1).1),
        ),
    ] {
        tokio::spawn(async move {
            while let Some(ev) = events.recv().await {
                match ev {
                    Event::Connected(conn) => {
                        if d.recognise(conn.peer())
                            .map(|r| r.is_trusted())
                            .unwrap_or(false)
                        {
                            let d = d.clone();
                            tokio::spawn(async move { d.on_trusted(&conn).await });
                        }
                    }
                    Event::Disconnected(peer) => d.on_disconnected(&peer),
                }
            }
        });
    }

    a.registry()
        .offer(Descriptor::new(CLIPBOARD_TYPE, Scope::User))
        .await;
    let a_key = *a.binding().public();
    let b_key = *b.binding().public();
    let b_registry: Arc<_> = b.registry().clone();
    let a_registry: Arc<_> = a.registry().clone();

    a.manager()
        .connect(b.manager().endpoint().local_addr().unwrap())
        .await
        .unwrap();
    until(|| b_registry.peers_offering(CLIPBOARD_TYPE) == vec![a_key]).await;
    until(|| {
        a_registry
            .peers()
            .iter()
            .any(|p| p.peer == b_key && p.capabilities.is_empty())
    })
    .await;

    // A withdraws: B sees the update.
    a.registry().withdraw(CLIPBOARD_TYPE).await;
    until(|| {
        b_registry.peers_offering(CLIPBOARD_TYPE).is_empty()
            && b_registry.peers().iter().any(|p| p.peer == a_key)
    })
    .await;
    // B offers: A sees it.
    b.registry()
        .offer(Descriptor::new(CLIPBOARD_TYPE, Scope::User))
        .await;
    until(|| a_registry.peers_offering(CLIPBOARD_TYPE) == vec![b_key]).await;

    // A disconnects: everything from A is gone on B.
    a.manager().drop_peer(&b_key);
    until(|| b_registry.peers().is_empty()).await;
    a.shutdown();
    b.shutdown();
}

/// A daemon of `person` on a loopback port, its events driven by the test.
fn daemon(dir: &Path, name: &str) -> (Arc<Daemon>, tokio::sync::mpsc::Receiver<Event>) {
    let (d, events) = Daemon::open(
        Locations::resolve(Some(dir), None),
        "127.0.0.1:0".parse().unwrap(),
        Some(name),
    )
    .unwrap();
    d.manager().admit_all(); // this test drives the manager without the event loop (LP-121)
    (d, events)
}

/// A file store whose availability the test switches.
struct SwitchedStore {
    inner: Arc<DirectoryStore>,
    available: AtomicBool,
}

impl FileStore for SwitchedStore {
    fn available(&self) -> bool {
        self.available.load(Ordering::SeqCst)
    }

    fn open(&self, file: &FileDescriptor) -> Result<Box<dyn Landing>, Error> {
        self.inner.open(file)
    }

    fn describe(&self) -> String {
        self.inner.describe()
    }
}

/// The descriptor of `family` in `manifest`, if it lists one.
fn listed<'a>(manifest: &'a Manifest, family: &str) -> Option<&'a Descriptor> {
    manifest
        .capabilities
        .iter()
        .find(|d| d.capability_type.as_str() == family)
}

/// The peer keeps every manifest it is sent, so a family missing from one of
/// them shows however short the gap is. A share that runs across a change
/// goes on, and a family with nothing left to offer is still withdrawn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_offer_replaces_the_old_one_without_a_withdrawal() {
    let alice = PersonKeys::generate().unwrap();
    let person = facts::person_fact(&alice, "Alice", 1, at(0)).unwrap();
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let (a, a_events) = daemon(dirs[0].path(), "a");
    let (b, b_events) = daemon(dirs[1].path(), "b");
    let a_key = *a.binding().public();
    for d in [&a, &b] {
        d.store().insert(&person).unwrap();
        d.update_keys(|k| k.set_joined(*alice.person(), Some(&alice.self_signing)))
            .unwrap();
        for (i, key) in [a_key, *b.binding().public()].into_iter().enumerate() {
            let role =
                facts::role_fact(&alice, Role::Binding, key, true, at(1 + i as i64)).unwrap();
            d.store().insert(&role).unwrap();
        }
    }

    // B records each manifest of A's before its registry takes it.
    let received: Arc<Mutex<Vec<Manifest>>> = Arc::default();
    let (log, registry) = (received.clone(), b.registry().clone());
    b.manager().on_stream(
        StreamHeader::MANIFEST,
        Arc::new(move |conn, mut stream| {
            let (log, registry) = (log.clone(), registry.clone());
            Box::pin(async move {
                while let Ok(Some(m)) = stream.recv::<Manifest>().await {
                    log.lock().unwrap().push(m.clone());
                    registry.update(*conn.peer(), m);
                }
            })
        }),
    );

    let display = lp_core::screen::Display {
        id: "DP-1".to_owned(),
        name: None,
        width: 1920,
        height: 1080,
        primary: true,
        scale: None,
    };
    let screen = FakeCapture::new(vec![display]);
    let screen_sync = a.attach_screen(Some(screen.clone()), None);
    let camera = FakeCapture::of_cameras(Vec::new());
    let camera_sync = a.attach_camera(Some(camera.clone()), None, None);
    let inject = FakeInject::new(1920, 1080);
    let input_sync = a.attach_input(None, Some(inject.clone()));
    let notifications = FakeNotifications::new(true, true);
    let notification_sync = a.attach_notifications(notifications.clone());
    let store = Arc::new(SwitchedStore {
        inner: DirectoryStore::new(dirs[0].path().join("files")),
        available: AtomicBool::new(true),
    });
    let files_sync = a.attach_files(store.clone(), FilesConfig::default());
    let viewer_sync = b.attach_screen(
        None,
        Some(lp_core::screen::ScreenParams {
            views: true,
            decodes: vec![Format::H264],
            max_width: 1920,
            max_height: 1080,
            max_frame_rate: 30,
            ..Default::default()
        }),
    );
    let families = [
        SCREEN_TYPE,
        CAMERA_TYPE,
        INPUT_TYPE,
        NOTIFICATIONS_TYPE,
        FILES_TYPE,
    ];
    until(|| {
        let local = Manifest::new(a.registry().local());
        families.iter().all(|f| listed(&local, f).is_some())
    })
    .await;

    for (d, mut events) in [(a.clone(), a_events), (b.clone(), b_events)] {
        tokio::spawn(async move {
            while let Some(ev) = events.recv().await {
                match ev {
                    Event::Connected(conn) => {
                        let d = d.clone();
                        tokio::spawn(async move { d.on_trusted(&conn).await });
                    }
                    Event::Disconnected(peer) => d.on_disconnected(&peer),
                }
            }
        });
    }
    a.manager()
        .connect(b.manager().endpoint().local_addr().unwrap())
        .await
        .unwrap();
    until(|| !received.lock().unwrap().is_empty()).await;
    let before = received.lock().unwrap().last().unwrap().clone();
    let mut watching = viewer_sync
        .watch(
            &a_key,
            Start {
                display: None,
                window: None,
                formats: Vec::new(),
                width: 1920,
                height: 1080,
                frame_rate: 30,
                audio: Vec::new(),
            },
        )
        .await
        .unwrap();

    // Every family changes and still offers something.
    screen.set_encodes(vec![Format::H264, Format::H264_444]);
    screen_sync.advertise().await;
    camera.set_encodes(vec![Format::H264, Format::H264_444]);
    camera_sync.advertise().await;
    inject.set_params(InputParams {
        accepts: true,
        provides: false,
        absolute: true,
        text: false,
    });
    input_sync.advertise().await;
    notifications.set_emits(false);
    notification_sync.advertise().await;
    store.available.store(false, Ordering::SeqCst);
    files_sync.advertise().await;
    until(|| {
        let received = received.lock().unwrap();
        let last = received.last().unwrap();
        families
            .iter()
            .all(|f| listed(last, f).is_some_and(|d| Some(d) != listed(&before, f)))
    })
    .await;
    for family in families {
        let missing = received
            .lock()
            .unwrap()
            .iter()
            .filter(|m| listed(m, family).is_none())
            .count();
        assert_eq!(missing, 0, "{family} was withdrawn while it changed");
    }

    // The share that was running still carries frames.
    let frame = EncodedFrame {
        at: 1,
        key: true,
        bytes: vec![7; 100],
    };
    assert!(screen.emit("DP-1", frame), "the share still runs");
    let seen = tokio::time::timeout(Duration::from_secs(5), watching.frames.recv())
        .await
        .expect("a frame in time");
    assert!(
        matches!(seen, Some(Viewed::Frame { key: true, .. })),
        "{seen:?}"
    );

    // Nothing left to share: the family goes, and the others stay.
    screen.set_shares(false);
    screen_sync.advertise().await;
    until(|| listed(received.lock().unwrap().last().unwrap(), SCREEN_TYPE).is_none()).await;
    let last = received.lock().unwrap().last().unwrap().clone();
    assert!(families[1..].iter().all(|f| listed(&last, f).is_some()));
    a.shutdown();
    b.shutdown();
}
