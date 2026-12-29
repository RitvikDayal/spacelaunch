//! Which on-screen controls need the user's yes before the AI uses them.

use std::sync::{LazyLock, OnceLock};

use regex::Regex;
use spacelaunch_client_core::protocol::AxElement;

static RISKY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(send(s|ing)?|submit(s|ting)?|repl(y|ies|ying)|forward(s|ing)?|publish(es|ing)?|post(s|ing)?|tweet|",
        r"share|invite|delet(e|es|ing|ions?)|remov(e|es|ing|al)|eras(e|es|ing)|trash|permanently|discard|don.?t save|",
        r"overwrite|replace|reset|format|install|uninstall|buy|purchas(e|es|ing)|pay(s|ing)?|payments?|checkout|",
        r"place (an? |the |your )?order|order now|transfer|subscribe|unsubscribe|cancel (my |the |your )?(subscription|membership|plan|account|order)|",
        r"passwords?|passcodes?|passphrases?|credentials?|(api|secret|private|ssh|access|encryption) keys?|(access|auth|bearer) tokens?|expir(y|ation) date|sign[ -]?(in|up|out)|log[ -]?(in|out)|",
        r"card number|cvv|cvc|security code|verification code|one.time code|otp|iban|",
        r"(audio|video|voice|phone) call|meet now|start (an? |the )?((new|instant|audio|video|voice|screen) )*(call|meeting|recording|webinar|video|huddle)|new meeting|",
        r"(call|dial|answer|record) now|^(call|dial|answer|record)( \S+)?$|",
        r"accept|agree|allow|authori[sz]e|approve|grant|confirm|close|quit|exit|shut ?down|restart|reboot|empty|clear all|run|",
        r"pin|account number|routing number|(recovery|seed) phrase|private key|social security|ssn|",
        r"terminate|revoke|(de|in)activate|disable|turn off|switch off|force stop|end (task|process|session)|",
        r"clear (browsing|history|data|cache|storage|cookies|site)|drop (table|database|column|schema)|merge pull request|",
        r"block (user|sender|account|contact|this|number)|withdraw|donate|book now|leave (group|team|server|organi[sz]ation)|",
        r"force push|place bid|(add|release) funds|enable (macros|content|editing)|kill|execute|go live|make public|move to (the )?bin|unfriend|copy (key|token|secret)|",
        // What is copied can be a secret, and shown dots are one.
        r"paste|unmask|show (key|secret|token)|",
        // Other languages in Latin letters. Names with accents or another script ask anyway.
        r"invia|elimina|cancella|rimuovi|acquista|paga|conferma|accedi|",
        r"verwijder(en)?|verzend(en)?|verstuur|betaal|betalen|kopen|",
        r"senden|absenden|entfernen|kaufen|bezahlen|abschicken|anmelden|",
        r"enviar|eliminar|borrar|pagar|comprar|aceptar|confirmar|excluir|apagar|remover|aceitar|",
        r"supprimer|envoyer|effacer|payer|acheter|accepter|confirmer|",
        r"hapus|kirim|bayar|beli|wyslij|usun|kup|sil|gonder|satin al|",
        r"bhejo|bhej do|hatao|mitao|kharido|bhugtan|",
        r"bestellen|akzeptieren|zustimmen|beenden|leeren|accepteren|akkoord|bevestigen|bestelling plaatsen|afrekenen|sluiten|afsluiten|versturen|(gegevens|alles) wissen|",
        r"accetta|chiudi|svuota|pubblica|esci|vaciar|deletar|",
        r"skicka|ta bort|betala|godkend|godkjenn|acceptera|radera|slet|slett|luk|lukk|bekreft|betal|fjern|poista|sulje|vahvista|maksa|^osta|",
        r"zamknij|akceptuj|zaloguj|",
        r"smazat|vymazat|odeslat|odstranit|poslat|koupit|zaplatit|potvrdit|",
        r"onayla|kabul et|kapat|temizle|trimite|accepta|confirma|",
        r"pirkt|trinti|pirkti|patvirtinti|elfogad(om)?|thanh toan|setuju|hantar|tutup|keluar|^padam$)\b"
    ))
    .unwrap()
});
/// Keys as the services write them.
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(sk|xai)-[\w-]{16}|\b[srp]k_(live|test)_\w{10}|\bgh[pousr]_\w{20}|\bgithub_pat_\w{20}|\bglpat-[\w-]{16}|",
        r"\b(AKIA|ASIA)[0-9A-Z]{16}|\b(npm|hf|gsk)_[A-Za-z0-9]{20}|\bxox[abeoprs]-[\w-]{10}|\bAIza[\w-]{30}|\beyJ[\w-]{10,}\.[\w-]{10,}\.|PRIVATE KEY-----"
    ))
    .unwrap()
});

pub fn is_secret(text: &str) -> bool {
    SECRET.is_match(text)
}

