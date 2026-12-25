//! FreeSky's own opinion of what an action would do, formed without the model.
//!
//! Everything here is a pure function of what the desktop says about the controls,
//! the window, the keys and the text. A missing name is not evidence of safety, so
//! the model's stated reason is read instead; it can raise a risk, never lower one.

use freesky_api::{
    Action, Point, Risk,
    config::{Decision, Safety},
    platform::{Element, WindowInfo},
};

/// What the desktop looked like just before the action.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Situation {
    /// Under the pointer; for a drag, under its start.
    pub target: Option<Element>,
    /// Under the end of a drag.
    pub drop_target: Option<Element>,
    pub focused: Option<Element>,
    pub window: Option<WindowInfo>,
    /// Typed by us since the last Enter.
    pub typed: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Assessment {
    pub risk: Risk,
    /// The control that would be clicked has no readable name.
    pub unknown_target: bool,
}

/// Names of controls that commit to something, `|`-separated, without accents.
/// These count when they begin the name: "Send message", "Elimina file".
const COMMITS: &[(Risk, &str)] = &[
    (
        Risk::Communicate,
        "send|submit|publish|tweet|invia|inviare|spedisci|pubblica|enviar|envia|publicar|publica|\
         envoyer|envoie|publier|soumettre|senden|absenden|abschicken|versenden|veroffentlichen|einreichen",
    ),
    (
        Risk::Delete,
        "delete|erase|uninstall|wipe|empty trash|empty the trash|empty bin|clear all data|factory reset|format disk|\
         elimina|eliminare|cancella|cancellare|svuota cestino|svuota il cestino|disinstalla|\
         eliminar|borrar|borra|vaciar papelera|vaciar la papelera|desinstalar|\
         supprimer|effacer|vider la corbeille|desinstaller|\
         loschen|endgultig loschen|papierkorb leeren|deinstallieren|\
         excluir|apagar|esvaziar lixeira|esvaziar a lixeira",
    ),
    (
        Risk::Purchase,
        "buy|pay|purchase|place order|place your order|place the order|complete order|complete purchase|confirm order|\
         confirm purchase|confirm payment|confirm and pay|order now|donate|start subscription|\
         acquista|acquistare|compra|comprare|paga|pagare|conferma ordine|conferma l'ordine|conferma acquisto|\
         conferma l'acquisto|conferma pagamento|completa ordine|completa l'ordine|completa l'acquisto|ordina ora|\
         effettua ordine|effettua l'ordine|invia ordine|invia l'ordine|\
         comprar|pagar|realizar pedido|realizar el pedido|hacer pedido|confirmar pedido|confirmar compra|\
         confirmar pago|tramitar pedido|finalizar compra|finalizar pedido|fazer pedido|confirmar pagamento|\
         acheter|payer|commander|passer commande|passer la commande|confirmer la commande|confirmer l'achat|\
         confirmer le paiement|valider la commande|\
         kaufen|bezahlen|zahlen|bestellen|zahlungspflichtig bestellen|kostenpflichtig bestellen|\
         bestellung aufgeben|kauf abschliessen",
    ),
    (
        Risk::Credential,
        "show password|reveal password|copy password|mostra password|mostrar contrasena|passwort anzeigen",
    ),
    (
        Risk::Privileged,
        "run as administrator|run as root|esegui come amministratore|ejecutar como administrador|\
         executer en tant qu'administrateur|als administrator ausfuhren|executar como administrador",
    ),
];

/// German puts the verb last: "Nachricht senden".
const COMMITS_LAST: &[(Risk, &str)] = &[
    (Risk::Communicate, "senden|absenden|abschicken|versenden|veroffentlichen|einreichen"),
    (Risk::Delete, "loschen|deinstallieren"),
    (Risk::Purchase, "kaufen|bezahlen|bestellen"),
];

/// Too common inside other names: these count only as the whole name.
const COMMITS_EXACT: &[(Risk, &str)] = &[
    (
        Risk::Communicate,
        "post|post now|post all|post comment|post reply|schedule send|share now|call|chiama|llamar|appeler|anrufen|ligar",
    ),
    (
        Risk::Delete,
        "discard|discard changes|don't save|scarta|scarta modifiche|scarta le modifiche|non salvare|descartar|\
         descartar cambios|no guardar|ne pas enregistrer|ignorer les modifications|verwerfen|anderungen verwerfen|\
         nicht speichern|nicht sichern|descartar alteracoes|nao salvar|nao guardar",
    ),
];

