//! English text to the sounds a voice model reads. The word list knows only
//! base forms; what it lacks is worked out here, because a word that is left
//! out can turn an answer into its opposite.

use std::collections::HashMap;

pub struct English(HashMap<String, String>);

const VOWELS: &str = "AIOWYQiuæɑɒəɛɪɔʊʌɜᵻᵊɐ";
const ONES: &[&str] = &[
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: &[&str] = &[
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const SHORT: &[(&str, &str)] = &[
    ("e.g", "for example"),
    ("i.e", "that is"),
    ("etc", "and so on"),
    ("vs", "versus"),
    ("mr", "mister"),
    ("mrs", "misses"),
    ("dr", "doctor"),
    ("approx", "about"),
    ("a.m", "A M"),
    ("p.m", "P M"),
];
/// Signs that change what is said, the longest first.
const SIGNS: &[(&str, &str)] = &[
    ("!=", " not equal to "),
    ("==", " equals "),
    ("<=", " at most "),
    (">=", " at least "),
    ("->", " to "),
    ("=>", " to "),
    ("≠", " not equal to "),
    ("≤", " at most "),
    ("≥", " at least "),
    ("→", " to "),
    ("±", " plus or minus "),
    ("×", " times "),
    ("÷", " divided by "),
    ("≈", " about "),
    ("½", " one half "),
    ("¼", " one quarter "),
    ("¾", " three quarters "),
    ("²", " squared "),
    ("³", " cubed "),
    ("✗", " no, "),
    ("✘", " no, "),
    ("❌", " no, "),
    ("✓", " yes, "),
    ("✔", " yes, "),
    ("✅", " yes, "),
    ("−", "-"),
    ("‑", "-"),
];
/// A sentence longer than this many sounds is read in pieces, so it starts soon.
const LONG: usize = 90;
const TOO_LONG: usize = 150;
/// How the letters of a name nobody listed usually sound, the longest first.
const SPELLINGS: &[(&str, &str)] = &[
    ("tion", "ʃən"),
    ("igh", "I"),
    ("tch", "ʧ"),
    ("sch", "sk"),
    ("sh", "ʃ"),
    ("ch", "ʧ"),
    ("th", "θ"),
    ("ph", "f"),
    ("gh", "ɡ"),
    ("kh", "k"),
    ("bh", "b"),
    ("dh", "d"),
    ("ck", "k"),
    ("qu", "kw"),
    ("wh", "w"),
    ("kn", "n"),
    ("wr", "ɹ"),
    ("ng", "ŋ"),
    ("ee", "i"),
    ("ea", "i"),
    ("ie", "i"),
    ("oo", "u"),
    ("ou", "W"),
    ("ow", "O"),
    ("ai", "A"),
    ("ay", "A"),
    ("ei", "A"),
    ("ey", "i"),
    ("oi", "Y"),
    ("oy", "Y"),
    ("au", "ɔ"),
    ("aw", "ɔ"),
    ("aa", "ɑ"),
    ("ar", "ɑɹ"),
    ("er", "əɹ"),
    ("ir", "əɹ"),
    ("ur", "əɹ"),
    ("or", "ɔɹ"),
    ("ce", "sɛ"),
    ("ci", "sɪ"),
    ("cy", "si"),
    ("a", "æ"),
    ("b", "b"),
    ("c", "k"),
    ("d", "d"),
    ("e", "ɛ"),
    ("f", "f"),
    ("g", "ɡ"),
    ("h", "h"),
    ("i", "ɪ"),
    ("j", "ʤ"),
    ("k", "k"),
    ("l", "l"),
    ("m", "m"),
    ("n", "n"),
    ("o", "ɑ"),
    ("p", "p"),
    ("q", "k"),
    ("r", "ɹ"),
    ("s", "s"),
    ("t", "t"),
    ("u", "ʌ"),
    ("v", "v"),
    ("w", "w"),
    ("x", "ks"),
];

/// Whether all of it is in letters, digits and signs this can read. Another
/// language needs another voice, and so does a sign that would be left out.
pub fn can_read(text: &str) -> bool {
    let is_listed = |c: char| "<>~".contains(c) || SIGNS.iter().any(|(s, _)| s.starts_with(c));
    text.chars().all(|c| match c {
        _ if is_listed(c) => true,
        '€' | '₹' | '™' => true,
        // Money, units and mathematics.
        '^' | '‰' | '¢' | '¤' | '¥' | '\u{20a0}'..='\u{20cf}' | '\u{2100}'..='\u{214f}' | '\u{2200}'..='\u{22ff}' => {
            false
        }
        c if c.is_numeric() => c.is_ascii_digit(),
        c => !c.is_alphabetic() || plain(c).is_some(),
    })
}

/// "<", ">" and "~" as words before a number only. They are more often a tag, a
/// folder, or "Settings > Voice", which gets a pause.
fn before_sums(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        let rest = text[i + c.len_utf8()..]
            .trim_start()
            .trim_start_matches(['-', '$', '€', '£', '₹', '.']);
        let is_sum = rest.starts_with(|c: char| c.is_ascii_digit());
        out += match c {
            '<' if is_sum => " less than ",
            '>' if is_sum => " more than ",
            '~' if is_sum => " about ",
            '>' if out.ends_with(' ') && text[i + 1..].starts_with(' ') => ", ",
            '<' | '>' | '~' => " ",
            _ => {
                out.push(c);
                continue;
            }
        };
    }
    // The pause belongs to the word before it.
    out.replace(" , ", ", ")
}

/// The letter without its accent.
fn plain(c: char) -> Option<char> {
    let low = c.to_lowercase().next()?;
    let bare = match low {
        'a'..='z' => return Some(c),
        'à'..='å' | 'ā' => 'a',
        'ç' | 'č' | 'ć' => 'c',
        'è'..='ë' | 'ē' | 'ę' => 'e',
        'ì'..='ï' | 'ī' => 'i',
        'ñ' | 'ń' => 'n',
        'ò'..='ö' | 'ø' | 'ō' => 'o',
        'ù'..='ü' | 'ū' => 'u',
        'ý' | 'ÿ' => 'y',
        'š' | 'ś' => 's',
        'ž' | 'ź' | 'ż' => 'z',
        'ł' => 'l',
        _ => return None,
    };
    Some(if c.is_uppercase() {
        bare.to_ascii_uppercase()
    } else {
        bare
    })
}

impl English {
    /// `list`: a word and its sounds on each line, with spaces between them.
    pub fn new(list: &str) -> English {
        let mut words = HashMap::new();
        for line in list.lines() {
            if let Some((word, sounds)) = line.split_once(' ') {
                words.entry(word.into()).or_insert_with(|| sounds.replace(' ', ""));
            }
        }
        English(words)
    }

    /// The sounds of each sentence.
    pub fn sentences(&self, text: &str) -> Vec<String> {
        let clean = |c| if c == '’' { '\'' } else { plain(c).unwrap_or(c) };
        let mut text: String = text.chars().map(clean).collect();
        for (sign, words) in SIGNS {
            text = text.replace(sign, words);
        }
        text = before_sums(&text);
        let (mut all, mut now) = (Vec::new(), Vec::<String>::new());
        for chunk in text.split_whitespace() {
            let start = chunk.trim_start_matches(|c: char| !c.is_alphanumeric() && !"$€£₹-+.°".contains(c));
            let core = start.trim_end_matches(|c: char| !c.is_alphanumeric() && !"%°+$€£₹".contains(c));
            let end = &start[core.len()..];
            let words = match chunk {
                "&" => "and".into(),
                "+" => "plus".into(),
                "=" => "equals".into(),
                "/" => "slash".into(),
                "%" | "%." | "%," => "percent".into(),
                "€" | "€." | "€," => "euros".into(),
                _ if core.chars().any(char::is_alphanumeric) => expand(core),
                _ => String::new(),
            };
            for word in words.split(' ') {
                for sounds in self.word(word) {
                    soften(&mut now, &sounds);
                    now.push(sounds);
                    // A path or a long code has no place to pause.
                    if now.iter().map(|w| w.chars().count() + 1).sum::<usize>() > TOO_LONG {
                        all.push(std::mem::take(&mut now).join(" "));
                    }
                }
            }
            let is_short = SHORT.iter().any(|(s, _)| core.eq_ignore_ascii_case(s));
            let mark = end.chars().find(|c| ",.;:!?…".contains(*c));
            let dash = matches!(chunk, "-" | "–" | "—").then_some(',');
            let Some(last) = now.last_mut() else { continue };
            if let Some(c) = mark.or(dash).filter(|_| !is_short)
                && !last.ends_with([',', '.', ';', ':', '!', '?', '…'])
            {
                last.push(c);
            }
            let length: usize = now.iter().map(|w| w.chars().count() + 1).sum();
            let pauses = now.last().is_some_and(|w| w.ends_with([',', ';', ':']));
            let is_long = length > TOO_LONG || length > LONG && pauses;
            if is_long || !is_short && end.contains(['.', '!', '?', '…']) {
                all.push(std::mem::take(&mut now).join(" "));
            }
        }
        if !now.is_empty() {
            all.push(now.join(" "));
        }
        all
    }

    /// The sounds of a word, or of the parts it is read in.
    fn word(&self, word: &str) -> Vec<String> {
        let low = word.to_lowercase();
        match (word, low.as_str()) {
            ("", _) => return Vec::new(),
            ("a", _) => return vec!["ɐ".into()],
            (_, "the") => return vec!["ðə".into()],
            (_, "to") => return vec!["tə".into()],
            _ => {}
        }
        let is_capitals = word.chars().all(|c| c.is_ascii_uppercase());
        if is_capitals && (word.len() == 1 && word != "I" || ["US", "IT"].contains(&word)) {
            return self.letters(&low);
        }
        if let Some(sounds) = self.known(&low) {
            return vec![sounds];
        }
        let parts = humps(word);
        if parts.len() > 1 {
            return parts.iter().flat_map(|p| self.word(p)).collect();
        }
        if is_capitals && word.len() < 6 || !low.contains(['a', 'e', 'i', 'o', 'u', 'y']) {
            return self.letters(&low);
        }
        // Two words written as one, such as "dropdown".
        let halves = (3..low.len().saturating_sub(2)).rev().find_map(|i| {
            let (a, b) = (low.get(..i)?, low.get(i..)?);
            Some(vec![self.known(a)?, self.known(b)?])
        });
        halves.unwrap_or_else(|| vec![guess(&low)])
    }

    fn letters(&self, word: &str) -> Vec<String> {
        let name = |c: char| match c {
            'a' => Some("ˈA".to_string()),
            c => self.0.get(c.encode_utf8(&mut [0; 4]) as &str).cloned(),
        };
        word.chars().filter_map(name).collect()
    }

    /// The sounds of a listed word, also with an ending.
    fn known(&self, word: &str) -> Option<String> {
        let get = |w: &str| self.0.get(w).cloned();
        if let Some(sounds) = get(word) {
            return Some(sounds);
        }
        let stem = |end: &str| word.strip_suffix(end).filter(|s| s.len() > 1);
        let doubled = |s: &str| {
            let mut c = s.bytes().rev();
            (c.next() == c.next()).then(|| get(s.get(..s.len() - 1)?)).flatten()
        };
        if let Some(s) = stem("'s") {
            return self.known(s).map(plural);
        }
        if let Some(s) = stem("s'") {
            return self.known(&format!("{s}s"));
        }
        if let Some(s) = stem("ies") {
            return get(&format!("{s}y")).map(plural);
        }
        if let Some(s) = stem("s").and_then(get).or_else(|| stem("es").and_then(get)) {
            return Some(plural(s));
        }
        if let Some(s) = stem("ied") {
            return get(&format!("{s}y")).map(past);
        }
        if let Some(s) = stem("ed") {
            let base = get(&format!("{s}e")).or_else(|| get(s)).or_else(|| doubled(s));
            return base.map(past);
        }
        let s = stem("ing")?;
        let base = get(s).or_else(|| get(&format!("{s}e"))).or_else(|| doubled(s))?;
        Some(flap(base) + "ɪŋ")
    }
}

fn is_vowel(c: char) -> bool {
    VOWELS.contains(c)
}

/// "the" and "to" sound fuller before a vowel.
fn soften(now: &mut [String], next: &str) {
    let vowel = next.trim_start_matches(['ˈ', 'ˌ']).starts_with(is_vowel);
    if let Some(last) = now.last_mut().filter(|_| vowel) {
        match last.as_str() {
            "ðə" => *last = "ði".into(),
            "tə" => *last = "tu".into(),
            _ => {}
        }
    }
}

fn plural(s: String) -> String {
    let end = match s.chars().last() {
        Some('p' | 't' | 'k' | 'f' | 'θ') => "s",
        Some('s' | 'z' | 'ʃ' | 'ʧ' | 'ʒ' | 'ʤ') => "ᵻz",
        _ => "z",
    };
    s + end
}

fn past(s: String) -> String {
    match s.chars().last() {
        Some('p' | 'k' | 'f' | 'θ' | 'ʃ' | 's' | 'ʧ') => s + "t",
        Some('d' | 't') => flap(s) + "ᵻd",
        _ => s + "d",
    }
}

/// An American t between vowels.
fn flap(s: String) -> String {
    match s.strip_suffix('t') {
        Some(front) if front.ends_with(|c| c == 'ɹ' || is_vowel(c)) => format!("{front}ɾ"),
        _ => s,
    }
}

/// "PostgreSQL" to "Postgre" and "SQL".
fn humps(word: &str) -> Vec<&str> {
    let b = word.as_bytes();
    let starts = |i: &usize| {
        let next_is_small = b.get(i + 1).is_some_and(u8::is_ascii_lowercase);
        b[*i].is_ascii_uppercase() && (b[i - 1].is_ascii_lowercase() || next_is_small)
    };
    let mut cuts = vec![0];
    cuts.extend((1..b.len()).filter(starts));
    cuts.push(b.len());
    cuts.windows(2).filter_map(|w| word.get(w[0]..w[1])).collect()
}

/// The likely sounds of a word that is in no list.
fn guess(word: &str) -> String {
    let (mut rest, mut out, mut stressed) = (word, String::new(), false);
    while let Some(first) = rest.chars().next() {
        let (len, sounds) = match (first, rest.len()) {
            ('e', 1) if word.len() > 2 => (1, ""),
            ('a', 1) => (1, "ə"),
            ('o', 1) => (1, "O"),
            ('i' | 'y', 1) => (1, "i"),
            ('u', 1) => (1, "u"),
            ('y', n) if n == word.len() => (1, "j"),
            ('y', _) => (1, "ɪ"),
            ('z', _) => (1, "z"),
            _ => {
                let found = SPELLINGS.iter().find(|(s, _)| rest.starts_with(s));
                found.map_or((first.len_utf8(), ""), |(s, p)| (s.len(), *p))
            }
        };
        rest = &rest[len..];
        // A doubled letter is one sound.
        if sounds.is_empty() || out.ends_with(sounds) {
            continue;
        }
        if !stressed && sounds.starts_with(is_vowel) {
            out.push('ˈ');
            stressed = true;
        }
        out += sounds;
    }
    out
}

/// Numbers, money, times and signs in words. Single capitals are read as letters.
fn expand(text: &str) -> String {
    if let Some((_, words)) = SHORT.iter().find(|(s, _)| text.eq_ignore_ascii_case(s)) {
        return (*words).into();
    }
    if text == "A" {
        return "a".into();
    }
    let is_money = |t: &&str| t.starts_with(COIN_SIGNS) || t.ends_with(COIN_SIGNS);
    if let Some(sum) = text.strip_prefix('-').filter(is_money) {
        return format!("minus {}", expand(sum));
    }
    time(text).or_else(|| money(text)).unwrap_or_else(|| signs(text))
}

fn time(text: &str) -> Option<String> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (h, rest) = text.split_once(':')?;
    let (m, tail) = (rest.get(..2)?, rest.get(2..)?);
    if !digits(h) || h.len() > 2 || !digits(m) || !tail.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let minutes = match m.strip_prefix('0') {
        Some("0") if tail.is_empty() => "o'clock".into(),
        Some("0") => String::new(),
        Some(m) => format!("O {}", whole(m)),
        None => whole(m),
    };
    let tail = tail.to_uppercase().replace("", " ");
    Some(format!("{} {minutes} {tail}", whole(h)))
}

