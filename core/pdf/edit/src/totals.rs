//! Boxes of a form that work themselves out. A form says that in a script; none is run. The one line every form
//! program writes for a sum, `AFSimple_Calculate("SUM", new Array("a", "b"))`, is read as what it says,
//! and so is the one that says how a number is written, `AFNumber_Format(2, 0, …)`.

/// How the boxes are taken together
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Sum,
    Product,
    Average,
    Least,
    Most,
}

/// What a box works out: of which others, by their whole names, a name with others under it standing for those
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Total {
    pub how: How,
    pub of: Vec<String>,
}

/// How a number is written: how many digits after the mark, and which marks (Acrobat's `sepStyle`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digits {
    pub after: usize,
    pub style: u8,
}

/// The script that says it, for a box made here
pub fn script(t: &Total) -> String {
    let how = match t.how { How::Sum => "SUM", How::Product => "PRD", How::Average => "AVG", How::Least => "MIN", How::Most => "MAX" };
    let of: Vec<String> = t.of.iter().map(|n| format!("\"{}\"", n.replace('\\', "\\\\").replace('"', "\\\""))).collect();
    format!("AFSimple_Calculate(\"{how}\", new Array ({}));", of.join(", "))
}

pub fn total(script: &str) -> Option<Total> {
    let mut r = Reader(script);
    r.word("AFSimple_Calculate")?;
    r.word("(")?;
    let how = match r.string()?.as_str() { "SUM" => How::Sum, "PRD" => How::Product, "AVG" => How::Average, "MIN" => How::Least, "MAX" => How::Most, _ => return None };
    r.word(",")?;
    let mut of = vec![];
    if r.word("new").is_some() {
        r.word("Array")?;
        r.word("(")?;
        while r.word(")").is_none() {
            of.push(r.string()?);
            if r.word(",").is_none() {
                r.word(")")?;
                break;
            }
        }
    } else {
        of = r.string()?.split(',').map(|n| n.trim().to_string()).collect();
    }
    r.word(")")?;
    let _ = r.word(";");
    (r.0.trim().is_empty() && !of.is_empty()).then_some(Total { how, of })
}

pub fn digits(script: &str) -> Option<Digits> {
    let mut r = Reader(script);
    r.word("AFNumber_Format")?;
    r.word("(")?;
    let after = r.number()?;
    r.word(",")?;
    let style = r.number()?;
    (after <= 10 && style <= 4).then_some(Digits { after, style: style as u8 })
}

struct Reader<'a>(&'a str);

impl Reader<'_> {
    fn word(&mut self, w: &str) -> Option<()> {
        self.0 = self.0.trim_start().strip_prefix(w)?;
        Some(())
    }
    fn number(&mut self) -> Option<usize> {
        let s = self.0.trim_start();
        let n = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        self.0 = &s[n..];
        s[..n].parse().ok()
    }
    fn string(&mut self) -> Option<String> {
        let mut s = self.0.trim_start().chars();
        let mark = s.next().filter(|c| matches!(c, '"' | '\''))?;
        let mut out = String::new();
        loop {
            match s.next()? {
                c if c == mark => break,
                // what else can be written with one is not guessed at
                '\\' => out.push(s.next().filter(|c| matches!(c, '\\' | '"' | '\''))?),
                c => out.push(c),
            }
        }
        self.0 = s.as_str();
        Some(out)
    }
}

/// A number as a person writes it, how many digits it has after the mark, and whether that mark is a comma.
/// With one mark and three digits after it, `style` says which it is
pub fn number(s: &str, style: Option<u8>) -> Option<(f64, usize, bool)> {
    let s: String = s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-')).collect();
    let comma = match (s.rfind('.'), s.rfind(',')) {
        (Some(p), Some(c)) => c > p,
        (None, Some(c)) => s.matches(',').count() == 1 && (s.len() - c != 4 || matches!(style, Some(2 | 3))),
        (Some(p), None) => s.matches('.').count() > 1 || (s.len() - p == 4 && matches!(style, Some(2 | 3))),
        (None, None) => matches!(style, Some(2 | 3)),
    };
    let (mark, other) = if comma { (',', '.') } else { ('.', ',') };
    let plain = s.replace(other, "").replace(mark, ".");
    let after = plain.split_once('.').map_or(0, |(_, a)| a.len());
    Some((plain.parse::<f64>().ok().filter(|n| n.is_finite())?, after, comma && s.contains(',')))
}