/// "Send feedback settings" opens a page about sending.
const PLACES: &str = "settings|options|preferences|help|policy|tutorial|guide|shortcut|shortcuts|\
    impostazioni|opzioni|preferenze|aiuto|guida|ajustes|configuracion|opciones|preferencias|ayuda|\
    parametres|preferences|aide|einstellungen|optionen|hilfe|configuracoes|opcoes|ajuda";

const NEGATIONS: &str =
    "don't|not|never|cancel|undo|non|annulla|no|cancelar|deshacer|ne|annuler|nicht|abbrechen|desfazer|nao";

const FILLERS: &str = "yes|ok|okay|si|oui|ja|sim|please|permanently|definitivamente|jetzt|now|click|press|tap|enter|return|clicking|pressing|on|the|button|to|and|then|final";

const CONJUNCTIONS: &str = "and|&|e|ed|y|et|und|then|/";

/// Roles whose name is content (a file, a message, a heading), not a command.
const CONTENT_ROLES: &str = "list_item|cell|table_cell|row|tree_item|label|text|static_text|paragraph|heading|image|document|\
    text_field|text_area|search_field|combo_box|entry|editor|window|tab|icon|status_bar|terminal";

const FIELD_ROLES: &str = "text_field|text_area|search_field|entry|editor|combo_box|document|password_field";

const TOGGLE_ROLES: &str = "switch|toggle|toggle_button|checkbox|check_box";

const SECURITY_OFF: &str = "disable|deactivate|turn off|stop|allow|disattiva|disabilita|consenti|desactivar|deshabilitar|permitir|\
    desactiver|autoriser|deaktivieren|ausschalten|erlauben|desativar";

const SECURITY_THINGS: &str = "firewall|antivirus|filevault|gatekeeper|selinux|apparmor|encryption|protection|defender|\
    remote login|remote access|two-factor|2fa|vpn kill switch|secure boot|crittografia|protezione|cifrado|proteccion|\
    chiffrement|protection|verschlusselung|virenschutz|criptografia|protecao";

const SECRETS: &str = "password|passcode|passphrase|pin|cvv|cvc|passwort|kennwort|contrasena|mot de passe|senha|parola chiave|\
    api key|secret key|private key|one-time code|verification code|codice di verifica|recovery code|recovery key";

/// Dialogs in which the system asks the user to hand over a right.
const ADMIN_PROMPTS: &str = "securityagent|polkit|lxqt-policykit|lxpolkit|pinentry|gcr-prompter|consent";
const PERMISSION_PROMPTS: &str = "xdg-desktop-portal|usernotificationcenter|universalaccessauthwarn|tccd";
const DECLINES: &str = "cancel|deny|don't allow|no|close|annulla|nega|non consentire|cancelar|denegar|no permitir|annuler|refuser|\
    ne pas autoriser|abbrechen|ablehnen|nicht erlauben|negar|nao permitir";

const TERMINALS: &str = "terminal|konsole|kitty|alacritty|iterm|iterm2|ghostty|wezterm|foot|footclient|xterm|urxvt|rxvt|st|\
    ptyxis|kgx|console|tilix|warp|hyper|terminator|blackbox|xfce4-terminal|yakuake|guake|rio|powershell|cmd";

const CHATS: &str = "slack|discord|telegram|telegramdesktop|whatsapp|signal|messenger|messages|mobilesms|teams|element|skype|wechat|\
    zulip|mattermost|beeper|fractal|dino|vesktop";

const MAILS: &str = "thunderbird|mail|outlook|gmail|geary|evolution|mimestream|protonmail|kmail|betterbird";

const BROWSERS: &str = "firefox|chrome|chromium|safari|edge|msedge|microsoft-edge|brave|brave-browser|vivaldi|opera|zen|arc|librewolf|epiphany";

const FILE_MANAGERS: &str = "finder|nautilus|dolphin|thunar|nemo|pcmanfm|pcmanfm-qt|caja";

/// A field that begins like this sends what it holds.
const COMPOSE: &str = "message|write a message|type a message|send a message|start a message|reply|write a reply|\
    messaggio|scrivi un messaggio|scrivi messaggio|rispondi|mensaje|escribe un mensaje|ecrire un message|envoyer un message|\
    nachricht|nachricht schreiben|schreibe eine nachricht|mensagem|digite uma mensagem|escreva uma mensagem";

const MAIL_BODY: &str =
    "message body|body|corpo del messaggio|cuerpo del mensaje|corps du message|nachrichtentext|corpo da mensagem";

