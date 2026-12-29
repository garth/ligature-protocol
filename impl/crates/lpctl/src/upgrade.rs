//! `lpctl upgrade` and the once-a-day check for a new release (LP-140, ADR 0042).
//!
//! A release is verified before anything of it is used: the checksum file's
//! minisign signature against [`RELEASE_PUBLIC_KEY`], its trusted comment
//! against the version asked for, and the tarball against its checksum. Only
//! then is the tarball unpacked and its `install.sh` run, which replaces the
//! binaries and restarts the service. A version no newer than the running one
//! is never installed, so a replayed older release is refused. A newer release
//! that does not verify is passed over for the next one that does (#11), and
//! every request, a redirect's included, goes over HTTPS to GitHub's hosts.
//!
//! The daily check is the CLI's alone. An ordinary command reads a small file
//! in the data directory ([`CHECK_FILE`]); when it is a day old the command
//! stamps it and spawns a detached `lpctl refresh-update-cache`, which asks
//! the releases listing for the newest version and writes it there; and when
//! the file names a version newer than this binary, the command says so in
//! one line on stderr once it is done. Nothing happens when stderr is not a
//! terminal or under [`NO_CHECK_ENV`], and the daemon never checks.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use lp_core::Error;
use lp_core::paths::Locations;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use time::OffsetDateTime;

/// The project's release key (ADR 0042), the one the install guide publishes.
pub const RELEASE_PUBLIC_KEY: &str = "RWRG8kOII0tLS+Ll66WZ15knTjMWMnxqIxyRfwJRiMB64wBRsGxJy2BJ";
/// The releases listing: GitHub's API, newest first.
pub const RELEASES_URL: &str =
    "https://api.github.com/repos/garth/ligature-protocol/releases?per_page=20";
/// Where a request may go: GitHub's API and pages, and the hosts it redirects a
/// download to, which have changed name before.
pub const RELEASE_ORIGINS: [&str; 3] = [
    "https://api.github.com",
    "https://github.com",
    "https://*.githubusercontent.com",
];
/// Set to anything to switch the daily check off.
pub const NO_CHECK_ENV: &str = "LIGATURE_NO_UPDATE_CHECK";
/// The daily check's file, in the data directory.
pub const CHECK_FILE: &str = "update-check.json";
/// How long one check holds.
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// The most a listing, a checksum file or a signature may be.
const SMALL_LIMIT: u64 = 4 * 1024 * 1024;
/// The most a tarball may be.
const TARBALL_LIMIT: u64 = 256 * 1024 * 1024;
/// How long a small request may take in all.
const SMALL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the download may take in all.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How many redirects one request may follow.
const MAX_REDIRECTS: usize = 5;
const USER_AGENT: &str = concat!(
    "lpctl/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/garth/ligature-protocol)"
);

/// Where releases are listed and which key signs them: GitHub and the
/// project's key, or a test's own.
#[derive(Debug, Clone)]
pub struct Source {
    /// The releases listing, in the GitHub API's shape.
    pub releases_url: String,
    /// The minisign public key that signs `SHA256SUMS`, base64.
    pub public_key: String,
    /// The origins (scheme, host and port) a request may go to; `https://*.x`
    /// stands for every host under `x`.
    pub origins: Vec<String>,
}

impl Source {
    /// Whether `url` is on one of the origins.
    fn allows(&self, url: &ureq::http::Uri) -> bool {
        let (Some(scheme), Some(authority)) = (url.scheme_str(), url.authority()) else {
            return false;
        };
        self.origins.iter().any(|origin| {
            let Some((allowed_scheme, allowed)) = origin.split_once("://") else {
                return false;
            };
            scheme == allowed_scheme
                && match allowed.strip_prefix('*') {
                    Some(suffix) => authority.as_str().ends_with(suffix),
                    None => authority.as_str() == allowed,
                }
        })
    }
}

impl Default for Source {
    fn default() -> Self {
        Self {
            releases_url: RELEASES_URL.to_owned(),
            public_key: RELEASE_PUBLIC_KEY.to_owned(),
            origins: RELEASE_ORIGINS.map(str::to_owned).to_vec(),
        }
    }
}

/// The version this binary is.
#[must_use]
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the crate version is semver")
}

/// One release of the listing.
#[derive(Debug, Clone)]
pub struct Release {
    /// The version, from the tag without its `v`.
    pub version: Version,
    /// Its files.
    pub assets: Vec<Asset>,
}

/// One file of a release.
#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    /// The file name, as `SHA256SUMS` lists it.
    pub name: String,
    /// Where to fetch it.
    #[serde(rename = "browser_download_url")]
    pub url: String,
}

#[derive(Deserialize)]
struct ListedRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// The releases a running `current` may move to, newest first: never a draft,
/// and a pre-release only while `current` is one itself.
///
/// # Errors
///
/// Returns [`Error::Decode`] when the listing is not the API's JSON.
pub fn eligible(listing: &str, current: &Version) -> Result<Vec<Release>, Error> {
    let listed: Vec<ListedRelease> = serde_json::from_str(listing)
        .map_err(|e| Error::Decode(format!("releases listing: {e}")))?;
    let mut releases: Vec<Release> = listed
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
            (version.pre.is_empty() || !current.pre.is_empty()).then_some(Release {
                version,
                assets: release.assets,
            })
        })
        .collect();
    releases.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(releases)
}

