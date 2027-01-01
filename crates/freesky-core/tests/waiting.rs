//! A wait ends as soon as what it is for is there, as far as the screen shows it, and not before.

mod common;

use std::{sync::Arc, sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{Action, Command, Event, Rect, SessionState, protocol::ActionOutcome};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

/// The menu bar is the first row of tiles, 0 to 19.
const SPINNER: [usize; 4] = [105, 106, 125, 126];
const CARET: [usize; 1] = [150];
const PAGE: std::ops::Range<usize> = 40..200;

fn wait(arguments: Value) -> Say {
    Say::Call("wait", arguments)
}

async fn every(ms: u64, times: u64, mut step: impl FnMut()) {
    for _ in 0..times {
        sleep(Duration::from_millis(ms)).await;
        step();
    }
}

/// How long a wait took on a screen on which this happens meanwhile, and what the model heard of it.
async fn waited<F: Future<Output = ()> + Send + 'static>(
    mut rig: Rig,
    happens: impl FnOnce(Arc<Desktop>) -> F,
) -> (Duration, String, Rig) {
    rig.begin("open the page");
    let is_wait = |e: &Event| matches!(e, Event::ActionStarted { action: Action::Wait { .. }, .. }).then_some(());
    rig.until("the wait", is_wait).await;
    let begun = Instant::now();
    let screen = tokio::spawn(happens(rig.desktop.clone()));
    rig.until("its end", |e| matches!(e, Event::ActionFinished { .. }).then_some(())).await;
    let took = begun.elapsed();
    screen.abort();
    rig.finished().await;
    let told = rig.told();
    (took, told, rig)
}

fn waits(ms: u64) -> Rig {
    Rig::new([vec![wait(json!({ "ms": ms }))], vec![finish()]])
}

fn between(took: Duration, from: u64, to: u64) -> bool {
    (Duration::from_millis(from)..=Duration::from_millis(to)).contains(&took)
}

#[tokio::test(start_paused = true)]
async fn a_wait_ends_once_the_page_is_there_and_the_loading_sign_is_gone() {
    // The sign turns from 0.3 s to 3.3 s. The page draws its frame early, and everything else at 3 s.
    let (took, told, rig) = waited(waits(10_000), |desktop| async move {
        sleep(Duration::from_millis(300)).await;
        desktop.mark(PAGE);
        let mut n = 0;
        every(50, 60, || {
            n += 1;
            desktop.mark(SPINNER);
            if n == 54 {
                desktop.mark(PAGE);
            }
        })
        .await;
        sleep(Duration::from_secs(60)).await;
    })
    .await;
    assert!(between(took, 4750, 4900), "{took:?}");
    assert!(told.contains("Done.") && !told.contains("Done after"), "or it would name longer times later: {told}");
    assert!(!rig.desktop.capturing.load(SeqCst));
}

#[tokio::test(start_paused = true)]
async fn a_page_that_goes_on_after_a_good_second_is_not_done_before() {
    // First the frame, and then what belongs in it.
    let (took, _, _) = waited(waits(10_000), |desktop| async move {
        every(1250, 2, || desktop.mark(PAGE)).await;
        sleep(Duration::from_secs(60)).await;
    })
    .await;
    assert!(between(took, 3950, 4250), "{took:?}");
}

/// The old page has gone, and the new one is not there yet.
#[tokio::test(start_paused = true)]
async fn an_empty_page_is_not_the_one_that_is_waited_for() {
    let (took, _, _) = waited(waits(10_000), |desktop| async move {
        sleep(Duration::from_millis(300)).await;
        desktop.empty(PAGE);
        sleep(Duration::from_millis(4000)).await;
        desktop.mark(PAGE);
        sleep(Duration::from_secs(60)).await;
    })
    .await;
    assert!(between(took, 5750, 6050), "{took:?}");
}

