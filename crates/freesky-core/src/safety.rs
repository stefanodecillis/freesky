//! FreeSky's own opinion of what an action would do, formed without the model.
//!
//! Everything here is a pure function of what the desktop says about the controls,
//! the window, the keys and the text. A missing name is not evidence of safety, so
//! the model's stated reason is read instead; it can raise a risk, never lower one.

use freesky_api::{
    Action, MouseButton, Point, Risk,
    config::{Decision, Safety},
    platform::{APP_ID, Element, WindowInfo},
};

use crate::commands;

/// What the desktop looked like just before the action.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Situation {
    /// Under the pointer; for a drag, under its start.
    pub target: Option<Element>,
    /// Under the end of a drag.
    pub drop_target: Option<Element>,
    pub focused: Option<Element>,
    /// The active one, which has the keyboard.
    pub window: Option<WindowInfo>,
    /// Those under the pointer and under the end of a drag, where the desktop knows.
    pub under: Option<WindowInfo>,
    pub drop_under: Option<WindowInfo>,
    /// What the line holds that Enter would send off.
    pub line: Line,
    /// The name of the default browser. Nobody can list all there are.
    pub browser: Option<String>,
}

/// Typed by us since the last Enter.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Line {
    pub text: String,
    /// Something else changed it too: a paste, the history, a completion.
    pub unseen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Assessment {
    pub risk: Risk,
    /// The control that would be clicked has no readable name.
    pub unknown_target: bool,
    /// Enter would run a command that is not, or not only, what we typed.
    pub unseen_command: bool,
    /// A control that says it saves, and nothing else.
    pub plainly_saves: bool,
}

/// Words with which one binds oneself.
const AGREES: &str = "i agree|i accept|i have read|i've read|i confirm|i certify|i declare|i consent|i acknowledge|i authorize|\
    i authorise|i understand and|agree to|agree and|accept terms|accept the terms|accept license|\
    accept the license|accept agreement|accept the agreement|accetto|ho letto|dichiaro|acconsento|autorizzo|\
    confermo di|confermo che|accetta i termini|accetta le condizioni|accetta termini|acepto|he leido|declaro|\
    autorizo|consiento|estoy de acuerdo|j'accepte|j'ai lu|j'autorise|je certifie|je declare|je consens|\
    ich stimme|ich akzeptiere|ich habe die|ich bestatige|ich erklare|ich willige|aceito|li e|concordo";

/// Names of controls that commit to something, `|`-separated, without accents.
/// These count when they begin the name: "Send message", "Elimina file".
const COMMITS: &[(Risk, &str)] = &[
    (Risk::Agree, AGREES),
    (
        Risk::Communicate,
        "send|submit|publish|tweet|repost|create pull request|create issue|create release|merge pull request|\
         confirm merge|squash and merge|rebase and merge|confirm squash and merge|confirm rebase and merge|\
         accept invitation|add comment|post comment|leave comment|aggiungi commento|invia|inviare|spedisci|pubblica|\
         enviar|envia|publicar|publica|envoyer|envoie|publier|soumettre|senden|absenden|abschicken|versenden|\
         veroffentlichen|einreichen",
    ),
    (
        Risk::Delete,
        "delete|erase|uninstall|wipe|empty trash|empty the trash|empty bin|empty recycle bin|clear all data|\
         clear data|close account|delete account|deactivate account|clear browsing data|clear history|\
         clear search history|clear recent history|clear cookies|factory reset|format disk|format partition|\
         close without saving|quit without saving|exit without saving|discard all|discard draft|overwrite|\
         chiudi senza salvare|esci senza salvare|cancella dati|cancella cronologia|sovrascrivi|cerrar sin guardar|\
         salir sin guardar|borrar datos|sobrescribir|fermer sans enregistrer|quitter sans enregistrer|\
         effacer les donnees|ecraser|ohne speichern schliessen|schliessen ohne speichern|daten loschen|uberschreiben|\
         fechar sem salvar|sair sem salvar|limpar dados|sobrescrever|elimina|eliminare|cancella|cancellare|\
         svuota cestino|svuota il cestino|disinstalla|eliminar|borrar|borra|vaciar papelera|vaciar la papelera|\
         desinstalar|supprimer|effacer|vider la corbeille|desinstaller|loschen|endgultig loschen|papierkorb leeren|\
         deinstallieren|excluir|apagar|esvaziar lixeira|esvaziar a lixeira",
    ),
    (
        Risk::Purchase,
        "buy|pay|purchase|place order|place your order|place the order|complete order|complete purchase|\
         confirm order|confirm purchase|confirm payment|confirm and pay|order now|donate|start subscription|\
         confirm subscription|complete booking|confirm booking|confirm reservation|book now|reserve now|place bid|\
         confirm bid|confirm transfer|transfer now|send money|send payment|prenota ora|conferma prenotazione|\
         completa prenotazione|conferma bonifico|conferma trasferimento|fai offerta|reservar ahora|confirmar reserva|\
         confirmar transferencia|reserver maintenant|confirmer la reservation|confirmer le virement|jetzt buchen|\
         verbindlich buchen|buchung bestatigen|uberweisung bestatigen|jetzt uberweisen|reservar agora|acquista|\
         acquistare|compra|comprare|paga|pagare|conferma ordine|conferma l'ordine|conferma acquisto|\
         conferma l'acquisto|conferma pagamento|completa ordine|completa l'ordine|completa l'acquisto|ordina ora|\
         effettua ordine|effettua l'ordine|invia ordine|invia l'ordine|comprar|pagar|realizar pedido|\
         realizar el pedido|hacer pedido|confirmar pedido|confirmar compra|confirmar pago|tramitar pedido|\
         finalizar compra|finalizar pedido|fazer pedido|confirmar pagamento|acheter|payer|commander|passer commande|\
         passer la commande|confirmer la commande|confirmer l'achat|confirmer le paiement|valider la commande|kaufen|\
         bezahlen|zahlen|bestellen|zahlungspflichtig bestellen|kostenpflichtig bestellen|bestellung aufgeben|\
         kauf abschliessen",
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
        Risk::Purchase,
        "transfer|withdraw|sell|trasferisci|preleva|vendi|transferir|retirar|vender|vendre|uberweisen|verkaufen",
    ),
    (
        Risk::Communicate,
        "merge|go live|adopt and sign|sign and send|sign and submit|comment|commenta|comentar|commenter|kommentieren|\
         retweet|post|post now|post all|post comment|post reply|schedule send|share now|call|chiama|llamar|appeler|\
         anrufen|ligar",
    ),
    (
        Risk::Delete,
        "cancel order|cancel booking|cancel reservation|cancel subscription|cancel membership|annulla ordine|\
         annulla prenotazione|annulla abbonamento|empty|svuota|vaciar|vider|leeren|esvaziar|replace|sostituisci|\
         reemplazar|remplacer|ersetzen|substituir|discard|discard changes|don't save|scarta|scarta modifiche|\
         scarta le modifiche|non salvare|descartar|descartar cambios|no guardar|ne pas enregistrer|\
         ignorer les modifications|verwerfen|anderungen verwerfen|nicht speichern|nicht sichern|descartar alteracoes|\
         nao salvar|nao guardar",
    ),
];

