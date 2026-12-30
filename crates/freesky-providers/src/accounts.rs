//! Signing in with the browser instead of pasting a key: ChatGPT plans, with what OpenAI offers for
//! open-source applications (developers.openai.com/siwc), and OpenRouter, which hands out a key.
//!
//! Anthropic and Google do not let other applications use their subscriptions, so there is nothing
//! for them here.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::{digest, rand, signature};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as BASE64};
use freesky_api::model::ModelError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use url::Url;

use crate::http::{build_client, extract_error_fields, map_http_error, map_reqwest_error};

/// How the application calls itself to a service, in every installation.
const APP_NAME: &str = "FreeSky";
/// For somebody who first has to find their password.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// A key that ends sooner than this is renewed before it is used.
const MARGIN: u64 = 15 * 60;
/// The one OpenAI shows in its examples. Any other does too, in case it is taken.
const USUAL_PORT: u16 = 1455;

const CHATGPT_NEW: &str = "dynamic_agent_client";
const CHATGPT_RESOURCE: &str = "https://api.openai.com/v1";
const CHATGPT_USE: &str = "chatgpt.tokens.use.direct";
const CHATGPT_SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";

/// What came out of a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    /// For the credential store: a key, or what [`usable_key`] makes one of.
    pub secret: String,
    /// Not secret. Kept also after signing out, and given to the next [`chatgpt`].
    pub registration: Option<String>,
}

/// The addresses, so that tests can use others.
struct Places {
    openai: String,
    openrouter: String,
    openrouter_api: String,
}

impl Default for Places {
    fn default() -> Self {
        Self {
            openai: "https://auth.openai.com".into(),
            openrouter: "https://openrouter.ai".into(),
            openrouter_api: "https://openrouter.ai/api/v1".into(),
        }
    }
}

/// `subject` tells one ChatGPT account from another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Registration {
    client_id: String,
    subject: String,
}

/// What is kept in the credential store.
#[derive(Serialize, Deserialize)]
struct Tokens {
    registration: Registration,
    access_token: String,
    refresh_token: String,
    id_token: String,
    /// Seconds since 1970.
    expires_at: u64,
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: Option<u64>,
    scope: Option<String>,
}

/// `host` tells this computer from the user's others. `registration`: from the last time.
pub async fn chatgpt(
    host: &str,
    registration: Option<&str>,
    open: impl FnOnce(String) + Send,
) -> Result<SignedIn, ModelError> {
    chatgpt_at(&Places::default(), host, registration, open).await
}

pub async fn openrouter(open: impl FnOnce(String) + Send) -> Result<SignedIn, ModelError> {
    openrouter_at(&Places::default(), open).await
}

/// The key to use now, and what to keep from now on if it had to be renewed.
pub async fn usable_key(secret: &str) -> Result<(String, Option<String>), ModelError> {
    usable_key_at(&Places::default(), secret).await
}

/// Ends the sign-in at OpenAI too.
pub async fn sign_out(secret: &str) -> Result<(), ModelError> {
    sign_out_at(&Places::default(), secret).await
}