/// The tarball's name for a platform: `linux` with the machine's architecture,
/// `macos-universal` on any Mac, nothing for a platform without a package.
#[must_use]
pub fn asset_name(version: &Version, os: &str, arch: &str) -> Option<String> {
    let suffix = match (os, arch) {
        ("linux", "x86_64" | "aarch64") => format!("linux-{arch}"),
        ("macos", _) => "macos-universal".to_owned(),
        _ => return None,
    };
    Some(format!("ligature-{version}-{suffix}.tar.gz"))
}

/// Checks a release's checksum file before it is read: the minisign signature
/// against `public_key` and the trusted comment against `version`, so one
/// release's checksums cannot stand in for another's.
///
/// # Errors
///
/// Returns [`Error::InvalidKey`] when the key does not decode and
/// [`Error::InvalidSignature`] when the signature does not decode, does not
/// verify, or is for another version.
pub fn verify_checksums(
    sums: &[u8],
    signature: &str,
    public_key: &str,
    version: &Version,
) -> Result<(), Error> {
    let key = minisign_verify::PublicKey::from_base64(public_key)
        .map_err(|e| Error::InvalidKey(format!("release key: {e}")))?;
    let signature = minisign_verify::Signature::decode(signature)
        .map_err(|e| Error::InvalidSignature(format!("SHA256SUMS.minisig: {e}")))?;
    key.verify(sums, &signature, false).map_err(|e| {
        Error::InvalidSignature(format!(
            "SHA256SUMS does not verify against the release key: {e}"
        ))
    })?;
    let expected = format!("ligature-protocol v{version}");
    if signature.trusted_comment() != expected {
        return Err(Error::InvalidSignature(format!(
            "SHA256SUMS is signed for {:?}, not {expected:?}",
            signature.trusted_comment()
        )));
    }
    Ok(())
}

/// The checksum `SHA256SUMS` gives for `name`.
///
/// # Errors
///
/// Returns [`Error::Decode`] when the file has no line for `name`, or one
/// that is not a hash.
pub fn checksum_of(sums: &str, name: &str) -> Result<[u8; 32], Error> {
    for line in sums.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(file)) = (parts.next(), parts.next()) else {
            continue;
        };
        if file.trim_start_matches('*') == name {
            let bytes = hex::decode(hash)
                .map_err(|e| Error::Decode(format!("SHA256SUMS line for {name}: {e}")))?;
            return <[u8; 32]>::try_from(bytes)
                .map_err(|_| Error::Decode(format!("SHA256SUMS line for {name}: not SHA-256")));
        }
    }
    Err(Error::Decode(format!("{name} is not in SHA256SUMS")))
}

/// What `lpctl upgrade` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// No release is newer than the running version.
    UpToDate,
    /// A newer release exists and was only reported (`--check`).
    Available(Version),
    /// A newer release was verified and its `install.sh` ran.
    Installed(Version),
}

/// The upgrade: a source, the running version and the platform to fetch for.
#[derive(Debug, Clone)]
pub struct Upgrader {
    /// Where releases come from.
    pub source: Source,
    /// The version running now.
    pub current: Version,
    /// `std::env::consts::OS`, or a test's.
    pub os: &'static str,
    /// `std::env::consts::ARCH`, or a test's.
    pub arch: &'static str,
}