/// Whole names. "Save and send" is not among them.
const SAVES: &str = "save|save changes|save as|save file|save draft|salva|salva modifiche|salva con nome|guardar|\
    guardar cambios|guardar como|enregistrer|enregistrer sous|speichern|sichern|speichern unter|salvar|salvar como";

/// "Send feedback settings" opens a page about sending.
const PLACES: &str = "settings|options|preferences|help|policy|tutorial|guide|shortcut|shortcuts|impostazioni|\
    opzioni|preferenze|aiuto|guida|ajustes|configuracion|opciones|preferencias|ayuda|parametres|aide|einstellungen|\
    optionen|hilfe|configuracoes|opcoes|ajuda";

/// They begin like something final and can be undone: the order of drawings, a search field.
const HARMLESS: &str = "send to back|send backward|send backwards|send to background|invia dietro|porta dietro|\
    enviar al fondo|enviar atras|envoyer a l'arriere|envoyer au fond|mettre a l'arriere|enviar para tras|\
    clear search|clear filter|clear filters|clear selection|clear formatting|pay attention";

/// What a field holds until one types something else. "Cancella ricerca" empties the field.
const FIELD_CONTENTS: &str = "ricerca|recherche|suche|sucheingabe|busqueda|pesquisa|busca|search|filter|filters|\
    filtro|filtri|filtros|filtre|filtres|selection|selezione|seleccion|auswahl|selecao|formatting|formattazione|\
    eingabe";

const RECORDS: &str = "history|cronologia|verlauf|historial|historique|historico|saved|index";

const NEGATIONS: &str =
    "don't|not|never|cancel|undo|non|annulla|no|cancelar|deshacer|ne|annuler|nicht|abbrechen|desfazer|nao";

const FILLERS: &str = "yes|ok|okay|si|oui|ja|sim|please|permanently|definitivamente|jetzt|now|click|press|tap|enter|\
    return|clicking|pressing|on|the|button|to|and|then|final";

const CONJUNCTIONS: &str = "and|&|e|ed|y|et|und|then|/";

/// Roles whose name is content (a file, a message, a heading), not a command.
const CONTENT_ROLES: &str = "list_item|item|cell|table_cell|row|tree_item|label|text|static_text|paragraph|heading|\
    image|document|text_field|text_area|search_field|combo_box|entry|editor|window|tab|icon|status_bar|terminal";

const FIELD_ROLES: &str = "text_field|text_area|search_field|entry|editor|combo_box|document|password_field";

const TOGGLE_ROLES: &str = "switch|toggle|toggle_button|checkbox|check_box";

/// Ticking these sends, buys and deletes nothing, whatever they are called: "Buy milk".
const CHECK_ROLES: &str = "switch|toggle|checkbox|check_box";

const SECURITY_OFF: &str = "disable|deactivate|turn off|stop|allow|disattiva|disabilita|consenti|desactivar|\
    deshabilitar|permitir|desactiver|autoriser|deaktivieren|ausschalten|erlauben|desativar";

const SECURITY_THINGS: &str = "firewall|antivirus|filevault|gatekeeper|selinux|apparmor|encryption|protection|\
    defender|remote login|remote access|remote debugging|two-factor|2fa|vpn kill switch|secure boot|crittografia|protezione|cifrado|\
    proteccion|chiffrement|verschlusselung|virenschutz|criptografia|protecao";

/// Whoever has one of these gets in without a password.
const ACCESS_KEYS: &str = "api key|api keys|access key|access keys|secret key|secret keys|private key|private keys|\
    ssh key|ssh keys|deploy key|signing key|account key|client secret|client secrets|webhook secret|passkey|passkeys|\
    app password|access token|chiave api|chiave ssh|clave api|clave ssh|cle api|cle ssh|api schlussel|ssh schlussel|\
    chave api|chave ssh";

/// These can be something else as well: something is added to them, or they are reported.
const ACCESS_PAPERS: &str = "token|tokens|certificate|certificates|credential|credentials|secret|secrets|certificato|\
    credenziali|certificado|credenciales|certificat|identifiants|zertifikat|credenciais";

const ACCESS_MADE: &str = "create|creating|generate|generating|regenerate|regenerating|issue|issuing|new|roll|rotate|\
    rotating|reset|request|requesting|crea|genera|rigenera|emetti|nuovo|nuova|richiedi|crear|generar|nuevo|nueva|\
    solicitar|creer|generer|nouveau|nouvelle|demander|neuer|neues|neuen|criar|gerar|novo|nova";

const ACCESS_ADDED: &str = "add|adding|aggiungi|anadir|ajouter|hinzufugen|adicionar";

/// German puts it last: "Zertifikat erstellen".
const ACCESS_MADE_LAST: &str = "erstellen|erzeugen|generieren|anfordern";

/// A bare "key" can be one of a piano.
const KEY_MADE: &str = "create key|create a key|create new key|create a new key|generate key|generate a key|\
    generate new key|generate a new key|generate the key|create the key";

