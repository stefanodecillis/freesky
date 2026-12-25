//! The promise that matters most: once the desktop has been taken away from the
//! agent, no further input begins, and nothing stays held down.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{Command, Event, SessionState, platform::HumanActivity};
use serde_json::json;

/// Small, seeded, and good enough to shuffle a schedule.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below
    }
}

fn busy_reply(dice: &mut Dice) -> Vec<Say> {
    let mut reply = Vec::new();
    for _ in 0..40 {
        reply.push(match dice.roll(6) {
            0 => type_text(
                "a longer text, typed one character at a time, e\u{301}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
            ),
            1 => Say::Call("drag", json!({"from_x": 5, "from_y": 5, "to_x": 600, "to_y": 300})),
            2 => Say::Call("press_keys", json!({"keys": ["ctrl", "shift", "x"]})),
            3 => Say::Call("click", json!({"x": 50, "y": 60, "modifiers": ["shift"]})),
            4 => Say::Call("scroll", json!({"x": 50, "y": 60, "direction": "down", "amount": 9})),
            _ => Say::Pause(dice.roll(3)),
        });
    }
    reply
}

async fn random_interruptions(seed: u64) {
    const ROUNDS: usize = 30;
    let mut dice = Dice(seed);
    let mut rig = Rig::new([]);
    let mut acted = 0;
    for round in 0..ROUNDS {
        let how = dice.roll(5);
        let mut reply = busy_reply(&mut dice);
        if how == 4 {
            // Ends in a question, with more steps already queued behind it.
            reply.truncate(dice.roll(6) as usize);
            reply.push(Say::Call("click", json!({"x": 9, "y": 9, "risk": "purchase"})));
            reply.extend(busy_reply(&mut dice));
        }
        reply.push(Say::Hang);
        rig.models.script.lock().unwrap().push_back(reply);
        // A takeover only counts after the grace period, so there the work has to last longer.
        rig.desktop.input_us.store(if how == 3 { 700 } else { [0, 0, 50, 700][dice.roll(4) as usize] }, SeqCst);
        rig.begin("work");
        rig.state(SessionState::Executing).await;
        if how != 4 {
            rig.eventually("the agent acts", |r| !r.desktop.inputs.lock().unwrap().is_empty()).await;
            // Mostly in the thick of it, and now and then while it waits for the screen to settle.
            let within = if dice.roll(3) == 0 { 900_000 } else { 6_000 };
            tokio::time::sleep(Duration::from_micros(dice.roll(within))).await;
        }

        let (core, desktop) = (rig.core.clone(), rig.desktop.clone());
        let forbid = move |stop: fn(&freesky_core::CoreHandle)| {
            std::thread::spawn(move || {
                stop(&core);
                desktop.forbidden.store(true, SeqCst);
            })
        };
        match how {
            // From a foreign thread, as a shortcut handler would.
            0 => drop(forbid(|core| core.emergency_stop()).join()),
            1 => drop(forbid(|core| core.send(Command::Stop)).join()),
            2 => {
                rig.desktop.human.send(HumanActivity::EmergencyStop).unwrap();
                rig.state(SessionState::Idle).await;
                rig.desktop.forbidden.store(true, SeqCst);
            }
            3 => {
                tokio::time::sleep(Duration::from_millis(410)).await;
                rig.desktop.human.send(HumanActivity::Pointer).unwrap();
                rig.state(SessionState::HumanControl).await;
                rig.desktop.forbidden.store(true, SeqCst);
            }
            _ => {
                rig.confirmation().await;
                rig.desktop.forbidden.store(true, SeqCst);
            }
        }
        let begun = rig.desktop.started.load(SeqCst);
        // A call that had begun may still take its time, and is let go of afterwards.
        rig.eventually("everything is released", |r| {
            r.desktop.inputs.lock().unwrap().len() == begun as usize && r.desktop.held.lock().unwrap().is_empty()
        })
        .await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(rig.desktop.offences.load(SeqCst), 0, "seed {seed}, round {round}, way {how}");
        assert_eq!(rig.desktop.started.load(SeqCst), begun, "seed {seed}, round {round}, way {how}");
        assert_eq!(*rig.desktop.held.lock().unwrap(), [""; 0], "seed {seed}, round {round}, way {how}");
        acted += begun as usize;

        rig.core.emergency_stop();
        if how > 2 {
            rig.state(SessionState::Idle).await;
        }
        rig.eventually("capture ends", |r| !r.desktop.capturing.load(SeqCst)).await;
        rig.desktop.inputs.lock().unwrap().clear();
        rig.desktop.started.store(0, SeqCst);
        while let Ok(event) = rig.events.try_recv() {
            rig.seen.push(event);
        }
        rig.seen.clear();
        rig.desktop.forbidden.store(false, SeqCst);
    }
    eprintln!("seed {seed}: {acted} inputs");
    assert!(acted > ROUNDS * 10, "too little happened to prove anything: {acted}");
}

macro_rules! seeds {
    ($($name:ident: $seed:expr,)*) => {$(
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            random_interruptions($seed).await;
        }
    )*};
}

// Separate tests, so that they run side by side.
seeds! {
    nothing_begins_after_the_gate_closes_1: 0x9E37_79B9_7F4A_7C15,
    nothing_begins_after_the_gate_closes_2: 0xD1B5_4A32_D192_ED03,
    nothing_begins_after_the_gate_closes_3: 0x94D0_49BB_1331_11EB,
    nothing_begins_after_the_gate_closes_4: 0xBF58_476D_1CE4_E5B9,
    nothing_begins_after_the_gate_closes_5: 0x2545_F491_4F6C_DD1D,
    nothing_begins_after_the_gate_closes_6: 0xA076_1D64_78BD_642F,
}

#[tokio::test(start_paused = true)]
async fn a_stop_in_the_middle_of_a_drag_lets_go_of_the_button() {
    let mut config = config();
    config.control.action_speed = freesky_api::config::ActionSpeed::Deliberate;
    let drag = Say::Call("drag", json!({"from_x": 5, "from_y": 5, "to_x": 600, "to_y": 300}));
    let mut rig = Rig::with(config, [vec![drag, Say::Hang]]);
    rig.begin("drag it");
    rig.eventually("the button is down", |r| !r.desktop.held.lock().unwrap().is_empty()).await;
    rig.core.emergency_stop();
    let count = rig.desktop.inputs().len();
    rig.state(SessionState::Idle).await;
    rig.eventually("it is released", |r| r.desktop.held.lock().unwrap().is_empty()).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(rig.desktop.inputs().len(), count);
    let outcome = rig.seen.iter().any(|e| matches!(e, Event::ActionFinished { .. }));
    assert!(!outcome || rig.desktop.releases.load(SeqCst) > 0);
}

#[tokio::test(start_paused = true)]
async fn instructions_queued_before_a_stop_do_not_run_after_it() {
    let mut rig = Rig::new([vec![type_text("no"), Say::Hang]]);
    rig.core.send(Command::Activate);
    rig.instruct("too late");
    rig.core.emergency_stop();
    rig.state(SessionState::Listening).await;
    rig.state(SessionState::Idle).await;
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert!(rig.desktop.inputs().is_empty());
}