impl Upgrader {
    /// The upgrade of this binary's platform from the project's releases.
    #[must_use]
    pub fn new(source: Source, current: Version) -> Self {
        Self {
            source,
            current,
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }

    /// Finds the newest release and, unless `check_only`, verifies it,
    /// unpacks it and runs its `install.sh`, with progress and the
    /// installer's output on `out`. A release that does not verify, or lacks a
    /// file, is passed over for the next newest that is still newer than
    /// `current`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transport`] when a request fails or would leave the
    /// source's origins, the verification errors of [`verify_checksums`] and
    /// [`checksum_of`] for the newest release when none verifies, and
    /// [`Error::Io`] when the tarball does not unpack or `install.sh` fails.
    pub fn run(&self, check_only: bool, out: &mut dyn Write) -> Result<Outcome, Error> {
        let client = Client::new(&self.source);
        let mut newer = eligible(&client.listing()?, &self.current)?;
        newer.retain(|release| release.version > self.current);
        if newer.is_empty() {
            return Ok(Outcome::UpToDate);
        }
        if check_only {
            return Ok(Outcome::Available(newer.remove(0).version));
        }
        let mut refused = None;
        for release in newer {
            let name = asset_name(&release.version, self.os, self.arch)
                .ok_or(Error::Unimplemented("a release package for this platform"))?;
            match self.fetch(&client, &release, &name, out) {
                Ok(tarball) => {
                    install(&name, &tarball, out)?;
                    return Ok(Outcome::Installed(release.version));
                }
                Err(e @ (Error::InvalidSignature(_) | Error::Decode(_))) => {
                    write_line(out, &format!("not installing {}: {e}", release.version))?;
                    refused.get_or_insert(e);
                }
                Err(e) => return Err(e),
            }
        }
        Err(refused.expect("a release that was not installed was refused"))
    }

    /// Downloads `release`'s tarball `name`, once its checksum file verifies,
    /// and checks it against that file.
    fn fetch(
        &self,
        client: &Client<'_>,
        release: &Release,
        name: &str,
        out: &mut dyn Write,
    ) -> Result<Vec<u8>, Error> {
        let url = |file: &str| {
            release
                .assets
                .iter()
                .find(|a| a.name == file)
                .map(|a| a.url.as_str())
                .ok_or_else(|| Error::Decode(format!("release {} has no {file}", release.version)))
        };
        write_line(
            out,
            &format!("found {}; fetching its checksums", release.version),
        )?;
        let sums = client.get(url("SHA256SUMS")?, SMALL_LIMIT, SMALL_TIMEOUT, "*/*")?;
        let signature = client.get(
            url("SHA256SUMS.minisig")?,
            SMALL_LIMIT,
            SMALL_TIMEOUT,
            "*/*",
        )?;
        let signature = String::from_utf8(signature)
            .map_err(|e| Error::InvalidSignature(format!("SHA256SUMS.minisig: {e}")))?;
        verify_checksums(&sums, &signature, &self.source.public_key, &release.version)?;
        let sums =
            String::from_utf8(sums).map_err(|e| Error::Decode(format!("SHA256SUMS: {e}")))?;
        let expected = checksum_of(&sums, name)?;
        write_line(out, &format!("downloading {name}"))?;
        let tarball = client.get(url(name)?, TARBALL_LIMIT, DOWNLOAD_TIMEOUT, "*/*")?;
        let actual: [u8; 32] = Sha256::digest(&tarball).into();
        if actual != expected {
            return Err(Error::InvalidSignature(format!(
                "{name} does not match its checksum"
            )));
        }
        Ok(tarball)
    }
}

/// Unpacks a verified tarball and runs its `install.sh`, with its output on
/// `out`.
fn install(name: &str, tarball: &[u8], out: &mut dyn Write) -> Result<(), Error> {
    let dir = tempfile::tempdir().map_err(|e| Error::Io(e.to_string()))?;
    std::fs::write(dir.path().join(name), tarball).map_err(|e| Error::Io(e.to_string()))?;
    let unpacked = unpack(dir.path(), name)?;
    write_line(out, "running its install.sh")?;
    let output = Command::new("sh")
        .arg("install.sh")
        .current_dir(&unpacked)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::Io(format!("install.sh: {e}")))?;
    out.write_all(&output.stdout)
        .and_then(|()| out.write_all(&output.stderr))
        .map_err(|e| Error::Io(e.to_string()))?;
    if !output.status.success() {
        return Err(Error::Io(format!("install.sh failed ({})", output.status)));
    }
    Ok(())
}

/// Unpacks `dir/name` with the system's `tar` and returns the directory it
/// held, which `install.sh` expects to run from.
fn unpack(dir: &Path, name: &str) -> Result<PathBuf, Error> {
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(name)
        .current_dir(dir)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| Error::Io(format!("tar: {e}")))?;
    if !status.success() {
        return Err(Error::Io(format!("tar failed on {name} ({status})")));
    }
    let unpacked = dir.join(name.trim_end_matches(".tar.gz"));
    if !unpacked.join("install.sh").is_file() {
        return Err(Error::Io(format!("{name} holds no install.sh")));
    }
    Ok(unpacked)
}

fn write_line(out: &mut dyn Write, line: &str) -> Result<(), Error> {
    writeln!(out, "{line}").map_err(|e| Error::Io(e.to_string()))
}

/// The HTTP client for one source, which goes only where that source allows.
struct Client<'a> {
    source: &'a Source,
    agent: ureq::Agent,
}

impl<'a> Client<'a> {
    fn new(source: &'a Source) -> Self {
        // The sessions' ring provider rather than ureq's default, aws-lc-rs.
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(lp_crypto::session::provider())
            .build();
        let agent = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .tls_config(tls)
            .https_only(source.origins.iter().all(|o| o.starts_with("https://")))
            // Followed in `get`, which checks where each one leads.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .build()
            .new_agent();
        Self { source, agent }
    }

    /// The releases listing.
    fn listing(&self) -> Result<String, Error> {
        let listing = self.get(
            &self.source.releases_url,
            SMALL_LIMIT,
            SMALL_TIMEOUT,
            "application/vnd.github+json",
        )?;
        String::from_utf8(listing).map_err(|e| Error::Decode(format!("releases listing: {e}")))
    }

    /// One GET, bounded in size and time, that follows redirects within the
    /// source's origins. A status outside 2xx is an error.
    fn get(
        &self,
        url: &str,
        limit: u64,
        timeout: Duration,
        accept: &str,
    ) -> Result<Vec<u8>, Error> {
        let started = Instant::now();
        let mut url = url.to_owned();
        for _ in 0..=MAX_REDIRECTS {
            let failed = |e: &dyn std::fmt::Display| Error::Transport(format!("{url}: {e}"));
            let uri: ureq::http::Uri = url.parse().map_err(|e| failed(&e))?;
            if !self.source.allows(&uri) {
                return Err(failed(&"not an address releases are fetched from"));
            }
            let mut response = self
                .agent
                .get(uri)
                .config()
                .timeout_global(Some(timeout.saturating_sub(started.elapsed())))
                .build()
                .header("Accept", accept)
                .call()
                .map_err(|e| failed(&e))?;
            if response.status().is_redirection() {
                let location = response
                    .headers()
                    .get("Location")
                    .and_then(|l| l.to_str().ok())
                    .ok_or_else(|| failed(&"a redirect to nowhere"))?;
                url = location.to_owned();
                continue;
            }
            return response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .map_err(|e| failed(&e));
        }
        Err(Error::Transport(format!("{url}: too many redirects")))
    }
}

