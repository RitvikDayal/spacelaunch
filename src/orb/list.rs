//! Several tasks in one request: "1. ... 2. ..." or a list with boxes to tick.
//! A line break is a space by the time it gets here.

use std::sync::LazyLock;

use regex::Regex;

pub const LONGEST: usize = 20;

static INTRO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:(?:can|could|would) you )?(?:please )?(?:(?:do|finish|work through) (?:this|these|the|my)(?: (?:to-?do|task))?(?: following)?(?: lists?| tasks?| things)?(?: for me)?[:.]? )?")
        .expect("a pattern of ours")
});
static BOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\s)[-*] \[([ xX])\]\s").expect("a pattern of ours"));

/// The tasks in their order, without the ticked ones; None when it is no list.
pub fn tasks(request: &str) -> Option<Vec<String>> {
    let said = &request[INTRO.find(request).map_or(0, |m| m.end())..].trim_start();
    let clean = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let boxes: Vec<_> = BOX.captures_iter(said).collect();
    if let Some(first) = boxes.first()
        && first.get(0)?.start() == 0
    {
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
    let mut rest = said.strip_prefix("1. ").or_else(|| said.strip_prefix("1) "))?;
    let mut all = Vec::new();
    for n in 2.. {
        let next = [format!(" {n}. "), format!(" {n}) ")];
        let Some((at, mark)) = next
            .iter()
            .filter_map(|m| Some((rest.find(m.as_str())?, m.len())))
            .min()
        else {
            break;
        };
        let mut from = at + mark;
        let mut to = at;
        // "Go to slide 2. 2. delete it": the first one belongs to the task.
        let again = rest[from..].trim_start();
        if next.iter().any(|m| again.starts_with(m.trim_start())) {
            to = from;
            from = rest.len() - again.len() + mark - 1;
        }
        all.push(clean(&rest[..to]));
        rest = &rest[from..];
        // "Go to page 2. Copy it 2. paste it": which one begins the task is a guess.
        let after = [format!(" {}. ", n + 1), format!(" {}) ", n + 1)];
        let end = after.iter().filter_map(|m| rest.find(m.as_str())).min();
        if next
            .iter()
            .any(|m| rest[..end.unwrap_or(rest.len())].contains(m.as_str()))
        {
            return None;
        }
    }
    all.push(clean(rest));
    if all.len() < 2 || all.iter().any(String::is_empty) {
        return None;
    }
    all.retain(|t| !t.to_lowercase().starts_with("[x]"));
    for t in &mut all {
        if let Some(open) = t.strip_prefix("[ ] ") {
            *t = open.into();
        }
    }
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
            ("Can you do these: 1. mute 2. scroll", Some(vec!["mute", "scroll"])),
            (
                "Please do the following: 1. mute 2. scroll",
                Some(vec!["mute", "scroll"]),
            ),
            ("Do these:  1. mute 2. scroll", Some(vec!["mute", "scroll"])),
            ("1. go to page 2. Copy the table 2. paste it into Excel", None),
            ("1. only one", None),
            ("make a list in Word: 1. milk 2. eggs", None),
            ("open version 1. 2. of the file", None),
            ("1. a 2.  3. c", None),
            ("scroll down", None),
        ] {
            let all = all.map(|a| a.into_iter().map(String::from).collect::<Vec<_>>());
            assert_eq!(tasks(said), all, "{said}");
        }
    }
}
