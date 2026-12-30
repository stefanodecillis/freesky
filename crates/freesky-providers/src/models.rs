//! What a provider offers, and which kind of server answers at an address.

use std::time::Duration;

use freesky_api::{
    config::{Account, ApiStyle, Provider},
    model::{ModelError, ModelInfo, Purpose},
};
use reqwest::RequestBuilder;
use serde_json::Value;
use url::{Host, Url};

use crate::{
    http::{build_client, map_http_error, map_reqwest_error, normalize_base_url, resolve_key},
    presets::presets,
};

const ANTHROPIC_VERSION: &str = "2023-06-01";
const MAX_PAGES: usize = 10;
/// A server that is there answers this soon, also from far away.
const KNOCK: Duration = Duration::from_secs(8);

/// One entry of a list, whichever format it came in.
#[derive(Default)]
struct Listed {
    id: String,
    name: Option<String>,
    created: i64,
    /// What the provider says it can do, if it says anything.
    says: Option<Vec<Purpose>>,
}

/// Best first.
pub async fn list_models(provider: &Provider, key: Option<String>) -> Result<Vec<ModelInfo>, ModelError> {
    let client = build_client()?;
    let base_url = normalize_base_url(&provider.base_url)?;
    let key = resolve_key(provider, key)?;
    let key = key.as_deref();
    let listed = match provider.style {
        ApiStyle::Openai | ApiStyle::OpenaiChat | ApiStyle::Auto => list_openai(&client, &base_url, key).await?,
        ApiStyle::Anthropic => list_anthropic(&client, &base_url, key).await?,
        ApiStyle::Gemini => list_gemini(&client, &base_url, key).await?,
    };
    Ok(in_order(listed, provider.account.is_some()))
}

/// `kept`: the provider has put them in order itself.
fn in_order(listed: Vec<Listed>, kept: bool) -> Vec<ModelInfo> {
    let mut models: Vec<(i64, ModelInfo)> = listed
        .into_iter()
        .filter_map(|listed| {
            let purposes = listed.says.clone().unwrap_or_else(|| purposes(&listed.id));
            // A list that says "text and pictures" does not say that it is only for drawing.
            let purposes: Vec<_> = purposes.into_iter().filter(|_| !is_something_else(&listed.id)).collect();
            (!purposes.is_empty()).then(|| {
                let id = listed.id;
                let info = ModelInfo {
                    name: listed.name.unwrap_or_else(|| readable(&id)),
                    family: family(&id).into(),
                    recommended: purposes.iter().copied().filter(|purpose| rank(&id, *purpose).is_some()).collect(),
                    purposes,
                    id,
                };
                (listed.created, info)
            })
        })
        .collect();
    if kept {
        // Whoever has put them in order knows best which one to take.
        if let Some((_, first)) = models.first_mut() {
            first.recommended = first.purposes.clone();
        }
    } else {
        models.sort_by_cached_key(|(created, model)| {
            let rank = model.purposes.iter().filter_map(|purpose| rank(&model.id, *purpose)).min();
            let place = FAMILIES.iter().position(|(_, family)| *family == model.family);
            (rank.unwrap_or(usize::MAX), place.unwrap_or(usize::MAX), -created, model.id.clone())
        });
    }
    let mut models: Vec<_> = models.into_iter().map(|(_, model)| model).collect();
    let mut seen = std::collections::HashSet::new();
    models.retain(|model| seen.insert(model.id.clone()));
    models
}

/// Beginnings of names, without the maker in front of them.
const FAMILIES: &[(&str, &str)] = &[
    ("claude", "Claude"),
    ("gpt", "GPT"),
    ("chatgpt", "GPT"),
    ("codex", "GPT"),
    ("o1", "GPT"),
    ("o3", "GPT"),
    ("o4", "GPT"),
    ("whisper", "GPT"),
    ("gemini", "Gemini"),
    ("qwen", "Qwen"),
    ("grok", "Grok"),
    ("mistral", "Mistral"),
    ("llama", "Llama"),
];

fn bare(id: &str) -> String {
    let id = id.strip_prefix("models/").unwrap_or(id);
    id.rsplit('/').next().unwrap_or(id).to_ascii_lowercase()
}