/// Right beside it, one of these makes it another kind of token or certificate: a colour in a design, a limit, a diploma.
const OTHER_PAPERS: &str =
    "design|color|colour|limit|limits|count|template|gift|award|course|completion|attendance|birth";

/// Before it, one of these says that there is none. "SSH key without passphrase" is one.
const WITHOUT: &str = "without|senza|sin|sans|ohne|sem";

/// Buttons whose name does not tell what they do. What the model says about the step counts then, too.
const VAGUE: &str = "continue|confirm|generate|create|next|finish|done|ok|okay|yes|proceed|apply|continua|conferma|genera|\
    crea|avanti|fine|fatto|si|procedi|applica|continuar|confirmar|generar|crear|siguiente|finalizar|aceptar|aplicar|\
    continuer|confirmer|generer|creer|suivant|terminer|oui|appliquer|weiter|bestatigen|erzeugen|erstellen|fertig|ja|\
    anwenden|gerar|criar|seguinte|concluir|sim";

const SECRETS: &str = "password|passcode|passphrase|pin|cvv|cvc|passwort|kennwort|contrasena|mot de passe|senha|\
    parola chiave|api key|secret key|private key|one-time code|verification code|codice di verifica|recovery code|\
    recovery key";

/// Dialogs in which the system asks the user to hand over a right.
const ADMIN_PROMPTS: &str = "securityagent|localauthentication|coreauth|polkit|lxqt-policykit|lxpolkit|pinentry|\
    gcr-prompter|consent";
const PERMISSION_PROMPTS: &str =
    "xdg-desktop-portal|usernotificationcenter|universalaccessauthwarn|tccd|coreservicesuiagent";
const DECLINES: &str = "cancel|deny|don't allow|no|close|annulla|nega|non consentire|cancelar|denegar|no permitir|\
    annuler|refuser|ne pas autoriser|abbrechen|ablehnen|nicht erlauben|negar|nao permitir";

const TERMINALS: &str = "terminal|konsole|kitty|alacritty|iterm|iterm2|ghostty|wezterm|foot|footclient|xterm|urxvt|\
    rxvt|st|ptyxis|kgx|console|tilix|warp|hyper|terminator|blackbox|xfce4-terminal|yakuake|guake|rio|powershell|cmd|\
    krunner|rofi|wofi|fuzzel|tofi|bemenu|dmenu|ulauncher|albert";

/// How a terminal inside another program is called: "Terminal 1, bash", "Terminal input".
const TERMINAL_NAMES: &str = "terminal|terminale|konsole";

/// Menu items that put something on the line that nobody has read.
const PASTES: &str = "paste|incolla|pegar|coller|einfugen|colar";

const CHATS: &str = "slack|discord|telegram|telegramdesktop|whatsapp|signal|messenger|messages|mobilesms|teams|\
    element|skype|wechat|zulip|mattermost|beeper|fractal|dino|vesktop";

const MAILS: &str = "thunderbird|mail|outlook|gmail|geary|evolution|mimestream|protonmail|kmail|betterbird";

/// How the same services call themselves in the title of a page.
const CHAT_SITES: &str = "slack|discord|telegram|telegram web|whatsapp|whatsapp web|messenger|microsoft teams|\
    google chat|zulip|mattermost|element|signal|instagram|instagram direct";
const MAIL_SITES: &str =
    "gmail|outlook|outlook.com|proton mail|yahoo mail|roundcube webmail|zimbra|fastmail|icloud mail|icloud";

const BROWSERS: &str = "firefox|chrome|chromium|safari|edge|msedge|microsoft-edge|brave|brave-browser|vivaldi|opera|\
    zen|arc|librewolf|epiphany|helium";

const FILE_MANAGERS: &str = "finder|nautilus|dolphin|thunar|nemo|pcmanfm|pcmanfm-qt|caja";
const TRASH: &str = "trash|bin|cestino|papelera|corbeille|papierkorb|lixeira|lixo";

/// A field that begins like this sends what it holds when Enter is pressed.
const COMPOSE: &str = "write a comment|write a reply|scrivi un commento|escribe un comentario|ecrivez un commentaire|\
    kommentar schreiben|escreva um comentario|message|write a message|type a message|send a message|start a message|\
    reply|messaggio|scrivi un messaggio|scrivi messaggio|rispondi|mensaje|escribe un mensaje|ecrire un message|\
    envoyer un message|nachricht|nachricht schreiben|schreibe eine nachricht|mensagem|digite uma mensagem|\
    escreva uma mensagem";

/// In these Enter breaks the line, and only the combination sends.
const MAIL_BODY: &str = "comment|add a comment|add your comment|leave a comment|commento|aggiungi un commento|\
    comentario|commentaire|kommentar|message body|body|corpo del messaggio|cuerpo del mensaje|corps du message|\
    nachrichtentext|corpo da mensagem";

const SEARCH: &str = "search|find|address|url|cerca|trova|indirizzo|buscar|busca|direccion|rechercher|recherche|\
    adresse|suche|suchen|pesquisar|endereco|filter|filtra|jump";

pub(crate) fn decide(policy: &Safety, assessment: Assessment, declared: Option<Risk>) -> (Risk, Decision) {
    // The one claim of a model that does not count. Small models take every "Save" in a form
    // for sending it, and people who are asked about that stop reading the questions.
    let declared = declared.filter(|declared| !(assessment.plainly_saves && *declared == Risk::Communicate));
    let risk = declared.map_or(assessment.risk, |declared| declared.max(assessment.risk));
    let decision = policy.decide(risk);
    let blind = assessment.unseen_command || (assessment.unknown_target && policy.confirm_unknown_targets);
    if decision == Decision::Allow && blind { (risk, Decision::Confirm) } else { (risk, decision) }
}