/// The daily check's file: when it last ran and the newest version it found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// When the listing was last asked, or last due to be asked.
    #[serde(with = "time::serde::rfc3339")]
    pub checked: OffsetDateTime,
    /// The newest eligible version the listing had, if it had one.
    pub latest: Option<String>,
}

/// What an ordinary command does about the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// The file is missing or a day old: stamp it and spawn a refresh.
    pub refresh: bool,
    /// The file names a version newer than the running one: say so.
    pub newer: Option<Version>,
}

/// Decides from the check file alone, so it can be tested without a clock.
#[must_use]
pub fn decide(check: Option<&Check>, now: OffsetDateTime, current: &Version) -> Decision {
    let Some(check) = check else {
        return Decision {
            refresh: true,
            newer: None,
        };
    };
    let newer = check
        .latest
        .as_deref()
        .and_then(|v| Version::parse(v).ok())
        .filter(|v| v > current);
    Decision {
        refresh: now - check.checked >= CHECK_EVERY,
        newer,
    }
}

/// Reads the check file; anything missing or unreadable counts as no check.
#[must_use]
pub fn read_check(path: &Path) -> Option<Check> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes the check file, making the data directory if it is not there yet.
///
/// # Errors
///
/// Returns [`Error::Io`] when the directory or the file cannot be written.
pub fn write_check(path: &Path, check: &Check) -> Result<(), Error> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::Io(e.to_string()))?;
    }
    let text = serde_json::to_string(check).map_err(|e| Error::Io(e.to_string()))?;
    std::fs::write(path, text).map_err(|e| Error::Io(e.to_string()))
}

/// The start of an ordinary command: spawns the refresh when one is due and
/// returns the newer version to mention once the command is done, if the
/// check file names one. Does nothing under [`NO_CHECK_ENV`] or when stderr
/// is not a terminal.
#[must_use]
pub fn begin(locations: &Locations, current: &Version) -> Option<Version> {
    use std::io::IsTerminal as _;
    if std::env::var_os(NO_CHECK_ENV).is_some() || !std::io::stderr().is_terminal() {
        return None;
    }
    let path = locations.data_dir.join(CHECK_FILE);
    let check = read_check(&path);
    let now = OffsetDateTime::now_utc();
    let decision = decide(check.as_ref(), now, current);
    if decision.refresh {
        // Stamp first, so a burst of commands spawns one refresh; the refresh
        // overwrites the stamp with what it finds.
        let stamped = Check {
            checked: now,
            latest: check.and_then(|c| c.latest),
        };
        if write_check(&path, &stamped).is_ok() {
            spawn_refresh(&locations.data_dir);
        }
    }
    decision.newer
}

/// The line an ordinary command ends with when a newer version is known.
#[must_use]
pub fn notice(newer: &Version, current: &Version) -> String {
    format!(
        "lpctl: Ligature Protocol {newer} is available (this device has {current}); \
         `lpctl upgrade` installs it, and your other devices need it too"
    )
}

/// Runs `lpctl refresh-update-cache --data-dir DIR` detached: its own process
/// group, no terminal, not waited for.
fn spawn_refresh(data_dir: &Path) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut command = Command::new(exe);
    command
        .arg("refresh-update-cache")
        .arg("--data-dir")
        .arg(data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    drop(command.spawn());
}

