//! The control channel between `lpctl` and the daemon. Milestone 1 decision
//! LP-30; `schemas/control.schema.json`. Implementation only, not protocol.
//!
//! A Unix domain socket at `<runtime-dir>/control.sock`, directory 0700 and
//! socket 0600, peer uid checked on accept. Frames are the same 4-byte length
//! plus CBOR map as on QUIC streams. Each request gets exactly one response;
//! events for a request may precede it; requests on one connection are
//! answered in order.

use std::path::Path;
use std::sync::Arc;

use lp_core::frame::{self, MAX_FRAME};
use lp_core::wire::TypeName;
use lp_core::{Error, PublicKey};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixStream};

use crate::daemon::Daemon;

/// How long a closed connection's queued output gets to be written before
/// its writer is stopped.
const WRITER_FLUSH: std::time::Duration = std::time::Duration::from_millis(500);
/// How long a stop waits for the captures it ends before it answers with
/// what still runs.
const STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Type names of the control messages.
pub mod types {
    /// Prefix of every control type.
    pub const PREFIX: &str = "org.ligatureprotocol.control.";
    /// The response type.
    pub const RESPONSE: &str = "org.ligatureprotocol.control.response";
    /// Create this person's keys on a fresh daemon.
    pub const INIT: &str = "org.ligatureprotocol.control.init";
    /// The daemon's status.
    pub const STATUS: &str = "org.ligatureprotocol.control.status";
    /// The trust store's devices.
    pub const DEVICES: &str = "org.ligatureprotocol.control.devices";
    /// Live capabilities of connected peers.
    pub const CAPS: &str = "org.ligatureprotocol.control.caps";
    /// Revoke a key.
    pub const REVOKE: &str = "org.ligatureprotocol.control.revoke";
    /// The grants this device issued.
    pub const GRANTS: &str = "org.ligatureprotocol.control.grants";
    /// The local clipboard's text (diagnostics and the loopback run).
    pub const CLIPBOARD_GET: &str = "org.ligatureprotocol.control.clipboard.get";
    /// Set the local clipboard's text (diagnostics and the loopback run).
    pub const CLIPBOARD_SET: &str = "org.ligatureprotocol.control.clipboard.set";
    /// Put one typed part, read from a file, on the local clipboard (diagnostics).
    pub const CLIPBOARD_PUT: &str = "org.ligatureprotocol.control.clipboard.put";
    /// Paste one type from the local clipboard to a file, fetching it if promised (diagnostics).
    pub const CLIPBOARD_PASTE: &str = "org.ligatureprotocol.control.clipboard.paste";
    /// Post a test notification from this device to every displaying peer.
    pub const NOTIFY: &str = "org.ligatureprotocol.control.notify";
    /// Start a ceremony as the introducer.
    pub const PAIR_INTRODUCE: &str = "org.ligatureprotocol.control.pair.introduce";
    /// Start a ceremony as the newcomer.
    pub const PAIR_JOIN: &str = "org.ligatureprotocol.control.pair.join";
    /// The user says the codes match.
    pub const PAIR_CONFIRM: &str = "org.ligatureprotocol.control.pair.confirm";
    /// The user stops the ceremony.
    pub const PAIR_ABORT: &str = "org.ligatureprotocol.control.pair.abort";
    /// Event: the offer to render as a QR code.
    pub const PAIR_OFFER: &str = "org.ligatureprotocol.control.pair.offer";
    /// Event: the six-digit code.
    pub const PAIR_CODE: &str = "org.ligatureprotocol.control.pair.code";
    /// Push files to one of this person's devices.
    pub const FILES_SEND: &str = "org.ligatureprotocol.control.files.send";
    /// Fetch files a device offered, by id.
    pub const FILES_GET: &str = "org.ligatureprotocol.control.files.get";
    /// Offer a file by id until withdrawn.
    pub const FILES_OFFER: &str = "org.ligatureprotocol.control.files.offer";
    /// The standing offers.
    pub const FILES_OFFERS: &str = "org.ligatureprotocol.control.files.offers";
    /// Withdraw an offer.
    pub const FILES_WITHDRAW: &str = "org.ligatureprotocol.control.files.withdraw";
    /// Cancel a transfer in flight.
    pub const FILES_CANCEL: &str = "org.ligatureprotocol.control.files.cancel";
    /// The transfers in flight.
    pub const FILES_TRANSFERS: &str = "org.ligatureprotocol.control.files.transfers";
    /// Event: a transfer's progress, before the response to `files.send` or
    /// `files.get`.
    pub const FILES_PROGRESS: &str = "org.ligatureprotocol.control.files.progress";
    /// `input.layout`: list the layout.
    pub const INPUT_LAYOUT: &str = "org.ligatureprotocol.control.input.layout";
    /// `input.layout.set`: make an edge lead to a device (`edge`, `key`).
    pub const INPUT_LAYOUT_SET: &str = "org.ligatureprotocol.control.input.layout.set";
    /// `input.layout.unset`: make an edge lead nowhere (`edge`).
    pub const INPUT_LAYOUT_UNSET: &str = "org.ligatureprotocol.control.input.layout.unset";
    /// `input.status`: what this device advertises, drives and is driven by.
    pub const INPUT_STATUS: &str = "org.ligatureprotocol.control.input.status";
    /// `input.release`: end the drive this device runs.
    pub const INPUT_RELEASE: &str = "org.ligatureprotocol.control.input.release";
    /// `input.drive`: start driving a device (`key`) with an absolute entry
    /// at `x`, `y`, for a viewer; answered with the driven screen's size.
    pub const INPUT_DRIVE: &str = "org.ligatureprotocol.control.input.drive";
    /// `input.send`: a batch of `events` to the device being driven.
    pub const INPUT_SEND: &str = "org.ligatureprotocol.control.input.send";
    /// `screen.displays`: list a device's displays and windows (`key`), or
    /// this device's own when no key is given.
    pub const SCREEN_DISPLAYS: &str = "org.ligatureprotocol.control.screen.displays";
    /// `screen.start`: watch a device's display or window (`key`, `display`
    /// or `window`, `width`, `height`, `frameRate`, `audio` for its sound);
    /// answered by `screen.started`, `screen.frame` and `screen.audio` events
    /// and, when the share ends, the response.
    pub const SCREEN_START: &str = "org.ligatureprotocol.control.screen.start";
    /// `screen.cast`: cast a display or a window of this device (`display` or
    /// `window`, the primary display when neither) to a device (`key`), with
    /// its sound unless `audio` is false; answered by `screen.started` once
    /// the receiver took it and, when the cast ends, the response.
    pub const SCREEN_CAST: &str = "org.ligatureprotocol.control.screen.cast";
    /// `screen.accept`: take the cast a device (`key`) offered this one, with
    /// its sound unless `audio` is false; answered as `screen.start` is.
    pub const SCREEN_ACCEPT: &str = "org.ligatureprotocol.control.screen.accept";
    /// `screen.decline`: leave the cast a device (`key`) offered this one.
    pub const SCREEN_DECLINE: &str = "org.ligatureprotocol.control.screen.decline";
    /// `screen.stop`: end the shares with a device (`key`), or every share this
    /// device runs.
    pub const SCREEN_STOP: &str = "org.ligatureprotocol.control.screen.stop";
    /// `screen.status`: what this device shares and watches.
    pub const SCREEN_STATUS: &str = "org.ligatureprotocol.control.screen.status";
    /// `permissions`: the platform permissions the daemon holds (macOS).
    pub const PERMISSIONS: &str = "org.ligatureprotocol.control.permissions";
    /// `permissions.request`: ask the platform for one permission (`name`),
    /// so it lists Ligature where the permission is turned on (macOS).
    pub const PERMISSIONS_REQUEST: &str = "org.ligatureprotocol.control.permissions.request";
    /// Event: the share started, with what the sharer settled on.
    pub const SCREEN_STARTED: &str = "org.ligatureprotocol.control.screen.started";
    /// Event: one chunk of one frame, in order.
    pub const SCREEN_FRAME: &str = "org.ligatureprotocol.control.screen.frame";
    /// Event: one packet of the share's sound.
    pub const SCREEN_AUDIO: &str = "org.ligatureprotocol.control.screen.audio";
    /// `camera.list`: list a device's cameras (`key`), or this device's own
    /// when no key is given.
    pub const CAMERA_LIST: &str = "org.ligatureprotocol.control.camera.list";
    /// `camera.start`: watch a device's camera (`key`, `camera`, `width`,
    /// `height`, `frameRate`, `audio` for its microphone); answered as
    /// `screen.start` is, with the camera events.
    pub const CAMERA_START: &str = "org.ligatureprotocol.control.camera.start";
    /// `camera.present`: present a device's camera (`key`, `camera`, the
    /// microphone unless `audio` is false) to this device's programs as a
    /// camera; answered by `camera.started` and, when the share ends, the
    /// response.
    pub const CAMERA_PRESENT: &str = "org.ligatureprotocol.control.camera.present";
    /// `camera.cast`: cast a camera of this device (`camera`, the first
    /// when absent) to a device (`key`), with the microphone unless `audio`
    /// is false, to be presented there when `present` is true; answered as
    /// `screen.cast` is.
    pub const CAMERA_CAST: &str = "org.ligatureprotocol.control.camera.cast";
    /// `camera.accept`: take the camera a device (`key`) offered this one.
    pub const CAMERA_ACCEPT: &str = "org.ligatureprotocol.control.camera.accept";
    /// `camera.decline`: leave the camera a device (`key`) offered this one.
    pub const CAMERA_DECLINE: &str = "org.ligatureprotocol.control.camera.decline";
    /// `camera.stop`: end the camera shares with a device (`key`), or every
    /// one this device runs.
    pub const CAMERA_STOP: &str = "org.ligatureprotocol.control.camera.stop";
    /// `camera.status`: what this device shares, shows and presents.
    pub const CAMERA_STATUS: &str = "org.ligatureprotocol.control.camera.status";
    /// Event: the camera share started, with what the sharer settled on.
    pub const CAMERA_STARTED: &str = "org.ligatureprotocol.control.camera.started";
    /// Event: one chunk of one frame of a camera, in order.
    pub const CAMERA_FRAME: &str = "org.ligatureprotocol.control.camera.frame";
    /// Event: one packet of a camera's microphone.
    pub const CAMERA_AUDIO: &str = "org.ligatureprotocol.control.camera.audio";
}