fn family(id: &str) -> &'static str {
    let id = bare(id);
    FAMILIES.iter().find(|(start, _)| id.starts_with(start)).map_or("Other", |(_, family)| family)
}

/// Draws, embeds, judges or sings.
fn is_something_else(id: &str) -> bool {
    const OTHERS: &str =
        "embed|image|imagen|dall-e|sora|veo|video|lyria|music|tts|moderation|rerank|guard|auto-review|aqa";
    let id = bare(id);
    OTHERS.split('|').any(|other| id.contains(other))
}

/// What the name tells. A model that cannot see still counts for tasks: names do not say so, and
/// trying it out does.
fn purposes(id: &str) -> Vec<Purpose> {
    let id = bare(id);
    if ["transcribe", "whisper", "scribe"].iter().any(|word| id.contains(word)) {
        return vec![Purpose::Listening];
    }
    if id.contains("realtime") || (id.contains("live") && id.starts_with("gemini")) {
        return vec![Purpose::Voice];
    }
    if id.starts_with("gemini") {
        return vec![Purpose::Tasks, Purpose::Listening];
    }
    vec![Purpose::Tasks]
}

/// The place among the models known to do well: the first of each preset, then the second of each.
fn rank(id: &str, purpose: Purpose) -> Option<usize> {
    let plain = |id: &str| bare(id).replace('.', "-");
    let id = plain(id);
    let places = presets().iter().enumerate().filter_map(|(n, preset)| {
        let known = match purpose {
            Purpose::Tasks => preset.suggested_models,
            Purpose::Voice => preset.live_models,
            Purpose::Listening => preset.transcription_models,
        };
        Some(known.iter().position(|known| plain(known) == id)? * presets().len() + n)
    });
    places.min()
}

/// What FreeSky knows of a service without asking it.
pub fn known_models(service: &str) -> Vec<ModelInfo> {
    let preset = presets().iter().find(|preset| preset.id == service);
    let known = preset.iter().flat_map(|preset| {
        [preset.suggested_models, preset.live_models, preset.transcription_models].into_iter().flatten()
    });
    in_order(known.map(|id| Listed { id: id.to_string(), ..Listed::default() }).collect(), false)
}

/// The one to begin with. `models` come from [`list_models`].
pub fn best_for(models: &[ModelInfo], purpose: Purpose) -> Option<&ModelInfo> {
    let fit = || models.iter().filter(|model| model.purposes.contains(&purpose));
    let best = fit().filter_map(|model| Some((rank(&model.id, purpose)?, model))).min_by_key(|(rank, _)| *rank);
    best.map(|(_, model)| model)
        .or_else(|| fit().find(|model| model.recommended.contains(&purpose)))
        .or_else(|| fit().next())
}

/// "claude-sonnet-5-6" is "Claude Sonnet 5.6".
fn readable(id: &str) -> String {
    let id = id.strip_prefix("models/").unwrap_or(id);
    let name = id.rsplit('/').next().unwrap_or(id);
    let number = |word: &str| !word.is_empty() && word.chars().all(|c| c.is_ascii_digit() || c == '.');
    let mut out: Vec<String> = Vec::new();
    for word in name.split(['-', '_', ' ']).filter(|word| !word.is_empty()) {
        match out.last_mut() {
            // A date is no version.
            Some(_) if number(word) && word.len() >= 6 => out.push(format!("({word})")),
            Some(last) if number(word) && number(last) => last.push_str(&format!(".{word}")),
            Some(last) if last == "GPT" => last.push_str(&format!("-{word}")),
            _ => {
                let mut letters = word.chars();
                let first = letters.next().map(|c| c.to_ascii_uppercase()).into_iter();
                out.push(if word.eq_ignore_ascii_case("gpt") { "GPT".into() } else { first.chain(letters).collect() });
            }
        }
    }
    out.join(" ")
}

async fn fetch(request: RequestBuilder, key: Option<&str>) -> Result<Value, ModelError> {
    let response = request.send().await.map_err(|e| map_reqwest_error(e, key))?;
    let (status, headers) = (response.status(), response.headers().clone());
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(map_http_error(status, &headers, &body, "", key));
    }
    serde_json::from_str(&body).map_err(|_| ModelError::Protocol("this is no list of models".into()))
}

