//! Websites and folders it can open by name, and search, without a click: an
//! address works the same in every browser and at every window size.

use std::sync::LazyLock;

use regex::Regex;

/// Its names, its address, and the start of the address of its search.
type Site = (&'static [&'static str], &'static str, &'static str);
#[rustfmt::skip]
const SITES: &[Site] = &[
    (&["google", "google search"], "https://www.google.com/", "https://www.google.com/search?q="),
    (&["youtube", "you tube"], "https://www.youtube.com/", "https://www.youtube.com/results?search_query="),
    (&["youtube music"], "https://music.youtube.com/", "https://music.youtube.com/search?q="),
    (&["gmail", "google mail"], "https://mail.google.com/mail/", "https://mail.google.com/mail/#search/"),
    (&["google maps", "maps"], "https://www.google.com/maps", "https://www.google.com/maps/search/"),
    (&["google images"], "https://images.google.com/", "https://www.google.com/search?udm=2&q="),
    (&["google drive"], "https://drive.google.com/", "https://drive.google.com/drive/search?q="),
    (&["google docs"], "https://docs.google.com/document/", ""),
    (&["google sheets"], "https://docs.google.com/spreadsheets/", ""),
    (&["google slides"], "https://docs.google.com/presentation/", ""),
    (&["google calendar"], "https://calendar.google.com/", ""),
    (&["google photos"], "https://photos.google.com/", "https://photos.google.com/search/"),
    (&["google translate"], "https://translate.google.com/", ""),
    (&["google news"], "https://news.google.com/", "https://news.google.com/search?q="),
    (&["google meet"], "https://meet.google.com/", ""),
    (&["bing"], "https://www.bing.com/", "https://www.bing.com/search?q="),
    (&["duckduckgo", "duck duck go"], "https://duckduckgo.com/", "https://duckduckgo.com/?q="),
    (&["wikipedia"], "https://www.wikipedia.org/", "https://en.wikipedia.org/w/index.php?search="),
    (&["amazon"], "https://www.amazon.com/", "https://www.amazon.com/s?k="),
    (&["amazon india"], "https://www.amazon.in/", "https://www.amazon.in/s?k="),
    (&["flipkart"], "https://www.flipkart.com/", "https://www.flipkart.com/search?q="),
    (&["ebay"], "https://www.ebay.com/", "https://www.ebay.com/sch/i.html?_nkw="),
    (&["reddit"], "https://www.reddit.com/", "https://www.reddit.com/search/?q="),
    (&["github", "git hub"], "https://github.com/", "https://github.com/search?q="),
    (&["stack overflow"], "https://stackoverflow.com/", "https://stackoverflow.com/search?q="),
    (&["hacker news"], "https://news.ycombinator.com/", "https://hn.algolia.com/?q="),
    (&["linkedin", "linked in"], "https://www.linkedin.com/", "https://www.linkedin.com/search/results/all/?keywords="),
    (&["x", "twitter"], "https://x.com/", "https://x.com/search?q="),
    (&["instagram"], "https://www.instagram.com/", ""),
    (&["facebook"], "https://www.facebook.com/", "https://www.facebook.com/search/top/?q="),
    (&["pinterest"], "https://www.pinterest.com/", "https://www.pinterest.com/search/pins/?q="),
    (&["quora"], "https://www.quora.com/", "https://www.quora.com/search?q="),
    (&["medium"], "https://medium.com/", "https://medium.com/search?q="),
    (&["whatsapp", "whatsapp web"], "https://web.whatsapp.com/", ""),
    (&["telegram", "telegram web"], "https://web.telegram.org/", ""),
    (&["discord"], "https://discord.com/app", ""),
    (&["slack"], "https://app.slack.com/", ""),
    (&["outlook"], "https://outlook.live.com/mail/", ""),
    (&["netflix"], "https://www.netflix.com/", "https://www.netflix.com/search?q="),
    (&["prime video", "amazon prime video"], "https://www.primevideo.com/", "https://www.primevideo.com/search?phrase="),
    (&["spotify"], "https://open.spotify.com/", "https://open.spotify.com/search/"),
    (&["twitch"], "https://www.twitch.tv/", "https://www.twitch.tv/search?term="),
    (&["imdb"], "https://www.imdb.com/", "https://www.imdb.com/find/?q="),
    (&["chatgpt", "chat gpt"], "https://chatgpt.com/", ""),
    (&["claude"], "https://claude.ai/", ""),
    (&["gemini"], "https://gemini.google.com/", ""),
    (&["perplexity"], "https://www.perplexity.ai/", "https://www.perplexity.ai/search?q="),
    (&["notion"], "https://www.notion.so/", ""),
    (&["figma"], "https://www.figma.com/", ""),
    (&["canva"], "https://www.canva.com/", ""),
    (&["npm"], "https://www.npmjs.com/", "https://www.npmjs.com/search?q="),
    (&["pypi"], "https://pypi.org/", "https://pypi.org/search/?q="),
];
#[cfg(target_os = "macos")]
const FOLDERS: &[(&str, &str)] = &[
    ("downloads", "~/Downloads"),
    ("documents", "~/Documents"),
    ("pictures", "~/Pictures"),
    ("music", "~/Music"),
    ("videos", "~/Movies"),
    ("movies", "~/Movies"),
    ("desktop", "~/Desktop"),
    ("trash", "~/.Trash"),
    ("recycle bin", "~/.Trash"),
];
/// Windows' own names for them, the same in every language and account.
#[cfg(not(target_os = "macos"))]
const FOLDERS: &[(&str, &str)] = &[
    ("downloads", "shell:Downloads"),
    ("documents", "shell:Personal"),
    ("pictures", "shell:My Pictures"),
    ("music", "shell:My Music"),
    ("videos", "shell:My Video"),
    ("desktop", "shell:Desktop"),
    ("recycle bin", "shell:RecycleBinFolder"),
];

