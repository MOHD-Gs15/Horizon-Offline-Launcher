//! How the launcher reaches Horizon's signed lists and the files they pin (docs/security.md,
//! "Signed lists"): its record folder, the bases lists are asked from, bounded https fetches, and
//! downloads that try each base until the pinned bytes arrive.
use crate::backend;
use horizon_release_sign::{dist, dist_store};
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Replaces the built-in bases: URL templates with `{tag}` and `{file}`, separated by spaces.
pub const DIST_VAR: &str = "HORIZON_DIST";
/// The most a `SHA256SUMS` may be.
pub const MAX_SUMS: u64 = 1 << 20;
/// The most a file fetched by name (no list gives its size) may be.
pub const MAX_BY_NAME: u64 = 4 << 30;
/// A list older than this shows a notice; nothing is refused for its age.
const STALE_DAYS: u64 = 14;

/// The bases lists are first fetched from: [`DIST_VAR`], else `DIST_BASES`. An invalid value is
/// refused, never replaced by the default.
pub fn built_in_bases() -> Result<Vec<String>, String> {
    bases_from(std::env::var_os(DIST_VAR).as_deref())
}

fn bases_from(value: Option<&OsStr>) -> Result<Vec<String>, String> {
    let Some(value) = value else {
        return Ok(horizon_addresses::DIST_BASES
            .iter()
            .map(|b| (*b).to_owned())
            .collect());
    };
    let value = value.to_str().ok_or_else(|| {
        format!("{DIST_VAR} is not valid text: nothing is downloaded until it is fixed or removed.")
    })?;
    let bases: Vec<String> = value.split_whitespace().map(str::to_owned).collect();
    // Checked as it is used, filled: an https address with a host and no user part.
    let bad = |base: &&String| {
        let url = dist::fill(base, "t", "f");
        let host = url
            .strip_prefix("https://")
            .and_then(|rest| rest.split(['/', '?', '#']).next());
        // The host must come before any `:port`, and there is no user part.
        let named =
            |host: &str| !host.contains('@') && !host.split(':').next().unwrap_or("").is_empty();
        !host.is_some_and(named) || !base.contains("{tag}") || !base.contains("{file}")
    };
    match bases.iter().find(bad) {
        _ if bases.is_empty() => Err(format!("{DIST_VAR} names no base.")),
        Some(bad) => Err(format!(
            "{DIST_VAR} has {bad:?}, which is not an https:// address with a host, {{tag}} and \
             {{file}}: nothing is downloaded until it is fixed or removed."
        )),
        None => Ok(bases),
    }
}

/// `inner`, refused as soon as it goes past `limit` bytes, and with `exact` when it ends short.
pub(crate) struct AtMost<R> {
    inner: R,
    left: u64,
    limit: u64,
    exact: bool,
    url: String,
}

impl<R: Read> AtMost<R> {
    pub(crate) fn new(inner: R, limit: u64, url: &str) -> Self {
        Self {
            inner,
            left: limit,
            limit,
            exact: false,
            url: url.to_owned(),
        }
    }

    /// `inner`, which must be exactly `size` bytes long.
    pub(crate) fn exactly(inner: R, size: u64, url: &str) -> Self {
        Self {
            exact: true,
            ..Self::new(inner, size, url)
        }
    }
}