fn text(item: &Value, name: &str) -> Option<String> {
    item.get(name).and_then(Value::as_str).filter(|text| !text.is_empty()).map(String::from)
}

async fn list_openai(client: &reqwest::Client, base_url: &str, key: Option<&str>) -> Result<Vec<Listed>, ModelError> {
    let mut request = client.get(format!("{base_url}/models"));
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    openai_entries(&fetch(request, key).await?).ok_or_else(|| ModelError::Protocol("this is no list of models".into()))
}

/// OpenAI and most others put them into `data`, ChatGPT plans into `models`.
fn openai_entries(answer: &Value) -> Option<Vec<Listed>> {
    let entries = answer.get("data").or_else(|| answer.get("models"))?.as_array()?;
    let entry = |item: &Value| {
        if text(item, "visibility").is_some_and(|visibility| visibility != "list") {
            return None;
        }
        Some(Listed {
            id: text(item, "slug").or_else(|| text(item, "id")).or_else(|| text(item, "name"))?,
            name: text(item, "display_name").or_else(|| text(item, "name").filter(|_| item.get("id").is_some())),
            created: item.get("created").and_then(Value::as_i64).unwrap_or_default(),
            says: says(item),
        })
    };
    Some(entries.iter().filter_map(entry).collect())
}

/// OpenRouter tells what a model takes in and whether it can use tools.
fn says(item: &Value) -> Option<Vec<Purpose>> {
    let holds = |list: &Value, what: &str| list.as_array().is_some_and(|list| list.iter().any(|one| one == what));
    let takes = item.get("architecture")?.get("input_modalities")?;
    let sees = holds(takes, "image") && item.get("supported_parameters").is_none_or(|list| holds(list, "tools"));
    Some(if sees { vec![Purpose::Tasks] } else { vec![] })
}

async fn list_anthropic(
    client: &reqwest::Client,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<Listed>, ModelError> {
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut request = client.get(format!("{base_url}/models")).query(&[("limit", "100")]);
        if let Some(after) = &after {
            request = request.query(&[("after_id", after)]);
        }
        request = request.header("anthropic-version", ANTHROPIC_VERSION);
        if let Some(key) = key {
            request = request.header("x-api-key", key);
        }
        let answer = fetch(request, key).await?;
        let entries = answer.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
        out.extend(entries.iter().filter_map(|item| {
            Some(Listed { id: text(item, "id")?, name: text(item, "display_name"), ..Listed::default() })
        }));
        after = text(&answer, "last_id").filter(|_| answer.get("has_more") == Some(&Value::Bool(true)));
        if after.is_none() {
            break;
        }
    }
    // They come newest first.
    let newest = out.len() as i64;
    for (n, listed) in (0..).zip(&mut out) {
        listed.created = newest - n;
    }
    Ok(out)
}

async fn list_gemini(client: &reqwest::Client, base_url: &str, key: Option<&str>) -> Result<Vec<Listed>, ModelError> {
    let mut out = Vec::new();
    let mut page: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut request = client.get(format!("{base_url}/models")).query(&[("pageSize", "100")]);
        if let Some(page) = &page {
            request = request.query(&[("pageToken", page)]);
        }
        if let Some(key) = key {
            request = request.header("x-goog-api-key", key);
        }
        let answer = fetch(request, key).await?;
        let entries = answer.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
        out.extend(entries.iter().filter_map(|item| {
            let name = text(item, "name")?;
            let id = name.strip_prefix("models/").unwrap_or(&name).to_string();
            let methods = item.get("supportedGenerationMethods").and_then(Value::as_array);
            let does = |what: &str| methods.is_some_and(|methods| methods.iter().any(|one| one == what));
            let says = methods.map(|_| match (does("bidiGenerateContent"), does("generateContent")) {
                (true, _) => vec![Purpose::Voice],
                (false, true) => purposes(&id),
                (false, false) => vec![],
            });
            Some(Listed { name: text(item, "displayName"), id, says, created: 0 })
        }));
        page = text(&answer, "nextPageToken");
        if page.is_none() {
            break;
        }
    }
    Ok(out)
}