/// Whether it names a password or key and gives it: "password: x", "my API key is x1".
pub fn tells_secret(text: &str) -> bool {
    static TELLS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)\b(passwords?|passcode|passphrase|pin|secret|token|(api|secret|private|access|ssh)[ _-]?key)",
            r"\s*([:=]\s*\S|is\s+[^\s\d]*\d)|",
            r"\b(my|our)\s+(\S+\s+){0,2}(passwords?|passcode|passphrase|pin|secret|token|key)\s+is\s+\S"
        ))
        .unwrap()
    });
    is_secret(text) || TELLS.is_match(text)
}

/// Whether it ends in what can be the first part of such a key.
pub fn may_begin_secret(text: &str) -> bool {
    static BEGINS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\b((sk|xai|glpat|xox[abeoprs])-|[srp]k_(live|test)_|gh[pousr]_|github_pat_|(npm|hf|gsk)_|",
            r"(AKIA|ASIA)[0-9A-Z]{2}|AIza|eyJ)[\w.-]*$"
        ))
        .unwrap()
    });
    BEGINS.is_match(text)
}

/// In a link these are orders only at the start: further on they are part of a headline.
static RISKY_NOT_IN_HEADLINES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(destroy|deploy|upload|wipe|sell|reserve|reveal|ban|revert|roll ?back|join|",
        r"quitter|sair|cerrar|fechar|publier|publicar|valider|vider|fermer)\b"
    ))
    .unwrap()
});
/// The user's own words that must ask, lowercase.
static ALWAYS_ASK: OnceLock<Vec<String>> = OnceLock::new();

pub fn always_ask(words: &[String]) {
    let _ = ALWAYS_ASK.set(words.iter().map(|w| w.to_lowercase()).collect());
}

static BACKS_OUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(cancel|not now|keep\b.*|back|dismiss|never mind)$").unwrap());
/// Dialogs where a "No" or "Don't" loses work.
static UNSAVED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(un)?sav(e|ed|ing)\b").unwrap());
static CAMEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-z])([A-Z])").unwrap());

/// Punctuation that shows up in ordinary English control names.
const PLAIN: &[char] = &[
    '…', '–', '—', '‘', '’', '“', '”', '•', '·', '\u{a0}', '©', '®', '™', '×',
];

pub fn names(el: &AxElement) -> Vec<&str> {
    [&el.title, &el.label, &el.placeholder, &el.id]
        .into_iter()
        .filter_map(|n| n.as_deref())
        .filter(|n| !n.trim().is_empty())
        .collect()
}

pub fn describe(el: &AxElement) -> String {
    match names(el).first() {
        // Escaped: a name with line breaks could fake the rest of a question.
        Some(n) => format!("{} {n:?}", el.role),
        None => format!("unnamed {}", el.role),
    }
}

pub fn takes_text(el: &AxElement) -> bool {
    matches!(el.role.as_str(), "field" | "document" | "combobox" | "terminal")
}

static SEARCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(search|find|filter)\b").unwrap());

/// Return in these opens what was typed, which can carry text out.
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(address|url|web ?site|link)\b").unwrap());

/// Whether its name says it only looks something up.
pub fn searches(el: &AxElement) -> bool {
    let has = |r: &Regex| names(el).iter().any(|n| r.is_match(n));
    reason(el).is_none() && has(&SEARCH) && !has(&ADDRESS)
}

/// A field where Return only looks something up.
pub fn is_search(el: &AxElement) -> bool {
    takes_text(el) && searches(el)
}

/// The reason for a word from `always_ask`, which asks in every mode.
pub const OWN_WORD: &str = "your settings say to ask about it";

/// Something to use, so not a page or what is only shown on it.
pub fn is_control(el: &AxElement) -> bool {
    !matches!(el.role.as_str(), "document" | "text" | "image" | "row" | "menubar")
}

fn is_risky(words: &str, role: &str) -> bool {
    let second = RISKY_NOT_IN_HEADLINES.find(words);
    RISKY.is_match(words) || second.is_some_and(|m| role != "link" || words[..m.start()].trim().is_empty())
}

