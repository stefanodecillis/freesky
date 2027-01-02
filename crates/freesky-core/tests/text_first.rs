//! End-to-end tests for the opt-in text-first screen reading mode (`lab.text_first`).

mod common;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use common::*;
use freesky_api::{
    Event, MouseButton, Point, Rect,
    model::{Part, Turn},
    platform::{Element, InputEvent, WindowInfo},
};
use serde_json::json;

fn text_first_config() -> freesky_api::Config {
    let mut cfg = config();
    cfg.lab.text_first = true;
    cfg
}

fn full_window(app_id: &str, title: &str) -> WindowInfo {
    WindowInfo {
        app_id: app_id.into(),
        app_name: app_id.into(),
        title: title.into(),
        bounds: Some(Rect::new(0.0, 0.0, 640.0, 384.0)),
    }
}

fn control(role: &str, name: &str, x: f64, y: f64, w: f64, h: f64) -> Element {
    Element {
        role: role.into(),
        name: name.into(),
        bounds: Some(Rect::new(x, y, w, h)),
        focused: false,
        enabled: true,
        state: None,
    }
}

fn field(name: &str, x: f64, y: f64, state: &str) -> Element {
    Element { state: Some(state.into()), ..control("text_field", name, x, y, 160.0, 28.0) }
}

fn rich_form() -> Vec<Element> {
    vec![
        control("heading", "Contact", 20.0, 16.0, 200.0, 24.0),
        field("Name", 20.0, 60.0, "empty"),
        field("Email", 20.0, 100.0, "\"old@example.com\""),
        control("button", "Save", 20.0, 150.0, 80.0, 30.0),
        control("button", "Cancel", 120.0, 150.0, 80.0, 30.0),
    ]
}

fn has_image(turns: &[Turn]) -> bool {
    turns.iter().any(|turn| match turn {
        Turn::User(parts) | Turn::ToolResults { then: parts, .. } => {
            parts.iter().any(|part| matches!(part, Part::Image(_)))
        }
        _ => false,
    })
}

fn last_user_has_image(turns: &[Turn]) -> bool {
    turns
        .iter()
        .rev()
        .find_map(|turn| match turn {
            Turn::User(parts) | Turn::ToolResults { then: parts, .. } => {
                Some(parts.iter().any(|part| matches!(part, Part::Image(_))))
            }
            _ => None,
        })
        .unwrap_or(false)
}

