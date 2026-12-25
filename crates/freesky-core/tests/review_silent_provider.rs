//! Promise: a slow or broken provider leaves the user with a clear message.

mod common;

use std::time::Duration;

use common::*;
use freesky_api::Event;
use tokio::time::{Instant, timeout};

/// It accepts the request and never answers. Every silence is waited out six times.
#[tokio::test(start_paused = true)]
async fn a_provider_that_never_answers_is_reported_within_two_minutes() {
    let mut rig = Rig::new((0..7).map(|_| vec![Say::Hang]));
    rig.begin("go");
    let begun = Instant::now();
    loop {
        match timeout(Duration::from_secs(3600), rig.events.recv()).await.expect("never reported") {
            Some(Event::Problem { .. }) => break,
            Some(_) => {}
            None => panic!("the core ended"),
        }
    }
    let waited = begun.elapsed().as_secs();
    assert!(waited <= 120, "the panel said \"Working\" for {waited} s before the first message");
}