async fn chatgpt_at(
    places: &Places,
    host: &str,
    registration: Option<&str>,
    open: impl FnOnce(String) + Send,
) -> Result<SignedIn, ModelError> {
    let known: Option<Registration> = registration.and_then(|text| serde_json::from_str(text).ok());
    let (state, nonce, proof) = (random()?, random()?, random()?);
    let door = Door::open("127.0.0.1", "/auth/callback").await?;
    let mut url = parse(&format!("{}/api/accounts/authorize", places.openai))?;
    {
        let mut query = url.query_pairs_mut();
        match &known {
            Some(known) => query.append_pair("client_id", &known.client_id),
            None => query.append_pair("client_id", CHATGPT_NEW).append_pair("agent_name_hint", APP_NAME),
        };
        query
            .append_pair("ext_agent_host_id", host)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &door.address)
            .append_pair("scope", CHATGPT_SCOPES)
            .append_pair("resource", CHATGPT_RESOURCE)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge(&proof));
    }
    open(url.into());
    let answer = door.wait(&state).await?;
    let client_id = match (&known, answer.get("client_id")) {
        (Some(known), None) => known.client_id.clone(),
        (Some(known), Some(given)) if known.client_id == *given => given.into(),
        (None, Some(given)) if given != CHATGPT_NEW => given.into(),
        _ => return Err(ModelError::Protocol("ChatGPT did not complete the registration".into())),
    };
    let code = answer.get("code").ok_or_else(|| ModelError::Protocol("ChatGPT sent no code".into()))?;
    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", &client_id),
        ("code", code),
        ("code_verifier", &proof),
        ("redirect_uri", &door.address),
        ("resource", CHATGPT_RESOURCE),
    ];
    let tokens = exchange(places, &form).await?;
    if !tokens.scope.as_deref().unwrap_or_default().split(' ').any(|scope| scope == CHATGPT_USE) {
        return Err(ModelError::NoCredit(
            "FreeSky may not use your ChatGPT plan. Connect it again and allow that in the browser".into(),
        ));
    }
    let id_token = tokens.id_token.ok_or_else(|| ModelError::Protocol("ChatGPT did not say who signed in".into()))?;
    let subject = who(places, &id_token, &client_id, &nonce).await?;
    if known.is_some_and(|known| known.subject != subject) {
        return Err(ModelError::BadRequest(OTHER_ACCOUNT.into()));
    }
    let registration = Registration { client_id, subject };
    let refresh_token =
        tokens.refresh_token.ok_or_else(|| ModelError::Protocol("ChatGPT did not allow to stay signed in".into()))?;
    let kept = Tokens {
        registration: registration.clone(),
        access_token: tokens.access_token,
        refresh_token,
        id_token,
        expires_at: now() + tokens.expires_in.unwrap_or(3600),
    };
    Ok(SignedIn { secret: write(&kept)?, registration: Some(write(&registration)?) })
}

/// The registration belongs to one account. Whoever sees this forgets it, and the next attempt registers anew.
pub const OTHER_ACCOUNT: &str = "that was another ChatGPT account than before";

async fn openrouter_at(places: &Places, open: impl FnOnce(String) + Send) -> Result<SignedIn, ModelError> {
    let (state, proof) = (random()?, random()?);
    let door = Door::open("localhost", "/callback").await?;
    let mut url = parse(&format!("{}/auth", places.openrouter))?;
    url.query_pairs_mut()
        .append_pair("callback_url", &door.address)
        .append_pair("code_challenge", &challenge(&proof))
        .append_pair("code_challenge_method", "S256")
        .append_pair("key_label", APP_NAME)
        .append_pair("state", &state);
    open(url.into());
    let answer = door.wait(&state).await?;
    let code = answer.get("code").ok_or_else(|| ModelError::Protocol("OpenRouter sent no code".into()))?;
    let request = build_client()?
        .post(format!("{}/auth/keys", places.openrouter_api))
        .json(&json!({"code": code, "code_verifier": proof, "code_challenge_method": "S256"}));
    let answer: Value = read(request).await?;
    let key = answer.get("key").and_then(Value::as_str).filter(|key| !key.is_empty());
    let key = key.ok_or_else(|| ModelError::Protocol("OpenRouter sent no key".into()))?;
    Ok(SignedIn { secret: key.into(), registration: None })
}

async fn usable_key_at(places: &Places, secret: &str) -> Result<(String, Option<String>), ModelError> {
    let mut tokens: Tokens = serde_json::from_str(secret).map_err(|_| ModelError::Unauthorized)?;
    if tokens.expires_at > now() + MARGIN {
        return Ok((tokens.access_token, None));
    }
    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", &tokens.registration.client_id),
        ("refresh_token", &tokens.refresh_token),
        ("resource", CHATGPT_RESOURCE),
    ];
    let new = match exchange(places, &form).await {
        Ok(new) => new,
        // It may still do for a while.
        Err(error) if error.is_transient() && tokens.expires_at > now() => return Ok((tokens.access_token, None)),
        Err(error) => return Err(error),
    };
    tokens.expires_at = now() + new.expires_in.unwrap_or(3600);
    tokens.access_token = new.access_token.clone();
    // The old one is worth nothing from now on.
    tokens.refresh_token = new.refresh_token.unwrap_or(tokens.refresh_token);
    tokens.id_token = new.id_token.unwrap_or(tokens.id_token);
    Ok((new.access_token, Some(write(&tokens)?)))
}