/// Why using this control needs a yes, or None. Words the list cannot judge,
/// in another script or with accents, ask: that also covers lookalike letters.
pub fn reason(el: &AxElement) -> Option<String> {
    let names = names(el);
    if names.is_empty() && !takes_text(el) {
        return Some("the control has no name".into());
    }
    let own = |n: &&str| {
        ALWAYS_ASK
            .get()
            .is_some_and(|words| words.iter().any(|w| n.to_lowercase().contains(w)))
    };
    if names.iter().any(own) {
        return Some(OWN_WORD.into());
    }
    for n in &names {
        let spaced = CAMEL.replace_all(n, "$1 $2");
        let words = spaced.replace(|c: char| c == '_' || c.is_ascii_digit(), " ");
        if is_risky(&words, &el.role) {
            return Some("its name suggests an action that may be hard to undo".into());
        }
        if n.chars().any(|c| !c.is_ascii() && !PLAIN.contains(&c)) {
            return Some("its name could not be checked".into());
        }
    }
    let backs_out = names.first().is_some_and(|n| BACKS_OUT.is_match(n.trim()));
    match &el.dialog {
        Some(d) if !backs_out && (is_risky(d, "dialog") || UNSAVED.is_match(d) || !d.is_ascii()) => {
            Some(format!("it answers a dialog: {d:?}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(title: &str) -> AxElement {
        AxElement {
            role: "button".into(),
            title: Some(title.into()),
            ..Default::default()
        }
    }

    #[test]
    fn risky_names_ask() {
        for n in [
            "Send",
            "Delete Report 12",
            "send_button",
            "btnDelete",
            "Pay now",
            "Sign in",
            "Close",
            "Ѕеnd",
            "削除",
            "S\u{200b}end",
            "",
            "Invia",
            "Elimina",
            "Verwijderen",
            "Löschen",
            "Senden",
            "Enviar",
            "Excluir",
            "Supprimer",
            "Hapus",
            "Kirim",
            "Bayar",
            "Usuń",
            "Bhejo",
            "Bestellen",
            "Ta bort",
            "Poista",
            "Zamknij",
            "Zaplatit",
            "Kabul et",
            "Trimite",
            "Pirkti",
            "Godkend",
            "Godkjenn",
            "Sluiten",
            "Bekreft",
            "Esci",
            "Tutup",
            "Elfogadom",
            "Quitter",
            "Publicar",
            "Gegevens wissen",
            "Join now",
            "Ask to join",
            "Join",
            "Voice call",
            "Start an audio call",
            "Start a new meeting",
            "Record",
            "New meeting",
            "Call Bob",
            "Answer",
            "Record screen",
            "Start huddle",
            "Start recording",
            "PIN",
            "Account number",
            "Recovery phrase",
            "Restart now",
            "apiKey",
            "sshKey",
            "myPin",
            "deleteAll",
            "Access token",
            "Expiry date",
            "Empty Recycle Bin",
            "Delete2",
            "2Send",
            "Destroy droplet",
            "Deploy to production",
            "Upload",
            "Turn off",
            "Disable protection",
            "Deactivate account",
            "Clear browsing data",
            "Merge pull request",
            "Revoke access",
            "End task",
            "Withdraw",
            "Block user",
            "Wipe disk",
            "Force push",
            "Place bid",
            "Enable macros",
            "Go live",
            "Move to Bin",
            "Copy token",
            "Rollback",
            "Yes, destroy it",
            "Start upload",
            "btnDeploy",
            "Paste",
            "Reveal",
        ] {
            assert!(reason(&button(n)).is_some(), "{n:?}");
        }
        for n in [
            "Bold",
            "Next page",
            "Postcard view",
            "Search…",
            "Heading 2",
            "Merge & Center",
            "Uploads",
            "Block quote",
            "Drop shadow",
            // Ordinary words of other languages do not.
            "Wissen",
            "Plaatsen",
            "Play Padam Padam",
            "Zoek",
            "Anterior",
            "Nowy",
        ] {
            assert!(reason(&button(n)).is_none(), "{n:?}");
        }
        let link = |n: &str| AxElement {
            role: "link".into(),
            ..button(n)
        };
        for n in [
            "Federal Reserve raises rates",
            "How to sell on eBay",
            "Last upload date",
            "Il va quitter le PSG",
            "La mairie va fermer trois ecoles",
            "La empresa va a cerrar tres fabricas",
            "Two more states join the union",
        ] {
            assert!(reason(&link(n)).is_none(), "{n:?}");
        }
        assert!(reason(&link("Deploy now")).is_some());
    }

    #[test]
    fn keys_are_known_by_their_look() {
        let long = "a1B2".repeat(10);
        for key in ["sk-proj-", "ghp_", "AIza", "xoxb-", "sk_live_"] {
            assert!(is_secret(&format!("it is {key}{long} ok")), "{key}");
        }
        for text in [
            "sk-8 skates",
            "ask-me-anything-about-the-plan",
            "a task-force-for-the-city",
        ] {
            assert!(!is_secret(text), "{text}");
        }
    }

    #[test]
    fn a_risky_dialog_asks_unless_the_button_backs_out() {
        let under = |n: &str| AxElement {
            dialog: Some("Delete Report 12?".into()),
            ..button(n)
        };
        assert!(reason(&under("OK")).is_some());
        assert!(reason(&under("Cancel")).is_none());
        assert!(reason(&under("Cancel subscription")).is_some());
        assert!(reason(&under("No")).is_some());
        let destroys = AxElement {
            dialog: Some("Do you want to destroy this droplet?".into()),
            ..button("OK")
        };
        assert!(reason(&destroys).is_some());
        let unsaved = AxElement {
            dialog: Some("Do you want to keep the changes to Report? They are not saved.".into()),
            ..button("No")
        };
        assert!(reason(&unsaved).is_some(), "No throws the work away");
    }

    #[test]
    fn the_users_own_words_ask() {
        assert!(reason(&button("Archive")).is_none());
        always_ask(&["archive".into()]);
        assert!(reason(&button("Archive all")).is_some());
    }
}
