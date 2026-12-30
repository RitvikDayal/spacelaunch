//! Several tasks in one request: "1. ... 2. ..." or a list with boxes to tick.
//! A line break is a space by the time it gets here.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

pub const LONGEST: usize = 20;

static INTRO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:(?:can|could|would) you )?(?:please )?(?:(?:do|finish|work through) (?:this|these|the|my)(?: (?:to-?do|task))?(?: following)?(?: lists?| tasks?| things)?(?: for me)?[:.]? )?")
        .expect("a pattern of ours")
});
static BOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\s)[-*] \[([ xX])\]").expect("a pattern of ours"));

static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" (\d{1,6})[.)]").expect("a pattern of ours"));

/// The tasks in their order, without the ticked ones; None when it is no list.
pub fn tasks(request: &str) -> Option<Vec<String>> {
    let said = &request[INTRO.find(request).map_or(0, |m| m.end())..].trim_start();
    let clean = |t: &str| t.trim().to_string();
    // Between quotes it is a text to write.
    let is_quoted = |at: usize| {
        let before = &said[..at];
        let count = |c: char| before.matches(c).count();
        count('"') % 2 == 1 || count('\u{201c}') > count('\u{201d}')
    };
    let ends = |at: usize| said[at..].chars().next().is_none_or(char::is_whitespace);
    let boxes: Vec<_> = BOX
        .captures_iter(said)
        .filter(|b| b.get(0).is_some_and(|m| ends(m.end())))
        .collect();
    if let Some(first) = boxes.first()
        && first.get(0)?.start() == 0
    {
        if boxes.iter().filter_map(|b| b.get(0)).any(|m| is_quoted(m.start())) {
            return None;
        }
        let mut open = Vec::new();
        for (i, b) in boxes.iter().enumerate() {
            let end = boxes
                .get(i + 1)
                .map_or(said.len(), |n| n.get(0).map_or(said.len(), |m| m.start()));
            if &b[1] == " " {
                open.push(clean(&said[b.get(0)?.end()..end]));
            }
        }
        open.retain(|t| !t.is_empty());
        return Some(open);
    }
    let mut from = said
        .strip_prefix("1. ")
        .or_else(|| said.strip_prefix("1) "))
        .map(|_| 3)?;
    let marks: Vec<_> = MARK
        .captures_iter(said)
        .filter_map(|c| Some((c.get(0)?, c[1].parse::<usize>().ok()?)))
        .filter(|(m, _)| said[m.end()..].starts_with(' '))
        .collect();
    let last: HashMap<_, _> = marks.iter().enumerate().map(|(i, (_, n))| (*n, i)).collect();
    let (mut all, mut at) = (Vec::new(), 0);
    for n in 2.. {
        let Some(mut i) = (at..marks.len()).find(|i| marks[*i].1 == n) else {
            // One was left out, so two tasks would become one.
            let is_task = |(m, k): &(regex::Match, usize)| *k > n || said[m.end()..].starts_with(" [");
            if marks[at..].iter().any(is_task) {
                return None;
            }
            break;
        };
        // A later number before this one: they are out of order, or belong to a text.
        if marks[at..i].iter().any(|(_, k)| *k > n) {
            return None;
        }
        let mut end = marks[i].0.start();
        if is_quoted(end) {
            return None;
        }
        // "Go to slide 2. 2. delete it": the first one belongs to the task.
        if let Some((next, _)) = marks
            .get(i + 1)
            .filter(|(m, k)| *k == n && m.start() == marks[i].0.end())
        {
            end = next.start();
            i += 1;
        }
        // "Go to page 2. Copy it 2. paste it": which one begins the task is a guess.
        if last.get(&n).is_some_and(|l| *l > i) {
            return None;
        }
        all.push(clean(&said[from..end]));
        (from, at) = (marks[i].0.end(), i + 1);
    }
    all.push(clean(&said[from..]));
    if all.len() < 2 || all.iter().any(String::is_empty) {
        return None;
    }
    all.retain(|t| !t.to_lowercase().starts_with("[x]"));
    for t in &mut all {
        if let Some(open) = t.strip_prefix("[ ]") {
            *t = clean(open);
        }
    }
    all.retain(|t| !t.is_empty());
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_list_apart_and_leaves_the_rest_alone() {
        for (said, all) in [
            (
                "1. open notepad 2. write hello  3. save it",
                Some(vec!["open notepad", "write hello", "save it"]),
            ),
            (
                "Do these tasks: 1) mute 2) open youtube",
                Some(vec!["mute", "open youtube"]),
            ),
            (
                "- [ ] mail Bob - [x] pay rent - [ ] book a table",
                Some(vec!["mail Bob", "book a table"]),
            ),
            ("- [x] pay rent", Some(vec![])),
            (
                "1. go to slide 2. 2. delete it",
                Some(vec!["go to slide 2.", "delete it"]),
            ),
            ("1. [x] pay rent 2. [ ] mail Bob", Some(vec!["mail Bob"])),
            ("1. [ ] open Notepad 2. [ ]", Some(vec!["open Notepad"])),
            ("Can you do these: 1. mute 2. scroll", Some(vec!["mute", "scroll"])),
            (
                "Please do the following: 1. mute 2. scroll",
                Some(vec!["mute", "scroll"]),
            ),
            ("Do these:  1. mute 2. scroll", Some(vec!["mute", "scroll"])),
            ("1. go to page 2. Copy the table 2. paste it into Excel", None),
            ("1. compare page 2. with page 3. 2. save the comparison", None),
            ("1. only one", None),
            ("make a list in Word: 1. milk 2. eggs", None),
            ("open version 1. 2. of the file", None),
            ("1. a 2.  3. c", None),
            ("1. [x] open Notepad 2. [x] write hello 4. [ ] save it", None),
            ("1. mute 2. open it 4. close it", None),
            ("1. [x] open Notepad 3. save it 2. [x] write hello", None),
            ("1. [x] open Notepad 2. [x] write hello 5. save it", None),
            (
                "1. dictate Name:  Alice 2. press Enter",
                Some(vec!["dictate Name:  Alice", "press Enter"]),
            ),
            ("- [ ] dictate \"Status - [x] complete\" - [ ] press Enter", None),
            ("1. type \"one 2. two\" 3. save it", None),
            ("- [ ] - [x] archive report - [ ] open notes", Some(vec!["open notes"])),
            ("scroll down", None),
        ] {
            let all = all.map(|a| a.into_iter().map(String::from).collect::<Vec<_>>());
            assert_eq!(tasks(said), all, "{said}");
        }
        let long: Vec<_> = (1..=20_000).map(|n| format!("{n}. task")).collect();
        let began = std::time::Instant::now();
        assert_eq!(tasks(&long.join(" ")).unwrap().len(), 20_000);
        assert!(began.elapsed().as_secs() < 5, "it runs while the orb is drawn");
    }
}