async fn sign_out_at(places: &Places, secret: &str) -> Result<(), ModelError> {
    let Ok(tokens) = serde_json::from_str::<Tokens>(secret) else { return Ok(()) };
    let form = [
        ("token", tokens.refresh_token.as_str()),
        ("token_type_hint", "refresh_token"),
        ("client_id", &tokens.registration.client_id),
    ];
    let url = format!("{}/api/accounts/oauth/revoke", places.openai);
    let answer = build_client()?.post(url).form(&form).send().await.map_err(|e| map_reqwest_error(e, None))?;
    if answer.status().is_success() {
        return Ok(());
    }
    Err(ModelError::Server(format!("it answered with {}", answer.status().as_u16())))
}

async fn exchange(places: &Places, form: &[(&str, &str)]) -> Result<TokenAnswer, ModelError> {
    let url = format!("{}/api/accounts/oauth/token", places.openai);
    read(build_client()?.post(url).form(form)).await
}

/// Never repeats what was sent, which is as good as a password.
async fn read<T: serde::de::DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T, ModelError> {
    let answer = request.send().await.map_err(|e| map_reqwest_error(e, None))?;
    let (status, headers) = (answer.status(), answer.headers().clone());
    let body = answer.text().await.map_err(|e| map_reqwest_error(e, None))?;
    if status.is_success() {
        return serde_json::from_str(&body).map_err(|_| ModelError::Protocol("the answer made no sense".into()));
    }
    // An ended sign-in comes as a bad request.
    const ENDED: &str = "invalid_grant|invalid_refresh_token|token_expired|refresh_token_expired|\
                         refresh_token_invalidated|refresh_token_reused";
    let code = serde_json::from_str::<Value>(&body).ok();
    let code = code.as_ref().and_then(|v| v.get("error")).and_then(Value::as_str).map(String::from);
    let code = code.or(extract_error_fields(&body).0).unwrap_or_default();
    if ENDED.split('|').any(|ended| ended == code) {
        return Err(ModelError::Unauthorized);
    }
    Err(map_http_error(status, &headers, &body, "", None))
}

/// Who has signed in, once it is certain that OpenAI says so, to us, and now.
async fn who(places: &Places, token: &str, client_id: &str, nonce: &str) -> Result<String, ModelError> {
    let wrong = || ModelError::Protocol("the answer about who signed in cannot be trusted".into());
    let parts: Vec<_> = token.split('.').collect();
    let &[head, claims, sign] = parts.as_slice() else { return Err(wrong()) };
    let decode = |text: &str| BASE64.decode(text.trim_end_matches('=')).map_err(|_| wrong());
    let object = |text: &str| serde_json::from_slice::<Value>(&decode(text)?).map_err(|_| wrong());
    let (head_value, claims_value) = (object(head)?, object(claims)?);
    let field = |value: &Value, name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
    if field(&head_value, "alg") != "RS256" {
        return Err(wrong());
    }
    let keys: Value = read(build_client()?.get(format!("{}/.well-known/jwks.json", places.openai))).await?;
    let kid = field(&head_value, "kid");
    let key = keys.get("keys").and_then(Value::as_array).into_iter().flatten().find(|key| field(key, "kid") == kid);
    let key = key.ok_or_else(wrong)?;
    let key = signature::RsaPublicKeyComponents { n: decode(&field(key, "n"))?, e: decode(&field(key, "e"))? };
    key.verify(&signature::RSA_PKCS1_2048_8192_SHA256, format!("{head}.{claims}").as_bytes(), &decode(sign)?)
        .map_err(|_| wrong())?;
    let audience = match claims_value.get("aud") {
        Some(Value::String(one)) => one == client_id,
        Some(Value::Array(many)) => many.iter().any(|one| one == client_id),
        _ => false,
    };
    let lasts = claims_value.get("exp").and_then(Value::as_u64).is_some_and(|exp| exp + 60 > now());
    let subject = field(&claims_value, "sub");
    let fits = field(&claims_value, "iss") == places.openai && field(&claims_value, "nonce") == nonce;
    if audience && lasts && fits && !subject.is_empty() { Ok(subject) } else { Err(wrong()) }
}