/// What `t` comes to, of the values of its boxes; "" while none of them has one
pub fn worked(t: &Total, values: &[String], digits: Option<Digits>) -> String {
    let style = digits.map(|d| d.style);
    let read: Vec<Option<(f64, usize, bool)>> = values.iter().map(|v| number(v, style)).collect();
    if read.iter().all(Option::is_none) {
        return String::new();
    }
    // an empty box counts as nothing, as in other programs
    let all = || read.iter().map(|n| n.map_or(0.0, |n| n.0));
    let n = match t.how {
        How::Sum => all().sum(),
        How::Average => all().sum::<f64>() / read.len() as f64,
        How::Product => all().product(),
        How::Least => all().fold(f64::INFINITY, f64::min),
        How::Most => all().fold(f64::NEG_INFINITY, f64::max),
    };
    let most = read.iter().flatten().map(|n| n.1).max().unwrap_or(0);
    let comma = read.iter().flatten().any(|n| n.2);
    let d = digits.unwrap_or(Digits { after: match t.how { How::Average => most.max(2), How::Product => most * 2, _ => most }.min(10), style: if comma { 3 } else { 1 } });
    written(n, d)
}

fn written(n: f64, d: Digits) -> String {
    let s = format!("{:.*}", d.after, n);
    let (minus, s) = s.strip_prefix('-').map_or(("", s.as_str()), |s| if s.bytes().any(|b| (b'1'..=b'9').contains(&b)) { ("-", s) } else { ("", s) });
    let (whole, after) = s.split_once('.').unwrap_or((s, ""));
    let (thousand, mark) = match d.style { 0 => (",", "."), 2 => (".", ","), 3 => ("", ","), 4 => ("'", "."), _ => ("", ".") };
    let mut out = minus.to_string();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out += thousand;
        }
        out.push(c);
    }
    if after.is_empty() { out } else { out + mark + after }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_for_a_sum_is_read_and_nothing_else_is() {
        let t = Total { how: How::Sum, of: vec!["a \"b\"".into(), "c\\d".into()] };
        assert_eq!(total(&script(&t)), Some(t));
        let is = |s: &str| total(s).map(|t| (t.how, t.of.join("|")));
        assert_eq!(is(" AFSimple_Calculate( 'AVG' ,\"a, b.c\" ) "), Some((How::Average, "a|b.c".into())));
        assert_eq!(is("AFSimple_Calculate(\"MAX\", new Array (\"x\",));"), Some((How::Most, "x".into())));
        for bad in ["", "event.value = 1;", "AFSimple_Calculate(\"SUM\", new Array(\"a\")); app.alert(1)", "AFSimple_Calculate(\"DIV\", \"a\");", "AFSimple_Calculate(\"SUM\", new Array(",
            "AFSimple_Calculate(\"SUM\", new Array(\"\\u0061\"));", "AFSimple_Calculate(\"SUM\", new Array());", "AFSimple_Calculate(\"SUM\", x)"] {
            assert_eq!(is(bad), None, "{bad}");
        }
        assert_eq!(digits("AFNumber_Format(2, 3, 0, 0, \"€\", true);"), Some(Digits { after: 2, style: 3 }));
        assert_eq!((digits("AFNumber_Format(99, 0)"), digits("AFDate_Format(1)")), (None, None));
    }

    #[test]
    fn numbers_are_read_as_people_write_them() {
        let n = |s: &str| number(s, None).map(|n| n.0);
        for (s, is) in [("12.50", 12.5), ("12,50", 12.5), ("1,234", 1234.0), ("1.234", 1.234), ("1.234,5", 1234.5), ("1,234.5", 1234.5), ("€ -3", -3.0), ("1.234.567", 1_234_567.0), ("1,234,567", 1_234_567.0)] {
            assert_eq!(n(s), Some(is), "{s}");
        }
        assert_eq!((n(""), n("none"), n("1-2"), number("1.234", Some(3)).unwrap().0), (None, None, None, 1234.0));
    }

    #[test]
    fn a_total_is_what_a_person_would_write() {
        let of = |how, v: &[&str], d| worked(&Total { how, of: vec![] }, &v.iter().map(|s| s.to_string()).collect::<Vec<_>>(), d);
        assert_eq!(of(How::Sum, &["0.10", "0.20", ""], None), "0.30");
        assert_eq!(of(How::Sum, &["850,00", "75,50"], None), "925,50");
        assert_eq!(of(How::Sum, &["850", "75"], None), "925");
        assert_eq!(of(How::Sum, &["", "n/a"], None), "");
        assert_eq!(of(How::Product, &["3", "2.5"], None), "7.50");
        assert_eq!(of(How::Average, &["1", "2"], None), "1.50");
        assert_eq!((of(How::Least, &["3", "-2"], None), of(How::Most, &["3", "-2"], None)), ("-2".into(), "3".into()));
        assert_eq!(of(How::Sum, &["1234567.891"], Some(Digits { after: 2, style: 0 })), "1,234,567.89");
        assert_eq!(of(How::Sum, &["-1.234,5"], Some(Digits { after: 2, style: 2 })), "-1.234,50");
        assert_eq!(of(How::Sum, &["-0.001"], Some(Digits { after: 2, style: 1 })), "0.00");
    }
}