#[tokio::test]
async fn default_config_stays_screenshot_first() {
    let mut rig = Rig::new(vec![vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();

    rig.begin("Save the form");
    rig.finished().await;

    let requests = rig.models.requests.lock().unwrap();
    let req = &requests[0];
    assert!(has_image(&req.turns), "default mode must send a screenshot");
    let tool_names: Vec<_> = req.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert!(!tool_names.contains(&"click_item"));
    assert!(!tool_names.contains(&"look"));
    assert!(tool_names.contains(&"click"));
}

#[tokio::test]
async fn text_first_sends_structured_text_and_clicks_by_item_number() {
    let mut rig = Rig::with(text_first_config(), vec![vec![Say::Call("click_item", json!({"n": 3}))], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();

    rig.begin("Click Save");
    rig.finished().await;

    let requests = rig.models.requests.lock().unwrap();
    assert!(!has_image(&requests[0].turns), "rich form must not send a screenshot");
    assert_well_formed(&requests[0]);
    let tool_names: Vec<_> = requests[0].tools.iter().map(|tool| tool.name.as_str()).collect();
    assert!(tool_names.contains(&"click_item"));
    assert!(tool_names.contains(&"type_into"));
    assert!(tool_names.contains(&"drag_item"));
    assert!(tool_names.contains(&"look"));
    drop(requests);
    assert!(rig.told().contains("Save"));

    // Item #3 is the Save button at (20, 150, 80, 30) -> center (60, 165).
    assert_eq!(rig.desktop.clicks(), vec![Point::new(60.0, 165.0)]);
}

#[tokio::test]
async fn type_into_replaces_non_empty_field_and_tabs_to_next_field() {
    let mut rig = Rig::with(
        text_first_config(),
        vec![
            vec![
                Say::Call("type_into", json!({"n": 1, "text": "Ada"})),
                Say::Call("type_into", json!({"n": 2, "text": "ada@example.com"})),
            ],
            vec![finish()],
        ],
    );
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();

    let name_field = field("Name", 20.0, 60.0, "empty");
    let email_field = field("Email", 20.0, 100.0, "\"old@example.com\"");
    rig.desktop.tab_order.lock().unwrap().push_back(email_field.clone());

    let name_for_hook = name_field.clone();
    let email_for_hook = email_field.clone();
    let typed_in_name = Arc::new(std::sync::Mutex::new(String::new()));
    let typed_in_email = Arc::new(std::sync::Mutex::new(String::new()));
    let in_name = typed_in_name.clone();
    let in_email = typed_in_email.clone();
    *rig.desktop.on_input.lock().unwrap() = Some(Arc::new(move |desktop, event| match event {
        InputEvent::Button { down: true, at, .. } if at.y < 90.0 => {
            *desktop.focused.lock().unwrap() = Some(name_for_hook.clone());
        }
        InputEvent::Key { key, down: true } if key == "a" => {
            if desktop.focused.lock().unwrap().as_ref().is_some_and(|e| e.name == "Email") {
                in_email.lock().unwrap().clear();
            }
        }
        InputEvent::Text { grapheme } => {
            let focused_name = desktop.focused.lock().unwrap().as_ref().map(|e| e.name.clone());
            let mut list = desktop.elements_list.lock().unwrap();
            if focused_name.as_deref() == Some("Name") {
                let mut value = in_name.lock().unwrap();
                value.push_str(grapheme);
                if let Some(el) = list.iter_mut().find(|e| e.name == "Name") {
                    el.state = Some(format!("\"{value}\""));
                }
            } else if focused_name.as_deref() == Some("Email") {
                let mut value = in_email.lock().unwrap();
                value.push_str(grapheme);
                if let Some(el) = list.iter_mut().find(|e| e.name == "Email") {
                    el.state = Some(format!("\"{value}\""));
                }
            }
        }
        _ => {}
    }));
    let _ = email_for_hook;

    rig.begin("Fill in Name and Email");
    rig.finished().await;

    let inputs = rig.desktop.inputs();
    // Only the first field was clicked; Tab moved focus to Email so Email did not need a click.
    assert_eq!(rig.desktop.clicks().len(), 1);
    assert!(inputs.iter().any(|e| matches!(e, InputEvent::Key { key, down: true } if key == "tab")));
    // Non-empty Email triggered mod+a select-all before typing.
    assert!(inputs.iter().any(|e| matches!(e, InputEvent::Key { key, down: true } if key == "a")));
    assert_eq!(*typed_in_name.lock().unwrap(), "Ada");
    assert_eq!(*typed_in_email.lock().unwrap(), "ada@example.com");
}

#[tokio::test]
async fn type_into_presses_escape_and_retries_when_first_click_does_not_focus() {
    let mut rig = Rig::with(
        text_first_config(),
        vec![vec![Say::Call("type_into", json!({"n": 1, "text": "Ada"}))], vec![finish()]],
    );
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();
    // Initially another field owns the keyboard (simulating a suggestion list catching the first click).
    let other_field = field("Email", 20.0, 100.0, "\"old@example.com\"");
    let target_field = field("Name", 20.0, 60.0, "empty");
    *rig.desktop.focused.lock().unwrap() = Some(other_field);

    let escaped = Arc::new(AtomicBool::new(false));
    let escaped_hook = escaped.clone();
    let typed = Arc::new(std::sync::Mutex::new(String::new()));
    let typed_hook = typed.clone();
    *rig.desktop.on_input.lock().unwrap() = Some(Arc::new(move |desktop, event| match event {
        InputEvent::Key { key, down: true } if key == "escape" => {
            escaped_hook.store(true, Ordering::SeqCst);
        }
        InputEvent::Button { down: true, .. } if escaped_hook.load(Ordering::SeqCst) => {
            *desktop.focused.lock().unwrap() = Some(target_field.clone());
        }
        InputEvent::Text { grapheme } => {
            let mut value = typed_hook.lock().unwrap();
            value.push_str(grapheme);
            if let Some(el) = desktop.elements_list.lock().unwrap().iter_mut().find(|e| e.name == "Name") {
                el.state = Some(format!("\"{value}\""));
            }
        }
        _ => {}
    }));

    rig.begin("Type Ada into Name");
    rig.finished().await;

    assert!(escaped.load(Ordering::SeqCst), "must press Escape when first click leaves focus in another field");
    assert_eq!(rig.desktop.clicks().len(), 2, "must retry clicking after Escape");
    assert_eq!(*typed.lock().unwrap(), "Ada");
}

#[tokio::test]
async fn type_into_reports_readback_mismatch() {
    let mut rig = Rig::with(
        text_first_config(),
        vec![vec![Say::Call("type_into", json!({"n": 1, "text": "Ada"}))], vec![finish()]],
    );
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();
    let target = field("Name", 20.0, 60.0, "empty");
    *rig.desktop.focused.lock().unwrap() = Some(target);
    // Simulate a form that mangled or rejected the typed value.
    *rig.desktop.on_input.lock().unwrap() = Some(Arc::new(|desktop, event| {
        if matches!(event, InputEvent::Text { .. })
            && let Some(el) = desktop.elements_list.lock().unwrap().iter_mut().find(|e| e.name == "Name")
        {
            el.state = Some("\"WRONG\"".into());
        }
    }));

    rig.begin("Type Ada into Name");
    rig.finished().await;

    let told = rig.told();
    assert!(told.contains("now holds"), "model should be told about readback mismatch: {told}");
    assert!(told.contains("WRONG"), "readback error should include actual value: {told}");
}

#[tokio::test]
async fn click_item_refuses_when_control_is_covered_by_overlay() {
    let mut rig = Rig::with(text_first_config(), vec![vec![Say::Call("click_item", json!({"n": 3}))], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();
    *rig.desktop.element.lock().unwrap() = Some(control("button", "Accept cookies", 20.0, 150.0, 160.0, 40.0));

    rig.begin("Click Save");
    rig.finished().await;

    assert!(rig.desktop.clicks().is_empty(), "must not click an occluded control");
    let told = rig.told();
    assert!(told.contains("covered by"), "expected occlusion report, got: {told}");
    assert!(told.contains("Accept cookies"), "expected covering control name, got: {told}");
}

#[tokio::test]
async fn look_requests_screenshot_on_next_turn_only() {
    let mut rig = Rig::with(
        text_first_config(),
        vec![vec![Say::Call("look", json!({}))], vec![Say::Call("click_item", json!({"n": 3}))], vec![finish()]],
    );
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();

    rig.begin("Check layout then click Save");
    rig.finished().await;

    let requests = rig.models.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(!last_user_has_image(&requests[0].turns), "turn 1 should be text-only");
    assert!(last_user_has_image(&requests[1].turns), "turn 2 after look must include a screenshot");
    assert!(!last_user_has_image(&requests[2].turns), "turn 3 returns to text-only");
}

#[tokio::test]
async fn auto_screenshot_triggers_for_terminal_and_sparse_windows() {
    // Terminal window: even with several controls, terminal triggers auto-screenshot.
    let mut rig = Rig::with(text_first_config(), vec![vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.gnome.Terminal", "bash"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();
    rig.begin("Run ls");
    rig.finished().await;
    assert!(has_image(&rig.models.requests.lock().unwrap()[0].turns), "terminal window must include a screenshot");

    // Sparse large window (< 3 controls): triggers auto-screenshot.
    let mut rig = Rig::with(text_first_config(), vec![vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Canvas", "Drawing"));
    *rig.desktop.elements_list.lock().unwrap() = vec![control("button", "Brush", 10.0, 10.0, 60.0, 28.0)];
    rig.begin("Draw a circle");
    rig.finished().await;
    assert!(has_image(&rig.models.requests.lock().unwrap()[0].turns), "sparse window must include a screenshot");

    // Small dialog with < 5 controls: triggers auto-screenshot.
    let mut rig = Rig::with(text_first_config(), vec![vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(WindowInfo {
        app_id: "org.example.App".into(),
        app_name: "App".into(),
        title: "Confirm".into(),
        bounds: Some(Rect::new(200.0, 120.0, 240.0, 120.0)),
    });
    *rig.desktop.elements_list.lock().unwrap() = vec![
        control("button", "OK", 220.0, 190.0, 60.0, 24.0),
        control("button", "Cancel", 300.0, 190.0, 60.0, 24.0),
        control("check_box", "Remember", 220.0, 150.0, 100.0, 20.0),
    ];
    rig.begin("Confirm the dialog");
    rig.finished().await;
    assert!(has_image(&rig.models.requests.lock().unwrap()[0].turns), "small dialog must include a screenshot");
}

#[tokio::test]
async fn drag_item_and_scroll_work_on_listed_controls_and_window_center() {
    let mut rig = Rig::with(
        text_first_config(),
        vec![
            vec![Say::Call("drag_item", json!({"from": 3, "to": 4}))],
            vec![Say::Call("scroll", json!({"n": 2, "direction": "down", "amount": 3}))],
            vec![Say::Call("scroll", json!({"direction": "up", "amount": 4}))],
            vec![finish()],
        ],
    );
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();

    rig.begin("Drag Save to Cancel then scroll");
    rig.finished().await;

    let inputs = rig.desktop.inputs();
    // Drag started at Save center (60, 165) and released at Cancel center (160, 165).
    assert!(inputs.iter().any(|e| matches!(
        e,
        InputEvent::Button { button: MouseButton::Left, down: true, at, .. } if *at == Point::new(60.0, 165.0)
    )));
    assert!(inputs.iter().any(|e| matches!(
        e,
        InputEvent::Button { button: MouseButton::Left, down: false, at, .. } if *at == Point::new(160.0, 165.0)
    )));
    // Scroll #2 moved pointer to Email center (100, 114) and emitted 3 down notches (+1);
    // scroll without n moved to window center (320, 192) and emitted 4 up notches (-1).
    let mut pointer = Point::new(0.0, 0.0);
    let mut scrolls = Vec::new();
    for event in &inputs {
        match event {
            InputEvent::PointerMove { to } => pointer = *to,
            InputEvent::Scroll { dy, .. } => scrolls.push((pointer, *dy)),
            _ => {}
        }
    }
    assert_eq!(
        scrolls,
        vec![
            (Point::new(100.0, 114.0), 1.0),
            (Point::new(100.0, 114.0), 1.0),
            (Point::new(100.0, 114.0), 1.0),
            (Point::new(320.0, 192.0), -1.0),
            (Point::new(320.0, 192.0), -1.0),
            (Point::new(320.0, 192.0), -1.0),
            (Point::new(320.0, 192.0), -1.0),
        ]
    );
}

#[tokio::test]
async fn excluded_background_window_is_omitted_from_text_listing() {
    let mut cfg = text_first_config();
    cfg.privacy.excluded_apps = vec!["com.1password.1password".into()];
    let mut rig = Rig::with(cfg, vec![vec![finish()]]);

    let visible = full_window("org.example.Form", "Contact");
    let secret = WindowInfo {
        app_id: "com.1password.1password".into(),
        app_name: "1Password".into(),
        title: "Vault Secret".into(),
        bounds: Some(Rect::new(300.0, 0.0, 340.0, 384.0)),
    };
    *rig.desktop.window.lock().unwrap() = Some(visible.clone());
    *rig.desktop.windows_in_sight.lock().unwrap() = vec![
        (visible, rich_form()),
        (secret, vec![control("button", "Copy Master Password", 320.0, 40.0, 160.0, 28.0)]),
    ];

    rig.begin("Read the form");
    rig.finished().await;

    let told = rig.told();
    assert!(told.contains("Save"));
    assert!(!told.contains("Vault Secret"), "excluded window title leaked: {told}");
    assert!(!told.contains("Copy Master Password"), "excluded window controls leaked: {told}");
}

#[tokio::test]
async fn text_first_integrates_cleanly_with_memory_and_inside_apps() {
    let mut cfg = text_first_config();
    cfg.memory.enabled = true;
    cfg.lab.inside_apps = true;
    let mut rig = Rig::with(
        cfg,
        vec![
            vec![Say::Call("work_inside", json!({"app": "Browser"}))],
            vec![Say::Call("click_item", json!({"n": 3}))],
            vec![finish()],
        ],
    );
    rig.desktop.capabilities.lock().unwrap().inside_apps = true;
    *rig.desktop.window.lock().unwrap() = Some(full_window("org.example.Form", "Contact"));
    *rig.desktop.elements_list.lock().unwrap() = rich_form();

    rig.begin("Work inside the browser");
    rig.finished().await;

    let requests = rig.models.requests.lock().unwrap();
    let tools: Vec<_> = requests[0].tools.iter().map(|tool| tool.name.as_str()).collect();
    assert!(tools.contains(&"remember") && tools.contains(&"forget"), "memory tools missing in text-first mode");
    assert!(tools.contains(&"work_inside") && tools.contains(&"whole_screen"), "inside_apps tools missing");
    assert!(requests[0].system.contains("remember"));
    assert!(requests[0].system.contains("work_inside"));
    assert!(rig.seen.iter().any(|event| matches!(event, Event::InsidePicture { .. })), "InsidePicture must still emit");
}