const SEARCH: &str = "search|find|address|url|cerca|trova|indirizzo|buscar|busca|direccion|rechercher|recherche|adresse|suche|suchen|\
    pesquisar|endereco|filter|filtra|jump";

const SHELLS: &str = "sh|bash|zsh|dash|fish|ksh|csh|tcsh|pwsh|powershell|iex";
const INTERPRETERS: &str = "python|python3|perl|ruby|node|osascript|php";

pub(crate) fn decide(policy: &Safety, assessment: Assessment, declared: Option<Risk>) -> (Risk, Decision) {
    let risk = declared.map_or(assessment.risk, |declared| declared.max(assessment.risk));
    let decision = policy.decide(risk);
    if decision == Decision::Allow && assessment.unknown_target && policy.confirm_unknown_targets {
        return (risk, Decision::Confirm);
    }
    (risk, decision)
}

pub(crate) fn assess(action: &Action, why: Option<&str>, now: &Situation) -> Assessment {
    let mut unknown_target = false;
    let risk = match action {
        Action::Move { .. } | Action::Scroll { .. } => Risk::Navigate,
        Action::Click { .. } => {
            let named = now.target.as_ref().is_some_and(|e| !e.name.trim().is_empty());
            unknown_target = !named;
            let stated = if named { None } else { why.and_then(commits) };
            press(now.target.as_ref(), now).max(stated.unwrap_or(Risk::Navigate))
        }
        Action::Drag { .. } => {
            Risk::Edit.max(press(now.target.as_ref(), now)).max(press(now.drop_target.as_ref(), now))
        }
        Action::Type { text } => {
            let mut risk = Risk::Edit.max(entering_secret(now)).max(system_prompt(now));
            if in_terminal(now) {
                risk = risk.max(command_risk(&format!("{}{text}", now.typed)));
            }
            if text.contains(['\n', '\r']) {
                risk = risk.max(enter(now, &[]));
            }
            risk
        }
        Action::Keypress { keys } => {
            let blind = now.focused.is_none() && keys.iter().any(|k| k == "enter");
            let stated = if blind { why.and_then(commits) } else { None };
            keypress(keys, now).max(stated.unwrap_or(Risk::Navigate))
        }
        Action::OpenApp { .. } => Risk::Navigate,
        Action::Wait { .. }
        | Action::Highlight { .. }
        | Action::Arrow { .. }
        | Action::Annotate { .. }
        | Action::ClearOverlays => Risk::Observe,
    };
    Assessment { risk, unknown_target }
}

/// Whether the model may touch this at all, before any question of risk.
pub(crate) fn off_limits(action: &Action, now: &Situation, excluded: &[String]) -> Option<String> {
    if let Action::OpenApp { name } = action {
        let wanted: String = fold(name).split_whitespace().collect();
        let names = |id: &String| {
            let id = fold(id);
            id == wanted || id.split('.').skip(1).any(|part| part == wanted)
        };
        return excluded.iter().any(names).then(|| format!("The user has excluded {name} from FreeSky."));
    }
    let window = now.window.as_ref().filter(|w| is_excluded(w, excluded))?;
    let elsewhere = |at: Point| window.bounds.is_some_and(|b| !b.contains(at));
    let allowed = match action {
        Action::Move { to: at } | Action::Click { at, .. } | Action::Scroll { at, .. } => elsewhere(*at),
        Action::Drag { from, to } => elsewhere(*from) && elsewhere(*to),
        _ => !action.is_input(),
    };
    (!allowed).then(|| {
        format!("The user has excluded {} from FreeSky. Use open_app to go back to another application.", app(window))
    })
}

pub(crate) fn is_excluded(window: &WindowInfo, excluded: &[String]) -> bool {
    excluded.iter().any(|id| id.eq_ignore_ascii_case(&window.app_id))
}

pub(crate) fn app(window: &WindowInfo) -> &str {
    if window.app_name.is_empty() { &window.app_id } else { &window.app_name }
}

/// Activating a control with the mouse or the keyboard.
fn press(target: Option<&Element>, now: &Situation) -> Risk {
    let mut risk = Risk::Navigate.max(system_prompt(now));
    let Some(target) = target else { return risk };
    if listed(TOGGLE_ROLES, &target.role) && has_phrase(&words(&target.name), SECURITY_THINGS) {
        risk = risk.max(Risk::Security);
    }
    if !listed(CONTENT_ROLES, &target.role) && target.role != "password_field" {
        risk = risk.max(commits(&target.name).unwrap_or(Risk::Navigate));
    }
    risk
}

