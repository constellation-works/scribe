//! The release rules: versions, sidecars, URLs and npm ownership.

use std::path::Path;

use super::signing::{TEST_SIGNING_PUB, sign_checksums};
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

#[test]
fn checksums_urls_name_the_tag_and_signed_list() {
    let version: Version = "0.3.0".parse().unwrap_or_else(|entry| panic!("{entry}"));
    let (checksums, signature) = checksums_urls(version);
    assert_eq!(
        checksums,
        "https://github.com/constellation-works/scribe/releases/download/v0.3.0/scribe-checksums.txt"
    );
    assert_eq!(signature, format!("{checksums}.sig"));
}

#[test]
fn checksum_for_asset_requires_one_exact_name() {
    let digest = "b".repeat(64);
    let manifest = format!("{digest}  scribe-x86_64-unknown-linux-gnu\n").into_bytes();
    assert_eq!(
        checksum_for_asset(&manifest, "scribe-x86_64-unknown-linux-gnu"),
        Ok(digest.clone())
    );
    for asset in ["scribe-y", "scribe-npm-1.2.3.tgz"] {
        let row = format!("{digest}  {asset}\n");
        for invalid in [
            String::new(),
            format!("{row}{row}"),
            format!("{digest}  dist/{asset}\n"),
            format!("{row}{digest} *./{asset}\n"),
            format!("{digest}  {asset} extra\n"),
        ] {
            assert!(checksum_for_asset(invalid.as_bytes(), asset).is_err());
        }
    }
}

#[test]
fn checksum_for_asset_rejects_a_second_row_for_the_asset() {
    let first = "a".repeat(64);
    let second = "b".repeat(64);
    let other = "c".repeat(64);
    // A unique row among others is still accepted.
    let unique = format!("{other}  scribe-z\n{first}  scribe-y\n").into_bytes();
    assert_eq!(checksum_for_asset(&unique, "scribe-y"), Ok(first.clone()));
    // Matching and conflicting duplicates, and names that normalize alike.
    for rows in [
        format!("{first}  scribe-y\n{first}  scribe-y\n"),
        format!("{first}  scribe-y\n{second}  scribe-y\n"),
        format!("{first}  scribe-y\n{first} *./dist/scribe-y\n"),
        format!("{first}  scribe-y\n{second}  ./scribe-y\n"),
    ] {
        let error = checksum_for_asset(rows.as_bytes(), "scribe-y")
            .err()
            .unwrap_or_else(|| panic!("accepted {rows:?}"));
        assert!(error.contains("more than one checksum"), "{error}");
    }
}

#[test]
fn checksum_for_asset_reads_an_unterminated_last_row() {
    let first = "a".repeat(64);
    let second = "b".repeat(64);
    let sole = format!("{first}  scribe-y");
    assert_eq!(
        checksum_for_asset(sole.as_bytes(), "scribe-y"),
        Ok(first.clone())
    );
    let duplicate = format!("{first}  scribe-y\n{second}  scribe-y");
    let error = checksum_for_asset(duplicate.as_bytes(), "scribe-y")
        .err()
        .unwrap_or_else(|| panic!("accepted {duplicate:?}"));
    assert!(error.contains("more than one checksum"), "{error}");
}

#[test]
fn checksum_for_asset_refuses_a_list_with_a_carriage_return() {
    let digest = "a".repeat(64);
    // `install.sh` cannot split on a carriage return, so neither verifier
    // accepts one: a CRLF list, a lone `\r` row and a bare `\r` all refuse.
    for list in [
        format!("{digest}  scribe-y\r\n"),
        format!("{digest}  scribe-y\r\n{digest}  scribe-y\r\n"),
        format!("{digest}  scribe-y\n{digest}  scribe-y\r"),
        format!("{digest}  scribe-y\n\r\n"),
    ] {
        let error = checksum_for_asset(list.as_bytes(), "scribe-y")
            .err()
            .unwrap_or_else(|| panic!("accepted {list:?}"));
        assert!(error.contains("carriage return"), "{error}");
    }
}

#[test]
fn checksum_for_asset_splits_fields_on_spaces_and_tabs_only() {
    let digest = "a".repeat(64);
    // A tab separates fields, so it cannot hide a second row for the asset,
    // but an entry written with one is refused.
    let tabbed = format!("{digest}\tscribe-y\n");
    assert!(checksum_for_asset(tabbed.as_bytes(), "scribe-y").is_err());
    let duplicate = format!("{digest}  scribe-y\n{tabbed}");
    let error = checksum_for_asset(duplicate.as_bytes(), "scribe-y")
        .err()
        .unwrap_or_else(|| panic!("accepted {duplicate:?}"));
    assert!(error.contains("more than one checksum"), "{error}");
    // A no-break space is part of the name, as it is for the shell `read`.
    let nbsp = format!("{digest}\u{a0}scribe-y\n");
    assert!(checksum_for_asset(nbsp.as_bytes(), "scribe-y").is_err());
    let suffixed = format!("{digest}  scribe-y\u{a0}\n");
    assert!(checksum_for_asset(suffixed.as_bytes(), "scribe-y").is_err());
}

#[test]
fn a_signature_verifies_only_over_its_own_list_and_key() {
    let manifest = b"abc  scribe-x\n";
    let signature = sign_checksums(manifest);
    assert_eq!(
        verify_checksum_signature_with_key(manifest, &signature, TEST_SIGNING_PUB),
        Ok(())
    );
    assert!(
        verify_checksum_signature_with_key(b"tampered\n", &signature, TEST_SIGNING_PUB).is_err()
    );
    assert!(verify_checksum_signature_with_key(manifest, &signature, RELEASE_SIGNING_PUB).is_err());
    assert!(verify_checksum_signature(manifest, &signature).is_err());
}

#[test]
fn the_trusted_key_is_the_committed_public_key() {
    assert!(RELEASE_SIGNING_PUB.starts_with("-----BEGIN PUBLIC KEY-----"));
    assert_eq!(RELEASE_KEY_ID, "scribe-release-key-2");
    assert_eq!(CHECKSUMS_FILE, "scribe-checksums.txt");
    assert_eq!(CHECKSUMS_SIGNATURE_FILE, "scribe-checksums.txt.sig");
}