/// A request from `lpctl`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    /// The request type.
    #[serde(rename = "type")]
    pub request_type: TypeName,
    /// Chosen by the client, unique on the connection.
    pub id: u64,
    /// `revoke`: the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<PublicKey>,
    /// `pair.introduce`: the scanned offer text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<String>,
    /// `pair.introduce`: whether the newcomer becomes an introducer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub introducer: Option<bool>,
    /// `pair.confirm`/`pair.abort`: the open pairing request's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing: Option<u64>,
    /// `init`: the person's display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `init`: this device's display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    /// `clipboard.set`: the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `notify`: the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `notify`: the body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// `files.send`, `files.offer`: absolute paths of the files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
    /// `clipboard.put`, `clipboard.paste`: the content type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// `files.get`: the ids to fetch; `files.withdraw`: the one id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
    /// `files.get`: an absolute directory or file path to land in, instead
    /// of the download folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// `files.cancel`: the transfer id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<String>,
    /// `input.layout.set`, `input.layout.unset`: the edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<String>,
    /// `screen.start`, `screen.cast`: the display, or the primary one when
    /// neither it nor `window` is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    /// `screen.start`, `screen.cast`: a window, instead of a display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    /// `screen.start`, `screen.accept`: whether the share's sound is wanted
    /// (no by default); `screen.cast`: whether it is offered (yes by default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<bool>,
    /// `camera.start`, `camera.present`, `camera.cast`: the camera's id, or
    /// the first one when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    /// `camera.cast`: ask the receiver to present the camera to its programs
    /// rather than show it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub present: Option<bool>,
    /// `screen.start`: the widest picture wanted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// `screen.start`: the tallest picture wanted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// `screen.start`: the frame rate wanted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<u32>,
    /// `screen.start`: the picture formats to offer, narrowing what this
    /// device decodes; all of them when absent (ADR 0044).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formats: Option<Vec<lp_core::screen::Format>>,
    /// `input.drive`: the entry point across the screen, a fraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    /// `input.drive`: the entry point down the screen, a fraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    /// `input.send`: the events, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<lp_core::input::InputEvent>>,
}

impl Request {
    /// A request of `t` with id `id` and no fields.
    #[must_use]
    pub fn new(t: &str, id: u64) -> Self {
        Self {
            request_type: TypeName::new(t),
            id,
            ..Self::default()
        }
    }
}

/// Why a request failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// One of the schema's codes.
    pub code: String,
    /// For a person.
    pub message: String,
}

impl ErrorBody {
    /// Maps a daemon error to a code and message.
    #[must_use]
    pub fn from_error(e: &Error) -> Self {
        let code = match e {
            Error::NotInitialised => "not-initialised",
            Error::AlreadyInitialised => "already-initialised",
            Error::Decode(_) | Error::InvalidKey(_) => "bad-request",
            Error::InvalidSignature(_) | Error::Chain(_) => "mismatch",
            Error::Refused(_) => "aborted",
            _ => "internal",
        };
        Self {
            code: code.to_owned(),
            message: e.to_string(),
        }
    }

    /// A body with `code` and `message`.
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
    }
}

/// The one response to a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    /// Always [`types::RESPONSE`].
    #[serde(rename = "type")]
    pub message_type: TypeName,
    /// The request's id.
    pub id: u64,
    /// The result on success.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<ciborium::Value>,
    /// The failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

impl Response {
    /// A success carrying `value`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Decode`] if `value` cannot be represented.
    pub fn ok<T: Serialize>(id: u64, value: &T) -> Result<Self, Error> {
        let ok = ciborium::Value::serialized(value).map_err(|e| Error::Decode(e.to_string()))?;
        Ok(Self {
            message_type: TypeName::new(types::RESPONSE),
            id,
            ok: Some(ok),
            error: None,
        })
    }

    /// A failure.
    #[must_use]
    pub fn error(id: u64, body: ErrorBody) -> Self {
        Self {
            message_type: TypeName::new(types::RESPONSE),
            id,
            ok: None,
            error: Some(body),
        }
    }

    /// Decodes the `ok` value as `T`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Refused`] with the daemon's message when it refused
    /// the request, and [`Error::Decode`] if there is no `ok` or it is not a
    /// `T`.
    pub fn into_ok<T: DeserializeOwned>(self) -> Result<T, Error> {
        match (self.ok, self.error) {
            (Some(v), _) => v.deserialized().map_err(|e| Error::Decode(e.to_string())),
            (None, Some(e)) => Err(Error::Refused(e.message)),
            (None, None) => Err(Error::Decode("response without ok or error".to_owned())),
        }
    }
}

