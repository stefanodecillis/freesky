//! What there is to get, and whether FreeSky's makers say so.

use std::collections::BTreeMap;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::{Engine, engine::general_purpose::STANDARD};
use freesky_api::config::UpdateChannel;
use semver::Version;
use serde::Deserialize;

/// The other half signs every release. `scripts/release/linux-feed.sh` reads this line.
const PUBLIC_KEY: &str = "j/lpUW55krIwlbJiwIHfB6kSaGt+F92DKomL6wzBiqs=";
const RELEASES: &str = "https://github.com/stefanodecillis/freesky/releases";
/// Many times what a version takes. More is a mistake.
const MOST_BYTES: u64 = 1 << 30;

/// Where new versions come from, and who has to have signed them.
#[derive(Debug, Clone)]
pub struct Source {
    pub stable: String,
    pub nightly: String,
    pub key: Vec<u8>,
}

impl Source {
    pub fn official() -> Self {
        Self {
            stable: format!("{RELEASES}/latest/download/latest-linux.json"),
            nightly: format!("{RELEASES}/download/nightly/latest-linux.json"),
            key: STANDARD.decode(PUBLIC_KEY).expect("the key is written in base64"),
        }
    }

    pub(crate) fn of(&self, channel: UpdateChannel) -> &str {
        match channel {
            UpdateChannel::Stable => &self.stable,
            UpdateChannel::Nightly => &self.nightly,
        }
    }
}

/// What has changed in a version.
pub fn notes_of(version: &Version) -> String {
    format!("{RELEASES}/tag/v{version}")
}

/// One version, for this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    pub version: Version,
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Somebody else has written it, or it was damaged on the way.
    Signature,
    /// It is signed, and yet nothing can be made of it.
    Nonsense,
    /// There is none for this kind of processor.
    NoBuild,
}

#[derive(Deserialize)]
struct Feed {
    version: Version,
    channel: UpdateChannel,
    files: BTreeMap<String, File>,
}

#[derive(Deserialize)]
struct File {
    url: String,
    sha256: String,
    size: u64,
}