/// Where the browser comes back to.
struct Door {
    listeners: Vec<TcpListener>,
    address: String,
    path: &'static str,
}

type Answer = std::collections::HashMap<String, String>;

impl Door {
    async fn open(name: &str, path: &'static str) -> Result<Self, ModelError> {
        let failed = |_| ModelError::Network("this computer did not let the browser come back to FreeSky".into());
        let first = match TcpListener::bind(("127.0.0.1", USUAL_PORT)).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind(("127.0.0.1", 0)).await.map_err(failed)?,
        };
        let port = first.local_addr().map_err(failed)?.port();
        let mut listeners = vec![first];
        // Some browsers take the other address for this name.
        if name == "localhost"
            && let Ok(second) = TcpListener::bind(("::1", port)).await
        {
            listeners.push(second);
        }
        Ok(Self { listeners, address: format!("http://{name}:{port}{path}"), path })
    }

    /// Browsers ask for more than they are sent to, and any page can knock here. Only what knows
    /// `state` counts.
    async fn wait(&self, state: &str) -> Result<Answer, ModelError> {
        let answer = async {
            loop {
                let (stream, _) = match self.listeners.as_slice() {
                    [one] => one.accept().await,
                    [one, two, ..] => tokio::select! { found = one.accept() => found, found = two.accept() => found },
                    [] => return Err(ModelError::Cancelled),
                }
                .map_err(|e| ModelError::Network(e.to_string()))?;
                if let Some(answer) = self.serve(stream, state).await {
                    return if answer.contains_key("error") {
                        Err(ModelError::BadRequest("the sign-in was refused in the browser".into()))
                    } else {
                        Ok(answer)
                    };
                }
            }
        };
        timeout(PATIENCE, answer)
            .await
            .unwrap_or_else(|_| Err(ModelError::Network("nobody signed in within ten minutes".into())))
    }

    async fn serve(&self, mut stream: TcpStream, state: &str) -> Option<Answer> {
        let head = timeout(Duration::from_secs(5), request_line(&mut stream)).await.ok().flatten()?;
        let target = head.strip_prefix("GET ")?.split(' ').next()?;
        let url = Url::parse("http://localhost").ok()?.join(target).ok()?;
        let answer: Answer = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        // OpenRouter leaves `state` out when the user refuses, and only then.
        let known = answer.get("state").map_or(answer.contains_key("error"), |given| given == state);
        let ours = url.path() == self.path && known;
        let (status, title, text) = match (ours, answer.contains_key("error")) {
            (false, _) if url.path() == self.path => {
                ("404 Not Found", "This page is too old", "FreeSky has opened a newer one since. Go on there.")
            }
            (false, _) => ("404 Not Found", "Nothing here", ""),
            (true, false) => ("200 OK", "Connected", "You can close this page and go back to FreeSky."),
            (true, true) => ("200 OK", "Not connected", "You can close this page. To try again, go back to FreeSky."),
        };
        let page = PAGE.replace("{title}", title).replace("{text}", text);
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
             Referrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(reply.as_bytes()).await;
        let _ = stream.shutdown().await;
        ours.then_some(answer)
    }
}

async fn request_line(stream: &mut TcpStream) -> Option<String> {
    let mut seen = Vec::new();
    let mut part = [0; 2048];
    while !seen.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = stream.read(&mut part).await.ok().filter(|read| *read > 0)?;
        seen.extend_from_slice(&part[..read]);
        if seen.len() > 32 * 1024 {
            return None;
        }
    }
    String::from_utf8_lossy(&seen).lines().next().map(String::from)
}