/// An event the daemon sends before a request's response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// [`types::PAIR_OFFER`], [`types::PAIR_CODE`] or [`types::FILES_PROGRESS`].
    #[serde(rename = "type")]
    pub event_type: TypeName,
    /// The request's id.
    pub id: u64,
    /// `pair.offer`: the text to render as a QR code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<String>,
    /// `pair.code`: the six digits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// `files.progress`: the transfer so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<crate::files_sync::TransferProgress>,
    /// `screen.started`: what the sharer settled on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<lp_core::screen::Started>,
    /// `screen.frame`: one chunk of one frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<lp_core::screen::Frame>,
    /// `screen.audio`: one packet of sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<lp_core::screen::Audio>,
}

/// Writes one frame to an async writer.
///
/// # Errors
///
/// Returns [`Error::Decode`] for an unencodable message and [`Error::Io`] on
/// the socket.
pub async fn write_frame<W: AsyncWrite + Unpin, T: Serialize>(
    w: &mut W,
    message: &T,
) -> Result<(), Error> {
    let bytes = frame::encode(message, MAX_FRAME)?;
    w.write_all(&bytes)
        .await
        .map_err(|e| Error::Io(format!("control write: {e}")))
}

/// Reads one frame body from an async reader; `None` at a clean end.
///
/// # Errors
///
/// Returns [`Error::Decode`] for an oversize frame and [`Error::Io`] on the
/// socket.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> Result<Option<Vec<u8>>, Error> {
    let mut prefix = [0u8; 4];
    match r.read_exact(&mut prefix).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(Error::Io(format!("control read: {e}"))),
    }
    let len = frame::body_len(prefix, MAX_FRAME)?;
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)
        .await
        .map_err(|e| Error::Io(format!("control read: {e}")))?;
    Ok(Some(body))
}

/// One device as `devices` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEntry {
    /// The device key.
    pub key: PublicKey,
    /// `binding` or `principal`.
    pub role: String,
    /// For a binding: whether it holds the self-signing key.
    pub introducer: bool,
    /// From its device record, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// From its device record, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// Whether a revocation names it.
    pub revoked: bool,
    /// Whether it is connected right now.
    pub connected: bool,
    /// Whether it is this device.
    pub this_device: bool,
    /// For a binding: the principal of the device it lives on, from its
    /// device record, so a list can group the two keys of one device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub principal: Option<PublicKey>,
}

/// One device as a person sees it: its binding and its principal together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceGroup {
    /// From whichever record names it.
    pub display_name: Option<String>,
    /// From whichever record names it.
    pub platform: Option<String>,
    /// My account on it, if any.
    pub binding: Option<DeviceEntry>,
    /// The device's own key, if known.
    pub principal: Option<DeviceEntry>,
}

impl DeviceGroup {
    /// Whether any of its keys is this device's.
    #[must_use]
    pub fn this_device(&self) -> bool {
        self.keys().any(|e| e.this_device)
    }

    /// Whether the binding is connected.
    #[must_use]
    pub fn connected(&self) -> bool {
        self.binding.as_ref().is_some_and(|b| b.connected)
    }

    /// Whether the binding is an introducer.
    #[must_use]
    pub fn introducer(&self) -> bool {
        self.binding.as_ref().is_some_and(|b| b.introducer)
    }

    /// Whether any of its keys is revoked.
    #[must_use]
    pub fn revoked(&self) -> bool {
        self.keys().any(|e| e.revoked)
    }

    /// Its keys, binding first.
    pub fn keys(&self) -> impl Iterator<Item = &DeviceEntry> {
        self.binding.iter().chain(self.principal.iter())
    }
}

/// Groups the entries of [`devices`] into one group per device: a binding
/// joins the principal its record names; a principal nobody binds to, or a
/// binding whose record names no principal, stands alone. Order follows the
/// entries.
#[must_use]
pub fn group_devices(entries: &[DeviceEntry]) -> Vec<DeviceGroup> {
    let mut groups: Vec<DeviceGroup> = Vec::new();
    for entry in entries {
        match entry.role.as_str() {
            "binding" => {
                let joined = entry.principal.and_then(|p| {
                    groups.iter_mut().find(|g| {
                        g.binding.is_none() && g.principal.as_ref().is_some_and(|e| e.key == p)
                    })
                });
                match joined {
                    Some(g) => {
                        g.binding = Some(entry.clone());
                        if g.display_name.is_none() {
                            g.display_name.clone_from(&entry.display_name);
                            g.platform.clone_from(&entry.platform);
                        }
                    }
                    None => groups.push(DeviceGroup {
                        display_name: entry.display_name.clone(),
                        platform: entry.platform.clone(),
                        binding: Some(entry.clone()),
                        principal: None,
                    }),
                }
            }
            _ => {
                let joined = groups.iter_mut().find(|g| {
                    g.principal.is_none()
                        && g.binding.as_ref().and_then(|b| b.principal) == Some(entry.key)
                });
                match joined {
                    Some(g) => g.principal = Some(entry.clone()),
                    None => groups.push(DeviceGroup {
                        display_name: entry.display_name.clone(),
                        platform: entry.platform.clone(),
                        binding: None,
                        principal: Some(entry.clone()),
                    }),
                }
            }
        }
    }
    groups
}

/// The `devices` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Devices {
    /// Every device the person's facts name, newest role first.
    pub devices: Vec<DeviceEntry>,
}

/// The daemon's devices, from its own verified role facts.
///
/// # Errors
///
/// Returns [`Error::NotInitialised`] or a store error.
pub fn devices(daemon: &Daemon) -> Result<Devices, Error> {
    use lp_core::facts::{DEVICE_TYPE, ROLE_TYPE, Role};
    use lp_identity::facts;
    let owner = daemon.person().ok_or(Error::NotInitialised)?;
    let store = daemon.store();
    let mut me = None;
    for stored in store.about(&owner)? {
        if stored.envelope.fact_type.as_str() == lp_core::facts::PERSON_TYPE
            && let Ok(p) = facts::verify_person(&stored.envelope)
            && me
                .as_ref()
                .is_none_or(|m: &lp_core::facts::PersonFact| p.version > m.version)
        {
            me = Some(p);
        }
    }
    let me = me.ok_or_else(|| Error::Chain("my person fact is missing".to_owned()))?;
    let connected = daemon.manager().peers();
    let mut out = Vec::new();
    for stored in store.of_type(ROLE_TYPE)? {
        let Ok(role) = facts::verify_role(&stored.envelope, &me) else {
            continue;
        };
        let role_name = match role.role {
            Role::Binding => "binding",
            Role::Principal => "principal",
            Role::Person => continue,
        };
        if out.iter().any(|d: &DeviceEntry| d.key == role.subject) {
            continue;
        }
        let record = store
            .about(&role.subject)?
            .into_iter()
            .filter(|s| s.envelope.fact_type.as_str() == DEVICE_TYPE)
            .filter_map(|s| facts::verify_device(&s.envelope).ok())
            .max_by_key(|d| d.created_at);
        out.push(DeviceEntry {
            key: role.subject,
            role: role_name.to_owned(),
            introducer: role.introducer,
            display_name: record.as_ref().map(|d| d.display_name.clone()),
            platform: record.as_ref().map(|d| d.platform.clone()),
            revoked: lp_identity::trust::is_revoked(store, &owner, &role.subject)?,
            connected: connected.contains(&role.subject),
            this_device: role.subject == *daemon.binding().public()
                || role.subject == *daemon.principal().public(),
            principal: record.as_ref().and_then(|d| d.principal),
        });
    }
    out.reverse();
    Ok(Devices { devices: out })
}