impl<R: Read> Read for AtMost<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // At the limit one more byte is asked for: any byte there means the file is too long.
        let room = usize::try_from(self.left)
            .unwrap_or(usize::MAX)
            .clamp(1, buf.len());
        let n = self.inner.read(&mut buf[..room])?;
        if n == 0 && self.exact && self.left > 0 {
            return Err(std::io::Error::other(format!(
                "{} is shorter than {} bytes",
                self.url, self.limit
            )));
        }
        if n as u64 > self.left {
            return Err(std::io::Error::other(format!(
                "{} is longer than {} bytes",
                self.url, self.limit
            )));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// `url`'s body, through the player's proxy, following redirects to https only; None on a 404.
pub(crate) fn open(url: &str) -> Result<Option<ureq::Response>, String> {
    // Tests serve plain http on the loopback.
    open_with(&agent(url, !cfg!(test)), url)
}

/// The agent for `url`: `https_only` holds for every redirect too.
fn agent(url: &str, https_only: bool) -> ureq::Agent {
    crate::proxy::agent(
        ureq::AgentBuilder::new()
            .user_agent(&format!("horizon-launcher/{}", backend::VERSION))
            .https_only(https_only)
            .timeout_connect(std::time::Duration::from_secs(15))
            .timeout_read(std::time::Duration::from_secs(20)),
        url,
    )
    .build()
}

fn open_with(agent: &ureq::Agent, url: &str) -> Result<Option<ureq::Response>, String> {
    match crate::download_retry::get(&agent.get(url)).map_err(|e| *e) {
        Ok(response) => Ok(Some(response)),
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(ureq::Error::Status(code, _)) => Err(format!("{url} answered {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("No connection: {t}")),
    }
}

use horizon_release_sign::dist_store::Anchor;
pub use horizon_release_sign::dist_store::Snapshot;

/// The roles an operation starts from: the stored checkpoint or the built-in roles, whichever is
/// newer ([`dist_store::starting_roles`]). A checkpoint that no longer verifies is an error.
pub fn starting_roles() -> Result<dist::Roles, String> {
    dist_store::starting_roles(&record_dir(), &Anchor::built_in())
}

/// This fork serves its lists from its own GitHub releases, not from signed roles files: its
/// CI publishes each release's `SHA256SUMS` with its signature (`SHA256SUMS.sig`), and the
/// release key built in from `crates/horizon-release-sign/release-keys.txt` is this
/// repository's own. So there are no roles to fetch: [`refresh`] is a no-op and [`snapshot`]
/// reads the releases API (kept on disk for a few minutes) and builds the releases list from
/// the verified `SHA256SUMS` of every release that has one. A repository that later adopts
/// Horizon's signed-list distribution replaces `snapshot` and `refresh` with
/// [`dist_store::refresh`] again.
pub fn refresh() -> Result<(), String> {
    built_in_bases()?;
    github_releases().map(drop)
}

/// The records as they are now, for one operation. With an invalid [`DIST_VAR`] there are none:
/// nothing is downloaded from a saved list's bases instead.
pub fn snapshot() -> Result<Snapshot, String> {
    built_in_bases()?;
    let releases = build_releases()?;
    Ok(Snapshot {
        dir: record_dir(),
        roles: dist::Roles::from_root(dist_store::root()),
        releases: Some(dist::Record::Current(dist::List {
            epoch: 1,
            seq: 1,
            digest: String::new(),
            issued_at: None,
            body: dist::Body::Releases(releases),
            // The list as served: this fork builds it, so the bytes are its JSON.
            bytes: Vec::new(),
        })),
        registry: None,
    })
}

/// How long a kept releases answer is used without asking again.
const FRESH: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// The fork's releases API answer (github.com/repos/<repo>/releases), kept on disk at
/// `<data>/cache/github-fork/releases.json` and re-read without asking for [`FRESH`]: the
/// launcher asks every few minutes, and several pages ask for the same list.
fn github_releases() -> Result<serde_json::Value, String> {
    use std::sync::Mutex;
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    static CACHED: Mutex<Option<serde_json::Value>> = Mutex::new(None);
    let url = format!("https://api.github.com/repos/{}/releases?per_page=100", backend::REPO);
    let fresh = LAST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|t| t.elapsed() < FRESH);
    if let (true, Some(cached)) = (fresh, CACHED.lock().unwrap_or_else(|e| e.into_inner()).clone())
    {
        return Ok(cached);
    }
    let response = open(&url)?.ok_or_else(|| format!("{url} answered 404"))?;
    let mut body = Vec::new();
    AtMost::new(response.into_reader(), 8 << 20, &url)
        .read_to_end(&mut body)
        .map_err(|e| format!("Download interrupted: {e}"))?;
    let releases: serde_json::Value =
        serde_json::from_slice(&body).map_err(|e| format!("{url}: {e}"))?;
    *CACHED.lock().unwrap_or_else(|e| e.into_inner()) = Some(releases.clone());
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    Ok(releases)
}

/// The releases list this fork offers: every release whose `SHA256SUMS` a built-in key signed,
/// newest first, with each file's pin and the size GitHub's API says it has.
fn build_releases() -> Result<dist::Releases, String> {
    let keys = horizon_release_sign::trusted_keys_for(backend::REPO);
    let mut tags = Vec::new();
    for release in github_releases()?
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let tag = release
            .get("tag_name")
            .and_then(|t| t.as_str())
            .unwrap_or_default()
            .to_owned();
        // Every kind a launcher may offer: the game's builds and Nightlies, the launcher
        // itself, the mod SDK. A release without a signed SHA256SUMS is not offered.
        let offered = backend::is_game_tag(&tag)
            || horizon_release_sign::is_nightly(&tag)
            || tag.starts_with(backend::LAUNCHER_TAG_PREFIX)
            || tag.starts_with(backend::OLD_LAUNCHER_TAG_PREFIX)
            || horizon_release_sign::is_sdk(&tag);
        if !offered {
            continue;
        }
        let title = release
            .get("name")
            .and_then(|t| t.as_str())
            .unwrap_or(&tag)
            .to_owned();
        let asset_url = |name: &str| {
            format!("https://github.com/{}/releases/download/{}/{}", backend::REPO, tag, name)
        };
        let mut sums = None;
        let mut signatures: Vec<Vec<u8>> = Vec::new();
        for asset in release.get("assets").and_then(|a| a.as_array()).unwrap_or(&Vec::new()) {
            match asset.get("name").and_then(|n| n.as_str()) {
                Some(horizon_release_sign::SUMS) => {
                    sums = Some(fetch_bytes(&asset_url(horizon_release_sign::SUMS))?);
                }
                Some(horizon_release_sign::SIGNATURE) => {
                    if let Ok(bytes) = fetch_bytes(&asset_url(horizon_release_sign::SIGNATURE)) {
                        signatures.push(bytes);
                    }
                }
                Some(horizon_release_sign::SIGNATURE_V2) => {
                    if let Ok(bytes) = fetch_bytes(&asset_url(horizon_release_sign::SIGNATURE_V2))
                    {
                        signatures.push(bytes);
                    }
                }
                _ => {}
            }
        }
        let Some(sums) = sums else { continue };
        // The signature is of `SHA256SUMS` itself (v1) or of the version-bound message (v2, a
        // Nightly's): either a built-in key signed is enough to offer the release.
        let message = horizon_release_sign::message(&tag, &sums);
        if !signatures.iter().any(|signature| {
            horizon_release_sign::signs(
                &message,
                &String::from_utf8_lossy(signature),
                &keys,
            )
        }) {
            continue;
        }
        let files: Vec<dist::File> = horizon_release_sign::parse_sums(&String::from_utf8_lossy(&sums))?
            .into_iter()
            .map(|(name, sha256)| {
                let size = release
                    .get("assets")
                    .and_then(|a| a.as_array())
                    .and_then(|assets| {
                        assets
                            .iter()
                            .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(name.as_str()))
                            .and_then(|a| a.get("size"))
                            .and_then(|s| s.as_u64())
                    })
                    .unwrap_or_default();
                dist::File { name, sha256, size }
            })
            .collect();
        tags.push(dist::Tag {
            sums: horizon_release_sign::sha256_hex(&sums),
            tag,
            title,
            files,
        });
    }
    Ok(dist::Releases {
        tags,
        objects: Default::default(),
        links: serde_json::Value::Null,
        bases: horizon_addresses::DIST_BASES
            .iter()
            .map(|b| (*b).to_owned())
            .collect(),
    })
}