/// What to open: how to say it, and the address.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub address: String,
}

fn re(s: &str) -> Regex {
    Regex::new(&format!("(?i){s}")).unwrap()
}

static SEARCHES: LazyLock<[Regex; 3]> = LazyLock::new(|| {
    [
        re(r"^(?:search|check)(?: on| in)? (?P<site>.+?) for (?P<words>.+)$"),
        re(r"^(?:search(?: for)?|look (?:for|up)|find) (?P<words>.+) (?:on|in) (?P<site>.+)$"),
        re(r"^(?:open|go to) (?P<site>.+?) and (?:search(?: for)?|look (?:for|up)|find) (?P<words>.+)$"),
    ]
});
static GOOGLE: LazyLock<Regex> = LazyLock::new(|| re("^google (.+)$"));
/// The words end where the next step begins.
static NEXT_STEP: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"[;\n]|\bthen\b|(?:\band|,) (?:also )?(?:play|open|click|press|select|choose|show|tell|give|read|copy|download|buy|add|send|save|sort|filter|pick|scroll|go|make|write|compare|close|quit|delete|remove|rename|print)\b",
    )
});
/// "How to open and close a window": both are words to look for.
static HOW_TO: LazyLock<Regex> = LazyLock::new(|| re(r"\bhow to \w+ and (?:close|quit|delete|remove|rename|print)\b"));
static DOT: LazyLock<Regex> = LazyLock::new(|| re(r" ?\bdot\b ?"));
/// Common endings only: "report.pdf" is a file.
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:https?://)?((?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+(?:com|org|net|edu|gov|io|ai|dev|app|co|in|uk|de|eu|fr|me|tv)(?:/[\w./~-]*)?)$",
    )
});
/// "Email bob at example dot com, subject lunch, saying see you at noon". What it should
/// be about is for an AI to write.
static MAIL: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:please )?(?:(?:(?:write|start|draft|compose|open|create|new) )?(?:an? )?(?:new )?(?:e-?)?mail(?: draft)?(?: to)? |(?:open )?mailto:)",
        r"(?P<who>[a-z0-9_][a-z0-9._+-]*)(?:@| at )(?P<host>(?:[a-z0-9-]+(?:\.| dot ))+[a-z]{2,})",
        r"(?:,? (?:and |with )?(?:the )?subject(?: line)?:? (?P<subject>.+?))?(?:(?P<mark>,? (?:and )?saying:?) (?P<body>.+)|[.!]?)$"
    ))
});
/// More than words for the mail: something to do, or how to write it.
static MORE_THAN_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"^(?:please )?(?:ask|remind|mention|tell|include|attach|translate|invite|explain|thank (?:him|her|them))\b|",
        r"\bb?cc\b|(?:,|\band\b|\bwith\b) (?:also |then |the |a )*(?:attach|ask|body|text|use|include|remind|mention|tell|sign|translate|thank|keep|be|call)\b|\b(?:this|column|page|summary of)\b|",
        r"\bin (?:an? .{2,20} (?:tone|way|style|voice)|(?-i:[A-Z])\w+|english|french|german|spanish|italian|portuguese|dutch|hindi|chinese|japanese)(?:,? (?:please|thanks|thank you))?$"
    ))
});
/// A mail that is being dictated is whole only at its end.
static MAIL_BEGINS: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(?:please )?(?:(?:open )?mailto:|(?:(?:write|start|draft|compose|open|create|new) )?(?:an? )?(?:new )?(?:e-?)?mail(?: draft)?(?: to)? (?:\S+(?:@| at )|(?:[\w.'-]+ ){0,2}[\w.'-]+,? (?:and |with )?(?:the |a )?(?:subject|saying)\b))",
    )
});
static WEB: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?: website| site|\.com| (?:in|on) (?:the|my|a) (?:browser|web))$"));