/// Revokes `key` with this device's self-signing key and drops its connection.
///
/// # Errors
///
/// Returns [`Error::NotInitialised`], [`Error::Chain`] if this device is not
/// an introducer, or a store error.
pub fn revoke(daemon: &Daemon, key: &PublicKey) -> Result<(), Error> {
    let owner = daemon.person().ok_or(Error::NotInitialised)?;
    let self_signing = daemon.self_signing()?.ok_or_else(|| {
        Error::Chain("this device is not an introducer and cannot revoke".to_owned())
    })?;
    let fact = lp_core::facts::RevocationFact {
        subject: *key,
        kind: lp_core::facts::RevocationKind::Revocation,
        person: owner,
        revoked_at: lp_core::wire::Timestamp::now(),
    };
    let env = lp_identity::facts::sign(&self_signing, &fact)?;
    daemon.store().insert(&env)?;
    daemon.manager().drop_peer(key);
    daemon.on_disconnected(key);
    tracing::info!(%key, "revoked");
    Ok(())
}

/// Revokes and then pushes the revocation to every connected peer.
///
/// # Errors
///
/// As [`revoke`].
pub async fn revoke_and_push(daemon: &Arc<Daemon>, key: &PublicKey) -> Result<(), Error> {
    revoke(daemon, key)?;
    daemon.gossip_all().await;
    Ok(())
}

/// Serves the control socket at `path` until the listener fails. Stale sockets
/// are removed; the directory is made 0700 and the socket 0600.
///
/// # Errors
///
/// Returns [`Error::Io`] if the socket cannot be bound.
pub fn serve(daemon: Arc<Daemon>, path: &Path) -> Result<tokio::task::JoinHandle<()>, Error> {
    let listener = bind(path)?;
    Ok(tokio::spawn(async move {
        loop {
            let (stream, _) = match listener.accept().await {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!(%e, "control socket accept failed");
                    break;
                }
            };
            if !same_user(&stream) {
                tracing::warn!("control connection from another user refused");
                continue;
            }
            let daemon = daemon.clone();
            tokio::spawn(async move {
                if let Err(e) = connection(daemon, stream).await {
                    tracing::debug!(%e, "control connection ended");
                }
            });
        }
    }))
}

fn bind(path: &Path) -> Result<UnixListener, Error> {
    let io = |e: std::io::Error| Error::Io(format!("{}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(io)?;
        }
    }
    if path.exists() {
        // Stale if nobody answers.
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(Error::Io(format!(
                "{}: another daemon is listening",
                path.display()
            )));
        }
        std::fs::remove_file(path).map_err(io)?;
    }
    let listener = UnixListener::bind(path).map_err(io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io)?;
    }
    tracing::info!(socket = %path.display(), "control socket ready");
    Ok(listener)
}

fn same_user(stream: &UnixStream) -> bool {
    match stream.peer_cred() {
        Ok(cred) => {
            #[cfg(unix)]
            {
                // SAFETY-free: getuid has no preconditions and cannot fail.
                let me = unsafe_free_uid();
                cred.uid() == me
            }
        }
        Err(_) => false,
    }
}

#[cfg(unix)]
fn unsafe_free_uid() -> u32 {
    // std exposes no getuid; the metadata of a file we own does. The data
    // directory is created by this process, so its owner is us.
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata("/proc/self")
        .or_else(|_| std::env::current_exe().and_then(std::fs::metadata))
        .map(|m| m.uid())
        .unwrap_or(u32::MAX)
}

/// Per-connection state: open pairings by request id.
#[derive(Default)]
pub struct ConnectionState {
    /// Pairing sessions keyed by the request id that opened them.
    pub pairings: std::collections::HashMap<u64, crate::ceremony::PairingHandle>,
    /// This connection started the drive the daemon runs (`input.drive`):
    /// when it closes, the drive ends, so a viewer that dies leaves nothing
    /// driven.
    pub drove: bool,
}

/// Something to write to the client.
#[derive(Debug)]
pub enum Outgoing {
    /// An event for an open request, boxed since an event carries a frame
    /// chunk or a packet of sound and a response does not.
    Event(Box<Event>),
    /// A request's response.
    Response(Response),
}

impl Outgoing {
    /// An event for an open request.
    #[must_use]
    pub fn event(event: Event) -> Self {
        Self::Event(Box::new(event))
    }
}

async fn connection(daemon: Arc<Daemon>, stream: UnixStream) -> Result<(), Error> {
    let (mut reader, mut writer) = stream.into_split();
    let (out, mut outgoing) = tokio::sync::mpsc::channel::<Outgoing>(32);
    let writer_task = tokio::spawn(async move {
        while let Some(msg) = outgoing.recv().await {
            let result = match &msg {
                Outgoing::Event(e) => write_frame(&mut writer, e).await,
                Outgoing::Response(r) => write_frame(&mut writer, r).await,
            };
            if result.is_err() {
                break;
            }
        }
    });
    let mut state = ConnectionState::default();
    let mut failed = None;
    loop {
        let body = match read_frame(&mut reader).await {
            Ok(Some(body)) => body,
            Ok(None) => break,
            Err(e) => {
                failed = Some(e);
                break;
            }
        };
        let request: Request = match frame::decode(&body) {
            Ok(r) => r,
            Err(e) => {
                let id = frame::decode::<serde_json_like::IdOnly>(&body)
                    .map(|i| i.id)
                    .unwrap_or(0);
                let _ = out
                    .send(Outgoing::Response(Response::error(
                        id,
                        ErrorBody::new("bad-request", e.to_string()),
                    )))
                    .await;
                continue;
            }
        };
        if let Some(response) = handle(&daemon, &mut state, request, out.clone()).await
            && out.send(Outgoing::Response(response)).await.is_err()
        {
            break;
        }
    }
    if state.drove
        && let Some(input) = daemon.input_sync()
        && input.is_driving()
    {
        tracing::info!("the client that started the drive went away; ending it");
        input.release_local(None).await;
    }
    drop(out);
    // What is queued gets a moment to be written. A stream that still holds a
    // sender (a share, a transfer's progress) must not keep the writer, and
    // through it the stream, alive for a client that is gone: aborting it
    // closes the channel, which those streams watch.
    let mut writer_task = writer_task;
    if tokio::time::timeout(WRITER_FLUSH, &mut writer_task)
        .await
        .is_err()
    {
        writer_task.abort();
    }
    failed.map_or(Ok(()), Err)
}

mod serde_json_like {
    #[derive(serde::Deserialize)]
    pub struct IdOnly {
        #[serde(default)]
        pub id: u64,
    }
}