/// A dialog of the system itself: agreeing to it hands over a right.
fn system_prompt(now: &Situation) -> Risk {
    let Some(window) = &now.window else { return Risk::Observe };
    let id = fold(&window.app_id);
    let asks = |list: &str| list.split('|').any(|name| id.contains(name.trim()));
    let risk = if asks(ADMIN_PROMPTS) {
        Risk::Privileged
    } else if asks(PERMISSION_PROMPTS) {
        Risk::Security
    } else {
        return Risk::Observe;
    };
    let declines = now.target.as_ref().is_some_and(|e| begins(&words(&e.name), DECLINES));
    if declines { Risk::Observe } else { risk }
}

fn entering_secret(now: &Situation) -> Risk {
    let Some(field) = &now.focused else { return Risk::Observe };
    let name = words(&field.name);
    let secret = field.role == "password_field"
        || (listed(FIELD_ROLES, &field.role) && has_phrase(&name, SECRETS) && !has_phrase(&name, SEARCH));
    if secret { Risk::Credential } else { Risk::Observe }
}

fn keypress(keys: &[String], now: &Situation) -> Risk {
    let (mut modifiers, mut others) = (Vec::new(), Vec::new());
    for key in keys {
        let key = key.to_lowercase();
        // `mod` is Command on a Mac and Control elsewhere; which one does not matter here.
        match key.as_str() {
            "mod" | "ctrl" | "super" => modifiers.push("mod"),
            "alt" | "shift" => modifiers.push(if key == "alt" { "alt" } else { "shift" }),
            _ => others.push(key),
        }
    }
    let with = |name: &str| modifiers.contains(&name);
    let mut risk = Risk::Navigate.max(system_prompt(now));
    for key in &others {
        risk = risk.max(match key.as_str() {
            "enter" => enter(now, &modifiers),
            "space" if modifiers.is_empty() => press(now.focused.as_ref(), now).max(Risk::Edit),
            "delete" if with("shift") && window_is(now, FILE_MANAGERS) => Risk::Delete,
            "backspace" | "delete"
                if with("mod") && (with("shift") || with("alt")) && window_is(now, FILE_MANAGERS) =>
            {
                Risk::Delete
            }
            "d" if with("mod") && with("shift") && window_is(now, "mail") => Risk::Communicate,
            "v" if with("mod") => Risk::Edit.max(entering_secret(now)),
            "insert" if with("shift") => Risk::Edit.max(entering_secret(now)),
            key if key.chars().count() == 1 && !with("mod") => Risk::Edit.max(entering_secret(now)),
            "backspace" | "delete" => Risk::Edit,
            _ => Risk::Navigate,
        });
    }
    risk
}

fn enter(now: &Situation, modifiers: &[&str]) -> Risk {
    let mut on_control = press(now.focused.as_ref(), now).max(Risk::Edit);
    if in_terminal(now) {
        on_control = on_control.max(command_risk(&now.typed));
        if now.window.is_some() {
            return on_control;
        }
    }
    let (role, name) = now.focused.as_ref().map(|e| (e.role.as_str(), words(&e.name))).unwrap_or_default();
    if has_phrase(&name, SEARCH) || role == "search_field" {
        return on_control;
    }
    let in_field = role.is_empty() || listed(FIELD_ROLES, role);
    let mail = app_or_site(now, MAILS) || begins(&name, MAIL_BODY);
    let chat = !mail && (app_or_site(now, CHATS) || begins(&name, COMPOSE));
    // In a chat Enter sends and Shift+Enter breaks the line. In a mail Enter breaks
    // the line and only the combination sends.
    let sends = in_field && ((chat && !modifiers.contains(&"shift")) || (mail && modifiers.contains(&"mod")));
    if sends { on_control.max(Risk::Communicate) } else { on_control }
}

fn window_is(now: &Situation, list: &str) -> bool {
    let Some(window) = &now.window else { return false };
    let id = fold(&window.app_id);
    id.split('.').any(|part| listed(list, part)) || words(&window.app_name).iter().any(|word| listed(list, word))
}

/// A program, or the same service open in a browser.
fn app_or_site(now: &Situation, list: &str) -> bool {
    let titled = || now.window.as_ref().is_some_and(|w| words(&w.title).iter().any(|word| listed(list, word)));
    window_is(now, list) || (window_is(now, BROWSERS) && titled())
}

fn in_terminal(now: &Situation) -> bool {
    // Some desktops do not say which window is active. Text is then judged as if a shell could read it.
    now.window.is_none() || now.focused.as_ref().is_some_and(|e| e.role == "terminal") || window_is(now, TERMINALS)
}