/// `Ok(None)` if there is nothing newer than `running`. An old feed keeps its signature for ever, so what it
/// offers must never be a way back.
pub(crate) fn read(
    feed: &[u8],
    signature: &[u8],
    source: &Source,
    channel: UpdateChannel,
    running: &Version,
) -> Result<Option<Release>, Refusal> {
    let signature = STANDARD.decode(signature.trim_ascii()).map_err(|_| Refusal::Signature)?;
    UnparsedPublicKey::new(&ED25519, &source.key).verify(feed, &signature).map_err(|_| Refusal::Signature)?;
    let feed: Feed = serde_json::from_slice(feed).map_err(|_| Refusal::Nonsense)?;
    let is_newer = feed.version.cmp_precedence(running).is_gt();
    // The feed of the nights may stand where the other one should. Whoever follows them gets the finished ones, too.
    let is_stable = feed.channel == UpdateChannel::Stable && feed.version.pre.is_empty();
    let is_wanted = channel == UpdateChannel::Nightly || is_stable;
    if !is_newer || !is_wanted {
        return Ok(None);
    }
    let file = feed.files.get(std::env::consts::ARCH).ok_or(Refusal::NoBuild)?;
    let is_hash = file.sha256.len() == 64 && file.sha256.bytes().all(|c| c.is_ascii_hexdigit());
    let is_possible = is_hash && (1..=MOST_BYTES).contains(&file.size);
    let is_open = |url: &str| !url.starts_with("https://") && source.stable.starts_with("https://");
    if !is_possible || is_open(&file.url) {
        return Err(Refusal::Nonsense);
    }
    Ok(Some(Release {
        version: feed.version,
        url: file.url.clone(),
        sha256: file.sha256.to_ascii_lowercase(),
        bytes: file.size,
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    use super::*;

    /// Made up for the tests, like everything it signs.
    pub fn pair(seed: u8) -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
    }

    pub fn source(address: &str, seed: u8) -> Source {
        let url = |name| format!("{address}/{name}/latest-linux.json");
        Source { stable: url("stable"), nightly: url("nightly"), key: pair(seed).public_key().as_ref().to_vec() }
    }

    pub fn sign(feed: &[u8], seed: u8) -> Vec<u8> {
        STANDARD.encode(pair(seed).sign(feed)).into_bytes()
    }

    pub fn feed(version: &str, url: &str, sha256: &str, size: u64) -> Vec<u8> {
        let channel = if version.contains('-') { "nightly" } else { "stable" };
        let arch = std::env::consts::ARCH;
        format!(
            r#"{{"version":"{version}","channel":"{channel}","notes":"https://example.org/{version}",
                "files":{{"{arch}":{{"url":"{url}","sha256":"{sha256}","size":{size}}}}},"later":"unknown"}}"#
        )
        .into_bytes()
    }

    const HASH: &str = "959646DE88d43100a82459da1c0c9d3a2b1a7536b54338b9c4fc9535bdb30970";

    fn offered(version: &str, channel: UpdateChannel, running: &str) -> Option<String> {
        let feed = feed(version, "https://example.org/a.tar.gz", HASH, 5);
        let read = read(&feed, &sign(&feed, 1), &source("https://example.org", 1), channel, &running.parse().unwrap());
        read.unwrap().map(|release| release.version.to_string())
    }

    #[test]
    fn only_what_is_newer_is_offered() {
        use UpdateChannel::{Nightly, Stable};
        for (version, channel, running, is_offered) in [
            ("0.1.1", Stable, "0.1.0", true),
            ("0.10.0", Stable, "0.9.9", true),
            ("0.1.0", Stable, "0.1.0", false),
            ("0.1.0", Stable, "0.1.1", false),
            ("0.1.0+rebuilt", Stable, "0.1.0", false),
            ("0.1.1-nightly.20261231.12", Nightly, "0.1.0", true),
            ("0.1.1-nightly.20261231.12", Nightly, "0.1.1-nightly.20261231.9", true),
            ("0.1.1-nightly.20261231.12", Nightly, "0.1.1-nightly.20270101.1", false),
            ("0.1.1-nightly.20261231.12", Nightly, "0.1.1", false),
            // From the nights back to what is finished, once that is newer.
            ("0.1.1", Stable, "0.1.1-nightly.20261231.12", true),
            ("0.1.1", Nightly, "0.1.1-nightly.20261231.12", true),
            ("0.1.0", Stable, "0.1.1-nightly.20261231.12", false),
            // Not what was chosen, even with a good signature.
            ("0.1.1-nightly.20261231.12", Stable, "0.1.0", false),
        ] {
            let found = offered(version, channel, running);
            assert_eq!(found, is_offered.then(|| version.to_string()), "{version} for {running} on {channel:?}");
        }
    }

    #[test]
    fn nobody_else_can_offer_anything() {
        let (feed, running) = (feed("9.0.0", "https://example.org/a.tar.gz", HASH, 5), Version::new(0, 1, 0));
        let from = source("https://example.org", 1);
        let read = |feed: &[u8], signature: &[u8]| read(feed, signature, &from, UpdateChannel::Stable, &running);
        let signature = sign(&feed, 1);
        assert!(read(&feed, &signature).unwrap().is_some());
        assert!(read(&feed, &[&signature, b"\n".as_slice()].concat()).unwrap().is_some(), "a line may end");
        assert_eq!(read(&feed, &sign(&feed, 2)), Err(Refusal::Signature), "another key");
        assert_eq!(read(&[&feed, b" ".as_slice()].concat(), &signature), Err(Refusal::Signature), "one byte more");
        for signature in [b"".as_slice(), b"<html>", b"AAAA", &[0xff; 64]] {
            assert_eq!(read(&feed, signature), Err(Refusal::Signature));
        }
    }

    #[test]
    fn a_feed_that_makes_no_sense_is_refused() {
        let from = source("https://example.org", 1);
        let running = Version::new(0, 1, 0);
        let refused = |feed: Vec<u8>| {
            read(&feed, &sign(&feed, 1), &from, UpdateChannel::Stable, &running).expect_err("it was taken")
        };
        let good = "https://example.org/a.tar.gz";
        assert_eq!(refused(b"{}".to_vec()), Refusal::Nonsense);
        assert_eq!(refused(feed("../../evil", good, HASH, 5)), Refusal::Nonsense);
        assert_eq!(refused(feed("9.0.0", good, "abc", 5)), Refusal::Nonsense);
        assert_eq!(refused(feed("9.0.0", good, HASH, 0)), Refusal::Nonsense);
        assert_eq!(refused(feed("9.0.0", good, HASH, u64::MAX)), Refusal::Nonsense);
        assert_eq!(refused(feed("9.0.0", "http://example.org/a.tar.gz", HASH, 5)), Refusal::Nonsense);
        let other = |from: &str, to: &str| {
            String::from_utf8(feed("9.0.0", good, HASH, 5)).unwrap().replace(from, to).into_bytes()
        };
        assert_eq!(refused(other("\"channel\":\"stable\",", "")), Refusal::Nonsense);
        assert_eq!(refused(other("\"stable\"", "\"preview\"")), Refusal::Nonsense);
        let mislabelled = other("\"stable\"", "\"nightly\"");
        let read = |channel| read(&mislabelled, &sign(&mislabelled, 1), &from, channel, &running).unwrap().is_some();
        assert_eq!((read(UpdateChannel::Stable), read(UpdateChannel::Nightly)), (false, true));
        let elsewhere = String::from_utf8(feed("9.0.0", good, HASH, 5)).unwrap();
        let elsewhere = elsewhere.replace(std::env::consts::ARCH, "riscv64").into_bytes();
        assert_eq!(refused(elsewhere), Refusal::NoBuild);
    }

    #[test]
    fn the_real_source_is_what_the_releases_are_called() {
        let source = Source::official();
        assert_eq!(source.key.len(), 32);
        let releases = "https://github.com/stefanodecillis/freesky/releases";
        assert_eq!(source.of(UpdateChannel::Stable), format!("{releases}/latest/download/latest-linux.json"));
        assert_eq!(source.of(UpdateChannel::Nightly), format!("{releases}/download/nightly/latest-linux.json"));
        assert_eq!(notes_of(&Version::new(0, 1, 2)), format!("{releases}/tag/v0.1.2"));
        assert_eq!(
            notes_of(&"0.1.3-nightly.20261231.12".parse().unwrap()),
            format!("{releases}/tag/v0.1.3-nightly.20261231.12")
        );
    }
}