/// Handles one request. Returns the response, or `None` when a task will
/// write it later (pairing, handled by [`crate::ceremony`]).
pub async fn handle(
    daemon: &Arc<Daemon>,
    state: &mut ConnectionState,
    request: Request,
    out: tokio::sync::mpsc::Sender<Outgoing>,
) -> Option<Response> {
    let id = request.id;
    let result: Result<Response, Error> = match request.request_type.as_str() {
        types::STATUS => Response::ok(id, &daemon.status()),
        types::PERMISSIONS => Response::ok(id, &permissions()),
        types::PERMISSIONS_REQUEST => match request
            .name
            .as_deref()
            .and_then(crate::permissions::Permission::from_name)
        {
            Some(permission) => {
                crate::permissions::request(permission);
                Response::ok(id, &Empty {})
            }
            None => Ok(Response::error(
                id,
                ErrorBody::new(
                    "bad-request",
                    "permissions.request needs accessibility, input-monitoring, \
                     screen-recording, camera or microphone",
                ),
            )),
        },
        types::INIT => match request.name.as_deref() {
            Some(name) if !name.trim().is_empty() => daemon
                .init(name.trim(), request.device_name.as_deref())
                .and_then(|person| Response::ok(id, &InitResult { person })),
            _ => Ok(Response::error(
                id,
                ErrorBody::new("bad-request", "init needs a name"),
            )),
        },
        types::DEVICES => devices(daemon).and_then(|d| Response::ok(id, &d)),
        types::GRANTS => crate::grants::list(daemon).and_then(|g| Response::ok(id, &g)),
        types::CLIPBOARD_GET => match daemon.clipboard() {
            Some(c) => c.read_value().and_then(|value| {
                let (mut parts, mut files, mut promised_files) =
                    (Vec::new(), Vec::new(), Vec::new());
                if let Some(v) = &value {
                    parts.extend(v.parts.iter().map(|p| ClipboardPartInfo {
                        mime: p.mime.clone(),
                        size: p.bytes.len() as u64,
                        promised: false,
                    }));
                    files.extend(v.files.iter().map(|f| f.name.clone()));
                }
                if let Some(sync) = daemon.clipboard_sync() {
                    for p in sync.promises() {
                        parts.push(ClipboardPartInfo {
                            mime: p.mime,
                            size: p.file.size,
                            promised: true,
                        });
                    }
                    promised_files.extend(sync.promised_files().into_iter().map(|f| f.name));
                }
                Response::ok(
                    id,
                    &ClipboardText {
                        available: c.available(),
                        text: value.and_then(|v| v.text),
                        parts,
                        files,
                        promised_files,
                    },
                )
            }),
            None => Ok(Response::error(
                id,
                ErrorBody::new("not-found", "no clipboard on this daemon"),
            )),
        },
        types::CLIPBOARD_SET => match (daemon.clipboard(), request.text.as_deref()) {
            (Some(c), Some(text)) => c.set_text(text).and_then(|()| Response::ok(id, &Empty {})),
            (None, _) => Ok(Response::error(
                id,
                ErrorBody::new("not-found", "no clipboard on this daemon"),
            )),
            (_, None) => Ok(Response::error(
                id,
                ErrorBody::new("bad-request", "clipboard.set needs text"),
            )),
        },
        types::CLIPBOARD_PUT => match (
            daemon.clipboard(),
            request.mime.as_deref(),
            request.paths.as_deref().and_then(|p| p.first()),
        ) {
            (Some(c), Some(mime), Some(path)) => match std::fs::read(path) {
                Ok(bytes) => {
                    let mut value = crate::clipboard::Incoming::text("");
                    value.text = None;
                    value.parts = vec![crate::clipboard::Part::new(mime, bytes)];
                    c.set_value(&value)
                        .and_then(|()| Response::ok(id, &Empty {}))
                }
                Err(e) => Err(Error::Io(format!("{path}: {e}"))),
            },
            (None, _, _) => Ok(Response::error(
                id,
                ErrorBody::new("not-found", "no clipboard on this daemon"),
            )),
            _ => Ok(Response::error(
                id,
                ErrorBody::new("bad-request", "clipboard.put needs mime and one path"),
            )),
        },
        types::CLIPBOARD_PASTE => match (
            daemon.clipboard(),
            request.mime.as_deref(),
            request.paths.as_deref().and_then(|p| p.first()),
        ) {
            (Some(c), Some(mime), Some(path)) => match c.paste(mime).await {
                Ok(bytes) => match std::fs::write(path, &bytes) {
                    Ok(()) => Response::ok(
                        id,
                        &ClipboardPasted {
                            size: bytes.len() as u64,
                        },
                    ),
                    Err(e) => Err(Error::Io(format!("{path}: {e}"))),
                },
                Err(e) => Err(e),
            },
            (None, _, _) => Ok(Response::error(
                id,
                ErrorBody::new("not-found", "no clipboard on this daemon"),
            )),
            _ => Ok(Response::error(
                id,
                ErrorBody::new("bad-request", "clipboard.paste needs mime and one path"),
            )),
        },
        types::NOTIFY => match (daemon.notification_sync(), request.title.as_deref()) {
            (Some(sync), Some(title)) => {
                let notification = crate::notifications::Notification {
                    id: format!("lpctl-{}", lp_core::wire::Timestamp::now().unix()),
                    app_id: crate::notification_sync::LPCTL_APP.to_owned(),
                    app_name: "lpctl".to_owned(),
                    title: Some(title.to_owned()),
                    body: request.body.clone(),
                    posted_at: lp_core::wire::Timestamp::now(),
                    icon: None,
                };
                sync.local_posted(&notification).await;
                Response::ok(id, &Empty {})
            }
            (None, _) => Ok(Response::error(
                id,
                ErrorBody::new("not-found", "no notifications on this daemon"),
            )),
            (_, None) => Ok(Response::error(
                id,
                ErrorBody::new("bad-request", "notify needs a title"),
            )),
        },
        types::CAPS => Response::ok(
            id,
            &Caps {
                local: daemon.registry().local(),
                peers: daemon.registry().peers(),
            },
        ),
        types::REVOKE => match request.key {
            Some(key) => revoke_and_push(daemon, &key)
                .await
                .and_then(|()| Response::ok(id, &Empty {})),
            None => Ok(Response::error(
                id,
                ErrorBody::new("bad-request", "revoke needs a key"),
            )),
        },
        t if t.starts_with(types::PREFIX) && t.contains(".pair.") => {
            return crate::ceremony::handle_control(daemon, state, request, out).await;
        }
        t if t.starts_with(types::PREFIX) && t.contains(".files.") => {
            return handle_files(daemon, request, out);
        }
        t if t.starts_with(types::PREFIX) && t.contains(".input.") => {
            return Some(handle_input(daemon, state, request).await);
        }
        t if t.starts_with(types::PREFIX) && t.contains(".screen.") => {
            return handle_screen(daemon, crate::screen::Family::Screen, request, out).await;
        }
        t if t.starts_with(types::PREFIX) && t.contains(".camera.") => {
            return handle_screen(daemon, crate::screen::Family::Camera, request, out).await;
        }
        other => Ok(Response::error(
            id,
            ErrorBody::new("unknown-type", format!("unknown request type {other}")),
        )),
    };
    Some(match result {
        Ok(r) => r,
        Err(e) => Response::error(id, ErrorBody::from_error(&e)),
    })
}