static PARTS: LazyLock<Regex> = LazyLock::new(|| re(r" [-—–|•/] "));
static MORE_TABS: LazyLock<Regex> = LazyLock::new(|| re(r" and \d+ more pages?$"));

fn site(name: &str) -> Option<&'static Site> {
    let name = name.trim().to_lowercase();
    let name = WEB.replace(&name, "");
    SITES.iter().find(|(names, ..)| names.contains(&&*name))
}

fn title(site: &Site) -> &'static str {
    site.0[0]
}

/// Only letters and digits stay as they are, so words cannot change where it goes.
fn encoded(words: &str) -> String {
    let byte = |b: u8| match b.is_ascii_alphanumeric() {
        true => char::from(b).to_string(),
        false => format!("%{b:02X}"),
    };
    words.trim().bytes().map(byte).collect()
}

fn place(name: &str, address: String) -> Place {
    Place {
        name: name.into(),
        address,
    }
}

/// A site, or a search on one. Never another address, which could carry
/// something out: this is what an AI may open.
pub fn known(name: &str) -> Option<Place> {
    asked(name).or_else(|| site(name).map(|s| place(title(s), s.1.into())))
}

/// What the user may open: a site, a folder or an address.
pub fn find(name: &str) -> Option<Place> {
    if let Some(s) = site(name) {
        return Some(place(title(s), s.1.into()));
    }
    let lower = name.trim().to_lowercase();
    // "open music" can mean much more than the folder.
    let sure = !["music", "desktop"].contains(&&*lower);
    let folder = lower.strip_suffix(" folder").or(sure.then_some(&*lower));
    if let Some((n, a)) = folder.and_then(|f| FOLDERS.iter().find(|(n, _)| *n == f)) {
        return cfg!(any(windows, target_os = "macos")).then(|| place(n, a.to_string()));
    }
    let said = DOT.replace_all(&lower, ".");
    let address = &ADDRESS.captures(&said)?[1];
    Some(place(address, format!("https://{address}")))
}

/// The results for these words on a site.
pub fn search(name: &str, words: &str) -> Option<Place> {
    let s = site(name).filter(|s| !s.2.is_empty())?;
    let words = words.trim();
    (!words.is_empty() && words.chars().count() <= 200).then(|| Place {
        name: format!("{} for {words}", title(s)),
        address: format!("{}{}", s.2, encoded(words)),
    })
}

