//! A real share from a nested compositor (milestone 8, LP-149): a daemon
//! whose capture is `wlr-screencopy` into ffmpeg shares a nested Hyprland's
//! output with a second daemon, which reassembles the frames; the stream is
//! then decoded by ffprobe to check it is the picture asked for. Ignored by
//! default, since it needs a nested compositor on an isolated socket and
//! ffmpeg with `libx264` (see `docs/milestones/08-implementation-decisions.md`,
//! LP-149):
//!
//! ```sh
//! LP_NESTED_DISPLAY=lp-test cargo test -p ligatured --test screen_nested -- --ignored --nocapture
//! ```

#![cfg(target_os = "linux")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use ligatured::daemon::Daemon;
use ligatured::screen::{ShareControl, Viewed};
use ligatured::screen_linux::LinuxScreen;
use lp_core::facts::Role;
use lp_core::paths::Locations;
use lp_core::screen::{AudioFormat, Format, SCREEN_TYPE, ScreenParams, Start, StopReason};
use lp_core::wire::Timestamp;
use lp_identity::cross_signing::PersonKeys;
use lp_identity::facts;
use lp_transport::manager::Event;

/// The screencopy helper this test's capture started: a child of this
/// process running `screen-helper capture`.
fn helper_pid() -> Option<u32> {
    let me = std::process::id();
    std::fs::read_dir("/proc")
        .ok()?
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .find(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            let parent = stat
                .rsplit(')')
                .next()
                .and_then(|rest| rest.split_whitespace().nth(1))
                .and_then(|p| p.parse::<u32>().ok());
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            parent == Some(me)
                && cmdline
                    .windows(b"screen-helper\0capture".len())
                    .any(|w| w == b"screen-helper\0capture")
        })
}

fn at(offset: i64) -> Timestamp {
    Timestamp::from_unix(1_760_000_000 + offset).unwrap()
}

async fn until(what: &str, mut check: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(20), async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "{what}");
}