/// Handles a `screen.*` request (milestones 8 and 9) or a `camera.*` one
/// (milestone 10), which is the same share under the camera's names. A
/// start, an accept, a present and a cast are answered by a task that sends
/// the `started`, `frame` and `audio` events and the response when the share
/// ends; a client that goes away ends a share it watches.
async fn handle_screen(
    daemon: &Arc<Daemon>,
    family: crate::screen::Family,
    request: Request,
    out: tokio::sync::mpsc::Sender<Outgoing>,
) -> Option<Response> {
    use crate::screen::Family;
    use lp_core::screen::Start;
    let id = request.id;
    let sync = match family {
        Family::Screen => daemon.screen_sync(),
        Family::Camera => daemon.camera_sync(),
    };
    let Some(screen) = sync else {
        return Some(Response::error(
            id,
            ErrorBody::new(
                "not-found",
                format!("no {} capability on this daemon", family.noun()),
            ),
        ));
    };
    let bad = |message: &str| Some(Response::error(id, ErrorBody::new("bad-request", message)));
    // The source a request names: a display or a window of a screen, a
    // camera of the camera family.
    let source_id = match family {
        Family::Screen => request.display.clone(),
        Family::Camera => request.camera.clone(),
    };
    let start = |audio: bool| Start {
        display: source_id.clone(),
        window: match family {
            Family::Screen => request.window.clone(),
            Family::Camera => None,
        },
        formats: request.formats.clone().unwrap_or_default(),
        width: request.width.unwrap_or(1920),
        height: request.height.unwrap_or(1080),
        frame_rate: request.frame_rate.unwrap_or(match family {
            Family::Screen => crate::screen::VIEW_RATE,
            Family::Camera => 30,
        }),
        audio: if audio {
            screen.params().audio_decodes
        } else {
            Vec::new()
        },
    };
    let result: Result<Response, Error> = match request.request_type.as_str() {
        types::SCREEN_DISPLAYS => match request.key {
            Some(peer) => screen.sources(&peer).await.and_then(|listed| {
                Response::ok(
                    id,
                    &ScreenDisplays {
                        displays: listed.displays.unwrap_or_default(),
                        windows: listed.windows.unwrap_or_default(),
                    },
                )
            }),
            None => {
                let listed = screen.local_sources();
                Response::ok(
                    id,
                    &ScreenDisplays {
                        displays: listed.displays.unwrap_or_default(),
                        windows: listed.windows.unwrap_or_default(),
                    },
                )
            }
        },
        types::CAMERA_LIST => match request.key {
            Some(peer) => screen
                .cameras(&peer)
                .await
                .and_then(|cameras| Response::ok(id, &CameraList { cameras })),
            None => Response::ok(
                id,
                &CameraList {
                    cameras: screen.local_cameras(),
                },
            ),
        },
        types::SCREEN_START | types::CAMERA_START => {
            let Some(peer) = request.key else {
                return bad("start needs a key");
            };
            match screen
                .watch(&peer, start(request.audio == Some(true)))
                .await
            {
                Ok(watching) => {
                    stream_share(id, family, watching, out);
                    return None;
                }
                Err(e) => Err(e),
            }
        }
        types::CAMERA_PRESENT => {
            let Some(peer) = request.key else {
                return bad("camera.present needs a key");
            };
            match screen
                .present(&peer, start(request.audio != Some(false)))
                .await
            {
                Ok(presenting) => {
                    stream_ended(id, family, presenting.started, presenting.ended, out);
                    return None;
                }
                Err(e) => Err(e),
            }
        }
        types::SCREEN_ACCEPT | types::CAMERA_ACCEPT => {
            let Some(peer) = request.key else {
                return bad("accept needs a key");
            };
            match screen.accept(&peer, request.audio != Some(false)).await {
                Ok(watching) => {
                    stream_share(id, family, watching, out);
                    return None;
                }
                Err(e) => Err(e),
            }
        }
        types::SCREEN_DECLINE | types::CAMERA_DECLINE => match request.key {
            Some(peer) => screen
                .decline(&peer)
                .and_then(|()| Response::ok(id, &Empty {})),
            None => return bad("decline needs a key"),
        },
        types::SCREEN_CAST | types::CAMERA_CAST => {
            let Some(peer) = request.key else {
                return bad("cast needs a key");
            };
            let source = crate::screen::CastSource {
                display: source_id.clone(),
                window: match family {
                    Family::Screen => request.window.clone(),
                    Family::Camera => None,
                },
                present: family == Family::Camera && request.present == Some(true),
            };
            match screen
                .cast(&peer, source, request.audio != Some(false))
                .await
            {
                Ok(casting) => {
                    stream_ended(id, family, casting.started, casting.ended, out);
                    return None;
                }
                Err(e) => Err(e),
            }
        }
        types::SCREEN_STOP | types::CAMERA_STOP => {
            // With no device: what this device shares, and what it
            // presents, which has no window to close instead.
            let outcome = screen
                .stop_and_wait(request.key.as_ref(), STOP_TIMEOUT)
                .await;
            if outcome.asked == 0 {
                Ok(Response::error(
                    id,
                    ErrorBody::new("not-found", "no share to stop"),
                ))
            } else if outcome.running.is_empty() {
                Response::ok(id, &Empty {})
            } else {
                Ok(Response::error(
                    id,
                    ErrorBody::new("still-running", still_running(family, &outcome.running)),
                ))
            }
        }
        types::SCREEN_STATUS | types::CAMERA_STATUS => Response::ok(id, &screen.status()),
        other => Ok(Response::error(
            id,
            ErrorBody::new("unknown-type", format!("unknown request type {other}")),
        )),
    };
    Some(match result {
        Ok(r) => r,
        Err(e) => Response::error(id, ErrorBody::from_error(&e)),
    })
}

/// What a stop answers when not everything has ended: what still runs, and
/// what to look at.
fn still_running(family: crate::screen::Family, running: &[String]) -> String {
    let status = match family {
        crate::screen::Family::Screen => "lpctl screen status",
        crate::screen::Family::Camera => "lpctl camera status",
    };
    format!(
        "asked to stop, but after {} seconds this still runs: {}. `{status}` shows when it has \
         ended",
        STOP_TIMEOUT.as_secs(),
        running.join("; ")
    )
}

/// A `screen.*` or `camera.*` event for request `id`: `started`, one `frame`
/// chunk or one `audio` packet.
fn screen_event(
    id: u64,
    family: crate::screen::Family,
    started: Option<lp_core::screen::Started>,
    frame: Option<lp_core::screen::Frame>,
    audio: Option<lp_core::screen::Audio>,
) -> Event {
    use crate::screen::Family;
    Event {
        event_type: TypeName::new(match (family, frame.is_some(), audio.is_some()) {
            (Family::Screen, true, _) => types::SCREEN_FRAME,
            (Family::Screen, false, true) => types::SCREEN_AUDIO,
            (Family::Screen, false, false) => types::SCREEN_STARTED,
            (Family::Camera, true, _) => types::CAMERA_FRAME,
            (Family::Camera, false, true) => types::CAMERA_AUDIO,
            (Family::Camera, false, false) => types::CAMERA_STARTED,
        }),
        id,
        offer: None,
        code: None,
        progress: None,
        started,
        frame,
        audio,
    }
}

/// For a cast and for a presented camera, whose frames stay in the daemon:
/// sends `started` once the share runs, then the response with why it ended.
/// A client that goes away does not end the share, which `stop` or the
/// sharer's own indicator does.
fn stream_ended(
    id: u64,
    family: crate::screen::Family,
    started: lp_core::screen::Started,
    ended: tokio::sync::oneshot::Receiver<lp_core::screen::StopReason>,
    out: tokio::sync::mpsc::Sender<Outgoing>,
) {
    tokio::spawn(async move {
        if out
            .send(Outgoing::event(screen_event(
                id,
                family,
                Some(started),
                None,
                None,
            )))
            .await
            .is_err()
        {
            return;
        }
        let reason = ended.await.unwrap_or(lp_core::screen::StopReason::Error);
        let response = Response::ok(id, &ScreenStopped { reason })
            .unwrap_or_else(|e| Response::error(id, ErrorBody::from_error(&e)));
        let _ = out.send(Outgoing::Response(response)).await;
    });
}

/// Sends `screen.started`, then a `screen.frame` event per chunk and a
/// `screen.audio` event per packet, then the response with why the share
/// ended; a client that stops reading ends it.
fn stream_share(
    id: u64,
    family: crate::screen::Family,
    mut watching: crate::screen::Watching,
    out: tokio::sync::mpsc::Sender<Outgoing>,
) {
    use lp_core::screen::chunk_frame;
    tokio::spawn(async move {
        let event = |started: Option<lp_core::screen::Started>,
                     frame: Option<lp_core::screen::Frame>| {
            screen_event(id, family, started, frame, None)
        };
        if out
            .send(Outgoing::event(event(Some(watching.started.clone()), None)))
            .await
            .is_err()
        {
            let _ = watching.control.send(crate::screen::ShareControl::Stop);
            return;
        }
        loop {
            let viewed = tokio::select! {
                viewed = watching.frames.recv() => viewed,
                () = out.closed() => {
                    // The client went while no frame was on its way.
                    let _ = watching.control.send(crate::screen::ShareControl::Stop);
                    return;
                }
            };
            let Some(viewed) = viewed else { break };
            match viewed {
                crate::screen::Viewed::Frame {
                    seq,
                    at,
                    key,
                    bytes,
                } => {
                    for chunk in chunk_frame(seq, at, key, &bytes) {
                        if out
                            .send(Outgoing::event(event(None, Some(chunk))))
                            .await
                            .is_err()
                        {
                            let _ = watching.control.send(crate::screen::ShareControl::Stop);
                            return;
                        }
                    }
                }
                crate::screen::Viewed::Audio { seq, at, bytes } => {
                    let packet = lp_core::screen::Audio {
                        seq,
                        at,
                        bytes: lp_core::wire::Bytes(bytes),
                    };
                    if out
                        .send(Outgoing::event(screen_event(
                            id,
                            family,
                            None,
                            None,
                            Some(packet),
                        )))
                        .await
                        .is_err()
                    {
                        let _ = watching.control.send(crate::screen::ShareControl::Stop);
                        return;
                    }
                }
                crate::screen::Viewed::Stopped(reason) => {
                    let response = Response::ok(id, &ScreenStopped { reason })
                        .unwrap_or_else(|e| Response::error(id, ErrorBody::from_error(&e)));
                    let _ = out.send(Outgoing::Response(response)).await;
                    return;
                }
            }
        }
    });
}