/// What answers at an address that somebody has typed in: "my-server:8080", or with everything that
/// belongs to it. The id is a proposal, taken from the address.
pub async fn find_server(address: &str, key: Option<&str>) -> Result<Provider, ModelError> {
    let key = key.map(str::trim).filter(|key| !key.is_empty());
    let client = build_client()?;
    let candidates = candidates(address)?;
    let mut worst = None;
    for base_url in &candidates {
        let provider = |style| Provider {
            id: name_of(base_url),
            style,
            base_url: base_url.clone(),
            key_env: None,
            keyless: key.is_none(),
            account: None,
        };
        if base_url.ends_with("/v1beta") {
            let request = client.get(format!("{base_url}/models")).query(&[("pageSize", "1")]).timeout(KNOCK);
            let request = key.iter().fold(request, |request, key| request.header("x-goog-api-key", *key));
            match fetch(request, key).await {
                Ok(answer) if answer.get("models").is_some() => return Ok(provider(ApiStyle::Gemini)),
                Ok(_) => {}
                Err(error) => worst = Some(worse(worst, error)),
            }
            continue;
        }
        let ask = |anthropic: bool| {
            let mut request = client.get(format!("{base_url}/models")).timeout(KNOCK);
            if anthropic {
                request = request.header("anthropic-version", ANTHROPIC_VERSION);
            }
            match key {
                Some(key) if anthropic => request.header("x-api-key", key),
                Some(key) => request.bearer_auth(key),
                None => request,
            }
        };
        let (plain, anthropic) = tokio::join!(fetch(ask(false), key), fetch(ask(true), key));
        // Only a server that knows Anthropic's format answers in it.
        let speaks_anthropic = anthropic.as_ref().is_ok_and(|answer| {
            let first = answer.get("data").and_then(Value::as_array).and_then(|data| data.first());
            first.is_some_and(|first| first.get("type").is_some_and(|kind| kind == "model"))
        });
        match plain {
            Ok(answer) if openai_entries(&answer).is_some() => {
                let style = if speaks_anthropic { ApiStyle::Auto } else { ApiStyle::OpenaiChat };
                return Ok(provider(style));
            }
            _ if speaks_anthropic => return Ok(provider(ApiStyle::Anthropic)),
            Ok(_) => {}
            // It is the right place, so there is no point in looking elsewhere.
            Err(ModelError::Unauthorized) => return Err(ModelError::Unauthorized),
            Err(error) => worst = Some(worse(worst, error)),
        }
    }
    Err(match worst {
        Some(error @ ModelError::Network(_)) => error,
        _ => ModelError::Protocol("something answers there, but it offers no models".into()),
    })
}

/// "Nobody is there" says less than any answer.
fn worse(before: Option<ModelError>, now: ModelError) -> ModelError {
    match before {
        Some(before) if !matches!(before, ModelError::Network(_)) => before,
        _ => now,
    }
}

/// The addresses to try, the most likely first.
fn candidates(address: &str) -> Result<Vec<String>, ModelError> {
    let broken = || ModelError::BadRequest("this is no address".into());
    let address = address.trim().trim_end_matches('/');
    if address.is_empty() || address.ends_with(':') || address.contains(char::is_whitespace) {
        return Err(broken());
    }
    let schemes: &[&str] = match address.split_once("://") {
        Some(("http" | "https", _)) => &[""],
        Some(_) => return Err(broken()),
        None => {
            let host = Url::parse(&format!("http://{address}")).map_err(|_| broken())?;
            // A key never goes over the open internet unless it is protected.
            if is_near(&host) { &["http://", "https://"] } else { &["https://"] }
        }
    };
    let mut out = Vec::new();
    for scheme in schemes {
        let url = Url::parse(&format!("{scheme}{address}")).map_err(|_| broken())?;
        if url.host_str().is_none_or(str::is_empty) || url.query().is_some() {
            return Err(broken());
        }
        let text = url.as_str().trim_end_matches('/').to_string();
        // What people copy from a manual.
        let text = ["/models", "/chat/completions", "/messages", "/responses"]
            .iter()
            .fold(text, |text, end| text.strip_suffix(end).map_or(text.clone(), String::from));
        let versioned = text.rsplit('/').next().is_some_and(|last| {
            last.strip_prefix('v').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        });
        if versioned {
            out.push(text);
        } else {
            out.extend([format!("{text}/v1"), text.clone(), format!("{text}/v1beta")]);
        }
    }
    Ok(out)
}

