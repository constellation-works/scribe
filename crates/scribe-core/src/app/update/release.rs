//! The release rules `update` decides by, with no I/O: versions, where a
//! release's files are, the signed checksum list and its signature that
//! `update` verifies before trusting any digest, the checksum sidecar, and
//! whether npm owns the running executable.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

/// The repository whose GitHub Releases scribe is published to, as
/// `install.sh` and the npm package read them.
pub(super) const REPO: &str = "constellation-works/scribe";

/// The npm package that owns a binary it installed.
pub(super) const NPM_PACKAGE: &str = "@orbit-tools/scribe";

/// The receipt `install.sh` writes beside the binary it installed: the
/// SHA-256 of that binary. A binary whose digest matches its receipt is one
/// the installer (or a later `update`) wrote, so `update` may replace it
/// (STD-03 R29).
pub(super) const INSTALL_RECEIPT: &str = ".scribe-installed.sha256";

/// The signed checksum list every release publishes, in `sha256sum`
/// format, and its detached signature (RELEASING.md, release signing).
pub(super) const CHECKSUMS_FILE: &str = "scribe-checksums.txt";

/// The detached RSA PKCS#1 v1.5 signature over [`CHECKSUMS_FILE`].
pub(super) const CHECKSUMS_SIGNATURE_FILE: &str = "scribe-checksums.txt.sig";

/// The generation label of the trusted release signing key, following
/// Orbit's `orbit-release-key-N` labels. The public half is the committed
/// `release-signing.pub` at the repository root, embedded below so an
/// installed binary trusts exactly the key its release was signed under.
pub(super) const RELEASE_KEY_ID: &str = "scribe-release-key-1";

/// The trusted release-signing public key (`scribe-release-key-1`), the
/// committed `release-signing.pub`. Keep any copy in `install.sh`
/// byte-identical to that file.
pub(super) const RELEASE_SIGNING_PUB: &str = include_str!("../../../../../release-signing.pub");

/// A release version, `MAJOR.MINOR.PATCH`. A release's tag is the version
/// with a leading `v`, and the npm package's version is the version itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
}

impl Version {
    /// The version this binary was built as.
    ///
    /// # Panics
    ///
    /// Never: the workspace version is a release version.
    #[must_use]
    pub(super) fn running() -> Self {
        env!("CARGO_PKG_VERSION").parse().unwrap_or(Self {
            major: 0,
            minor: 0,
            patch: 0,
        })
    }

    /// The release tag, `vMAJOR.MINOR.PATCH`.
    #[must_use]
    pub(super) fn tag(self) -> String {
        format!("v{self}")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl FromStr for Version {
    type Err = String;

    /// `MAJOR.MINOR.PATCH`, or the same with a leading `v`; no leading zeros,
    /// no pre-release or build suffix (the release workflow tags none).
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bare = text.strip_prefix('v').unwrap_or(text);
        let invalid = || format!("{text:?} is not a release version such as 0.3.0");
        let mut parts = bare.split('.');
        let mut next = || -> Result<u64, String> {
            let part = parts.next().ok_or_else(invalid)?;
            let digits = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            if !digits || (part.len() > 1 && part.starts_with('0')) {
                return Err(invalid());
            }
            part.parse().map_err(|_| invalid())
        };
        let version = Self {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        if parts.next().is_some() {
            return Err(invalid());
        }
        Ok(version)
    }
}

/// The release target this binary was built for, as release assets name it
/// (`scribe-<target>`), or `None` on a platform scribe publishes no binary
/// for.
#[must_use]
pub(super) const fn target() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        target_arch = "aarch64"
    )) {
        Some("aarch64-unknown-linux-gnu")
    } else if cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        target_arch = "x86_64"
    )) {
        Some("x86_64-unknown-linux-gnu")
    } else {
        None
    }
}

/// The GitHub API address of the newest published release.
#[must_use]
pub(super) fn latest_url() -> String {
    format!("https://api.github.com/repos/{REPO}/releases/latest")
}

/// The release binary for `target` and its SHA-256 sidecar.
#[must_use]
pub(super) fn asset_urls(version: Version, target: &str) -> (String, String) {
    let base = format!(
        "https://github.com/{REPO}/releases/download/{}/scribe-{target}",
        version.tag()
    );
    let sidecar = format!("{base}.sha256");
    (base, sidecar)
}

/// The signed checksum list for `version` and its detached signature.
#[must_use]
pub(super) fn checksums_urls(version: Version) -> (String, String) {
    let base = format!(
        "https://github.com/{REPO}/releases/download/{}",
        version.tag()
    );
    (
        format!("{base}/{CHECKSUMS_FILE}"),
        format!("{base}/{CHECKSUMS_SIGNATURE_FILE}"),
    )
}