const COIN_SIGNS: [char; 4] = ['$', '€', '£', '₹'];
const COINS: [(char, &str); 4] = [('$', "dollar"), ('€', "euro"), ('£', "pound"), ('₹', "rupee")];

/// Also with the sign after the sum.
fn money(text: &str) -> Option<String> {
    if let Some(sum) = text
        .strip_suffix(COIN_SIGNS)
        .filter(|s| s.starts_with(|c: char| c.is_ascii_digit()))
    {
        let sign = text.chars().next_back()?;
        return money(&format!("{sign}{sum}"));
    }
    let (coin, name) = COINS.iter().find(|(c, _)| text.starts_with(*c))?;
    let sum = &text[coin.len_utf8()..];
    let (big, small) = sum.split_once('.').unwrap_or((sum, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit() || b == b',');
    let s = if big == "1" { "" } else { "s" };
    if !digits(big) || !(small.len() == 2 && digits(small) || small.is_empty()) {
        return Some(format!("{} {name}s", signs(sum)));
    }
    let small = if small.is_empty() || small == "00" {
        String::new()
    } else {
        whole(small)
    };
    Some(format!("{} {name}{s} {small}", number(big, false)))
}

fn signs(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let is_digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let point = |i: usize| i > 0 && c[i] == '.' && is_digit(i - 1) && is_digit(i + 1);
    let dashes = c.iter().skip(1).filter(|c| "-–".contains(**c)).count();
    // "5-10", but not a date or a phone number.
    let is_range = |i: usize| {
        let next = if c.get(i + 1).is_some_and(|c| COIN_SIGNS.contains(c)) {
            i + 2
        } else {
            i + 1
        };
        // "555-1234", "Boeing 737-800"
        let is_name = i == 3 && (c.len() == 7 || c.len() == 8);
        dashes == 1 && i > 0 && (is_digit(i - 1) || c[i - 1] == '%') && is_digit(next) && !is_name
    };
    let is_version = (0..c.len()).filter(|i| point(*i)).count() > 1;
    let (mut out, mut i) = (String::new(), 0);
    while i < c.len() {
        let from = i;
        if is_digit(i) {
            let grouped = |i: usize| c[i] == ',' && (1..4).all(|n| is_digit(i + n)) && !is_digit(i + 4);
            while i < c.len() && (is_digit(i) || grouped(i)) {
                i += 1;
            }
            let digits: String = c[from..i].iter().collect();
            let ending: String = c[i..].iter().take_while(|c| c.is_alphabetic()).collect();
            if from > 0 && point(from - 1) && !is_version {
                out += &each(&digits);
            } else if ["st", "nd", "rd", "th"].contains(&ending.as_str()) {
                i += 2;
                out += &ordinal(&number(&digits, false));
            } else {
                out += &number(&digits, true);
            }
        } else if c[i].is_alphabetic() {
            while i < c.len() && (c[i].is_alphabetic() || c[i] == '\'') {
                i += 1;
            }
            let word: String = c[from..i].iter().collect();
            match word.to_lowercase().as_str() {
                "am" if from > 0 && is_digit(from - 1) => out += "A M",
                "pm" if from > 0 && is_digit(from - 1) => out += "P M",
                _ => out += &word,
            }
        } else {
            i += 1;
            out += match c[from] {
                '.' if point(from) || (from == 0 || from == 1 && c[0] == '-') && is_digit(i) => "point",
                '.' if i < c.len() => "dot",
                '-' | '–' if is_range(from) => "to",
                '-' if from == 0 && (is_digit(i) || c.get(i) == Some(&'.')) => "minus",
                '@' => "at",
                '*' if from > 0 && is_digit(from - 1) && is_digit(i) => "times",
                '/' => "slash",
                '\\' => "back slash",
                '&' => "and",
                '+' => "plus",
                '=' => "equals",
                '%' => "percent",
                '°' => "degrees",
                _ => "",
            };
        }
        out.push(' ');
    }
    out
}

fn each(digits: &str) -> String {
    let words = digits
        .bytes()
        .filter_map(|b| ONES.get(usize::from(b.wrapping_sub(b'0'))).copied());
    words.collect::<Vec<_>>().join(" ")
}

/// `text`: digits, maybe with commas.
fn number(text: &str, may_be_year: bool) -> String {
    let digits = text.replace(',', "");
    if may_be_year && text.len() == 4 && matches!(digits.parse(), Ok(1901..=1999 | 2010..=2099)) {
        let (a, b) = digits.split_at(2);
        return match b.strip_prefix('0') {
            Some(b) => format!("{} O {}", whole(a), whole(b)),
            None => format!("{} {}", whole(a), whole(b)),
        };
    }
    // An id or a phone number, not an amount.
    if digits.len() > 12 || digits.len() > 1 && digits.starts_with('0') {
        return each(&digits);
    }
    whole(&digits)
}

/// Up to twelve digits.
fn whole(digits: &str) -> String {
    let n: u64 = digits.parse().unwrap_or_default();
    let mut out: Vec<&str> = Vec::new();
    for (size, name) in [
        (1_000_000_000, "billion"),
        (1_000_000, "million"),
        (1000, "thousand"),
        (1, ""),
    ] {
        let part = (n / size % 1000) as usize;
        if part >= 100 {
            out.extend([ONES[part / 100], "hundred"]);
        }
        match part % 100 {
            0 if n > 0 || size > 1 => {}
            rest if rest < 20 => out.push(ONES[rest]),
            rest if rest % 10 == 0 => out.push(TENS[rest / 10]),
            rest => out.extend([TENS[rest / 10], ONES[rest % 10]]),
        }
        if part > 0 && size > 1 {
            out.push(name);
        }
    }
    out.join(" ")
}

fn ordinal(words: &str) -> String {
    let (front, last) = words.rsplit_once(' ').unwrap_or(("", words));
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        l => l.strip_suffix('y').map_or(format!("{l}th"), |l| format!("{l}ieth")),
    };
    format!("{front} {last}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> String {
        expand(text).split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn says_numbers_in_words() {
        for (text, words) in [
            ("0", "zero"),
            ("27", "twenty seven"),
            ("1,250", "one thousand two hundred fifty"),
            ("2000000", "two million"),
            ("2026", "twenty twenty six"),
            ("2005", "two thousand five"),
            ("2026-12-07", "twenty twenty six twelve zero seven"),
            ("14:30", "fourteen thirty"),
            ("9:05", "nine O five"),
            ("14:00", "fourteen o'clock"),
            ("3:00pm", "three P M"),
            ("3pm", "three P M"),
            ("$25.50", "twenty five dollars fifty"),
            ("$1", "one dollar"),
            ("₹1,200", "one thousand two hundred rupees"),
            ("$3.5M", "three point five M dollars"),
            ("3.14", "three point one four"),
            ("0.8.0", "zero point eight point zero"),
            ("-5", "minus five"),
            ("50%", "fifty percent"),
            ("-$5", "minus five dollars"),
            ("5€", "five euros"),
            ("5-10", "five to ten"),
            ("-5-10", "minus five to ten"),
            ("737-800", "seven hundred thirty seven eight hundred"),
            ("-.5", "minus point five"),
            ("3*4", "three times four"),
            ("°C", "degrees C"),
            ("-5€", "minus five euros"),
            ("$5-$10", "five to ten dollars"),
            ("5%-10%", "five percent to ten percent"),
            (
                "555-1234",
                "five hundred fifty five one thousand two hundred thirty four",
            ),
            ("21st", "twenty first"),
            ("30th", "thirtieth"),
            ("0123", "zero one two three"),
            ("report-final.pdf", "report final dot pdf"),
            ("me@example.com", "me at example dot com"),
        ] {
            assert_eq!(said(text), words, "{text}");
        }
        assert_eq!(said(&"9".repeat(30)).split(' ').count(), 30);
        for odd in [
            ":", "1:", ":30", "$", "$$", "5$$", "-$", "$.", "$,", "$é", "1:é9", ".", "-", "%", "1,2,3", "5:3", "'",
        ] {
            said(odd);
        }
    }

    #[test]
    fn leaves_no_word_out() {
        let list = "open ˈ O p ᵊ n\ncopy k ˈ ɑ p i\nwant w ˈ ɑ n t\nwait w ˈ A t\nstop s t ˈ ɑ p\nbox b ˈ ɑ k s\n\
                    space s p ˈ A s\nlaunch l ˈ ɔ n ʧ\nb b ˈ i\nnot n ˈ ɑ t\nmove m ˈ u v\n";
        let e = English::new(list);
        for (word, sounds) in [
            ("opened", "ˈOpᵊnd"),
            ("copies", "kˈɑpiz"),
            ("copied", "kˈɑpid"),
            ("wanted", "wˈɑntᵻd"),
            ("waiting", "wˈAɾɪŋ"),
            ("stopped", "stˈɑpt"),
            ("moving", "mˈuvɪŋ"),
            ("boxes", "bˈɑksᵻz"),
            ("box's", "bˈɑksᵻz"),
            ("SpaceLaunch", "spˈAs lˈɔnʧ"),
            ("spacebox", "spˈAs bˈɑks"),
            ("Ritvik", "ɹˈɪtvɪk"),
        ] {
            assert_eq!(e.word(word).join(" "), sounds, "{word}");
        }
        let read = e.sentences("Do not open the box. Not B!");
        assert_eq!(read, ["dˈO nˈɑt ˈOpᵊn ðə bˈɑks.", "nˈɑt bˈi!"]);
        let read = e.sentences("to open - the 🙂 launch");
        assert_eq!(read, ["tu ˈOpᵊn, ðə lˈɔnʧ"]);
        assert!(e.sentences(" 🙂 … ").is_empty());
        assert_eq!(e.sentences("It is 5 °C."), e.sentences("It is 5°C."));
        for text in ["a!=b", "a ≠ b", "❌ b", "-5", "−5", "<5", "a ≥ b", "½", "10²"] {
            let bare: String = text.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            let words = |t: &str| e.sentences(t).join(" ").split(' ').count();
            assert!(words(text) > words(&bare), "{text}");
        }
        for (text, read) in [
            ("a > b", "a, b"),
            ("<b>bold</b>", "b bold /b"),
            ("in ~/x", "in /x"),
            ("> 5 and <$5, ~5", "more than 5 and less than $5, about 5"),
        ] {
            let got = before_sums(text);
            assert_eq!(got.split_whitespace().collect::<Vec<_>>().join(" "), read);
        }
        let path = e.sentences(&"open/the/box/".repeat(20));
        assert!(
            path.len() > 3 && path.iter().all(|s| s.chars().count() < 170),
            "{path:?}"
        );
        let long = e.sentences(&"open the box, not b ".repeat(20));
        assert!(
            long.len() > 3 && long.iter().all(|s| s.chars().count() < 170),
            "{long:?}"
        );
    }

    #[test]
    fn leaves_other_languages_to_other_voices() {
        assert!(can_read("Café Müller, 5 €. 🙂"));
        assert!(can_read("“Done” – 3 files… • © 2026, SpaceLaunch™ costs ₹5"));
        for lost in ["2^3", "5‰", "¥500", "20 ℃"] {
            assert!(!can_read(lost), "{lost}");
        }
        assert!(!can_read("नमस्ते"));
        assert!(!can_read("Say 你好"));
        assert!(!can_read("٣ mails") && !can_read("⅓ left") && !can_read("a ∉ b"));
    }
}