/// "search YouTube for lo-fi", in the ways people say it.
pub fn asked(said: &str) -> Option<Place> {
    if NEXT_STEP.is_match(&HOW_TO.replace(said, "")) {
        return None;
    }
    if let Some(c) = GOOGLE.captures(said) {
        // "google maps" is a place of its own, and "google maps for a cafe" a search there.
        let own = site(said).is_some() || said.split(" for ").next().is_some_and(|s| site(s).is_some());
        return if own { None } else { search("google", &c[1]) };
    }
    SEARCHES
        .iter()
        .filter_map(|r| r.captures(said))
        .find_map(|c| search(&c["site"], &c["words"]))
}

/// A draft in the user's own mail app, which sends nothing. Only for the user's words: an AI
/// could put into it what it has read.
pub fn mail(said: &str) -> Option<Place> {
    let said = said.trim();
    if NEXT_STEP.is_match(said) {
        return None;
    }
    let c = MAIL.captures(said)?;
    // "Subject things worth saying goodbye to" can be all subject.
    if c.name("subject").is_some() && c.name("mark").is_some_and(|m| m.as_str() == " saying") {
        return None;
    }
    let words = [c.name("subject"), c.name("body")];
    if words
        .iter()
        .flatten()
        .any(|w| MORE_THAN_WORDS.is_match(w.as_str().trim_end_matches(['.', '!', '?'])))
    {
        return None;
    }
    let to = format!("{}@{}", &c["who"], DOT.replace_all(&c["host"], ".")).to_lowercase();
    let part = |name: &str| c.name(name).map(|w| encoded(w.as_str()));
    let parts: Vec<_> = ["subject", "body"]
        .into_iter()
        .filter_map(|n| Some(format!("{n}={}", part(n)?)))
        .collect();
    let more = if parts.is_empty() { "" } else { "?" };
    Some(place(
        &format!("a mail to {to}"),
        format!("mailto:{to}{more}{}", parts.join("&")),
    ))
}

pub fn may_begin_mail(said: &str) -> bool {
    MAIL_BEGINS.is_match(said.trim())
}