/// It blinks for as long as the page is there.
#[tokio::test(start_paused = true)]
async fn a_caret_on_the_new_page_does_not_hold_the_wait() {
    let (took, _, _) = waited(waits(10_000), |desktop| async move {
        sleep(Duration::from_millis(500)).await;
        desktop.mark(PAGE);
        every(530, 100, || desktop.mark(CARET)).await;
    })
    .await;
    assert!(between(took, 1950, 2100), "{took:?}");
}

/// A second after a page is there, the browser may put another sign on its button for loading it again.
#[tokio::test(start_paused = true)]
async fn a_button_that_changes_does_not_hold_the_wait() {
    let (took, _, _) = waited(waits(10_000), |desktop| async move {
        sleep(Duration::from_millis(500)).await;
        desktop.mark(PAGE);
        sleep(Duration::from_millis(1200)).await;
        every(33, 9, || desktop.mark([42, 43, 62, 63])).await;
        sleep(Duration::from_secs(60)).await;
    })
    .await;
    assert!(between(took, 1950, 2100), "{took:?}");
}

/// How busy the computer is, for instance, every second anew.
#[tokio::test(start_paused = true)]
async fn what_the_menu_bar_shows_does_not_hold_the_wait() {
    let (took, _, _) = waited(waits(10_000), |desktop| async move {
        sleep(Duration::from_millis(500)).await;
        desktop.mark(PAGE);
        every(1100, 100, || desktop.mark([15, 16])).await;
    })
    .await;
    assert!(between(took, 1950, 2300), "{took:?}");
}

/// It was quiet before, too, and the model waits all the same.
#[tokio::test(start_paused = true)]
async fn a_still_screen_ends_no_wait() {
    let (took, _, _) = waited(waits(6000), |_| async {}).await;
    assert!(between(took, 5990, 6100), "{took:?}");
}

#[tokio::test(start_paused = true)]
async fn a_text_that_is_being_written_is_waited_for() {
    let (took, _, _) = waited(waits(10_000), |desktop| async move {
        let mut tile = 40;
        every(120, 30, || {
            desktop.mark([tile]);
            tile += 1;
        })
        .await;
        sleep(Duration::from_secs(60)).await;
    })
    .await;
    assert!(between(took, 5050, 5350), "{took:?}");
}

/// None of this says that something has come, and the last two say that it is still coming.
#[tokio::test(start_paused = true)]
async fn what_always_moves_ends_no_wait() {
    type Moves = fn(Arc<Desktop>, u64);
    let moves: [(&str, u64, Moves); 5] = [
        ("a caret", 530, |desktop, _| desktop.mark(CARET)),
        ("a clock in the menu bar", 1000, |desktop, _| desktop.mark([17, 18, 19])),
        ("a clock on the page", 1000, |desktop, _| desktop.mark([88, 89])),
        ("a loading sign", 50, |desktop, _| desktop.mark(SPINNER)),
        ("a film", 40, |desktop, n| desktop.mark(if n == 0 { PAGE } else { 60..140 })),
    ];
    for (what, ms, step) in moves {
        let (took, _, _) = waited(waits(8000), move |desktop| async move {
            let mut n = 0;
            every(ms, 1000, || {
                step(desktop.clone(), n);
                n += 1;
            })
            .await;
        })
        .await;
        assert!(between(took, 7990, 8100), "{what}: {took:?}");
    }
}