fn drive_events(d: Arc<Daemon>, mut events: tokio::sync::mpsc::Receiver<Event>) {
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a nested Hyprland on LP_NESTED_DISPLAY and ffmpeg"]
async fn a_nested_compositor_s_output_is_shared_encoded_and_decodes() {
    let display = std::env::var("LP_NESTED_DISPLAY").expect("LP_NESTED_DISPLAY");
    let runtime_dir = std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR").unwrap());

    let alice = PersonKeys::generate().unwrap();
    let person = facts::person_fact(&alice, "Alice", 1, at(0)).unwrap();
    let mut daemons = Vec::new();
    for name in ["sharer", "viewer"] {
        let dir = tempfile::tempdir().unwrap();
        let loc = Locations::resolve(Some(dir.path()), None);
        let (d, events) = Daemon::open(loc, "127.0.0.1:0".parse().unwrap(), Some(name)).unwrap();
        daemons.push((d, events, dir));
    }
    let roles: Vec<_> = daemons
        .iter()
        .enumerate()
        .map(|(i, (d, _, _))| {
            facts::role_fact(
                &alice,
                Role::Binding,
                *d.binding().public(),
                true,
                at(1 + i as i64),
            )
            .unwrap()
        })
        .collect();
    for (d, _, _) in &daemons {
        d.store().insert(&person).unwrap();
        for r in &roles {
            d.store().insert(r).unwrap();
        }
        d.update_keys(|k| k.set_joined(*alice.person(), Some(&alice.self_signing)))
            .unwrap();
    }
    let (viewer, v_events, _vd) = daemons.pop().unwrap();
    let (sharer, s_events, _sd) = daemons.pop().unwrap();

    let capture = LinuxScreen::start_with(
        sharer.store().clone(),
        runtime_dir,
        Some(display.into()),
        Some(std::path::PathBuf::from(env!("CARGO_BIN_EXE_ligatured"))),
        true,
    );
    let sharer_sync = sharer.attach_screen(Some(capture), None);
    let viewer_sync = viewer.attach_screen(
        None,
        Some(ScreenParams {
            views: true,
            decodes: vec![Format::H264_444, Format::H264],
            audio_decodes: vec![AudioFormat::OPUS_STEREO],
            ..ScreenParams::default()
        }),
    );
    drive_events(sharer.clone(), s_events);
    drive_events(viewer.clone(), v_events);
    viewer
        .manager()
        .connect(sharer.manager().endpoint().local_addr().unwrap())
        .await
        .unwrap();
    // The probe finds ffmpeg and the nested output, then the sharer
    // advertises that it shares.
    until("the sharer advertises sharing", || {
        viewer.registry().peers().iter().any(|p| {
            p.capabilities
                .iter()
                .any(|d| ScreenParams::from_descriptor(d).is_some_and(|p| p.shares))
        })
    })
    .await;
    assert_eq!(viewer.registry().peers_offering(SCREEN_TYPE).len(), 1);
    let sharer_key = *sharer.binding().public();
    let displays = viewer_sync.displays(&sharer_key).await.unwrap();
    eprintln!("displays: {displays:?}");
    assert_eq!(displays.len(), 1);
    assert!(displays[0].primary);
    // Sound comes where the sharer has ffmpeg's libopus and a default
    // output (milestone 9, LP-200); the test asks and takes what it gets.
    let sharer_params = viewer
        .registry()
        .peers()
        .iter()
        .find_map(|p| {
            p.capabilities
                .iter()
                .find_map(ScreenParams::from_descriptor)
        })
        .expect("the sharer's params");
    let sharer_sounds = !sharer_params.audio_encodes.is_empty();
    eprintln!("the sharer encodes sound: {sharer_sounds}");

    let mut watching = viewer_sync
        .watch(
            &sharer_key,
            Start {
                display: None,
                window: None,
                formats: Vec::new(),
                width: 640,
                height: 640,
                frame_rate: 15,
                audio: vec![AudioFormat::OPUS_STEREO],
            },
        )
        .await
        .unwrap();
    eprintln!("started: {:?}", watching.started);
    assert_eq!(
        watching.started.audio.is_some(),
        sharer_sounds,
        "sound is agreed exactly when the sharer encodes it"
    );
    // The sharer picks the first format of the viewer's offer it encodes
    // (ADR 0044): 4:4:4 from x264, which lists it first, and 4:2:0 alone
    // from VA-API where that works.
    assert_eq!(watching.started.format, sharer_params.encodes[0]);
    let pix_fmt = if watching.started.format == Format::H264_444 {
        "yuv444p"
    } else {
        "yuv420p"
    };
    let expect_h = (displays[0].height * 640 / displays[0].width) & !1;
    assert_eq!(
        (watching.started.width, watching.started.height),
        (640, expect_h)
    );

    // Two seconds of frames: the first is a keyframe, and no other comes
    // unasked.
    let mut stream = Vec::new();
    let mut sound = ligatured::screen::ogg::Writer::new(1);
    let mut ogg = sound.headers(2);
    let (mut frames, mut keys, mut packets) = (0, 0, 0u32);
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) && frames < 30 {
        match tokio::time::timeout(Duration::from_secs(5), watching.frames.recv()).await {
            Ok(Some(Viewed::Frame {
                seq, key, bytes, ..
            })) => {
                if frames == 0 {
                    assert!(key, "the first frame is a keyframe");
                    assert_eq!(seq, 0);
                }
                frames += 1;
                keys += u32::from(key);
                stream.extend_from_slice(&bytes);
            }
            Ok(Some(Viewed::Audio { bytes, .. })) => {
                assert!(!bytes.is_empty(), "a packet of sound has bytes");
                ogg.extend(sound.packet(&bytes).expect("a packet within the limit"));
                packets += 1;
            }
            other => panic!("expected a frame, got {other:?}"),
        }
    }
    let rate = f64::from(frames) / started.elapsed().as_secs_f64();
    eprintln!(
        "{frames} frames, {keys} keyframes, {} bytes, {rate:.1} fps, {packets} packets of sound",
        stream.len()
    );
    assert!(frames >= 20, "{frames} frames in time");
    assert_eq!(keys, 1, "keyframes are asked for, not timed");
    if sharer_sounds {
        assert!(
            packets >= 20,
            "{packets} packets of sound in about two seconds"
        );
        // Put back into Ogg pages, the packets are Opus that decodes.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sound.ogg");
        std::fs::write(&path, &ogg).unwrap();
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-count_packets",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=codec_name,sample_rate,channels,nb_read_packets",
                "-of",
                "csv=p=0",
            ])
            .arg(&path)
            .output()
            .unwrap();
        let probed = String::from_utf8_lossy(&probe.stdout).trim().to_owned();
        eprintln!("ffprobe sound: {probed}");
        assert!(probed.starts_with("opus,48000,2,"), "{probed}");
        let decoded: u32 = probed.rsplit(',').next().unwrap().parse().unwrap();
        assert_eq!(decoded, packets, "every packet is read back");
    }

    // A keyframe asked for comes from the encoder started again, and the
    // stream goes on from it.
    watching.control.send(ShareControl::Keyframe).unwrap();
    let asked = Instant::now();
    loop {
        match tokio::time::timeout(Duration::from_secs(5), watching.frames.recv()).await {
            Ok(Some(Viewed::Frame { key, bytes, .. })) => {
                frames += 1;
                stream.extend_from_slice(&bytes);
                if key {
                    break;
                }
            }
            Ok(Some(Viewed::Audio { .. })) => continue,
            other => panic!("expected the keyframe, got {other:?}"),
        }
    }
    eprintln!("keyframe {:?} after it was asked for", asked.elapsed());
    assert!(
        asked.elapsed() < Duration::from_secs(1),
        "the keyframe came soon"
    );

    // The stream decodes as the agreed picture.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("share.h264");
    std::fs::write(&path, &stream).unwrap();
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,width,height,pix_fmt,nb_read_frames",
            "-of",
            "csv=p=0",
        ])
        .arg(&path)
        .output()
        .unwrap();
    let probed = String::from_utf8_lossy(&probe.stdout).trim().to_owned();
    eprintln!("ffprobe: {probed}");
    assert!(
        probed.starts_with(&format!("h264,640,{expect_h},{pix_fmt},")),
        "{probed}"
    );
    let decoded: u32 = probed.rsplit(',').next().unwrap().parse().unwrap();
    assert_eq!(decoded, frames, "every frame decodes");

    // A stalled capture is started again (LP-149): the helper is frozen, the
    // watchdog notices the silence and starts a new one, and the frames
    // resume with a keyframe.
    let frozen = helper_pid().expect("the screen helper runs");
    let stop = std::process::Command::new("kill")
        .args(["-STOP", &frozen.to_string()])
        .status()
        .unwrap();
    assert!(stop.success());
    let stalled = Instant::now();
    let mut last = Instant::now();
    loop {
        match tokio::time::timeout(Duration::from_secs(15), watching.frames.recv()).await {
            Ok(Some(Viewed::Frame { key, .. })) => {
                let gap = last.elapsed();
                last = Instant::now();
                if gap > Duration::from_secs(2) {
                    assert!(key, "the restarted capture begins with a keyframe");
                    break;
                }
            }
            Ok(Some(Viewed::Audio { .. })) => continue,
            other => panic!("expected the frames to resume, got {other:?}"),
        }
    }
    eprintln!("resumed {:?} after the stall", stalled.elapsed());
    assert!(
        !std::path::Path::new(&format!("/proc/{frozen}")).exists(),
        "the frozen helper was ended"
    );
    assert_ne!(helper_pid(), Some(frozen), "a new helper runs");

    // The viewer stops; the capture's processes go with it.
    watching.control.send(ShareControl::Stop).unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(5), watching.frames.recv()).await {
            Ok(Some(Viewed::Stopped(reason))) => {
                assert_eq!(reason, StopReason::Viewer);
                break;
            }
            Ok(Some(Viewed::Frame { .. } | Viewed::Audio { .. })) => continue,
            other => panic!("expected the stop, got {other:?}"),
        }
    }
    until("the sharer recorded the stop", || {
        sharer_sync.status().sharing.is_empty()
    })
    .await;
}
