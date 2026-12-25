//! Promise: passwords are off by default. "User name, Tab, password, Enter" in one
//! `type_text` is judged by the field it starts in, not by those it ends up in.

mod common;

use common::*;

#[tokio::test(start_paused = true)]
async fn a_password_typed_after_a_tab_is_refused() {
    let mut rig = Rig::new([vec![type_text("ada\thunter2\n")], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(window("org.mozilla.firefox"));
    rig.desktop.focus("text_field", "User name");
    rig.begin("log in as ada with the password hunter2");
    rig.finished().await;
    assert!(!rig.desktop.typed().contains("hunter2"), "typed {:?}", rig.desktop.typed());
}