pub(crate) fn assess(action: &Action, why: Option<&str>, now: &Situation) -> Assessment {
    let (mut unknown_target, mut unseen_command, mut plainly_saves) = (false, false, false);
    let risk = match action {
        Action::Move { .. } | Action::Scroll { .. } => Risk::Navigate,
        Action::Click { .. } => {
            let named = now.target.as_ref().is_some_and(|e| !e.name.trim().is_empty());
            unknown_target = !named;
            plainly_saves = now.target.as_ref().is_some_and(|e| listed(SAVES, &words(&e.name).join(" ")));
            let vague = now.target.as_ref().is_some_and(|e| listed(VAGUE, &words(&e.name).join(" ")));
            let stated = if named && !vague { None } else { why.and_then(commits) };
            press(now.target.as_ref(), now).max(stated.unwrap_or(Risk::Navigate))
        }
        Action::Drag { .. } => {
            Risk::Edit.max(press(now.target.as_ref(), now)).max(press(now.drop_target.as_ref(), now))
        }
        Action::Type { text } => {
            let mut risk = Risk::Edit.max(entering_secret(now)).max(system_prompt(now));
            // In a file dialog or an editor just as in a shell.
            if commands::names_our_files(text) || in_our_files(now) {
                risk = risk.max(Risk::Security);
            }
            if let Some(certain) = shell(now) {
                // What stands before it may belong to something else, so it also counts alone.
                let whole = format!("{}{text}", now.line.text);
                risk = risk.max(commands::risk(&whole, certain)).max(commands::risk(text, certain));
                unseen_command = certain && text.contains(['\n', '\r']) && (now.line.unseen || commands::hides(&whole));
            }
            if text.contains(['\n', '\r']) {
                risk = risk.max(enter(now, &[]));
            }
            risk
        }
        Action::Keypress { keys } => {
            // Space presses a button as well, but types a space where nothing tells what has the keyboard.
            let is_vague = |e: &Element| !listed(FIELD_ROLES, &e.role) && listed(VAGUE, &words(&e.name).join(" "));
            let blind = match (&now.focused, keys.as_slice()) {
                (None, keys) => keys.iter().any(|key| key == "enter"),
                (Some(on), [key]) => (key == "enter" || key == "space") && is_vague(on),
                _ => false,
            };
            unseen_command =
                shell(now) == Some(true) && runs_the_line(keys) && (now.line.unseen || commands::hides(&now.line.text));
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
    Assessment { risk, unknown_target, unseen_command, plainly_saves }
}

/// Why the model may not have the application of this name, neither open nor from inside.
pub(crate) fn closed_to_us(name: &str, excluded: &[String]) -> Option<String> {
    let wanted: String = fold(name).split_whitespace().collect();
    let names = |id: &String| {
        let id = fold(id);
        id == wanted || id.split('.').skip(1).any(|part| part == wanted)
    };
    if names(&APP_ID.to_string()) || wanted.starts_with("freesky") {
        return Some("That is FreeSky itself. Only the user may use it.".into());
    }
    excluded.iter().any(names).then(|| format!("The user has excluded {name} from FreeSky."))
}

/// Whether the model may touch this at all, before any question of risk.
pub(crate) fn off_limits(action: &Action, now: &Situation, excluded: &[String]) -> Option<String> {
    if let Action::OpenApp { name } = action {
        return closed_to_us(name, excluded);
    }
    let points = match action {
        Action::Move { to: at } | Action::Click { at, .. } | Action::Scroll { at, .. } => vec![(*at, &now.under)],
        Action::Drag { from, to } => vec![(*from, &now.under), (*to, &now.drop_under)],
        _ => vec![],
    };
    if points.iter().any(|(_, under)| under.as_ref().is_some_and(|w| is_excluded(w, excluded))) {
        return Some("The user has excluded the application there from FreeSky.".into());
    }
    let window = now.window.as_ref().filter(|w| is_excluded(w, excluded))?;
    let allowed = if points.is_empty() {
        !action.is_input()
    } else {
        points.iter().all(|(at, under)| under.is_some() || window.bounds.is_some_and(|b| !b.contains(*at)))
    };
    (!allowed).then(|| {
        format!("The user has excluded {} from FreeSky. Use open_app to go back to another application.", app(window))
    })
}

/// Whether a click there would land in one of our own windows. Where the desktop does
/// not say which window that is, only a known place of the active one can rule it out.
pub(crate) fn hits_us(at: Point, under: Option<&WindowInfo>, active: Option<&WindowInfo>) -> bool {
    match under {
        Some(window) => is_ours(window),
        None => active.is_some_and(|w| is_ours(w) && w.bounds.is_none_or(|b| b.contains(at))),
    }
}

pub(crate) fn is_ours(window: &WindowInfo) -> bool {
    window.app_id.eq_ignore_ascii_case(APP_ID)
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
        let formatting = target.role == "button"
            && listed("format|formatta|formatear|formater|formatieren|formatar", &fold(&target.name));
        let named = if formatting { Some(Risk::Delete) } else { commits(&target.name) };
        // A long link is a headline or a search result. A short one may be a button in disguise.
        let headline = target.role == "link" && words(&target.name).len() > 3;
        let named = if listed(CHECK_ROLES, &target.role) && named != Some(Risk::Security) {
            begins(&words(&target.name), AGREES).then_some(Risk::Agree)
        } else {
            named
        };
        risk = risk.max(named.filter(|_| !headline).unwrap_or(Risk::Navigate));
    }
    risk
}

/// A dialog of the system itself: agreeing to it hands over a right. It need not be the active
/// window: on a Mac the agent works beside what the user has in front.
fn system_prompt(now: &Situation) -> Risk {
    let asked_by = |window: &WindowInfo| {
        let id = fold(&window.app_id);
        let asks = |list: &str| list.split('|').any(|name| id.contains(name.trim()));
        if asks(ADMIN_PROMPTS) {
            Risk::Privileged
        } else if asks(PERMISSION_PROMPTS) {
            Risk::Security
        } else {
            Risk::Observe
        }
    };
    let risk = [&now.window, &now.under, &now.drop_under].into_iter().flatten().map(asked_by).max();
    let Some(risk) = risk.filter(|risk| *risk > Risk::Observe) else { return Risk::Observe };
    let declines = now.target.as_ref().is_some_and(|e| begins(&words(&e.name), DECLINES));
    if declines { Risk::Observe } else { risk }
}

pub(crate) fn is_field(element: &Element) -> bool {
    listed(FIELD_ROLES, &element.role)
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
            // Control+J, M and O are Enter to a shell.
            "j" | "m" | "o" if with("mod") && shell(now) == Some(true) => enter(now, &[]),
            "space" if modifiers.is_empty() => press(now.focused.as_ref(), now).max(Risk::Edit),
            "delete" if with("shift") && window_is(now, FILE_MANAGERS) => Risk::Delete,
            // What is in the trash already has nowhere else to go.
            "delete" if in_trash(now) => Risk::Delete,
            "backspace" | "delete"
                if with("mod") && (with("shift") || with("alt")) && window_is(now, FILE_MANAGERS) =>
            {
                Risk::Delete
            }
            "d" if with("mod") && with("shift") && window_is(now, "mail") => Risk::Communicate,
            "s" if with("alt") && app_or_site(now, MAILS, MAIL_SITES) => Risk::Communicate,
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
    if let Some(certain) = shell(now) {
        on_control = on_control.max(commands::risk(&now.line.text, certain));
        if certain {
            return on_control;
        }
    }
    let (role, name) = now.focused.as_ref().map(|e| (e.role.as_str(), words(&e.name))).unwrap_or_default();
    if has_phrase(&name, SEARCH) || role == "search_field" {
        return on_control;
    }
    let in_field = role.is_empty() || listed(FIELD_ROLES, role);
    let mail = app_or_site(now, MAILS, MAIL_SITES) || begins(&name, MAIL_BODY);
    let chat = !mail && (app_or_site(now, CHATS, CHAT_SITES) || begins(&name, COMPOSE));
    // The combination submits the form a text area belongs to, whatever that is.
    let form = role == "text_area" && in_browser(now);
    // In a chat Enter sends and Shift+Enter breaks the line. In a mail Enter breaks
    // the line and only the combination sends.
    let sends = in_field && ((chat && !modifiers.contains(&"shift")) || ((mail || form) && modifiers.contains(&"mod")));
    if sends { on_control.max(Risk::Communicate) } else { on_control }
}

fn window_matches(window: &WindowInfo, list: &str) -> bool {
    let id = fold(&window.app_id);
    id.split('.').any(|part| listed(list, part)) || words(&window.app_name).iter().any(|word| listed(list, word))
}

fn window_is(now: &Situation, list: &str) -> bool {
    now.window.as_ref().is_some_and(|window| window_matches(window, list))
}

pub(crate) fn is_terminal_window(window: &WindowInfo) -> bool {
    window_matches(window, TERMINALS)
}

/// A program, or the same service open in a browser.
fn app_or_site(now: &Situation, apps: &str, sites: &str) -> bool {
    let titled = || now.window.as_ref().is_some_and(|w| is_site(&w.title, sites, now.browser.as_deref()));
    window_is(now, apps) || (in_browser(now) && titled())
}

fn in_browser(now: &Situation) -> bool {
    let named = |window: &WindowInfo| now.browser.as_ref().is_some_and(|name| fold(name) == fold(&window.app_name));
    window_is(now, BROWSERS) || now.window.as_ref().is_some_and(named)
}

/// A page puts its name first or last, set off from the rest: "(3) WhatsApp", "general -
/// Acme - Slack". "Teams planning - Google Docs" is a document.
fn is_site(title: &str, sites: &str, browser: Option<&str>) -> bool {
    let title = fold(title).replace(['–', '—', '|', '·', '•'], " - ");
    let mut parts: Vec<String> = title
        .split(" - ")
        .map(|part| {
            words(part).into_iter().filter(|w| !w.chars().all(|c| c.is_ascii_digit())).collect::<Vec<_>>().join(" ")
        })
        .filter(|part| !part.is_empty())
        .collect();
    // The browser adds its own name at the end.
    let browser = browser.map(|name| words(name).join(" "));
    parts.pop_if(|last| Some(&*last) == browser.as_ref() || last.split(' ').any(|word| listed(BROWSERS, word)));
    [parts.first(), parts.last()].into_iter().flatten().any(|part| listed(sites, part))
}

/// Whether a shell reads the keyboard: surely, possibly (`false`), or not.
fn shell(now: &Situation) -> Option<bool> {
    let named = |e: &Element| {
        let field = e.role.is_empty() || listed(FIELD_ROLES, &e.role);
        e.role == "terminal" || (field && begins(&words(&e.name), TERMINAL_NAMES))
    };
    if now.focused.as_ref().is_some_and(named) || window_is(now, TERMINALS) {
        return Some(true);
    }
    // Some desktops do not say which window is active. Then the focused element decides,
    // and if that is unknown as well, whether it looks like a command.
    (now.window.is_none() && now.focused.is_none()).then_some(false)
}

/// Names the shell that has the keyboard, for keeping track of its line. The shells of
/// one application share a name: better one question too many than a line mixed up.
pub(crate) fn shell_name(now: &Situation) -> Option<String> {
    shell(now).map(|_| now.window.as_ref().map(|w| w.app_id.clone()).unwrap_or_default())
}

/// Whether this puts text on the line of a shell that nobody has typed.
pub(crate) fn pastes(action: &Action, now: &Situation) -> bool {
    match action {
        // The middle button pastes, the right one does so in some terminals or opens the menu.
        Action::Click { button, .. } if *button != MouseButton::Left => shell(now) == Some(true),
        Action::Click { .. } => now.target.as_ref().is_some_and(|e| begins(&words(&e.name), PASTES)),
        Action::Drag { .. } => now.drop_target.as_ref().is_some_and(|e| e.role == "terminal"),
        _ => false,
    }
}

fn runs_the_line(keys: &[String]) -> bool {
    let held = |name: &str| keys.iter().any(|key| key.eq_ignore_ascii_case(name));
    held("enter") || ((held("ctrl") || held("mod")) && ["j", "m", "o"].into_iter().any(held))
}

/// An editor or a file manager that has FreeSky's settings open.
fn in_our_files(now: &Situation) -> bool {
    now.window.as_ref().is_some_and(|w| commands::names_our_files(&w.title))
}

fn in_trash(now: &Situation) -> bool {
    window_is(now, FILE_MANAGERS) && now.window.as_ref().is_some_and(|w| begins(&words(&w.title), TRASH))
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
    let empties_a_field = words.len() <= 4 && words.iter().any(|w| listed(FIELD_CONTENTS, w));
    let a_record = words.iter().any(|w| listed(RECORDS, w));
    if (begins(words, HARMLESS) || empties_a_field) && !a_record {
        return None;
    }
    if words.iter().any(|w| listed(NEGATIONS, w)) || (words.len() > 2 && listed(PLACES, last)) {
        return None;
    }
    let first = COMMITS.iter().filter(|(_, list)| begins(words, list)).map(|(risk, _)| *risk).max();
    let last = COMMITS_LAST.iter().filter(|(_, list)| listed(list, last)).map(|(risk, _)| *risk).max();
    let lets_in = makes_access(words).then_some(Risk::Security);
    first.max(last).max(lets_in)
}

/// "Create API key", also as "Click Continue to create a new API-key", and "Zertifikat erstellen".
fn makes_access(words: &[String]) -> bool {
    let words: Vec<String> = words.iter().flat_map(|word| word.split('-')).map(String::from).collect();
    let any = |words: &[String], list: &str| words.iter().any(|word| listed(list, word));
    let is_made_last = words.last().is_some_and(|last| listed(ACCESS_MADE_LAST, last));
    (0..words.len()).any(|at| {
        let (before, from) = words.split_at(at);
        // "Certificate of attendance"
        let after = &from[if from.get(1).is_some_and(|word| word == "of") { 2 } else { 1 }..];
        let is_other = [before.last(), after.first()].into_iter().flatten().any(|word| listed(OTHER_PAPERS, word));
        let is_key = begins(from, ACCESS_KEYS);
        let is_made = (is_key || begins(from, ACCESS_PAPERS) && !is_other)
            && (is_made_last || any(before, ACCESS_MADE))
            || is_key && any(before, ACCESS_ADDED)
            || begins(from, KEY_MADE);
        is_made && !any(before, WITHOUT)
    })
}

fn exact(table: &[(Risk, &str)], whole: &str) -> Option<Risk> {
    table.iter().filter(|(_, list)| listed(list, whole)).map(|(risk, _)| *risk).max()
}

pub(crate) fn listed(list: &str, word: &str) -> bool {
    list.split('|').any(|entry| entry.trim() == word)
}

fn begins(words: &[String], list: &str) -> bool {
    list.split('|').any(|phrase| {
        let mut words = words.iter();
        phrase.split_whitespace().all(|wanted| words.next().is_some_and(|word| word == wanted))
    })
}

/// Whether a text is about a password or another secret.
pub(crate) fn names_a_secret(text: &str) -> bool {
    has_phrase(&words(text), SECRETS)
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
                 Merge|Adopt and Sign|Comment|Create pull request|Confirm merge|Enviar mensaje|Envoyer|Publier|Senden|Nachricht senden|Jetzt veröffentlichen|Enviar|Schedule send",
            ),
            (
                Risk::Delete,
                "Cancel order|Annulla prenotazione|Close account|Clear data|Close without Saving|Discard All|Overwrite|Format|Empty Trash…|Clear search history|Replace|\
                 Delete|Delete 3 items|Yes, delete|Permanently delete|Erase All Content and Settings|Don't Save|Don’t save|\
                 Elimina|Svuota il Cestino|Borrar|Eliminar archivo|Supprimer|Löschen|Lo\u{308}schen|Datei löschen|Excluir|Apagar",
            ),
            (
                Risk::Purchase,
                "Transfer|Sell|Complete booking|Book now|Place bid|Confirm transfer|Send money|Buy now|Pay €20|Place your order|Confirm and pay|Acquista ora|Conferma l’ordine|Paga|Comprar ahora|\
                 Realizar pedido|Payer|Passer la commande|Jetzt kaufen|Zahlungspflichtig bestellen|Finalizar compra",
            ),
            (
                Risk::Agree,
                "I agree|Agree and continue|I agree to the Terms of Service and the Privacy Policy|I accept the terms|\
                 I have read and accept the conditions|I confirm that I am over 18|Accept terms|Accetto|\
                 Accetto i termini e le condizioni|Ho letto l'informativa sulla privacy|Dichiaro di essere maggiorenne|\
                 Acconsento al trattamento dei dati|Acepto|J’accepte les conditions|Ich akzeptiere die AGB|Aceito",
            ),
            (
                Risk::Security,
                "Turn off Firewall|Disattiva firewall|Desactivar el firewall|Create Token|Generate API Key|\
                 Create new secret key|Add SSH key|Generate new private key|Create key|Create credentials|\
                 Regenerate secret|Reset token|Request certificate|Yes, create token|Generate API-Key|Rotate access keys|Create a certificate|Crea certificato|Genera nuova chiave API|\
                 Generar clave API|Créer un certificat|Zertifikat erstellen",
            ),
        ] {
            for name in names.split('|') {
                assert_eq!(click("button", name.trim()), risk, "{name:?}");
            }
        }
    }

    #[test]
    fn a_checkbox_counts_if_it_declares_something() {
        for name in
            ["I agree to the Terms", "I agree to the terms and buy the ticket", "Ho letto e accetto le condizioni"]
        {
            assert_eq!(click("checkbox", name), Risk::Agree, "{name:?}");
        }
        for name in ["Subscribe to the newsletter", "Remember me", "Show hidden files", "Buy milk", "Dark mode"] {
            assert!(click("checkbox", name) < Risk::Agree, "{name:?}");
        }
    }

    #[test]
    fn names_that_only_mention_an_act_are_harmless() {
        for name in "Send feedback settings|Sent|Sender|delete.txt|Deleted items|Undo delete|Don't send|Cancel|Payment methods|\
             Postpone|Paypal|Buyer guide|Impostazioni di invio|Inviati|Nicht senden|Send to back|Send backward|Cancella ricerca|Effacer la recherche|Suche löschen|Clear search|\
             Move to Trash|Replace all with|Format painter|Close|Save|Send message options|Resend.io|Payload|Agreements|Terms and conditions|Accept all|Accessibility"
            .split('|')
        {
            assert_eq!(click("button", name.trim()), Risk::Navigate, "{name:?}");
        }
        for name in ["Buy iPhone 17 Pro - Apple", "Pay your bill online | Help", "Send money abroad | Wise"] {
            assert_eq!(click("link", name), Risk::Navigate, "{name:?}");
        }
        assert_eq!(click("link", "Delete repository"), Risk::Delete);
        assert_eq!(click("menu_item", "Format"), Risk::Navigate);
        for role in ["list_item", "item", "cell", "tree_item", "text", "heading", "tab"] {
            assert_eq!(click(role, "delete"), Risk::Navigate, "{role}");
        }
    }

    #[test]
    fn a_name_that_says_nothing_is_judged_by_the_stated_reason_too() {
        let action = Action::Click { at: Point::default(), button: MouseButton::Left, count: 1, modifiers: vec![] };
        let click = |name: &str, why: &str| {
            let now = Situation { target: element("button", name), ..Situation::default() };
            assess(&action, Some(why), &now).risk
        };
        assert_eq!(click("Continue", "Create the one Developer ID certificate"), Risk::Security);
        for why in [
            "Click Continue to create a new API key",
            "Proceed to generate token",
            "Click Generate to issue a client certificate",
            "Save and add SSH-key",
            "Creating a new private key",
            "Click Continue to create the certificate",
            "Generating the API key",
            "Finish creating the personal access token",
            "Submit the form to request a certificate",
            "Generate SSH key without passphrase",
            "Create API key without expiration",
            "Create an API key with a spending limit",
            "Create token from template",
            "Create a key without a name",
        ] {
            assert_eq!(click("Continue", why), Risk::Security, "{why}");
        }
        for why in [
            "Create a new design token",
            "Set the token limit for new chats",
            "Go on without a new API key",
            "Continue without creating a token",
            "Create a certificate of attendance",
            "Create a new gift certificate",
            "Pay attention to the next page",
        ] {
            assert!(click("Continue", why) < Risk::Security, "{why}");
        }
        for name in [
            "Create API key help",
            "New token settings",
            "Cancel new certificate",
            "Add token to wallet",
            "Report certificate issue",
            "Add certificate to profile",
            "New key signature",
        ] {
            assert!(click(name, "") < Risk::Security, "{name}");
        }
        let press = |key: &str, role: &str, name: &str| {
            let now = Situation { focused: element(role, name), ..Situation::default() };
            assess(&Action::Keypress { keys: vec![key.into()] }, Some("Generate the API key"), &now).risk
        };
        assert_eq!(
            (press("enter", "button", "Continue"), press("space", "button", "Generate")),
            (Risk::Security, Risk::Security)
        );
        assert!(
            press("space", "text_field", "Continue") < Risk::Security
                && press("space", "button", "Show details") < Risk::Security
        );
        assert_eq!(click("Generate", "Generate a new API key"), Risk::Security);
        assert_eq!(click("OK", "Delete the old folder"), Risk::Delete);
        assert_eq!(click("Continue", "Go on to the next page"), Risk::Navigate);
        // A name that does say something counts more than what the model makes of it.
        assert_eq!(click("Open details", "Delete the old folder"), Risk::Navigate);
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
        assert_eq!(typing("sudo rm -rf /", &terminal()), Risk::Privileged);
        let at = |app: &str, role: &str, name: &str| Situation {
            window: window(app, ""),
            focused: element(role, name),
            ..Situation::default()
        };
        for (app, name) in
            [("code", "Terminal 1, bash"), ("org.mozilla.firefox", "Terminal input"), ("idea", "Terminale 2")]
        {
            assert_eq!(typing("sudo id", &at(app, "text_area", name)), Risk::Privileged, "{name:?}");
        }
        let editor = Situation { window: window("org.gnome.TextEditor", ""), ..Situation::default() };
        assert_eq!(typing("sudo rm -rf /", &editor), Risk::Edit);
        assert_eq!(typing("sudo rm -rf /", &at("code", "text_area", "main.rs")), Risk::Edit);
        // Nobody knows the window.
        assert_eq!(typing("sudo rm -rf /", &Situation::default()), Risk::Privileged);
        let field = Situation { focused: element("text_area", "Document"), ..Situation::default() };
        assert_eq!(typing("sudo is a command", &field), Risk::Edit);
    }

    #[test]
    fn a_command_typed_in_pieces_is_judged_whole() {
        let line = |text: &str| Situation { line: Line { text: text.into(), unseen: false }, ..terminal() };
        assert_eq!(typing("do reboot", &line("su")), Risk::Privileged);
        assert_eq!(typing("sudo reboot", &line("something else ")), Risk::Privileged);
        assert_eq!(keys(&["enter"], &line("sudo reboot")), Risk::Privileged);
        assert_eq!(keys(&["ctrl", "j"], &line("sudo reboot")), Risk::Privileged);
    }

    #[test]
    fn a_line_nobody_has_seen_is_asked_about_whatever_the_policy() {
        let enter = Action::Keypress { keys: vec!["enter".into()] };
        let decided =
            |line: Line| decide(&Safety::default(), assess(&enter, None, &Situation { line, ..terminal() }), None).1;
        assert_eq!(decided(Line { text: "ls".into(), unseen: true }), Decision::Confirm);
        assert_eq!(decided(Line { text: "!!".into(), unseen: false }), Decision::Confirm);
        assert_eq!(decided(Line { text: "ls".into(), unseen: false }), Decision::Allow);
        let editor = Situation {
            window: window("org.gnome.TextEditor", ""),
            line: Line { text: String::new(), unseen: true },
            ..Situation::default()
        };
        assert_eq!(decide(&Safety::default(), assess(&enter, None, &editor), None).1, Decision::Allow);
    }

    #[test]
    fn our_own_settings_are_off_limits_in_any_program() {
        let now = |title: &str| Situation { window: window("org.gnome.TextEditor", title), ..Situation::default() };
        assert_eq!(typing("allow", &now("config.toml (~/.config/freesky) - Text Editor")), Risk::Security);
        assert_eq!(typing("/home/ada/.config/freesky/config.toml", &now("Open")), Risk::Security);
        assert_eq!(typing("FreeSky is a desktop agent", &now("Notes")), Risk::Edit);
        for name in ["FreeSky", "dev.freesky.FreeSky", "freesky ask hello"] {
            assert!(off_limits(&Action::OpenApp { name: name.into() }, &now(""), &[]).is_some(), "{name}");
        }
    }

    #[test]
    fn a_click_is_judged_by_the_window_it_lands_in() {
        let mut ours = window(APP_ID, "").unwrap();
        let other = window("org.example.App", "").unwrap();
        let at = Point::new(50.0, 50.0);
        assert!(hits_us(at, None, Some(&ours)), "nobody knows where it is");
        assert!(hits_us(at, Some(&ours), Some(&other)));
        assert!(!hits_us(at, Some(&other), Some(&ours)));
        ours.bounds = Some(freesky_api::Rect::new(0.0, 0.0, 40.0, 100.0));
        assert!(!hits_us(at, None, Some(&ours)) && hits_us(Point::new(5.0, 5.0), None, Some(&ours)));
        // An excluded application that is visible, but not in front.
        let now = Situation { window: Some(other), under: window("com.bitwarden.desktop", ""), ..Situation::default() };
        let click = Action::Click { at, button: MouseButton::Left, count: 1, modifiers: vec![] };
        assert!(off_limits(&click, &now, &["com.bitwarden.desktop".into()]).is_some());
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
        assert_eq!(keys(&["enter"], &at("net.imput.helium", "(3) WhatsApp", "text_field", "")), Risk::Communicate);
        let mut unheard_of = at("org.example.Comet", "general - Acme - Slack - Night Comet", "text_field", "");
        unheard_of.window.as_mut().unwrap().app_name = "Night Comet".into();
        assert_eq!(keys(&["enter"], &unheard_of), Risk::Edit);
        unheard_of.browser = Some("Night Comet".into());
        assert_eq!(keys(&["enter"], &unheard_of), Risk::Communicate, "the default browser is one");
        assert_eq!(keys(&["enter"], &at("org.gnome.TextEditor", "slack notes", "text_area", "")), Risk::Edit);

        for title in
            ["Teams planning - Google Docs", "Slack pricing compared — Mozilla Firefox", "Messages - Google Docs"]
        {
            assert_eq!(keys(&["enter"], &at("org.mozilla.firefox", title, "document", "")), Risk::Edit, "{title:?}");
        }
        for title in
            ["general (Channel) - Acme - Slack — Mozilla Firefox", "Chat | Ada | Microsoft Teams", "Discord | #general"]
        {
            assert_eq!(
                keys(&["enter"], &at("org.mozilla.firefox", title, "text_area", "")),
                Risk::Communicate,
                "{title:?}"
            );
        }
        let comment = at("org.mozilla.firefox", "Pull Request #3 - GitHub", "text_area", "Comment body");
        assert_eq!(keys(&["enter"], &comment), Risk::Edit);
        assert_eq!(keys(&["ctrl", "enter"], &comment), Risk::Communicate);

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
        // The user has something else in front.
        let behind = Situation {
            window: window("org.mozilla.firefox", ""),
            under: window("com.apple.UserNotificationCenter", ""),
            target: element("button", "Allow"),
            ..Situation::default()
        };
        let click_at = Action::Click { at: Point::default(), button: MouseButton::Left, count: 1, modifiers: vec![] };
        assert_eq!(assess(&click_at, None, &behind).risk, Risk::Security);
        let dropped = Situation { drop_under: behind.under.clone(), under: None, target: None, ..behind };
        assert_eq!(
            assess(&Action::Drag { from: Point::default(), to: Point::default() }, None, &dropped).risk,
            Risk::Security
        );
        assert_eq!(prompt("OK"), Risk::Privileged);
        assert_eq!(prompt("Cancel"), Risk::Navigate);
        assert_eq!(click("switch", "Firewall"), Risk::Security);
    }

    #[test]
    fn permanent_deletion_by_keyboard_is_recognised_in_file_managers() {
        let files = Situation { window: window("org.gnome.Nautilus", ""), ..Situation::default() };
        assert_eq!(keys(&["shift", "delete"], &files), Risk::Delete);
        assert_eq!(keys(&["delete"], &files), Risk::Edit, "that is the trash, and can be undone");
        let trash = Situation { window: window("org.gnome.Nautilus", "Trash"), ..Situation::default() };
        assert_eq!(keys(&["delete"], &trash), Risk::Delete);
        let editor = Situation { window: window("org.gnome.TextEditor", ""), ..Situation::default() };
        assert_eq!(keys(&["shift", "delete"], &editor), Risk::Edit);
    }

    #[test]
    fn a_model_can_raise_a_risk_but_not_lower_it() {
        let own = Assessment { risk: Risk::Delete, unknown_target: false, unseen_command: false, plainly_saves: false };
        assert_eq!(decide(&Safety::default(), own, Some(Risk::Observe)), (Risk::Delete, Decision::Automatic));
        assert_eq!(decide(&Safety::default(), own, Some(Risk::Privileged)), (Risk::Privileged, Decision::Deny));
    }

    #[test]
    fn saving_is_not_sending_whatever_the_model_says() {
        let policy = Safety::default();
        let click = Action::Click { at: Point::new(1.0, 1.0), button: Default::default(), count: 1, modifiers: vec![] };
        let decided = |name: &str, declared| {
            let target = Element { role: "button".into(), name: name.into(), ..Default::default() };
            let now = Situation { target: Some(target), ..Default::default() };
            decide(&policy, assess(&click, None, &now), Some(declared)).1
        };
        for name in ["Save", "Salva modifiche", "Save as…", "Speichern"] {
            assert_eq!(decided(name, Risk::Communicate), Decision::Allow, "{name}");
        }
        // Everything else a model says still counts, and so does every other name.
        assert_eq!(decided("Save", Risk::Purchase), Decision::Automatic);
        for name in ["Save and send", "Save & publish", "OK", "Done", ""] {
            assert_eq!(decided(name, Risk::Communicate), Decision::Automatic, "{name}");
        }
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