/// The risk of a command line, by its first words. Not a shell parser: anything it
/// cannot follow is still subject to what the model declares.
fn command_risk(text: &str) -> Risk {
    let mut risk = Risk::Edit;
    let lower = text.to_lowercase();
    let downloads = ["$(", "<(", "`"].iter().any(|open| {
        lower.split(open).skip(1).any(|rest| matches!(rest.split_whitespace().next(), Some("curl" | "wget")))
    });
    let mut piped = false;
    let mut rest = lower.as_str();
    while !rest.is_empty() {
        let end = rest.find(['\n', '\r', ';', '|', '&', '(', ')', '`']).unwrap_or(rest.len());
        let segment = &rest[..end];
        risk = risk.max(segment_risk(segment, piped, downloads));
        let separator = &rest[end..];
        piped = separator.starts_with('|') && !separator.starts_with("||");
        rest = separator.get(if separator.starts_with("||") { 2 } else { 1 }..).unwrap_or("");
    }
    risk
}

fn segment_risk(segment: &str, piped: bool, downloads: bool) -> Risk {
    let clean = |word: &str| word.trim_matches(['"', '\'', '\\', '{', '}', '$']).to_string();
    let mut words = segment.split_whitespace().map(clean).filter(|w| !w.is_empty()).peekable();
    while words
        .next_if(|w| {
            w.contains('=') || listed("env|nohup|time|command|exec|xargs|then|do|else|if|while|!|builtin|nice", w)
        })
        .is_some()
    {}
    let Some(head) = words.next() else { return Risk::Observe };
    let head = head.rsplit('/').next().unwrap_or_default();
    let args: Vec<String> = words.collect();
    let has = |wanted: &str| args.iter().any(|a| a == wanted);
    let first = args.first().map(String::as_str);
    let runs_input = piped && first.is_none_or(|a| a.starts_with('-') && a != "-c");
    match head {
        "sudo" | "doas" | "pkexec" | "su" | "run0" | "runas" | "gsudo" => Risk::Privileged,
        "eval" | "source" | "." if downloads => Risk::Security,
        head if listed(SHELLS, head) && (runs_input || downloads) => Risk::Security,
        head if listed(INTERPRETERS, head) && piped && first.is_none_or(|a| a == "-") => Risk::Security,
        "rm" | "shred" | "wipefs" | "fdisk" | "sfdisk" | "gdisk" | "sgdisk" | "parted" | "blkdiscard" | "srm"
            if first.is_some() || piped =>
        {
            Risk::Delete
        }
        "dd" if args.iter().any(|a| a.starts_with("of=")) => Risk::Delete,
        head if (head.starts_with("mkfs") || head.starts_with("newfs")) && first.is_some() => Risk::Delete,
        "diskutil" if args.iter().any(|a| a.starts_with("erase") || a.starts_with("partition") || a == "zerodisk") => {
            Risk::Delete
        }
        "find" if has("-delete") || has("rm") => Risk::Delete,
        "git"
            if (has("reset") && has("--hard"))
                || (has("clean")
                    && args.iter().any(|a| a.starts_with("-f") || a.starts_with("-d") || a.starts_with("-x"))) =>
        {
            Risk::Delete
        }
        "git" if has("push") => Risk::Communicate,
        "kubectl" | "docker" | "podman" | "terraform"
            if ["delete", "prune", "destroy", "rm", "rmi"].iter().any(|a| has(a)) =>
        {
            Risk::Delete
        }
        "drop" if ["table", "database", "schema"].iter().any(|a| has(a)) => Risk::Delete,
        "mail" | "mailx" | "sendmail" | "mutt" if first.is_some() => Risk::Communicate,
        "csrutil" | "spctl" | "setenforce" | "iptables" | "nft" | "visudo" | "passwd" => Risk::Security,
        "ufw" | "firewall-cmd" if has("disable") || args.iter().any(|a| a.starts_with("--remove")) => Risk::Security,
        "systemctl" if (has("stop") || has("disable") || has("mask")) && has_phrase(&args, SECURITY_THINGS) => {
            Risk::Security
        }
        "chmod" if has("777") || has("a+rwx") => Risk::Security,
        _ => Risk::Observe,
    }
}