/// The digest `manifest` (a verified `scribe-checksums.txt`) records for
/// `asset`. Every entry is a lowercase SHA-256, two spaces and a bare file
/// name; the signed release line is skipped. Fields split on spaces and tabs
/// only, and a carriage return anywhere refuses the list, so `install.sh`
/// reaches the same verdict on every list.
///
/// # Errors
///
/// When the list holds a carriage return, when an entry has any other form,
/// when two entries name the same file (even with the same digest, and however
/// the second name is spelled), or when no entry names `asset`.
pub(super) fn checksum_for_asset(manifest: &[u8], asset: &str) -> Result<String, String> {
    let text = std::str::from_utf8(manifest)
        .map_err(|_| String::from("the release checksum list is not UTF-8"))?;
    if text.contains('\r') {
        return Err(String::from(
            "the release checksum list holds a carriage return",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut expected = None;
    for line in text.lines() {
        if line.starts_with("# scribe-release ") {
            continue;
        }
        let invalid = || String::from("the release checksum list has an invalid entry");
        let mut fields = line.split([' ', '\t']).filter(|field| !field.is_empty());
        let (Some(digest), Some(name)) = (fields.next(), fields.next()) else {
            return Err(invalid());
        };
        let name = name.strip_prefix('*').unwrap_or(name);
        let name = name.rsplit('/').next().unwrap_or(name);
        if seen.contains(name) {
            return Err(format!(
                "the release checksum list names more than one checksum for {name}"
            ));
        }
        if line != format!("{digest}  {name}")
            || digest.len() != 64
            || name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-._".contains(&byte))
        {
            return Err(invalid());
        }
        seen.insert(name);
        let digest = parse_checksum(digest.as_bytes())?;
        if name == asset {
            expected = Some(digest);
        }
    }
    expected.ok_or_else(|| format!("the release checksum list names no checksum for {asset}"))
}

/// Verify the detached signature over `manifest` against one public key:
/// RSA PKCS#1 v1.5 over SHA-256, the scheme the release workflow signs
/// with. Exposed separately from [`verify_checksum_signature`] so tests
/// can pin a throwaway keypair without mutating the trusted key.
///
/// # Errors
///
/// When the key cannot be loaded or the signature does not verify.
pub(super) fn verify_checksum_signature_with_key(
    manifest: &[u8],
    signature: &[u8],
    public_key_pem: &str,
) -> Result<(), String> {
    use rsa::pkcs1v15::{Signature as RsaSignature, VerifyingKey};
    use rsa::pkcs8::DecodePublicKey;
    use rsa::signature::Verifier;
    use sha2::Sha256;

    let public_key = rsa::PublicKey::from_public_key_pem(public_key_pem)
        .map_err(|error| format!("failed to load trusted release checksum signing key: {error}"))?;
    let signature = RsaSignature::try_from(signature).map_err(|error| {
        format!("release checksum signature verification failed for {CHECKSUMS_FILE}: {error}")
    })?;
    VerifyingKey::<Sha256>::new(public_key)
        .verify(manifest, &signature)
        .map_err(|error| {
            format!("release checksum signature verification failed for {CHECKSUMS_FILE}: {error}")
        })
}

/// Verify the detached signature over `manifest` against the trusted
/// release signing key ([`RELEASE_SIGNING_PUB`], [`RELEASE_KEY_ID`]).
///
/// # Errors
///
/// When the signature does not verify under the trusted key.
pub(super) fn verify_checksum_signature(manifest: &[u8], signature: &[u8]) -> Result<(), String> {
    verify_checksum_signature_with_key(manifest, signature, RELEASE_SIGNING_PUB).map_err(|_| {
        format!(
            "release checksum signature verification failed for {CHECKSUMS_FILE}: no trusted release signing key matched ({RELEASE_KEY_ID})"
        )
    })
}

/// The version named by the GitHub API's newest-release document
/// (`tag_name`).
///
/// # Errors
///
/// When the document is not JSON, has no `tag_name`, or the tag is not a
/// release version.
pub(super) fn parse_latest(document: &[u8]) -> Result<Version, String> {
    let value: serde_json::Value = serde_json::from_slice(document)
        .map_err(|_| String::from("the newest-release document is not JSON"))?;
    value
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| String::from("the newest-release document names no tag"))?
        .parse()
}

/// The digest a sidecar holds: the bare lowercase SHA-256 the release
/// workflow writes, optionally followed by whitespace and a file name.
///
/// # Errors
///
/// When the first word is not 64 lowercase hex digits.
pub(super) fn parse_checksum(sidecar: &[u8]) -> Result<String, String> {
    let digest = std::str::from_utf8(sidecar)
        .ok()
        .and_then(|text| text.split_whitespace().next())
        .unwrap_or_default();
    if digest.len() == 64
        && digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        Ok(digest.to_owned())
    } else {
        Err(String::from("the checksum sidecar does not hold a SHA-256"))
    }
}

/// The npm package manifest that would own the executable at `path`: the
/// package installs it at `node_modules/@orbit-tools/scribe/binaries/scribe`,
/// with `package.json` two levels up. `None` when `path` is not laid out so.
#[must_use]
pub(super) fn npm_manifest(path: &Path) -> Option<std::path::PathBuf> {
    npm_layout(path).then(|| path.parent()?.parent().map(|dir| dir.join("package.json")))?
}

/// Whether the manifest `document` is the npm package scribe publishes.
#[must_use]
pub(super) fn is_npm_package(document: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(document)
        .ok()
        .is_some_and(|value| {
            value.get("name").and_then(serde_json::Value::as_str) == Some(NPM_PACKAGE)
        })
}

/// The release version the npm manifest `document` records, when it is
/// scribe's package.
#[must_use]
pub(super) fn npm_version(document: &[u8]) -> Option<Version> {
    let value = serde_json::from_slice::<serde_json::Value>(document).ok()?;
    if value.get("name").and_then(serde_json::Value::as_str) != Some(NPM_PACKAGE) {
        return None;
    }
    value.get("version")?.as_str()?.parse().ok()
}

/// Whether `path` is a test harness cargo built (`target/<profile>/deps/
/// <crate>-<16 hex digits>`): `update` never runs one as the new binary
/// (STD-03 R19).
#[must_use]
pub(super) fn is_test_harness(path: &Path) -> bool {
    let in_deps = path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|dir| dir == "deps");
    let hashed = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.rsplit_once('-'))
        .is_some_and(|(_, hash)| {
            hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
    in_deps && hashed
}

fn npm_layout(path: &Path) -> bool {
    let parts: Vec<_> = path
        .components()
        .rev()
        .take(5)
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts
        == [
            "scribe",
            "binaries",
            "scribe",
            "@orbit-tools",
            "node_modules",
        ]
}