/// The `screen.displays` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenDisplays {
    /// The device's displays.
    pub displays: Vec<lp_core::screen::Display>,
    /// The device's windows, where its platform lets it pick one by id.
    #[serde(default)]
    pub windows: Vec<lp_core::screen::Window>,
}

/// The `camera.list` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraList {
    /// The device's cameras, the first being the one shared by default.
    pub cameras: Vec<lp_core::camera::Camera>,
}

/// The `screen.start` response, once the share has ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenStopped {
    /// Why it ended.
    pub reason: lp_core::screen::StopReason,
}

/// Handles an `input.*` request (milestone 7).
async fn handle_input(
    daemon: &Arc<Daemon>,
    state: &mut ConnectionState,
    request: Request,
) -> Response {
    let id = request.id;
    let Some(input) = daemon.input_sync() else {
        return Response::error(
            id,
            ErrorBody::new("not-found", "no input capability on this daemon"),
        );
    };
    let bad = |message: &str| Response::error(id, ErrorBody::new("bad-request", message));
    let edge = || -> Result<lp_core::input::Edge, Error> {
        request
            .edge
            .as_deref()
            .ok_or_else(|| Error::Decode("an edge is needed".to_owned()))?
            .parse()
    };
    let result: Result<Response, Error> = match request.request_type.as_str() {
        types::INPUT_LAYOUT => Response::ok(
            id,
            &InputLayout {
                layout: input.layout(),
            },
        ),
        types::INPUT_LAYOUT_SET => match (edge(), request.key) {
            (Ok(edge), Some(key)) => input
                .set_edge(edge, key)
                .and_then(|()| Response::ok(id, &Empty {})),
            (Err(e), _) => Err(e),
            (_, None) => return bad("input.layout.set needs a key"),
        },
        types::INPUT_LAYOUT_UNSET => match edge() {
            Ok(edge) => input.unset_edge(edge).and_then(|was| {
                if was {
                    Response::ok(id, &Empty {})
                } else {
                    Ok(Response::error(
                        id,
                        ErrorBody::new("not-found", format!("the {edge} edge led nowhere")),
                    ))
                }
            }),
            Err(e) => Err(e),
        },
        types::INPUT_STATUS => Response::ok(id, &input.status()),
        types::INPUT_DRIVE => match request.key {
            Some(peer) => {
                let enter = lp_core::input::Enter::absolute(
                    request.x.unwrap_or(0.5),
                    request.y.unwrap_or(0.5),
                );
                input.drive(peer, enter).await.and_then(|ready| {
                    state.drove = true;
                    Response::ok(
                        id,
                        &InputDriven {
                            width: ready.width,
                            height: ready.height,
                        },
                    )
                })
            }
            None => return bad("input.drive needs a key"),
        },
        types::INPUT_SEND => match request.events {
            Some(events) => input
                .send(events, None)
                .await
                .and_then(|()| Response::ok(id, &Empty {})),
            None => return bad("input.send needs events"),
        },
        types::INPUT_RELEASE => {
            if input.is_driving() {
                input.release_local(None).await;
                Response::ok(id, &Empty {})
            } else {
                Ok(Response::error(
                    id,
                    ErrorBody::new("not-found", "this device is not driving another"),
                ))
            }
        }
        other => Ok(Response::error(
            id,
            ErrorBody::new("unknown-type", format!("unknown request type {other}")),
        )),
    };
    match result {
        Ok(r) => r,
        Err(e) => Response::error(id, ErrorBody::from_error(&e)),
    }
}

/// One permission the platform asks the user for, as `permissions` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionState {
    /// Its name on the command line (`accessibility`, `input-monitoring`,
    /// `screen-recording`, `camera`, `microphone`).
    pub name: String,
    /// Its name in System Settings.
    pub label: String,
    /// Whether the daemon holds it.
    pub granted: bool,
    /// What it lets this device do.
    pub enables: String,
}

/// The `permissions` result: empty where the platform asks for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permissions {
    /// Each permission, in order.
    pub permissions: Vec<PermissionState>,
}