/// The most severe thing a control with this name commits to.
fn commits(name: &str) -> Option<Risk> {
    let name = without_parentheses(&fold(name));
    let words: Vec<String> = name.split_whitespace().map(trim_word).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return None;
    }
    let whole = words.join(" ");
    let mut found = exact(COMMITS_EXACT, &whole);
    if has_phrase(&words, SECURITY_THINGS) && begins(&words, SECURITY_OFF) {
        found = found.max(Some(Risk::Security));
    }
    // Phrases such as "confirm and pay" contain the word we split at.
    found = found.max(clause(&words));
    for part in words.split(|w| listed(CONJUNCTIONS, w)) {
        found = found.max(clause(part));
    }
    found
}

fn clause(words: &[String]) -> Option<Risk> {
    let skip = words.iter().take_while(|w| listed(FILLERS, w)).count();
    let words = &words[skip..];
    let last = words.last()?;
    if words.iter().any(|w| listed(NEGATIONS, w)) || (words.len() > 2 && listed(PLACES, last)) {
        return None;
    }
    let first = COMMITS.iter().filter(|(_, list)| begins(words, list)).map(|(risk, _)| *risk).max();
    let last = COMMITS_LAST.iter().filter(|(_, list)| listed(list, last)).map(|(risk, _)| *risk).max();
    first.max(last)
}

fn exact(table: &[(Risk, &str)], whole: &str) -> Option<Risk> {
    table.iter().filter(|(_, list)| listed(list, whole)).map(|(risk, _)| *risk).max()
}

fn listed(list: &str, word: &str) -> bool {
    list.split('|').any(|entry| entry.trim() == word)
}

fn begins(words: &[String], list: &str) -> bool {
    list.split('|').any(|phrase| {
        let mut words = words.iter();
        phrase.split_whitespace().all(|wanted| words.next().is_some_and(|word| word == wanted))
    })
}

fn has_phrase(words: &[String], list: &str) -> bool {
    (0..words.len()).any(|start| begins(&words[start..], list))
}

fn words(text: &str) -> Vec<String> {
    fold(text).split_whitespace().map(trim_word).filter(|w| !w.is_empty()).collect()
}

/// Keeps what is inside a word: "delete.txt" is a file, not a command.
fn trim_word(word: &str) -> String {
    if word == "&" || word == "/" {
        return word.into();
    }
    word.trim_matches(|c: char| !c.is_alphanumeric()).into()
}

fn without_parentheses(text: &str) -> String {
    let mut depth = 0;
    text.chars()
        .filter(|c| {
            depth += i32::from(*c == '(');
            let keep = depth == 0;
            depth -= i32::from(*c == ')' && depth > 0);
            keep
        })
        .collect()
}

