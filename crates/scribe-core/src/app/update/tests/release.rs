//! The release rules: versions, sidecars, URLs and npm ownership.

use std::path::Path;

use crate::app::update::release::*;

#[test]
fn versions_parse_with_or_without_v_and_order_numerically() {
    let other_version: Version = "0.9.0".parse().unwrap_or_else(|entry| panic!("{entry}"));
    let version: Version = "v0.10.0".parse().unwrap_or_else(|entry| panic!("{entry}"));
    assert!(other_version < version);
    assert_eq!(version.to_string(), "0.10.0");
    assert_eq!(version.tag(), "v0.10.0");
    for bad in [
        "",
        "1.2",
        "1.2.3.4",
        "01.2.3",
        "1.2.3-rc.1",
        "v",
        "a.b.c",
        "1..3",
    ] {
        assert!(bad.parse::<Version>().is_err(), "{bad:?} parsed");
    }
}

#[test]
fn latest_reads_tag_name() {
    assert_eq!(
        parse_latest(br#"{"tag_name":"v1.2.3","name":"Scribe v1.2.3"}"#),
        "1.2.3".parse()
    );
    assert!(parse_latest(b"{}").is_err());
    assert!(parse_latest(b"<html>").is_err());
    assert!(parse_latest(br#"{"tag_name":"nightly"}"#).is_err());
}

#[test]
fn checksum_takes_the_bare_digest_or_a_named_line() {
    let digest = "a".repeat(64);
    assert_eq!(
        parse_checksum(format!("{digest}\n").as_bytes()),
        Ok(digest.clone())
    );
    assert_eq!(
        parse_checksum(format!("{digest}  scribe-x\n").as_bytes()),
        Ok(digest)
    );
    assert!(parse_checksum("A".repeat(64).as_bytes()).is_err());
    assert!(parse_checksum(b"abc").is_err());
    assert!(parse_checksum(b"").is_err());
}

#[test]
fn npm_ownership_needs_the_package_layout_and_manifest() {
    assert_eq!(
        npm_manifest(Path::new(
            "/usr/lib/node_modules/@orbit-tools/scribe/binaries/scribe"
        )),
        Some(Path::new("/usr/lib/node_modules/@orbit-tools/scribe/package.json").to_path_buf())
    );
    assert_eq!(npm_manifest(Path::new("/home/u/.cargo/bin/scribe")), None);
    assert_eq!(
        npm_manifest(Path::new(
            "/usr/lib/node_modules/@other/scribe/binaries/scribe"
        )),
        None
    );
    assert!(is_npm_package(
        br#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#
    ));
    assert!(!is_npm_package(br#"{"name":"scribe"}"#));
    assert!(!is_npm_package(b"not json"));
}

#[test]
fn a_cargo_test_harness_is_recognised() {
    assert!(is_test_harness(Path::new(
        "/w/target/debug/deps/scribe_core-0123456789abcdef"
    )));
    assert!(!is_test_harness(Path::new("/w/target/debug/scribe")));
    assert!(!is_test_harness(Path::new(
        "/w/target/debug/deps/libfoo.rlib"
    )));
    assert!(!is_test_harness(Path::new("/home/u/.cargo/bin/scribe")));
}

#[test]
fn asset_urls_name_the_tag_and_target() {
    let version: Version = "0.3.0".parse().unwrap_or_else(|entry| panic!("{entry}"));
    let (binary, sidecar) = asset_urls(version, "x86_64-apple-darwin");
    assert_eq!(
        binary,
        "https://github.com/constellation-works/scribe/releases/download/v0.3.0/scribe-x86_64-apple-darwin"
    );
    assert_eq!(sidecar, format!("{binary}.sha256"));
}

#[test]
fn the_npm_version_is_read_only_from_scribes_manifest() {
    assert_eq!(
        npm_version(br#"{"name":"@orbit-tools/scribe","version":"0.4.0"}"#),
        "0.4.0".parse().ok()
    );
    assert_eq!(npm_version(br#"{"name":"other","version":"0.4.0"}"#), None);
    assert_eq!(npm_version(br#"{"name":"@orbit-tools/scribe"}"#), None);
}