/// `url`'s body, bounded, through the player's proxy; an empty body on a 404 (a release may
/// carry the sums without the signature yet).
fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let response = open(url)?.ok_or_else(|| format!("{url} answered 404"))?;
    let mut body = Vec::new();
    AtMost::new(response.into_reader(), 4 << 20, url)
        .read_to_end(&mut body)
        .map_err(|e| format!("Download interrupted: {e}"))?;
    Ok(body)
}

/// [`snapshot`], with `then` run on it under the records' shared lock
/// ([`dist_store::with_snapshot`]): no refresh commits until `then` returns.
pub fn with_snapshot<T>(then: impl FnOnce(Result<Snapshot, String>) -> T) -> T {
    let dir = record_dir();
    let ready = built_in_bases().and_then(|_| match dir.exists() {
        true => private_dir(&dir),
        false => Ok(()),
    });
    match ready {
        Ok(()) => dist_store::with_snapshot(&dir, &Anchor::built_in(), then),
        Err(e) => then(Err(e)),
    }
}

/// `horizon-launcher dist-reset`: removes the list records and a roles checkpoint that no longer
/// verifies; a readable checkpoint stays, so the next refresh walks on from it. Nothing is
/// downloaded again before that refresh brings a list.
pub fn reset() -> Result<(), String> {
    reset_in(&store()?, &Anchor::built_in())
}