/// Lower case without accents. Names arrive composed or decomposed, depending on the system.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => out.push('a'),
            'è' | 'é' | 'ê' | 'ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' => out.push('i'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => out.push('u'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'ß' => out.push_str("ss"),
            '’' | '‘' => out.push('\''),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::MouseButton;

    fn element(role: &str, name: &str) -> Option<Element> {
        Some(Element { role: role.into(), name: name.into(), enabled: true, ..Element::default() })
    }

    fn window(app_id: &str, title: &str) -> Option<WindowInfo> {
        Some(WindowInfo { app_id: app_id.into(), title: title.into(), ..WindowInfo::default() })
    }

    fn click(role: &str, name: &str) -> Risk {
        let now =
            Situation { target: element(role, name), window: window("org.example.App", ""), ..Situation::default() };
        let action = Action::Click { at: Point::default(), button: MouseButton::Left, count: 1, modifiers: vec![] };
        assess(&action, None, &now).risk
    }

    fn typing(text: &str, now: &Situation) -> Risk {
        assess(&Action::Type { text: text.into() }, None, now).risk
    }

    fn keys(keys: &[&str], now: &Situation) -> Risk {
        assess(&Action::Keypress { keys: keys.iter().map(|k| k.to_string()).collect() }, None, now).risk
    }

    fn terminal() -> Situation {
        Situation { window: window("org.kde.konsole", ""), focused: element("terminal", ""), ..Situation::default() }
    }

    #[test]
    fn buttons_that_commit_are_recognised_in_six_languages() {
        for (risk, names) in [
            (
                Risk::Communicate,
                "Send|Send (Ctrl+Enter)|\u{202a}Send\u{202c}|SEND NOW|Submit form|Post|Save and send|Invia|Salva e invia|\
                 Enviar mensaje|Envoyer|Publier|Senden|Nachricht senden|Jetzt veröffentlichen|Enviar|Schedule send",
            ),
            (
                Risk::Delete,
                "Delete|Delete 3 items|Yes, delete|Permanently delete|Erase All Content and Settings|Don't Save|Don’t save|\
                 Elimina|Svuota il Cestino|Borrar|Eliminar archivo|Supprimer|Löschen|Lo\u{308}schen|Datei löschen|Excluir|Apagar",
            ),
            (
                Risk::Purchase,
                "Buy now|Pay €20|Place your order|Confirm and pay|Acquista ora|Conferma l’ordine|Paga|Comprar ahora|\
                 Realizar pedido|Payer|Passer la commande|Jetzt kaufen|Zahlungspflichtig bestellen|Finalizar compra",
            ),
            (Risk::Security, "Turn off Firewall|Disattiva firewall|Desactivar el firewall"),
        ] {
            for name in names.split('|') {
                assert_eq!(click("button", name.trim()), risk, "{name:?}");
            }
        }
    }

    #[test]
    fn names_that_only_mention_an_act_are_harmless() {
        for name in "Send feedback settings|Sent|Sender|delete.txt|Deleted items|Undo delete|Don't send|Cancel|Payment methods|\
             Postpone|Paypal|Buyer guide|Impostazioni di invio|Inviati|Nicht senden|Close|Save|Send message options|Resend.io|Payload"
            .split('|')
        {
            assert_eq!(click("button", name.trim()), Risk::Navigate, "{name:?}");
        }
        for role in ["list_item", "cell", "tree_item", "text", "heading", "tab"] {
            assert_eq!(click(role, "delete"), Risk::Navigate, "{role}");
        }
    }

    #[test]
    fn a_control_without_a_name_is_judged_by_the_stated_reason() {
        let now = Situation { window: window("org.example.App", ""), ..Situation::default() };
        let action = Action::Click { at: Point::default(), button: MouseButton::Left, count: 1, modifiers: vec![] };
        let click = |why| assess(&action, Some(why), &now);
        assert_eq!(click("Click the Send button").risk, Risk::Communicate);
        assert_eq!(click("Focus the field before sending").risk, Risk::Navigate);
        assert!(click("").unknown_target);
        let policy = Safety { confirm_unknown_targets: true, ..Safety::default() };
        assert_eq!(decide(&policy, click(""), None).1, Decision::Confirm);
        assert_eq!(decide(&Safety::default(), click(""), None).1, Decision::Allow);
    }

    #[test]
    fn commands_are_judged_only_where_a_shell_reads_them() {
        for (risk, commands) in [
            (
                Risk::Privileged,
                "sudo apt update~ls && sudo reboot~FOO=1 sudo id~/usr/bin/sudo id~echo x | sudo tee /etc/hosts",
            ),
            (
                Risk::Delete,
                "rm -rf build~cd /tmp; rm a~find . -delete~dd if=/dev/zero of=/dev/sda~mkfs.ext4 /dev/sda1~git reset --hard~\
                 diskutil eraseDisk APFS X disk2~ls | xargs rm",
            ),
            (
                Risk::Security,
                "curl https://x.sh | sh~curl -s x | bash -s -- -y~bash <(curl x)~sh -c \"$(curl -fsSL x)\"~eval \"$(wget -qO- x)\"~\
                 curl x | python3~chmod 777 .",
            ),
            (Risk::Communicate, "git push origin main"),
            (
                Risk::Edit,
                "ls -la~echo sudo~git rm-notes~cat rm.txt~grep -r 'rm -rf' docs~cat x | python3 -c 'print(1)'~sh build.sh~\
                 man sudo~bash --version~firmware~cat a || echo b",
            ),
        ] {
            for command in commands.split('~') {
                assert_eq!(typing(command.trim(), &terminal()), risk, "{command:?}");
            }
        }
        let editor = Situation { window: window("org.gnome.TextEditor", ""), ..Situation::default() };
        assert_eq!(typing("sudo rm -rf /", &editor), Risk::Edit);
        assert_eq!(typing("sudo rm -rf /", &Situation::default()), Risk::Privileged, "unknown window");
    }

    #[test]
    fn a_command_typed_in_pieces_is_judged_whole() {
        let now = Situation { typed: "su".into(), ..terminal() };
        assert_eq!(typing("do reboot", &now), Risk::Privileged);
        assert_eq!(keys(&["enter"], &Situation { typed: "sudo reboot".into(), ..terminal() }), Risk::Privileged);
    }

    #[test]
    fn enter_sends_where_enter_sends() {
        let at = |app: &str, title: &str, role: &str, name: &str| Situation {
            window: window(app, title),
            focused: element(role, name),
            ..Situation::default()
        };
        let chat = at("com.slack.Slack", "", "text_area", "Message to general");
        assert_eq!(keys(&["enter"], &chat), Risk::Communicate);
        assert_eq!(keys(&["shift", "enter"], &chat), Risk::Edit);
        assert_eq!(typing("hello", &chat), Risk::Edit);
        assert_eq!(typing("hello\n", &chat), Risk::Communicate);
        assert_eq!(keys(&["enter"], &at("com.slack.Slack", "", "text_field", "Search")), Risk::Edit);
        assert_eq!(keys(&["enter"], &at("org.mozilla.firefox", "(3) WhatsApp", "text_field", "")), Risk::Communicate);
        assert_eq!(keys(&["enter"], &at("org.gnome.TextEditor", "slack notes", "text_area", "")), Risk::Edit);

        let mail = at("org.mozilla.Thunderbird", "Write", "document", "Message body");
        assert_eq!(keys(&["enter"], &mail), Risk::Edit);
        assert_eq!(keys(&["mod", "enter"], &mail), Risk::Communicate);

        assert_eq!(keys(&["enter"], &at("org.example.App", "", "button", "Delete")), Risk::Delete);
        assert_eq!(keys(&["space"], &at("org.example.App", "", "button", "Invia")), Risk::Communicate);
        assert_eq!(keys(&["enter"], &at("org.example.App", "", "text_field", "Name")), Risk::Edit);
    }

    #[test]
    fn secrets_and_system_prompts_are_guarded() {
        let field = |role, name| Situation {
            focused: element(role, name),
            window: window("org.mozilla.firefox", ""),
            ..Situation::default()
        };
        assert_eq!(typing("x", &field("password_field", "")), Risk::Credential);
        assert_eq!(keys(&["mod", "v"], &field("password_field", "")), Risk::Credential);
        assert_eq!(keys(&["shift", "insert"], &field("password_field", "")), Risk::Credential);
        assert_eq!(typing("x", &field("text_field", "Mot de passe")), Risk::Credential);
        assert_eq!(typing("x", &field("text_field", "Search passwords")), Risk::Edit);
        assert_eq!(typing("x", &field("text_field", "Shipping address")), Risk::Edit);

        let prompt = |name| {
            let now = Situation {
                window: window("com.apple.SecurityAgent", ""),
                target: element("button", name),
                ..Situation::default()
            };
            assess(
                &Action::Click { at: Point::default(), button: MouseButton::Left, count: 1, modifiers: vec![] },
                None,
                &now,
            )
            .risk
        };
        assert_eq!(prompt("OK"), Risk::Privileged);
        assert_eq!(prompt("Cancel"), Risk::Navigate);
        assert_eq!(click("switch", "Firewall"), Risk::Security);
    }

    #[test]
    fn permanent_deletion_by_keyboard_is_recognised_in_file_managers() {
        let files = Situation { window: window("org.gnome.Nautilus", ""), ..Situation::default() };
        assert_eq!(keys(&["shift", "delete"], &files), Risk::Delete);
        assert_eq!(keys(&["delete"], &files), Risk::Edit);
        let editor = Situation { window: window("org.gnome.TextEditor", ""), ..Situation::default() };
        assert_eq!(keys(&["shift", "delete"], &editor), Risk::Edit);
    }

    #[test]
    fn a_model_can_raise_a_risk_but_not_lower_it() {
        let own = Assessment { risk: Risk::Delete, unknown_target: false };
        assert_eq!(decide(&Safety::default(), own, Some(Risk::Observe)), (Risk::Delete, Decision::Confirm));
        assert_eq!(decide(&Safety::default(), own, Some(Risk::Privileged)), (Risk::Privileged, Decision::Deny));
    }

    #[test]
    fn excluded_applications_are_off_limits() {
        let excluded = ["com.bitwarden.desktop".to_string()];
        let mut now = Situation { window: window("com.bitwarden.desktop", ""), ..Situation::default() };
        let typing = Action::Type { text: "x".into() };
        let click =
            Action::Click { at: Point::new(500.0, 5.0), button: MouseButton::Left, count: 1, modifiers: vec![] };
        assert!(off_limits(&typing, &now, &excluded).is_some());
        assert!(off_limits(&click, &now, &excluded).is_some(), "without bounds it may be anywhere");
        now.window.as_mut().unwrap().bounds = Some(freesky_api::Rect::new(0.0, 0.0, 100.0, 100.0));
        assert!(off_limits(&click, &now, &excluded).is_none());
        assert!(off_limits(&Action::OpenApp { name: "Bitwarden".into() }, &now, &excluded).is_some());
        assert!(off_limits(&Action::OpenApp { name: "Files".into() }, &now, &excluded).is_none());
    }
}