const PAGE: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>FreeSky</title>\
    <meta name=\"viewport\" content=\"width=device-width\"><style>:root{color-scheme:light dark}\
    body{font:17px/1.5 system-ui,sans-serif;display:grid;place-content:center;min-height:90vh;margin:0 24px;\
    text-align:center}h1{font-size:28px;font-weight:600;margin:0 0 8px}p{margin:0;opacity:.7}</style></head>\
    <body><h1>{title}</h1><p>{text}</p></body></html>";

fn parse(url: &str) -> Result<Url, ModelError> {
    Url::parse(url).map_err(|_| ModelError::Protocol("the address for signing in is broken".into()))
}

fn random() -> Result<String, ModelError> {
    let mut bytes = [0; 32];
    rand::fill(&mut bytes).map_err(|_| ModelError::Protocol("this computer has no random numbers".into()))?;
    Ok(BASE64.encode(bytes))
}

fn challenge(proof: &str) -> String {
    BASE64.encode(digest::digest(&digest::SHA256, proof.as_bytes()))
}

fn write(value: &impl Serialize) -> Result<String, ModelError> {
    serde_json::to_string(value).map_err(|e| ModelError::Protocol(e.to_string()))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// A name for this computer that says nothing about it.
pub fn new_host() -> Result<String, ModelError> {
    let mut b = [0u8; 16];
    rand::fill(&mut b).map_err(|_| ModelError::Protocol("this computer has no random numbers".into()))?;
    // Version 4, as OpenAI asks for.
    (b[6], b[8]) = (b[6] & 0x0f | 0x40, b[8] & 0x3f | 0x80);
    let hex: String = b.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("urn:uuid:{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::{rsa, signature::KeyPair};
    use std::{sync::Arc, sync::Mutex};
    use wiremock::{
        Mock, MockServer, Request, ResponseTemplate,
        matchers::{body_string_contains, method, path},
    };

    /// OpenAI, with a browser in which somebody signs in.
    struct Fake {
        server: MockServer,
        places: Places,
        key: Arc<rsa::KeyPair>,
        nonce: Arc<Mutex<String>>,
        asked: Arc<Mutex<Answer>>,
    }

    const ALL: &str = "chatgpt.tokens.use.direct email offline_access openid profile resource.invoke";

    impl Fake {
        async fn new(subject: &'static str, scope: &'static str) -> Self {
            let server = MockServer::start().await;
            let key = Arc::new(rsa::KeyPair::generate(rsa::KeySize::Rsa2048).unwrap());
            // Of 2048 bits, so everything has its place: head, 256 bytes of n, head, 3 bytes of e.
            let der = key.public_key().as_ref();
            assert_eq!(der.len(), 270);
            let (n, e) = (BASE64.encode(&der[9..265]), BASE64.encode(&der[267..]));
            let jwks = json!({"keys": [{"kid": "k1", "kty": "RSA", "n": n, "e": e}]});
            Mock::given(method("GET"))
                .and(path("/.well-known/jwks.json"))
                .respond_with(ResponseTemplate::new(200).set_body_json(jwks))
                .mount(&server)
                .await;
            let (nonce, places) = (
                Arc::new(Mutex::new(String::new())),
                Places { openai: server.uri(), openrouter: server.uri(), openrouter_api: server.uri() },
            );
            let (signer, said, issuer) = (key.clone(), nonce.clone(), server.uri());
            Mock::given(method("POST"))
                .and(path("/api/accounts/oauth/token"))
                .and(body_string_contains("grant_type=authorization_code"))
                .and(body_string_contains("client_id=oaiapp_1"))
                .respond_with(move |_: &Request| {
                    let claims = json!({"iss": issuer, "aud": "oaiapp_1", "sub": subject, "exp": now() + 600,
                        "nonce": *said.lock().unwrap()});
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"access_token": "access-1", "refresh_token": "refresh-1",
                        "id_token": sign(&signer, &claims), "expires_in": 3600, "scope": scope}))
                })
                .mount(&server)
                .await;
            Self { server, places, key, nonce, asked: Arc::default() }
        }

        /// Follows the address like a browser in which the user agrees, and comes back with `more`.
        fn browser(&self, more: &'static str) -> impl FnOnce(String) + Send + use<> {
            let (nonce, asked) = (self.nonce.clone(), self.asked.clone());
            move |url| {
                let url = Url::parse(&url).unwrap();
                let query: Answer = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
                *nonce.lock().unwrap() = query.get("nonce").cloned().unwrap_or_default();
                *asked.lock().unwrap() = query.clone();
                let back = query.get("redirect_uri").or(query.get("callback_url")).unwrap().clone();
                tokio::spawn(async move {
                    // Something else knocks first.
                    let stranger = reqwest::get(format!("{back}?code=evil&state=guess")).await.unwrap();
                    assert_eq!(stranger.status(), 404);
                    assert!(stranger.text().await.unwrap().contains("too old"));
                    let page = reqwest::get(format!("{back}?state={}&{more}", query["state"])).await.unwrap();
                    assert!(page.text().await.unwrap().contains("You can close this page"));
                });
            }
        }
    }

    fn sign(key: &rsa::KeyPair, claims: &Value) -> String {
        let part = |value: &Value| BASE64.encode(value.to_string());
        let text = format!("{}.{}", part(&json!({"alg": "RS256", "kid": "k1"})), part(claims));
        let mut signature = vec![0; key.public_modulus_len()];
        let random = rand::SystemRandom::new();
        key.sign(&signature::RSA_PKCS1_SHA256, &random, text.as_bytes(), &mut signature).unwrap();
        format!("{text}.{}", BASE64.encode(signature))
    }

    #[tokio::test]
    async fn a_chatgpt_plan_is_connected_once_and_taken_up_again() {
        let fake = Fake::new("ada", ALL).await;
        let back = "code=c1&client_id=oaiapp_1";
        let first = chatgpt_at(&fake.places, "urn:uuid:1", None, fake.browser(back)).await.unwrap();
        {
            let asked = fake.asked.lock().unwrap();
            assert_eq!((asked["client_id"].as_str(), asked["agent_name_hint"].as_str()), (CHATGPT_NEW, "FreeSky"));
            assert!(asked["redirect_uri"].starts_with("http://127.0.0.1:"), "{}", asked["redirect_uri"]);
        }
        let (key, renewed) = usable_key_at(&fake.places, &first.secret).await.unwrap();
        assert_eq!((key.as_str(), renewed), ("access-1", None));

        let known = first.registration.unwrap();
        assert!(!known.contains("access") && !known.contains("refresh"), "nothing secret");
        chatgpt_at(&fake.places, "urn:uuid:1", Some(&known), fake.browser("code=c2")).await.unwrap();
        let asked = fake.asked.lock().unwrap();
        assert_eq!((asked["client_id"].as_str(), asked.get("agent_name_hint")), ("oaiapp_1", None));
    }

    #[tokio::test]
    async fn only_what_really_comes_from_the_same_account_is_taken() {
        let fake = Fake::new("ada", ALL).await;
        let bob = r#"{"client_id": "oaiapp_1", "subject": "bob"}"#;
        let error = chatgpt_at(&fake.places, "h", Some(bob), fake.browser("code=c")).await.unwrap_err();
        assert!(error.to_string().contains(OTHER_ACCOUNT), "{error}");
        for back in ["code=c&client_id=dynamic_agent_client", "code=c", "error=access_denied"] {
            chatgpt_at(&fake.places, "h", None, fake.browser(back)).await.unwrap_err();
        }
        let claims = |change: &str, to: Value| {
            let mut claims =
                json!({"iss": fake.places.openai, "aud": "oaiapp_1", "sub": "ada", "exp": now() + 9, "nonce": "n"});
            claims[change] = to;
            claims
        };
        let check = async |token: String| who(&fake.places, &token, "oaiapp_1", "n").await.is_ok();
        assert!(check(sign(&fake.key, &claims("sub", json!("ada")))).await);
        for (name, wrong) in [
            ("iss", json!("https://evil.example")),
            ("aud", json!("other")),
            ("nonce", json!("old")),
            ("exp", json!(1000)),
            ("sub", json!("")),
        ] {
            assert!(!check(sign(&fake.key, &claims(name, wrong))).await, "{name}");
        }
        let stranger = rsa::KeyPair::generate(rsa::KeySize::Rsa2048).unwrap();
        assert!(!check(sign(&stranger, &claims("sub", json!("ada")))).await);
    }

    #[tokio::test]
    async fn without_leave_to_use_the_plan_there_is_no_connection() {
        let fake = Fake::new("ada", "openid profile email").await;
        let back = "code=c1&client_id=oaiapp_1";
        let error = chatgpt_at(&fake.places, "h", None, fake.browser(back)).await.unwrap_err();
        assert!(error.to_string().contains("may not use your ChatGPT plan"), "{error}");
    }

    #[tokio::test]
    async fn an_old_key_is_renewed_and_an_ended_sign_in_says_so() {
        let fake = Fake::new("ada", ALL).await;
        let kept = |refresh: &str, expires_at| {
            let registration = Registration { client_id: "oaiapp_1".into(), subject: "ada".into() };
            let (access_token, id_token) = ("old".into(), "id".into());
            write(&Tokens { registration, access_token, refresh_token: refresh.into(), id_token, expires_at }).unwrap()
        };
        let renews = Mock::given(method("POST"))
            .and(path("/api/accounts/oauth/token"))
            .and(body_string_contains("refresh_token=good"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"access_token": "new", "refresh_token": "next", "expires_in": 3600})),
            );
        renews.expect(1).mount(&fake.server).await;
        let (key, secret) = usable_key_at(&fake.places, &kept("good", now() + 60)).await.unwrap();
        assert_eq!(key, "new");
        let secret = secret.unwrap();
        assert!(secret.contains("next") && !secret.contains("good"));
        assert_eq!(usable_key_at(&fake.places, &secret).await.unwrap(), ("new".into(), None));

        let ended =
            ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant", "error_description": "gone"}));
        Mock::given(body_string_contains("refresh_token=ended")).respond_with(ended).mount(&fake.server).await;
        let error = usable_key_at(&fake.places, &kept("ended", now() - 5)).await.unwrap_err();
        assert!(matches!(error, ModelError::Unauthorized), "{error}");

        // While nothing answers, what is there is used up to its end.
        Mock::given(body_string_contains("refresh_token=busy"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&fake.server)
            .await;
        assert_eq!(usable_key_at(&fake.places, &kept("busy", now() + 60)).await.unwrap().0, "old");
        assert!(usable_key_at(&fake.places, &kept("busy", now() - 5)).await.unwrap_err().is_transient());

        Mock::given(path("/api/accounts/oauth/revoke"))
            .and(body_string_contains("token=good"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&fake.server)
            .await;
        sign_out_at(&fake.places, &kept("good", 0)).await.unwrap();
        sign_out_at(&fake.places, "sk-a-plain-key").await.unwrap();
    }

    #[tokio::test]
    async fn openrouter_hands_out_a_key() {
        let fake = Fake::new("ada", ALL).await;
        Mock::given(method("POST"))
            .and(path("/auth/keys"))
            .and(body_string_contains("\"code\":\"c9\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"key": "sk-or-1"})))
            .mount(&fake.server)
            .await;
        let got = openrouter_at(&fake.places, fake.browser("code=c9")).await.unwrap();
        assert_eq!(got, SignedIn { secret: "sk-or-1".into(), registration: None });
        assert!(fake.asked.lock().unwrap()["callback_url"].starts_with("http://localhost:"));
    }

    #[test]
    fn every_computer_gets_a_name_of_its_own() {
        let (one, two) = (new_host().unwrap(), new_host().unwrap());
        assert!(one != two && one.starts_with("urn:uuid:") && one.len() == 45, "{one}");
        assert_eq!(one.as_bytes()["urn:uuid:".len() + 14], b'4');
    }
}
