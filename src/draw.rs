//! `draw` and `curve`: strokes with a pen, many in one line.

/// A stroke, point by point.
pub type Stroke = Vec<(i64, i64)>;
/// Draws strokes given in screen pixels, with the user's own mouse when the
/// second argument is true. It calls the third between
/// points and ends at once, with the pen lifted, when that is an error.
pub type Pen = Box<dyn FnMut(&[Stroke], bool, &mut dyn FnMut() -> Result<(), String>) -> Result<(), String>>;

const MAX_STROKES: usize = 60;
const MAX_POINTS: usize = 1500;
/// Points a curve gets between two that were given.
const SMOOTH: usize = 8;

/// `draw X Y X Y … | X Y X Y …`, or `curve` for smooth strokes through the
/// points. None when the line is neither.
pub fn parse(raw: &str) -> Option<Result<Vec<Stroke>, String>> {
    let (verb, rest) = raw.trim().split_once(' ')?;
    let curve = match verb {
        "draw" => false,
        "curve" => true,
        _ => return None,
    };
    Some(strokes(rest, curve))
}

fn strokes(text: &str, curve: bool) -> Result<Vec<Stroke>, String> {
    let mut all = vec![];
    for part in text.split('|').filter(|p| !p.trim().is_empty()) {
        let numbers = part
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|n| !n.is_empty());
        let numbers: Result<Vec<i64>, _> = numbers.map(|n| n.parse::<i32>().map(i64::from)).collect();
        let numbers = numbers.map_err(|_| "a stroke is whole numbers: X Y X Y, with | before the next stroke")?;
        if numbers.is_empty() || numbers.len() % 2 == 1 {
            return Err("a stroke is points, each X Y".into());
        }
        all.push(numbers.chunks(2).map(|p| (p[0], p[1])).collect::<Stroke>());
    }
    if all.is_empty() || all.len() > MAX_STROKES || all.iter().map(Vec::len).sum::<usize>() > MAX_POINTS {
        return Err(format!(
            "one line takes 1 to {MAX_STROKES} strokes and {MAX_POINTS} points"
        ));
    }
    if curve {
        all = all.iter().map(|s| smooth(s)).collect();
    }
    Ok(all)
}

/// A Catmull-Rom curve: it goes through every point. A stroke that ends where
/// it starts is round there too.
fn smooth(points: &[(i64, i64)]) -> Stroke {
    let last = points.len() - 1;
    let closed = last > 2 && points[0] == points[last];
    let at = |i: isize| -> (f64, f64) {
        let i = match closed {
            true => i.rem_euclid(last as isize),
            false => i.clamp(0, last as isize),
        };
        let (x, y) = points[i as usize];
        (x as f64, y as f64)
    };
    let mut out = vec![points[0]];
    for i in 0..last as isize {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for step in 1..=SMOOTH {
            let t = step as f64 / SMOOTH as f64;
            let on = |a: f64, b: f64, c: f64, d: f64| {
                let bend = (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t;
                (0.5 * (2.0 * b + (c - a) * t + bend)).round() as i64
            };
            out.push((on(a.0, b.0, c.0, d.0), on(a.1, b.1, c.1, d.1)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_strokes() {
        assert_eq!(
            parse("draw 1 2 3 4 | 5,6 7,8").unwrap().unwrap(),
            vec![vec![(1, 2), (3, 4)], vec![(5, 6), (7, 8)]]
        );
        for bad in ["draw 1 2 3", "draw a b c d", "draw 99999999999 1", "draw |"] {
            assert!(parse(bad).unwrap().is_err(), "{bad}");
        }
        assert!(parse("drag 1 2 3 4").is_none());
        assert_eq!(parse("curve 5 6").unwrap().unwrap(), vec![vec![(5, 6)]], "a tap");
        assert!(parse(&format!("draw {}", "1 2 3 4 | ".repeat(61))).unwrap().is_err());
    }

    #[test]
    fn a_curve_goes_through_its_points_and_closes() {
        let given = [(0, 0), (100, 0), (100, 100), (0, 100), (0, 0)];
        let s = &parse("curve 0 0 100 0 100 100 0 100 0 0").unwrap().unwrap()[0];
        assert!(given.iter().all(|p| s.contains(p)), "{s:?}");
        assert_eq!((s[0], s[s.len() - 1]), ((0, 0), (0, 0)));
        assert!(s.iter().any(|p| p.1 < 0), "round, not a square: {s:?}");
    }
}