fn reset_in(dir: &Path, anchor: &Anchor) -> Result<(), String> {
    let state = dist_store::state_dir(dir, anchor);
    std::fs::create_dir_all(&state).map_err(|e| format!("{}: {e}", state.display()))?;
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(state.join(".lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut gone = vec!["releases.json", "registry.json"];
    if dist_store::starting_roles(dir, anchor).is_err() {
        gone.push("roles.json");
    }
    for name in gone {
        match std::fs::remove_file(state.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{}: {e}", state.join(name).display()))
            }
            _ => {}
        }
    }
    Ok(())
}

/// Where the launcher keeps its verified roles and lists.
pub fn record_dir() -> PathBuf {
    backend::data_dir().join("dist")
}

/// [`record_dir`], made ready by [`private_dir`].
fn store() -> Result<PathBuf, String> {
    let dir = record_dir();
    private_dir(&dir)?;
    Ok(dir)
}

/// `dir` and the built-in anchor's state folder in it, made ready and private to this account
/// ([`dist_store::private_dir`]).
fn private_dir(dir: &Path) -> Result<(), String> {
    dist_store::private_dir(dir, &Anchor::built_in())
}

/// The notice a list signed at `issued_at` shows when it is more than [`STALE_DAYS`] old at `now`
/// (Unix seconds). Its age only shows: nothing is refused for it.
pub fn stale_notice(issued_at: Option<&str>, now: u64) -> Option<String> {
    let age = now.checked_sub(unix_seconds(issued_at?)?)?;
    let days = age / 86_400;
    (age > STALE_DAYS * 86_400).then(|| {
        crate::i18n::trf(
            "Horizon's update list is {days} days old.",
            &[("days", &days.to_string())],
        )
    })
}

/// `2026-12-07T10:00:00Z` (RFC 3339 in UTC) as Unix seconds; anything else is None.
fn unix_seconds(text: &str) -> Option<u64> {
    let num = |range: std::ops::Range<usize>| -> Option<u64> {
        let part = text.get(range)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let b = text.as_bytes();
    if text.len() != 20 || [b[4], b[7], b[10], b[13], b[16], b[19]] != *b"--T::Z" {
        return None;
    }
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, min, s) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if y == 0 || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    // Days from 1970-01-01 to the date (Howard Hinnant's days_from_civil).
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y / 400;
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((days.checked_sub(719_468)?) * 86_400 + h * 3600 + min * 60 + s)
}

/// `(tag, name)` open from the first of `bases` that has it; None when none has it.
pub fn open_from(
    bases: &[String],
    tag: &str,
    name: &str,
) -> Result<Option<(String, ureq::Response)>, String> {
    let mut failed = None;
    for base in bases {
        let url = dist::fill(base, tag, name);
        match open(&url) {
            Ok(Some(response)) => return Ok(Some((url, response))),
            Ok(None) => {}
            Err(e) => failed = Some(e),
        }
    }
    failed.map_or(Ok(None), Err)
}

/// `(tag, name)` whole, at most `limit` bytes, from the first of `bases` whose copy `check`
/// accepts; a base whose copy is refused gives way to the next.
pub fn small_from(
    bases: &[String],
    tag: &str,
    name: &str,
    limit: u64,
    check: impl Fn(&[u8]) -> Result<(), String>,
) -> Result<Option<Vec<u8>>, String> {
    small_set_from(bases, tag, &[name], limit, |mut files| {
        let body = files.remove(0).unwrap_or_default();
        check(&body).map(|()| body)
    })
}

/// The files `names` of `tag`, read whole from one base at a time (each at most `limit` bytes;
/// None where that base has no such file), until `check` accepts what one base served. A base
/// without the first name is passed over. None when no base has it; else the last refusal.
pub fn small_set_from<T>(
    bases: &[String],
    tag: &str,
    names: &[&str],
    limit: u64,
    check: impl Fn(Vec<Option<Vec<u8>>>) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let read = |base: &String, name: &str| -> Result<Option<Vec<u8>>, String> {
        let url = dist::fill(base, tag, name);
        let Some(response) = open(&url)? else {
            return Ok(None);
        };
        let mut body = Vec::new();
        AtMost::new(response.into_reader(), limit, &url)
            .read_to_end(&mut body)
            .map_err(|e| format!("Download interrupted: {e}"))?;
        Ok(Some(body))
    };
    let mut failed = None;
    for base in bases {
        let files: Result<Vec<_>, String> = names.iter().map(|name| read(base, name)).collect();
        let checked = files.and_then(|files| match files[0] {
            None => Ok(None),
            Some(_) => check(files).map(Some),
        });
        match checked {
            Ok(Some(found)) => return Ok(Some(found)),
            Ok(None) => {}
            Err(e) => failed = Some(e),
        }
    }
    failed.map_or(Ok(None), Err)
}

/// Saves `(tag, name)` as `to` from the first of `bases` whose bytes have `sha256` and are exactly
/// `size` long (None: any length up to [`MAX_BY_NAME`]); a base that fails gives way to the next.
/// `stop` is asked before each chunk ([`backend::save_checked_until`]).
pub fn download(
    bases: &[String],
    tag: &str,
    pin: (&str, &str, Option<u64>),
    to: &Path,
    progress: &impl Fn(f32),
    stop: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let (name, sha256, size) = pin;
    let mut failed = nowhere(tag, name);
    for base in bases {
        let url = dist::fill(base, tag, name);
        let saved = open(&url).and_then(|r| {
            let Some(r) = r else {
                return Ok(false);
            };
            let shown = size.or_else(|| r.header("Content-Length")?.parse().ok());
            let reader = match size {
                Some(size) => AtMost::exactly(r.into_reader(), size, &url),
                None => AtMost::new(r.into_reader(), MAX_BY_NAME, &url),
            };
            backend::save_checked_until(
                reader,
                shown.unwrap_or(0),
                name,
                sha256,
                to,
                progress,
                stop,
            )
            .map(|()| true)
        });
        match saved {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(e) => {
                stop()?;
                failed = e;
            }
        }
    }
    Err(failed)
}

/// [`download`]'s error when every base answered that it has no `(tag, name)`, and only then.
pub fn nowhere(tag: &str, name: &str) -> String {
    format!("{tag}/{name} is on none of Horizon's download hosts.")
}

#[cfg(test)]
#[path = "dist/tests.rs"]
pub(crate) mod tests;
