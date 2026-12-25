//! "Wait for manual resume" is stored as nothing at all, and nothing means three seconds.

mod common;

use common::*;
use freesky_api::{Command, Config, Event};

async fn settings(rig: &mut Rig, wanted: impl Fn(&Config) -> bool) -> Config {
    rig.until("the settings", |e| match e {
        Event::ConfigChanged { config } if wanted(config) => Some((**config).clone()),
        _ => None,
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn the_agent_still_waits_for_resume_after_a_restart() {
    let mut rig = Rig::new([]);
    let mut patient = config();
    patient.control.resume_after_secs = None;
    rig.core.send(Command::SetConfig { config: Box::new(patient) });
    settings(&mut rig, |c| c.control.resume_after_secs.is_none()).await;

    let Rig { core, dir, .. } = rig;
    drop(core);
    let mut again = Rig::in_dir(dir, []);
    let loaded = settings(&mut again, |_| true).await;
    assert_eq!(loaded.control.resume_after_secs, None, "it goes on by itself although the user chose otherwise");
}