/// An icon in the menu bar that turns for a while, or a button that does.
#[tokio::test(start_paused = true)]
async fn something_that_has_stopped_moving_is_no_page_either() {
    for tiles in [vec![17, 18], SPINNER.to_vec()] {
        let (took, _, _) = waited(waits(6000), move |desktop| async move {
            every(50, 30, || desktop.mark(tiles.clone())).await;
            sleep(Duration::from_secs(60)).await;
        })
        .await;
        assert!(between(took, 5990, 6100), "{took:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_film_on_the_other_display_does_not_hold_the_wait() {
    for film in [2, 1] {
        let rig = waits(6000);
        rig.desktop.displays.lock().unwrap().push(display(2, 640.0));
        let (took, _, _) = waited(rig, move |desktop| async move {
            sleep(Duration::from_millis(500)).await;
            desktop.mark(PAGE);
            every(40, 1000, || desktop.mark_on(film, 60..140)).await;
        })
        .await;
        let expected = if film == 2 { 1950..2300 } else { 5990..6100 };
        assert!(between(took, expected.start, expected.end), "{film}: {took:?}");
    }
}

/// What came while nobody could look counts from when somebody can.
#[tokio::test(start_paused = true)]
async fn an_excluded_application_in_front_is_waited_for_too() {
    let rig = waits(9000);
    rig.desktop.capabilities.lock().unwrap().excludes_apps = false;
    let (took, _, _) = waited(rig, |desktop| async move {
        sleep(Duration::from_millis(1000)).await;
        *desktop.window.lock().unwrap() = Some(window("com.bitwarden.desktop"));
        sleep(Duration::from_millis(3000)).await;
        desktop.mark(PAGE);
        *desktop.window.lock().unwrap() = Some(window("org.example.Editor"));
        sleep(Duration::from_secs(60)).await;
    })
    .await;
    assert!(between(took, 5450, 6000), "{took:?}");
}

/// Where the pictures show our own windows, what happens there is not what the model waits for.
#[tokio::test(start_paused = true)]
async fn our_own_bar_and_what_moves_above_it_are_no_page() {
    // The bar covers four tiles of the fifth row, and the animation moves above it.
    let bar = Rect::new(256.0, 130.0, 128.0, 30.0);
    let moving = || [48, 49, 50, 51, 68, 69, 70, 71, 88, 89, 90, 91];
    for shown in [true, false] {
        let rig = waits(6000);
        rig.desktop.capabilities.lock().unwrap().hides_own_windows = !shown;
        rig.core.send(Command::SetOwnWindows { rects: vec![bar] });
        let (took, _, _) = waited(rig, move |desktop| async move {
            sleep(Duration::from_millis(500)).await;
            desktop.mark(PAGE);
            every(50, 1000, || desktop.mark(moving())).await;
        })
        .await;
        // Where they are not shown, something else of the page moves there.
        let expected = if shown { 1950..2300 } else { 5990..6100 };
        assert!(between(took, expected.start, expected.end), "{shown}: {took:?}");
    }
}

/// The model has thought for a while, and the page came meanwhile.
#[tokio::test(start_paused = true)]
async fn what_came_while_the_model_was_thinking_counts() {
    let mut rig = Rig::new([vec![Say::Pause(4000), wait(json!({"ms": 8000}))], vec![finish()]]);
    rig.begin("open the page");
    rig.eventually("a request", |r| r.requests() == 1 && !r.desktop.capturing.load(SeqCst)).await;
    sleep(Duration::from_secs(2)).await;
    rig.desktop.mark(PAGE);
    let is_wait = |e: &Event| matches!(e, Event::ActionStarted { action: Action::Wait { .. }, .. }).then_some(());
    rig.until("the wait", is_wait).await;
    let begun = Instant::now();
    rig.until("its end", |e| matches!(e, Event::ActionFinished { .. }).then_some(())).await;
    assert!(between(begun.elapsed(), 1500, 1750), "{:?}", begun.elapsed());
    rig.finished().await;
}

/// Somebody has said "wait ten seconds", or has to do something meanwhile.
#[tokio::test(start_paused = true)]
async fn a_wait_for_the_time_itself_is_as_long_as_it_says() {
    // Small models put it in quotes.
    for exact in [json!(true), json!("true")] {
        let rig = Rig::new([vec![wait(json!({"ms": 10_000, "exact": exact}))], vec![finish()]]);
        let (took, _, rig) = waited(rig, |desktop| async move { every(1000, 2, || desktop.mark(PAGE)).await }).await;
        assert!(between(took, 9990, 10_100), "{took:?}");
        assert!(rig.desktop.recorded() < Duration::from_secs(1), "{:?}", rig.desktop.recorded());
    }

    // One that is over before the screen could tell anything is not recorded either.
    let (took, _, rig) = waited(waits(500), |_| async {}).await;
    assert!(between(took, 490, 600) && rig.desktop.recorded() < Duration::from_millis(400), "{took:?}");
}

#[tokio::test(start_paused = true)]
async fn inside_an_application_a_wait_ends_just_the_same() {
    let mut config = common::config();
    config.lab.inside_apps = true;
    let script =
        [vec![Say::Call("work_inside", json!({"app": "Browser"}))], vec![wait(json!({"ms": 9000}))], vec![finish()]];
    let rig = Rig::with(config, script);
    rig.desktop.capabilities.lock().unwrap().inside_apps = true;
    // Our own windows are somewhere else.
    rig.desktop.capabilities.lock().unwrap().hides_own_windows = false;
    rig.core.send(Command::SetOwnWindows { rects: vec![Rect::new(0.0, 0.0, 640.0, 384.0)] });
    let (took, _, rig) = waited(rig, |desktop| async move {
        sleep(Duration::from_millis(1000)).await;
        desktop.mark(PAGE);
        sleep(Duration::from_secs(60)).await;
    })
    .await;
    assert!(between(took, 2450, 2750), "{took:?}");
    assert_eq!(rig.desktop.ways.lock().unwrap()[0].as_deref(), Some("Browser"));
}

/// What the agent has just drawn there for the user looks like something that has come.
#[tokio::test(start_paused = true)]
async fn with_a_drawing_on_the_screen_a_wait_is_as_long_as_it_says() {
    for hidden in [true, false] {
        let mark = Say::Call("highlight", json!({"x": 10, "y": 10, "width": 300, "height": 300}));
        let rig = Rig::new([vec![mark, wait(json!({"ms": 6000}))], vec![finish()]]);
        rig.desktop.capabilities.lock().unwrap().hides_own_windows = hidden;
        let (took, _, _) = waited(rig, |desktop| async move {
            sleep(Duration::from_millis(50)).await;
            desktop.mark(PAGE);
            sleep(Duration::from_secs(60)).await;
        })
        .await;
        assert!(if hidden { between(took, 1500, 1800) } else { between(took, 5990, 6100) }, "{hidden}: {took:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_a_wait_at_once() {
    let mut rig = waits(20_000);
    rig.begin("open the page");
    rig.eventually("it looks", |r| r.requests() == 1 && r.desktop.capturing.load(SeqCst)).await;
    sleep(Duration::from_secs(1)).await;
    let begun = Instant::now();
    rig.core.send(Command::Stop);
    rig.state(SessionState::Idle).await;
    rig.eventually("nothing is recorded", |r| !r.desktop.capturing.load(SeqCst)).await;
    assert!(begun.elapsed() < Duration::from_millis(100), "{:?}", begun.elapsed());
}

/// However late it comes, the wait has not been carried out.
#[tokio::test(start_paused = true)]
async fn a_stop_in_the_last_moment_is_a_stop() {
    for before_the_end in [25, 10, 1] {
        let mut rig = Rig::new([vec![wait(json!({"ms": 1000, "exact": true}))], vec![finish()]]);
        rig.begin("wait a second");
        let is_wait = |e: &Event| matches!(e, Event::ActionStarted { action: Action::Wait { .. }, .. }).then_some(());
        rig.until("the wait", is_wait).await;
        sleep(Duration::from_millis(1000 - before_the_end)).await;
        rig.core.emergency_stop();
        let outcome = |e: &Event| match e {
            Event::ActionFinished { outcome, .. } => Some(outcome.clone()),
            _ => None,
        };
        assert_eq!(rig.until("its end", outcome).await, ActionOutcome::Cancelled, "{before_the_end} ms");
    }
}