/// `lpctl refresh-update-cache`: asks the listing for the newest eligible
/// version and writes the check file.
///
/// # Errors
///
/// Returns [`Error::Transport`] when the listing cannot be fetched,
/// [`Error::Decode`] when it does not parse and [`Error::Io`] when the file
/// cannot be written.
pub fn refresh(source: &Source, locations: &Locations, current: &Version) -> Result<(), Error> {
    let latest = eligible(&Client::new(source).listing()?, current)?
        .first()
        .map(|r| r.version.to_string());
    write_check(
        &locations.data_dir.join(CHECK_FILE),
        &Check {
            checked: OffsetDateTime::now_utc(),
            latest,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::{BufRead as _, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use base64_lite::encode;
    use blake2::Blake2b512;
    use ed25519_dalek::{Signer as _, SigningKey};

    use super::*;

    /// Base64 without another dependency: the standard alphabet with padding.
    mod base64_lite {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

        pub fn encode(bytes: &[u8]) -> String {
            let mut out = String::new();
            for chunk in bytes.chunks(3) {
                let b = [
                    chunk[0],
                    chunk.get(1).copied().unwrap_or(0),
                    chunk.get(2).copied().unwrap_or(0),
                ];
                let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
                for i in 0..4 {
                    if i <= chunk.len() {
                        out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
                    } else {
                        out.push('=');
                    }
                }
            }
            out
        }
    }

    /// A minisign key pair made in the test, signing as minisign does:
    /// Ed25519 over the BLAKE2b-512 of the file, then over the signature and
    /// the trusted comment.
    struct TestKey {
        key: SigningKey,
        id: [u8; 8],
    }

    impl TestKey {
        fn new(seed: u8) -> Self {
            Self {
                key: SigningKey::from_bytes(&[seed; 32]),
                id: [seed, 2, 3, 4, 5, 6, 7, 8],
            }
        }

        fn public(&self) -> String {
            let mut bin = b"Ed".to_vec();
            bin.extend_from_slice(&self.id);
            bin.extend_from_slice(&self.key.verifying_key().to_bytes());
            encode(&bin)
        }

        fn sign(&self, file: &[u8], trusted: &str) -> String {
            let digest = Blake2b512::digest(file);
            let signature = self.key.sign(&digest).to_bytes();
            let mut bin = b"ED".to_vec();
            bin.extend_from_slice(&self.id);
            bin.extend_from_slice(&signature);
            let mut global = signature.to_vec();
            global.extend_from_slice(trusted.as_bytes());
            let global = self.key.sign(&global).to_bytes();
            format!(
                "untrusted comment: test\n{}\ntrusted comment: {trusted}\n{}\n",
                encode(&bin),
                encode(&global)
            )
        }
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    /// Signed by the release key with rsign2 (LP-140), so the test knows the
    /// compiled-in key is the one that signs releases.
    const REAL_SUMS: &str = "0000000000000000000000000000000000000000000000000000000000000001  \
                             ligature-0.1.1-alpha-linux-x86_64.tar.gz\n\
                             0000000000000000000000000000000000000000000000000000000000000002  \
                             ligature-0.1.1-alpha-android.apk\n";
    const REAL_SIG: &str = "untrusted comment: signature from rsign secret key\n\
        RURG8kOII0tLSzBQhpn+nfWoMb4PLmAoIpTpaVVOPt4ytHf4a+NpmllQGnb/LzbWgJYBB4ncQF6jO0UndNq8PISoRIPCIIPALg4=\n\
        trusted comment: ligature-protocol v0.1.1-alpha\n\
        12o9XiaaNHJ5cIxKaYTiDW0evhAd4bWBQwEoVtmp4F0fRlTb5URol3ug3gCgDc7feO/UkdaBuv+uUkBBskDjBw==\n";

    #[test]
    fn the_compiled_in_key_verifies_a_real_signature() {
        verify_checksums(
            REAL_SUMS.as_bytes(),
            REAL_SIG,
            RELEASE_PUBLIC_KEY,
            &v("0.1.1-alpha"),
        )
        .unwrap();
        assert!(matches!(
            verify_checksums(
                REAL_SUMS.as_bytes(),
                REAL_SIG,
                RELEASE_PUBLIC_KEY,
                &v("0.1.2-alpha")
            ),
            Err(Error::InvalidSignature(_))
        ));
        let mut tampered = REAL_SUMS.to_owned();
        tampered.replace_range(0..1, "f");
        assert!(matches!(
            verify_checksums(
                tampered.as_bytes(),
                REAL_SIG,
                RELEASE_PUBLIC_KEY,
                &v("0.1.1-alpha")
            ),
            Err(Error::InvalidSignature(_))
        ));
    }

    #[test]
    fn a_test_key_signs_as_minisign_does() {
        let key = TestKey::new(1);
        let sig = key.sign(b"hello\n", "ligature-protocol v1.2.3");
        verify_checksums(b"hello\n", &sig, &key.public(), &v("1.2.3")).unwrap();
        let other = TestKey::new(2);
        assert!(matches!(
            verify_checksums(b"hello\n", &sig, &other.public(), &v("1.2.3")),
            Err(Error::InvalidSignature(_))
        ));
    }

    #[test]
    fn checksum_lines() {
        let sums = "ab".repeat(32) + "  a.tar.gz\n" + &"cd".repeat(32) + " *b.apk\n";
        assert_eq!(checksum_of(&sums, "a.tar.gz").unwrap(), [0xab; 32]);
        assert_eq!(checksum_of(&sums, "b.apk").unwrap(), [0xcd; 32]);
        assert!(matches!(checksum_of(&sums, "c"), Err(Error::Decode(_))));
        assert!(matches!(
            checksum_of("zz  a.tar.gz\n", "a.tar.gz"),
            Err(Error::Decode(_))
        ));
    }

    #[test]
    fn asset_names() {
        let ver = v("0.2.0-alpha");
        assert_eq!(
            asset_name(&ver, "linux", "x86_64").unwrap(),
            "ligature-0.2.0-alpha-linux-x86_64.tar.gz"
        );
        assert_eq!(
            asset_name(&ver, "linux", "aarch64").unwrap(),
            "ligature-0.2.0-alpha-linux-aarch64.tar.gz"
        );
        assert_eq!(
            asset_name(&ver, "macos", "aarch64").unwrap(),
            "ligature-0.2.0-alpha-macos-universal.tar.gz"
        );
        assert_eq!(asset_name(&ver, "linux", "riscv64"), None);
        assert_eq!(asset_name(&ver, "windows", "x86_64"), None);
    }

    fn listing(entries: &[(&str, bool)]) -> String {
        let items: Vec<String> = entries
            .iter()
            .map(|(tag, draft)| {
                format!(
                    r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":true,"assets":[{{"name":"SHA256SUMS","browser_download_url":"http://x/{tag}/SHA256SUMS"}}]}}"#
                )
            })
            .collect();
        format!("[{}]", items.join(","))
    }

    #[test]
    fn eligible_releases_come_newest_first() {
        let l = listing(&[
            ("v0.1.0-alpha", false),
            ("v0.3.0-alpha", true),
            ("v0.2.0-alpha", false),
            ("not-a-version", false),
            ("v0.1.1-alpha", false),
        ]);
        let versions = |listing: &str, current: &str| -> Vec<String> {
            eligible(listing, &v(current))
                .unwrap()
                .iter()
                .map(|r| r.version.to_string())
                .collect()
        };
        assert_eq!(
            versions(&l, "0.1.0-alpha"),
            ["0.2.0-alpha", "0.1.1-alpha", "0.1.0-alpha"]
        );
        assert_eq!(
            eligible(&l, &v("0.1.0-alpha")).unwrap()[0].assets[0].url,
            "http://x/v0.2.0-alpha/SHA256SUMS"
        );
        // A stable version never moves to a pre-release.
        assert!(versions(&l, "0.1.0").is_empty());
        let with_stable = listing(&[("v0.2.0-alpha", false), ("v0.1.5", false)]);
        assert_eq!(versions(&with_stable, "0.1.0"), ["0.1.5"]);
        assert_eq!(
            versions(&with_stable, "0.1.0-alpha"),
            ["0.2.0-alpha", "0.1.5"]
        );
        assert!(versions("[]", "0.1.0").is_empty());
        assert!(matches!(
            eligible("nonsense", &v("0.1.0")),
            Err(Error::Decode(_))
        ));
    }

    #[test]
    fn requests_go_to_githubs_hosts_over_https_alone() {
        let source = Source::default();
        let allows = |url: &str| source.allows(&url.parse().unwrap());
        assert!(allows(RELEASES_URL));
        assert!(allows(
            "https://github.com/garth/ligature-protocol/releases/download/v1/SHA256SUMS"
        ));
        assert!(allows("https://release-assets.githubusercontent.com/x?y=z"));
        assert!(!allows("http://github.com/x"));
        assert!(!allows("https://github.com.example.org/x"));
        assert!(!allows("https://github.com@example.org/x"));
        assert!(!allows("https://example.org/github.com"));
        assert!(!allows("https://examplegithubusercontent.com/x"));
        assert!(!allows("/releases"));
    }

    #[test]
    fn a_redirect_is_followed_within_the_origins_and_refused_outside() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let to = |location: &str| Reply::Redirect(location.to_owned());
        serve_on(
            listener,
            HashMap::from([
                ("/file".to_owned(), Reply::Body(b"here".to_vec())),
                ("/near".to_owned(), to(&format!("{base}/file"))),
                ("/far".to_owned(), to("http://example.org/file")),
                ("/loop".to_owned(), to(&format!("{base}/loop"))),
            ]),
        );
        let source = Source {
            origins: vec![base.clone()],
            ..Source::default()
        };
        let client = Client::new(&source);
        let get = |path: &str| client.get(&format!("{base}{path}"), 100, SMALL_TIMEOUT, "*/*");
        assert_eq!(get("/near").unwrap(), b"here");
        let refused = get("/far").unwrap_err().to_string();
        assert!(refused.contains("http://example.org/file"), "{refused}");
        let looped = get("/loop").unwrap_err().to_string();
        assert!(looped.contains("too many redirects"), "{looped}");
        assert!(matches!(get("/none"), Err(Error::Transport(_))));
    }

    #[test]
    fn install_sh_checks_against_the_same_key() {
        let install = include_str!("../../../../packaging/install.sh");
        assert!(install.contains(&format!("release_key={RELEASE_PUBLIC_KEY}\n")));
    }

    #[test]
    fn decisions() {
        let now = OffsetDateTime::now_utc();
        let current = v("0.1.1-alpha");
        assert_eq!(
            decide(None, now, &current),
            Decision {
                refresh: true,
                newer: None
            }
        );
        let fresh_newer = Check {
            checked: now - Duration::from_secs(3600),
            latest: Some("0.2.0-alpha".to_owned()),
        };
        assert_eq!(
            decide(Some(&fresh_newer), now, &current),
            Decision {
                refresh: false,
                newer: Some(v("0.2.0-alpha"))
            }
        );
        let stale_same = Check {
            checked: now - CHECK_EVERY,
            latest: Some("0.1.1-alpha".to_owned()),
        };
        assert_eq!(
            decide(Some(&stale_same), now, &current),
            Decision {
                refresh: true,
                newer: None
            }
        );
        let stale_older = Check {
            checked: now - CHECK_EVERY * 3,
            latest: Some("0.1.0-alpha".to_owned()),
        };
        assert_eq!(
            decide(Some(&stale_older), now, &current),
            Decision {
                refresh: true,
                newer: None
            }
        );
        let fresh_unknown = Check {
            checked: now,
            latest: None,
        };
        assert_eq!(
            decide(Some(&fresh_unknown), now, &current),
            Decision {
                refresh: false,
                newer: None
            }
        );
    }

    #[test]
    fn the_check_file_round_trips_and_tolerates_rubbish() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data").join(CHECK_FILE);
        assert!(read_check(&path).is_none());
        let check = Check {
            checked: OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap(),
            latest: Some("0.2.0-alpha".to_owned()),
        };
        write_check(&path, &check).unwrap();
        assert_eq!(read_check(&path).unwrap(), check);
        std::fs::write(&path, "{not json").unwrap();
        assert!(read_check(&path).is_none());
    }

    /// Fake releases on a loopback server, and the file the one installed
    /// writes the directory it ran in to.
    struct FakeRelease {
        base: String,
        marker: PathBuf,
    }

    /// One release to fake: a tarball whose `install.sh` writes the marker,
    /// and its checksums signed by `key` with `comment`, or not signed.
    /// `tamper` changes the tarball after it was summed.
    struct Fake<'a> {
        version: &'a str,
        key: &'a TestKey,
        comment: Option<&'a str>,
        tamper: bool,
    }

    fn fake_release(
        dir: &Path,
        version: &str,
        key: &TestKey,
        comment: &str,
        tamper: bool,
    ) -> FakeRelease {
        fake_releases(
            dir,
            &[Fake {
                version,
                key,
                comment: Some(comment),
                tamper,
            }],
        )
    }

    fn fake_releases(dir: &Path, releases: &[Fake<'_>]) -> FakeRelease {
        let marker = dir.join("install-ran");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mut routes = HashMap::new();
        let mut listed = Vec::new();
        for release in releases {
            let version = release.version;
            let name = format!("ligature-{version}-linux-x86_64");
            let unpacked = dir.join(&name);
            std::fs::create_dir_all(&unpacked).unwrap();
            std::fs::write(
                unpacked.join("install.sh"),
                format!(
                    "#!/bin/sh\necho installing from \"$PWD\"\necho \"$PWD\" > '{}'\n",
                    marker.display()
                ),
            )
            .unwrap();
            let tarball = format!("{name}.tar.gz");
            let status = Command::new("tar")
                .args(["-czf", &tarball, &name])
                .current_dir(dir)
                .status()
                .unwrap();
            assert!(status.success());
            let mut bytes = std::fs::read(dir.join(&tarball)).unwrap();
            let sums = format!("{}  {tarball}\n", hex::encode(Sha256::digest(&bytes)));
            if release.tamper {
                bytes.push(0);
            }
            let mut files = vec![(tarball, bytes)];
            if let Some(comment) = release.comment {
                let sig = release.key.sign(sums.as_bytes(), comment);
                files.push(("SHA256SUMS.minisig".to_owned(), sig.into_bytes()));
            }
            files.push(("SHA256SUMS".to_owned(), sums.into_bytes()));
            let assets: Vec<String> = files
                .into_iter()
                .map(|(file, bytes)| {
                    let path = format!("/dl/{version}/{file}");
                    let asset =
                        format!(r#"{{"name":"{file}","browser_download_url":"{base}{path}"}}"#);
                    routes.insert(path, Reply::Body(bytes));
                    asset
                })
                .collect();
            listed.push(format!(
                r#"{{"tag_name":"v{version}","draft":false,"prerelease":true,"assets":[{}]}}"#,
                assets.join(",")
            ));
        }
        let listing = format!("[{}]", listed.join(","));
        routes.insert("/releases".to_owned(), Reply::Body(listing.into_bytes()));
        serve_on(listener, routes);
        FakeRelease { base, marker }
    }

    /// What the loopback server answers a path with.
    #[derive(Clone)]
    enum Reply {
        Body(Vec<u8>),
        Redirect(String),
    }

    /// A loopback HTTP server for the files of a fake release, keyed by path.
    fn serve_on(listener: TcpListener, routes: HashMap<String, Reply>) {
        let routes = Arc::new(Mutex::new(routes));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let routes = Arc::clone(&routes);
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        return;
                    }
                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                            break;
                        }
                    }
                    let reply = routes.lock().unwrap().get(&path).cloned();
                    let mut stream = reader.into_inner();
                    let response = match reply {
                        Some(Reply::Redirect(location)) => format!(
                            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                        .into_bytes(),
                        Some(Reply::Body(body)) => {
                            let mut r = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            )
                            .into_bytes();
                            r.extend_from_slice(&body);
                            r
                        }
                        None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    };
                    drop(stream.write_all(&response));
                    drop(stream.flush());
                });
            }
        });
    }

    fn upgrader(release: &FakeRelease, key: &TestKey, current: &str) -> Upgrader {
        Upgrader {
            source: Source {
                releases_url: format!("{}/releases", release.base),
                public_key: key.public(),
                origins: vec![release.base.clone()],
            },
            current: v(current),
            os: "linux",
            arch: "x86_64",
        }
    }

    #[test]
    fn a_verified_release_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let key = TestKey::new(1);
        let release = fake_release(
            dir.path(),
            "0.9.0-alpha",
            &key,
            "ligature-protocol v0.9.0-alpha",
            false,
        );
        let mut out = Vec::new();
        let outcome = upgrader(&release, &key, "0.1.1-alpha")
            .run(false, &mut out)
            .unwrap();
        assert_eq!(outcome, Outcome::Installed(v("0.9.0-alpha")));
        let out = String::from_utf8(out).unwrap();
        assert!(
            out.contains("downloading ligature-0.9.0-alpha-linux-x86_64.tar.gz"),
            "{out}"
        );
        assert!(out.contains("installing from"), "{out}");
        let ran_in = std::fs::read_to_string(&release.marker).unwrap();
        assert!(
            ran_in.trim().ends_with("ligature-0.9.0-alpha-linux-x86_64"),
            "{ran_in}"
        );
    }

    #[test]
    fn check_only_reports_and_downloads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let key = TestKey::new(1);
        // Signed for the wrong version: a download would fail, a check does not.
        let release = fake_release(dir.path(), "0.9.0-alpha", &key, "wrong", false);
        let mut out = Vec::new();
        let outcome = upgrader(&release, &key, "0.1.1-alpha")
            .run(true, &mut out)
            .unwrap();
        assert_eq!(outcome, Outcome::Available(v("0.9.0-alpha")));
        assert!(!release.marker.exists());
    }

    #[test]
    fn an_older_or_equal_release_is_up_to_date() {
        let dir = tempfile::tempdir().unwrap();
        let key = TestKey::new(1);
        let release = fake_release(
            dir.path(),
            "0.9.0-alpha",
            &key,
            "ligature-protocol v0.9.0-alpha",
            false,
        );
        let mut out = Vec::new();
        assert_eq!(
            upgrader(&release, &key, "0.9.0-alpha")
                .run(false, &mut out)
                .unwrap(),
            Outcome::UpToDate
        );
        assert_eq!(
            upgrader(&release, &key, "1.0.0-alpha")
                .run(false, &mut out)
                .unwrap(),
            Outcome::UpToDate
        );
        assert!(!release.marker.exists());
    }

    #[test]
    fn a_release_signed_by_another_key_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let key = TestKey::new(1);
        let release = fake_release(
            dir.path(),
            "0.9.0-alpha",
            &key,
            "ligature-protocol v0.9.0-alpha",
            false,
        );
        let mut out = Vec::new();
        let err = upgrader(&release, &TestKey::new(2), "0.1.1-alpha")
            .run(false, &mut out)
            .unwrap_err();
        assert!(matches!(err, Error::InvalidSignature(_)), "{err}");
        assert!(!release.marker.exists());
    }

    #[test]
    fn checksums_for_another_version_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let key = TestKey::new(1);
        let release = fake_release(
            dir.path(),
            "0.9.0-alpha",
            &key,
            "ligature-protocol v0.8.0-alpha",
            false,
        );
        let mut out = Vec::new();
        let err = upgrader(&release, &key, "0.1.1-alpha")
            .run(false, &mut out)
            .unwrap_err();
        assert!(matches!(err, Error::InvalidSignature(_)), "{err}");
        assert!(!release.marker.exists());
    }

    #[test]
    fn a_tarball_that_does_not_match_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let key = TestKey::new(1);
        let release = fake_release(
            dir.path(),
            "0.9.0-alpha",
            &key,
            "ligature-protocol v0.9.0-alpha",
            true,
        );
        let mut out = Vec::new();
        let err = upgrader(&release, &key, "0.1.1-alpha")
            .run(false, &mut out)
            .unwrap_err();
        assert!(matches!(err, Error::InvalidSignature(_)), "{err}");
        assert!(!release.marker.exists());
    }

    #[test]
    fn a_release_that_does_not_verify_is_passed_over_for_the_next_newest() {
        let dir = tempfile::tempdir().unwrap();
        let (key, other) = (TestKey::new(1), TestKey::new(2));
        let fake = |version, key, comment, tamper| Fake {
            version,
            key,
            comment,
            tamper,
        };
        let releases = [
            fake("0.6.0", &key, Some("ligature-protocol v0.6.0"), false),
            fake("0.7.0", &key, Some("ligature-protocol v0.7.0"), false),
            fake("0.8.0", &key, Some("ligature-protocol v0.8.0"), true),
            fake("0.9.0", &other, Some("ligature-protocol v0.9.0"), false),
            fake("1.0.0", &key, None, false),
        ];
        let release = fake_releases(dir.path(), &releases);
        let mut out = Vec::new();
        let outcome = upgrader(&release, &key, "0.5.0")
            .run(false, &mut out)
            .unwrap();
        assert_eq!(outcome, Outcome::Installed(v("0.7.0")));
        let out = String::from_utf8(out).unwrap();
        for passed_over in ["1.0.0", "0.9.0", "0.8.0"] {
            assert!(
                out.contains(&format!("not installing {passed_over}: ")),
                "{out}"
            );
        }
        let ran_in = std::fs::read_to_string(&release.marker).unwrap();
        assert!(ran_in.trim().ends_with("ligature-0.7.0-linux-x86_64"));

        // Nothing newer than the running version verifies: the newest's fault
        // is the answer, and the older release stays where it is.
        std::fs::remove_file(&release.marker).unwrap();
        let err = upgrader(&release, &key, "0.7.0")
            .run(false, &mut Vec::new())
            .unwrap_err();
        assert!(err.to_string().contains("1.0.0"), "{err}");
        assert!(!release.marker.exists());
    }

    #[test]
    fn refresh_writes_what_the_listing_says() {
        let dir = tempfile::tempdir().unwrap();
        let key = TestKey::new(1);
        let release = fake_release(
            dir.path(),
            "0.9.0-alpha",
            &key,
            "ligature-protocol v0.9.0-alpha",
            false,
        );
        let data = dir.path().join("data");
        let locations = Locations {
            data_dir: data.clone(),
            runtime_dir: data.clone(),
        };
        let source = Source {
            releases_url: format!("{}/releases", release.base),
            public_key: key.public(),
            origins: vec![release.base.clone()],
        };
        refresh(&source, &locations, &v("0.1.1-alpha")).unwrap();
        let check = read_check(&data.join(CHECK_FILE)).unwrap();
        assert_eq!(check.latest.as_deref(), Some("0.9.0-alpha"));
        let decision = decide(Some(&check), OffsetDateTime::now_utc(), &v("0.1.1-alpha"));
        assert_eq!(decision.newer, Some(v("0.9.0-alpha")));
        assert!(!decision.refresh);
    }
}
