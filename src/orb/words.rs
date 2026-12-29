//! The user's own words: names and terms that the speech model should expect.

use std::collections::HashMap;

/// How much more likely they get. Measured with 24 names in 144 spoken sentences:
/// 47 right without this, 119 with 2.0. From 3.0 on it hears names nobody said.
pub const STRENGTH: f32 = 2.0;
/// With 100 of them, long dictation gets worse.
pub const MOST: usize = 50;

/// Where a word begins, in the model's list of pieces.
const START: char = '\u{2581}';
/// Words that orders need and the model gets wrong without help: from a computer
/// voice it wrote "every week they add nine" in 3 of 5 repeats.
const OURS: [&str; 1] = ["weekday"];

/// The words as the model writes them, for one recording, ours included. Without
/// those that it has no letters for.
pub fn hints(words: &[String], tokens: &str) -> String {
    let ids: HashMap<&str, u32> = tokens
        .lines()
        .filter_map(|l| l.rsplit_once(' '))
        .filter_map(|(piece, id)| Some((piece, id.parse().ok()?)))
        .collect();
    let words = words.iter().map(String::as_str).chain(OURS);
    let all: Vec<_> = words.filter_map(|w| pieces(w, &ids)).collect();
    all.join("/")
}

/// The model joins the pair that comes first in its list, again and again. With
/// any other parts it would never see the word in what it hears.
fn pieces(words: &str, ids: &HashMap<&str, u32>) -> Option<String> {
    let mut all = vec![];
    let words = words.replace('’', "'");
    for word in words.split_whitespace() {
        let mut parts: Vec<String> = [START].into_iter().chain(word.chars()).map(String::from).collect();
        let id = |p: &[String]| ids.get(p.concat().as_str()).copied();
        while let Some((_, i)) = (1..parts.len()).filter_map(|i| Some((id(&parts[i - 1..=i])?, i))).min() {
            let right = parts.remove(i);
            parts[i - 1] += &right;
        }
        all.extend(parts);
    }
    let known = all.iter().all(|p| ids.contains_key(p.as_str()));
    // The slash stands between two of them. A piece with a colon would be read as a
    // strength, and all of them would be dropped.
    (known && !all.is_empty() && !words.contains(['/', ':'])).then(|| all.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKENS: &str = "<unk> 0\n\u{2581}t 1\ner 2\nin 3\n\u{2581}H 4\net 5\nz 6\nn 7\n\u{2581} 8\nH 9\ne 10\nt 11\nr 12\n\u{2581}Het 13\n: 14\n' 15\n";

    #[test]
    fn splits_words_as_the_model_does() {
        let hint = |w: &str| hints(&[w.into()], TOKENS);
        assert_eq!(hint("Hetzner"), "\u{2581}Het z n er");
        assert_eq!(hint(" Het  Hetz "), "\u{2581}Het \u{2581}Het z");
        assert_eq!(hint("Hä"), "", "no such letter");
        assert_eq!(hint("H/t"), "");
        assert_eq!(hint("Het’z"), hint("Het'z"));
        assert_ne!(hint("Het’z"), "");
        assert_eq!(
            hints(&["Het".into(), "Hä".into(), "Het: z".into(), "ter".into()], TOKENS),
            "\u{2581}Het/\u{2581}t er"
        );
        let letters = "\u{2581} 1\nw 2\ne 3\nk 4\nd 5\na 6\ny 7\nH 8\n";
        assert_eq!(hints(&[], letters), "\u{2581} w e e k d a y", "ours without the user's");
        assert_eq!(hints(&["He".into()], letters), "\u{2581} H e/\u{2581} w e e k d a y");
    }
}