/// What the daemon holds of the platform's permissions.
fn permissions() -> Permissions {
    #[cfg(target_os = "macos")]
    let held = Some(crate::permissions::current());
    #[cfg(not(target_os = "macos"))]
    let held: Option<crate::permissions::Access> = None;
    Permissions {
        permissions: held
            .map(|held| {
                crate::permissions::Permission::ALL
                    .into_iter()
                    .map(|p| PermissionState {
                        name: p.name().to_owned(),
                        label: p.label().to_owned(),
                        granted: held.holds(p),
                        enables: p.enables().to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// The `input.drive` result: the driven screen's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDriven {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// The `input.layout` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputLayout {
    /// Each edge that leads somewhere.
    pub layout: Vec<crate::input::LayoutEntry>,
}

/// Handles a `files.*` request. A send or a get is answered by a task that
/// first streams progress events; the rest answer at once.
fn handle_files(
    daemon: &Arc<Daemon>,
    request: Request,
    out: tokio::sync::mpsc::Sender<Outgoing>,
) -> Option<Response> {
    use crate::files::Destination;
    use crate::files_sync::FilesSync;
    let id = request.id;
    let Some(files) = daemon.files_sync() else {
        return Some(Response::error(
            id,
            ErrorBody::new("not-found", "no files capability on this daemon"),
        ));
    };
    let bad = |message: &str| Some(Response::error(id, ErrorBody::new("bad-request", message)));
    let result: Result<Response, Error> = match request.request_type.as_str() {
        types::FILES_SEND => {
            let (Some(peer), Some(paths)) = (request.key, request.paths.as_deref()) else {
                return bad("files.send needs a key and paths");
            };
            let mut list = Vec::new();
            for path in paths {
                match FilesSync::new_id().and_then(|fid| {
                    crate::files::FileSource::describe_path(&fid, std::path::Path::new(path))
                }) {
                    Ok(entry) => list.push(entry),
                    Err(e) => return Some(Response::error(id, ErrorBody::from_error(&e))),
                }
            }
            match files.push(&peer, list) {
                Ok(transfer) => {
                    stream_progress(id, transfer, out);
                    return None;
                }
                Err(e) => Err(e),
            }
        }
        types::FILES_GET => {
            let (Some(peer), Some(ids)) = (request.key, request.ids.clone()) else {
                return bad("files.get needs a key and ids");
            };
            let destination = request
                .to
                .as_deref()
                .map_or(Destination::Downloads, |p| Destination::Path(p.into()));
            match files.fetch(&peer, ids, destination) {
                Ok(transfer) => {
                    stream_progress(id, transfer, out);
                    return None;
                }
                Err(e) => Err(e),
            }
        }
        types::FILES_OFFER => match request.paths.as_deref().and_then(<[String]>::first) {
            Some(path) => files
                .offer_path(std::path::Path::new(path))
                .and_then(|file| Response::ok(id, &file)),
            None => return bad("files.offer needs a path"),
        },
        types::FILES_OFFERS => Response::ok(
            id,
            &Offers {
                offers: files.offers(),
                location: files.store_description(),
            },
        ),
        types::FILES_WITHDRAW => match request.ids.as_deref().and_then(<[String]>::first) {
            Some(fid) if files.withdraw(fid) => Response::ok(id, &Empty {}),
            Some(fid) => Ok(Response::error(
                id,
                ErrorBody::new("not-found", format!("no standing offer {fid}")),
            )),
            None => return bad("files.withdraw needs an id"),
        },
        types::FILES_CANCEL => match request.transfer.as_deref() {
            Some(t) if files.cancel(t) => Response::ok(id, &Empty {}),
            Some(t) => Ok(Response::error(
                id,
                ErrorBody::new("not-found", format!("no transfer {t} in flight")),
            )),
            None => return bad("files.cancel needs a transfer"),
        },
        types::FILES_TRANSFERS => Response::ok(
            id,
            &Transfers {
                transfers: files.transfers(),
            },
        ),
        other => Ok(Response::error(
            id,
            ErrorBody::new("unknown-type", format!("unknown request type {other}")),
        )),
    };
    Some(match result {
        Ok(r) => r,
        Err(e) => Response::error(id, ErrorBody::from_error(&e)),
    })
}

/// Sends a `files.progress` event for every change of `transfer`, then its
/// final state as the response to request `id`.
fn stream_progress(
    id: u64,
    transfer: Arc<crate::files_sync::Transfer>,
    out: tokio::sync::mpsc::Sender<Outgoing>,
) {
    tokio::spawn(async move {
        let mut rx = transfer.watch();
        loop {
            let progress = rx.borrow_and_update().clone();
            let finished = progress.finished.is_some();
            if finished {
                let response = Response::ok(id, &progress)
                    .unwrap_or_else(|e| Response::error(id, ErrorBody::from_error(&e)));
                let _ = out.send(Outgoing::Response(response)).await;
                return;
            }
            let event = Event {
                event_type: TypeName::new(types::FILES_PROGRESS),
                id,
                offer: None,
                code: None,
                progress: Some(progress),
                started: None,
                frame: None,
                audio: None,
            };
            if out.send(Outgoing::event(event)).await.is_err() {
                // The client went away: the transfer carries on unwatched.
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The `files.offers` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offers {
    /// The standing offers.
    pub offers: Vec<lp_core::files::FileDescriptor>,
    /// Where pushed files land on this device.
    pub location: String,
}

/// The `files.transfers` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfers {
    /// Every transfer in flight.
    pub transfers: Vec<crate::files_sync::TransferProgress>,
}

/// The `init` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitResult {
    /// The new person's master key.
    pub person: PublicKey,
}

/// The `caps` result: the live view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Caps {
    /// What this device offers.
    pub local: Vec<lp_core::capability::Descriptor>,
    /// Per connected peer, its newest manifest.
    pub peers: Vec<crate::capabilities::PeerCaps>,
}

/// The `clipboard.get` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardText {
    /// Whether the clipboard is reachable.
    pub available: bool,
    /// Its text, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Its other representations, pushed or promised.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ClipboardPartInfo>,
    /// The files on it: this device's own, from a local copy.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// The files on it that a peer promised, fetched on paste.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub promised_files: Vec<String>,
}

/// One representation as `lpctl clipboard` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardPartInfo {
    /// The content type.
    pub mime: String,
    /// Its size in bytes.
    pub size: u64,
    /// Whether it is a promise still to be fetched.
    pub promised: bool,
}

/// The `clipboard.paste` result: the bytes went to the path asked for,
/// since a clipboard value can exceed a control frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardPasted {
    /// How many bytes were written.
    pub size: u64,
}

/// An empty result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Empty {}

/// A client of the control socket, for `lpctl` and tests.
#[derive(Debug)]
pub struct Client {
    stream: UnixStream,
    next_id: u64,
}

impl Client {
    /// Connects to the socket at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if nobody is listening.
    pub async fn connect(path: &Path) -> Result<Self, Error> {
        let stream = UnixStream::connect(path)
            .await
            .map_err(|e| Error::Io(format!("{}: {e} (is ligatured running?)", path.display())))?;
        Ok(Self { stream, next_id: 1 })
    }

    /// Sends a request and returns its response. Events for it go to
    /// `on_event`, which may answer with a follow-up request (such as
    /// `pair.confirm`) that is sent on the same connection; the follow-up's
    /// own response is checked for an error and otherwise skipped.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] or [`Error::Decode`] on the channel; a daemon
    /// error is inside the response.
    pub async fn call(
        &mut self,
        mut request: Request,
        mut on_event: impl FnMut(&Event) -> Option<Request>,
    ) -> Result<Response, Error> {
        request.id = self.next_id;
        self.next_id += 1;
        write_frame(&mut self.stream, &request).await?;
        loop {
            let body = read_frame(&mut self.stream)
                .await?
                .ok_or_else(|| Error::Io("daemon closed the control connection".to_owned()))?;
            let t = frame::peek_type(&body)?;
            if t.as_str() == types::RESPONSE {
                let response: Response = frame::decode(&body)?;
                if response.id == request.id {
                    return Ok(response);
                }
                if let Some(e) = &response.error {
                    return Err(Error::Decode(format!(
                        "follow-up request failed: {}: {}",
                        e.code, e.message
                    )));
                }
                continue;
            }
            let event: Event = frame::decode(&body)?;
            if let Some(mut follow_up) = on_event(&event) {
                follow_up.id = self.next_id;
                self.next_id += 1;
                write_frame(&mut self.stream, &follow_up).await?;
            }
        }
    }

    /// Sends a request with no interest in events and decodes its `ok`.
    ///
    /// # Errors
    ///
    /// Returns the daemon's error as [`Error::Decode`] with its code.
    pub async fn request<T: DeserializeOwned>(&mut self, request: Request) -> Result<T, Error> {
        self.call(request, |_| None).await?.into_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_that_leaves_something_running_names_it() {
        use crate::screen::Family;
        let running = [
            "the display DP-1, shared with phone".to_owned(),
            "the display DP-2, shared with tablet".to_owned(),
        ];
        let message = still_running(Family::Screen, &running);
        assert!(message.contains(
            "still runs: the display DP-1, shared with phone; the display DP-2, shared with tablet."
        ));
        assert!(message.contains("`lpctl screen status`"), "{message}");
        assert!(still_running(Family::Camera, &running).contains("`lpctl camera status`"));
    }

    #[test]
    fn a_peer_s_refusal_is_aborted_and_reads_plainly() {
        let refused = Error::Refused("Mac refused the share: consent".to_owned());
        let body = ErrorBody::from_error(&refused);
        assert_eq!(body.code, "aborted");
        assert_eq!(body.message, "Mac refused the share: consent");
    }

    #[test]
    fn a_refusal_reads_as_the_daemon_wrote_it() {
        let refused = Error::Chain("z6Mk… does not accept input".to_owned());
        let response = Response::error(7, ErrorBody::from_error(&refused));
        let err = response.into_ok::<Empty>().unwrap_err();
        assert!(matches!(err, Error::Refused(_)));
        assert_eq!(err.to_string(), "trust chain: z6Mk… does not accept input");
    }
}