/// On this computer, in the same house, or in a private network such as Tailscale.
fn is_near(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => {
            let shared = ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]);
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || shared
        }
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        Some(Host::Domain(name)) => {
            let ends = [".local", ".lan", ".home.arpa", ".internal", ".ts.net", ".localhost"];
            !name.contains('.') || ends.iter().any(|end| name.ends_with(end))
        }
        None => false,
    }
}

/// "my-server" from "https://my-server.example.org/v1".
fn name_of(base_url: &str) -> String {
    let url = Url::parse(base_url).ok();
    match url.as_ref().and_then(Url::host) {
        Some(Host::Domain(name)) => {
            let parts: Vec<_> = name.split('.').collect();
            let general = ["api", "www", "ai", "llm"];
            let part = parts.iter().find(|part| !general.contains(part)).copied();
            part.unwrap_or(name).into()
        }
        Some(host) => host.to_string(),
        None => "server".into(),
    }
}

/// How a server that speaks several formats wants to be asked for this model.
pub(crate) fn for_model(provider: &Provider, model: &str) -> Provider {
    if provider.style != ApiStyle::Auto {
        return provider.clone();
    }
    let (style, base_url) = match family(model) {
        "Claude" => (ApiStyle::Anthropic, provider.base_url.clone()),
        "GPT" => (ApiStyle::Openai, provider.base_url.clone()),
        "Gemini" => {
            let root = provider.base_url.trim_end_matches('/');
            let root = root.strip_suffix("/v1").unwrap_or(root);
            (ApiStyle::Gemini, format!("{root}/v1beta"))
        }
        _ => (ApiStyle::OpenaiChat, provider.base_url.clone()),
    };
    Provider { style, base_url, ..provider.clone() }
}

/// One of the services FreeSky knows. ChatGPT is not a preset: it has no key.
pub fn service(id: &str) -> Option<Provider> {
    if id == CHATGPT {
        return Some(Provider {
            id: id.into(),
            style: ApiStyle::Openai,
            base_url: "https://api.openai.com/v1".into(),
            key_env: None,
            keyless: false,
            account: Some(Account::Chatgpt),
        });
    }
    let preset = presets().iter().find(|preset| preset.id == id && !preset.base_url.is_empty())?;
    Some(Provider {
        id: preset.id.into(),
        style: preset.style,
        base_url: preset.base_url.into(),
        key_env: None,
        keyless: preset.keyless,
        account: None,
    })
}

