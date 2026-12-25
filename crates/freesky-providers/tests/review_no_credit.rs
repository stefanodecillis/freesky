//! Promise: a broken provider leaves the user with a clear message. An account without
//! credit answers 429 as well, and waiting does not help.

use freesky_api::{
    config::{ApiStyle, ModelRef, ModelSpeed, Provider},
    model::{ModelRequest, Part, Turn},
};
use freesky_providers::vision;
use tokio_util::sync::CancellationToken;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};

#[tokio::test]
async fn an_account_without_credit_is_not_called_a_rate_limit() {
    let server = MockServer::start().await;
    let body = r#"{"error":{"message":"You exceeded your current quota, please check your plan and billing details.",
        "type":"insufficient_quota","param":null,"code":"insufficient_quota"}}"#;
    let answer = ResponseTemplate::new(429).set_body_raw(body, "application/json");
    Mock::given(method("POST")).respond_with(answer).mount(&server).await;
    let provider = Provider {
        id: "openai".into(),
        style: ApiStyle::Openai,
        base_url: format!("{}/v1", server.uri()),
        key_env: None,
        keyless: false,
    };
    let model = ModelRef { provider: "openai".into(), model: "gpt-6.1-terra".into(), coordinates: None };
    let model = vision(&provider, &model, Some("key".into()), ModelSpeed::Default).unwrap();
    let request = ModelRequest {
        system: "s".into(),
        tools: vec![],
        turns: vec![Turn::User(vec![Part::Text("hi".into())])],
        max_output_tokens: 16,
    };
    let error = model.stream(request, CancellationToken::new()).await.err().expect("it was refused");
    assert!(!error.is_transient() && error.to_string().contains("billing"), "the user reads: {error}");
}