/// The site a browser shows, by the title of its window: "Tides - YouTube — Zen Browser".
pub fn shown(title: &str) -> Option<&'static str> {
    // The site's name comes last, before the browser's own.
    let mut parts: Vec<&str> = PARTS.split(title).map(str::trim).collect();
    parts.reverse();
    parts
        .into_iter()
        .find_map(|p| site(MORE_TABS.split(p).next()?))
        .map(self::title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dictated_mail_is_held_until_its_end() {
        for said in [
            "email a@b.org saying Hello.",
            "Open mailto:a@b.org saying Hello.",
            "mailto:a@b.org",
        ] {
            assert!(may_begin_mail(said), "{said}");
        }
        assert!(!may_begin_mail("open my mail") && !may_begin_mail("open notepad"));
    }

    #[test]
    fn starts_a_mail_only_from_plain_words() {
        for (said, address) in [
            ("email bob@example.com", Some("mailto:bob@example.com")),
            (
                "write an email to Bob.Lee at example dot co dot uk",
                Some("mailto:bob.lee@example.co.uk"),
            ),
            (
                "new mail to a@b.org, subject lunch & more, saying See you at 5?",
                Some("mailto:a@b.org?subject=lunch%20%26%20more&body=See%20you%20at%205%3F"),
            ),
            (
                "Email a@b.org with the subject line Lunch, saying See you there!",
                Some("mailto:a@b.org?subject=Lunch&body=See%20you%20there%21"),
            ),
            ("email a@b.org, subject lunch, and ask him when he is free", None),
            ("email a@b.org subject lunch with body see you", None),
            ("email a@b.org saying hi, cc c@d.org", None),
            ("email a@b.org saying hello in french", None),
            ("email a@b.org saying ask if he is free tomorrow", None),
            (
                "email a@b.org saying Are you free tomorrow?",
                Some("mailto:a@b.org?body=Are%20you%20free%20tomorrow%3F"),
            ),
            ("email a@b.org saying hello in french.", None),
            ("email a@b.org saying hi in Swedish", None),
            ("email a@b.org saying hello in french please", None),
            ("email a@b.org saying hello in french, please.", None),
            ("email a@b.org subject Things worth saying goodbye to", None),
            (
                "email a@b.org subject lunch and saying See you at 5",
                Some("mailto:a@b.org?subject=lunch&body=See%20you%20at%205"),
            ),
            ("email a@b.org saying I will be late, keep it short", None),
            ("email a@b.org subject the summary of this page", None),
            ("mailbox at example.com", None),
            ("emails@example.com", None),
            ("mailto:a@b.org", Some("mailto:a@b.org")),
            ("mailto:a@b.org?attach=C:/secret.txt", None),
            ("email bob@example.com about the delay", None),
            ("email bob@example.com saying hi and send it", None),
            ("email a@b.org saying Hi, and close Notepad", None),
            ("email a@b.org saying Hi and delete the file", None),
            (
                "email a@b.org saying We close at 5",
                Some("mailto:a@b.org?body=We%20close%20at%205"),
            ),
            ("email bob", None),
        ] {
            assert_eq!(mail(said).map(|p| p.address).as_deref(), address, "{said}");
            assert!(known(said).is_none(), "an AI cannot: {said}");
        }
    }

    #[test]
    fn opens_sites_folders_and_addresses() {
        for (said, address) in [
            ("YouTube", Some("https://www.youtube.com/")),
            ("the web", None),
            ("Amazon.com", Some("https://www.amazon.com/")),
            ("Reddit website", Some("https://www.reddit.com/")),
            ("claude in the browser", Some("https://claude.ai/")),
            ("example dot org", Some("https://example.org")),
            ("news.bbc.co.uk/sport", Some("https://news.bbc.co.uk/sport")),
            ("report.pdf", None),
            ("evil.com/?q=1", None),
            ("user@evil.com", None),
        ] {
            assert_eq!(find(said).map(|p| p.address).as_deref(), address, "{said}");
        }
        for (said, folder) in [("downloads folder", true), ("pictures", true), ("music", false)] {
            assert_eq!(
                find(said).is_some(),
                folder && cfg!(any(windows, target_os = "macos")),
                "{said}"
            );
        }
    }

    #[test]
    fn knows_the_site_by_the_window() {
        for (title, name) in [
            ("Tides - YouTube — Zen Browser", Some("youtube")),
            (
                "(3) Tides - YouTube and 4 more pages - Personal - Microsoft Edge",
                Some("youtube"),
            ),
            ("youtube - Google Search - Google Chrome", Some("google")),
            ("Home / X - Brave", Some("x")),
            ("New Tab - Google Chrome", None),
        ] {
            assert_eq!(shown(title), name, "{title}");
        }
    }

    #[test]
    fn searches_a_site_by_its_address() {
        for (said, address) in [
            (
                "search YouTube for lo-fi & rain",
                Some("https://www.youtube.com/results?search_query=lo%2Dfi%20%26%20rain"),
            ),
            (
                "look up cats and dogs on wikipedia",
                Some("https://en.wikipedia.org/w/index.php?search=cats%20and%20dogs"),
            ),
            (
                "open Amazon and search for a desk lamp",
                Some("https://www.amazon.com/s?k=a%20desk%20lamp"),
            ),
            (
                "google how to tie a tie",
                Some("https://www.google.com/search?q=how%20to%20tie%20a%20tie"),
            ),
            (
                "search google maps for coffee",
                Some("https://www.google.com/maps/search/coffee"),
            ),
            ("google maps", None),
            ("search YouTube for lo-fi and play the first one", None),
            (
                "search youtube for how to open and close a window",
                Some("https://www.youtube.com/results?search_query=how%20to%20open%20and%20close%20a%20window"),
            ),
            ("search youtube for cats and close Notepad", None),
            (
                "search youtube for how to open and close a window and close Notepad",
                None,
            ),
            ("search for tides", None),
            ("search my notes for tides", None),
            ("search ChatGPT for tides", None),
        ] {
            assert_eq!(asked(said).map(|p| p.address).as_deref(), address, "{said}");
        }
    }
}