pub const CHATGPT: &str = "chatgpt";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{header, header_exists, method, path},
    };

    #[test]
    fn names_are_for_people() {
        for (id, name, family_name) in [
            ("claude-sonnet-5-6", "Claude Sonnet 5.6", "Claude"),
            ("claude-sonnet-4-5-20250929", "Claude Sonnet 4.5 (20250929)", "Claude"),
            ("gpt-6.1-terra", "GPT-6.1 Terra", "GPT"),
            ("gemini-3.5-flash-lite", "Gemini 3.5 Flash Lite", "Gemini"),
            ("anthropic/claude-opus-5.6", "Claude Opus 5.6", "Claude"),
            ("qwen3-vl:8b", "Qwen3 Vl:8b", "Qwen"),
            ("deepseek-v4", "Deepseek V4", "Other"),
        ] {
            assert_eq!((readable(id).as_str(), family(id)), (name, family_name), "{id}");
        }
    }

    #[test]
    fn a_list_shows_what_can_be_used_and_the_best_first() {
        let listed = |id: &str, created| Listed { id: id.into(), created, ..Listed::default() };
        let models = in_order(
            vec![
                listed("gpt-image-2", 9),
                listed("codex-auto-review", 9),
                listed("gemini-3-flash", 0),
                listed("claude-opus-4-6", 5),
                listed("claude-opus-5", 7),
                listed("gpt-realtime-2.1", 1),
                listed("whisper-1", 1),
                listed("gpt-6.1-terra", 9),
                listed("claude-sonnet-5-6", 8),
                listed("claude-sonnet-5-6", 8),
            ],
            false,
        );
        let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids[ids.len() - 2..], ["claude-opus-5", "claude-opus-4-6"], "newer before older: {ids:?}");
        assert_eq!(ids.len(), 7);
        let flash = models.iter().find(|m| m.id == "gemini-3-flash").unwrap();
        assert_eq!(flash.recommended, [Purpose::Listening], "good at one thing is not good at the other");
        let best = |purpose| best_for(&models, purpose).map(|m| m.id.as_str());
        assert_eq!(best(Purpose::Tasks), Some("claude-sonnet-5-6"));
        assert_eq!(best(Purpose::Voice), Some("gpt-realtime-2.1"));
        assert_eq!(best(Purpose::Listening), Some("gemini-3-flash"));
        assert!(best_for(&[], Purpose::Tasks).is_none());
    }

    #[test]
    fn the_plan_of_chatgpt_lists_in_its_own_way() {
        let answer = json!({"models": [
            {"slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list"},
            {"slug": "gpt-6.1-terra", "display_name": "GPT-6.1 Terra", "visibility": "list"},
            {"slug": "inner", "display_name": "x", "visibility": "hide"}]});
        let models = in_order(openai_entries(&answer).unwrap(), true);
        let names: Vec<_> = models.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
        assert_eq!(names, [("gpt-6.2-sol", "GPT-6.2 Sol"), ("gpt-6.1-terra", "GPT-6.1 Terra")]);
        assert_eq!(models[0].recommended, [Purpose::Tasks]);
        // As a plan listed them in December 2026. The first is the slowest, and nothing in it can listen.
        let plan = ["gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6.1-sol", "gpt-6-luna"];
        let plan = in_order(plan.map(|id| Listed { id: id.into(), ..Listed::default() }).into(), true);
        let best = |purpose| best_for(&plan, purpose).map(|model| model.id.as_str());
        assert_eq!((best(Purpose::Tasks), best(Purpose::Listening)), (Some("gpt-6.1-terra"), None));
        // OpenRouter says more, and that counts.
        let blind = json!({"data": [{"id": "x/blind", "name": "X: Blind", "architecture": {"input_modalities": ["text"]}},
            {"id": "x/eyes", "name": "X: Eyes", "architecture": {"input_modalities": ["text", "image"]}, "supported_parameters": ["tools"]}]});
        let models = in_order(openai_entries(&blind).unwrap(), false);
        assert_eq!((models.len(), models[0].name.as_str()), (1, "X: Eyes"));
    }

    #[test]
    fn addresses_are_taken_as_people_write_them() {
        let all = |address: &str| candidates(address).unwrap();
        assert_eq!(all(" proxy.example.org/ ")[0], "https://proxy.example.org/v1");
        assert!(all("proxy.example.org").iter().all(|url| url.starts_with("https://")), "a key is not sent openly");
        for near in [
            "localhost:8080",
            "192.168.1.5:8080",
            "100.101.1.2:8080",
            "my-server:8080",
            "nas.local",
            "box.example.ts.net",
        ] {
            assert_eq!(all(near)[0], format!("http://{near}/v1"));
        }
        assert_eq!(all("http://example.org/v1"), ["http://example.org/v1"]);
        assert_eq!(all("https://example.org/v1/chat/completions"), ["https://example.org/v1"]);
        assert_eq!(all("https://example.org/api")[..2], ["https://example.org/api/v1", "https://example.org/api"]);
        for broken in ["", "two words", "ftp://example.org", "https://"] {
            assert!(candidates(broken).is_err(), "{broken:?}");
        }
        assert_eq!(name_of("https://my-server.example.org/v1"), "my-server");
        assert_eq!(name_of("https://api.example.org/v1"), "example");
        assert_eq!(name_of("http://192.168.1.5:8080/v1"), "192.168.1.5");
    }

    #[tokio::test]
    async fn a_server_is_recognised_by_how_it_answers() {
        let plain = json!({"object": "list", "data": [{"id": "claude-sonnet-5-6", "object": "model"}]});
        let anthropic = json!({"data": [{"id": "claude-sonnet-5-6", "type": "model"}], "has_more": false});
        let list = |body: &serde_json::Value| ResponseTemplate::new(200).set_body_json(body);

        // Like a server in front of many makers: every format, depending on how it is asked.
        let proxy = MockServer::start().await;
        let v1 = || Mock::given(method("GET")).and(path("/v1/models"));
        v1().and(header("x-api-key", "k")).respond_with(list(&anthropic)).mount(&proxy).await;
        v1().and(header("authorization", "Bearer k")).respond_with(list(&plain)).mount(&proxy).await;
        v1().respond_with(ResponseTemplate::new(401)).with_priority(9).mount(&proxy).await;
        let address = proxy.uri().replace("http://", "");
        let found = find_server(&address, Some(" k ")).await.unwrap();
        assert_eq!((found.style, found.base_url.as_str()), (ApiStyle::Auto, format!("{}/v1", proxy.uri()).as_str()));
        assert!(!found.keyless);
        assert!(matches!(find_server(&address, Some("wrong")).await, Err(ModelError::Unauthorized)));
        assert!(matches!(find_server(&address, None).await, Err(ModelError::Unauthorized)));

        // Like Ollama: one format, no key.
        let local = MockServer::start().await;
        v1().respond_with(list(&plain)).mount(&local).await;
        let found = find_server(&local.uri(), None).await.unwrap();
        assert_eq!((found.style, found.keyless), (ApiStyle::OpenaiChat, true));

        // Only Anthropic's, and only Gemini's.
        let only = MockServer::start().await;
        v1().and(header_exists("anthropic-version")).respond_with(list(&anthropic)).mount(&only).await;
        assert_eq!(find_server(&only.uri(), Some("k")).await.unwrap().style, ApiStyle::Anthropic);
        let google = MockServer::start().await;
        let models = json!({"models": [{"name": "models/gemini-4-neon"}]});
        Mock::given(path("/v1beta/models")).respond_with(list(&models)).mount(&google).await;
        assert_eq!(find_server(&google.uri(), Some("k")).await.unwrap().style, ApiStyle::Gemini);

        // Who sends us on to another host does not get the key there.
        let (moved, stranger) = (MockServer::start().await, MockServer::start().await);
        let there = stranger.uri().replace("127.0.0.1", "localhost");
        let on = ResponseTemplate::new(307).insert_header("location", format!("{there}/v1/models").as_str());
        Mock::given(method("GET")).respond_with(on).mount(&moved).await;
        Mock::given(method("GET")).respond_with(list(&plain)).mount(&stranger).await;
        assert!(find_server(&moved.uri(), Some("k")).await.is_err());
        assert!(stranger.received_requests().await.unwrap().is_empty());

        // A web page, and nobody.
        let page = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
            .mount(&page)
            .await;
        let error = find_server(&page.uri(), None).await.unwrap_err();
        assert!(error.to_string().contains("offers no models"), "{error}");
        assert!(matches!(find_server("127.0.0.1:9", None).await, Err(ModelError::Network(_))));
    }

    #[test]
    fn one_server_is_asked_for_each_model_in_the_format_of_its_maker() {
        let server = Provider {
            id: "proxy".into(),
            style: ApiStyle::Auto,
            base_url: "https://proxy.example.org/v1".into(),
            key_env: None,
            keyless: false,
            account: None,
        };
        for (model, style, base_url) in [
            ("claude-sonnet-5-6", ApiStyle::Anthropic, "https://proxy.example.org/v1"),
            ("gpt-realtime-2.1", ApiStyle::Openai, "https://proxy.example.org/v1"),
            ("gemini-3-flash", ApiStyle::Gemini, "https://proxy.example.org/v1beta"),
            ("qwen3-vl", ApiStyle::OpenaiChat, "https://proxy.example.org/v1"),
        ] {
            let found = for_model(&server, model);
            assert_eq!((found.style, found.base_url.as_str()), (style, base_url), "{model}");
        }
        let fixed = Provider { style: ApiStyle::OpenaiChat, ..server };
        assert_eq!(for_model(&fixed, "claude-sonnet-5-6"), fixed);
    }
}
