use commonty_pages_core::formula::*;
use proptest::prelude::*;
use std::collections::BTreeMap;

fn run(src: &str, values: &[(&str, Value)]) -> Result<Value, Error> {
    let values: BTreeMap<String, Value> = values.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    let formulas = BTreeMap::new();
    evaluate(&parse(src)?, &Row { values: &values, formulas: &formulas, now_ms: parse_date("2026-12-20").unwrap() })
}

fn n(x: f64) -> Value {
    Value::Num(x)
}
fn t(s: &str) -> Value {
    Value::Text(s.into())
}

#[test]
fn arithmetic_comparisons_and_logic() {
    assert_eq!(run("1 + 2 * 3", &[]), Ok(n(7.0)));
    assert_eq!(run("(1 + 2) * 3 % 4", &[]), Ok(n(1.0)));
    assert_eq!(run("-2 - -3", &[]), Ok(n(1.0)));
    assert_eq!(run("1 / 0", &[]), Ok(Value::Empty));
    assert_eq!(run("2 > 1 and not (1 == 2) || false", &[]), Ok(Value::Bool(true)));
    assert_eq!(run(r#""a" + 1"#, &[]), Ok(t("a1")));
}

#[test]
fn properties_if_and_text() {
    let row = [("Points", n(5.0)), ("Name", t("Trip"))];
    assert_eq!(run(r#"if(prop("Points") >= 5, "big", "small")"#, &row), Ok(t("big")));
    assert_eq!(run(r#"upper(prop("Name")) + "!""#, &row), Ok(t("TRIP!")));
    assert_eq!(run(r#"length(prop("Name"))"#, &row), Ok(n(4.0)));
    assert_eq!(run(r#"contains(prop("Name"), "ri")"#, &row), Ok(Value::Bool(true)));
    assert_eq!(run(r#"slice("hello", 1, 3)"#, &row), Ok(t("el")));
    assert_eq!(run(r#"replace("a-b-c", "-", "+")"#, &row), Ok(t("a+b+c")));
    assert_eq!(run(r#"prop("Missing")"#, &row), Err(Error::NoProperty("Missing".into())));
    assert_eq!(run("round(2.345, 2)", &row), Ok(n(2.35)));
}

#[test]
fn dates() {
    let d = |s| Value::Date(parse_date(s).unwrap());
    let row = [("Due", d("2026-01-31"))];
    assert_eq!(run(r#"formatDate(dateAdd(prop("Due"), 1, "months"))"#, &row), Ok(t("2026-02-28")));
    assert_eq!(run(r#"formatDate(dateAdd(prop("Due"), 2, "weeks"))"#, &row), Ok(t("2026-02-14")));
    assert_eq!(run(r#"dateBetween(now(), prop("Due"), "days")"#, &row), Ok(n(323.0)));
    assert_eq!(run(r#"dateBetween(now(), prop("Due"), "months")"#, &row), Ok(n(10.0)));
    assert_eq!(run(r#"formatDate(date("2024-02-29") + 365)"#, &row), Ok(t("2025-02-28")));
    for days in [-800_000i64, -1, 0, 1, 19_000, 2_000_000] {
        let (y, m, dd) = civil_from_days(days);
        assert_eq!(days_from_civil(y, m, dd), days);
    }
}

#[test]
fn lists_from_relations() {
    let row = [("Tasks", Value::List(vec![n(3.0), n(5.0), n(8.0)]))];
    assert_eq!(run(r#"sum(prop("Tasks"))"#, &row), Ok(n(16.0)));
    assert_eq!(run(r#"sum(map(prop("Tasks"), current * 2))"#, &row), Ok(n(32.0)));
    assert_eq!(run(r#"length(filter(prop("Tasks"), current > 4))"#, &row), Ok(n(2.0)));
    assert_eq!(run(r#"join([1, 2, 3], "-")"#, &row), Ok(t("1-2-3")));
    assert_eq!(run(r#"at(prop("Tasks"), -1)"#, &row), Ok(n(8.0)));
    assert_eq!(run(r#"max(1, 9, 4)"#, &row), Ok(n(9.0)));
}

#[test]
fn a_formula_naming_another_is_evaluated_and_cycles_are_refused() {
    let values = BTreeMap::from([("Points".to_string(), n(2.0))]);
    let mut formulas = BTreeMap::new();
    formulas.insert("Double".into(), parse(r#"prop("Points") * 2"#).unwrap());
    formulas.insert("Quad".into(), parse(r#"prop("Double") * 2"#).unwrap());
    formulas.insert("A".into(), parse(r#"prop("B")"#).unwrap());
    formulas.insert("B".into(), parse(r#"prop("A") + 1"#).unwrap());
    let row = Row { values: &values, formulas: &formulas, now_ms: 0 };
    assert_eq!(evaluate_property("Quad", &row), Ok(n(8.0)));
    assert!(matches!(evaluate_property("A", &row), Err(Error::Cycle(_))));
}

// T17: no formula runs past its steps or its parser's bounds
#[test]
fn the_worst_formulas_stop_within_their_bounds() {
    let deep = "(".repeat(200) + "1" + &")".repeat(200);
    assert_eq!(parse(&deep), Err(Error::TooDeep));
    assert_eq!(parse(&"1+".repeat(3000)), Err(Error::TooLong));
    let big = format!("[{}]", vec!["1"; 900].join(","));
    let nested = format!("sum(map({big}, sum(map({big}, current))))");
    assert_eq!(run(&nested, &[]), Err(Error::OutOfSteps));
    let doubling = (0..20).fold(r#""ab""#.to_string(), |acc, _| format!("concat({acc}, {acc})"));
    assert!(matches!(run(&doubling, &[]), Err(Error::TooBig) | Err(Error::OutOfSteps) | Err(Error::TooLong)));
}

// T17: text never grows past MAX_TEXT, whichever function builds it
#[test]
fn text_stops_at_its_limit_before_it_is_built() {
    let big = t(&"a".repeat(MAX_TEXT / 2));
    let row = [("Big", big.clone()), ("Many", Value::List(vec![big.clone(); 5_000]))];
    assert_eq!(run(r#"replace(prop("Big"), "a", "aaaa")"#, &row), Err(Error::TooBig));
    assert_eq!(run(r#"replace(prop("Big"), "", "xx")"#, &row), Err(Error::TooBig));
    assert!(matches!(run(r#"replace(prop("Big"), "a", "b")"#, &row), Ok(Value::Text(s)) if s.len() == MAX_TEXT / 2));
    assert_eq!(run(r#"join(prop("Many"), "-")"#, &row), Err(Error::TooBig));
    assert_eq!(run(r#"length(prop("Many") + "")"#, &row), Err(Error::TooBig));
    assert_eq!(run(r#"concat(prop("Big"), prop("Big"), "x")"#, &row), Err(Error::TooBig));
    // ΐ upper-cases to three letters, three times as long
    let sharp = [("S", t(&"ΐ".repeat(MAX_TEXT / 4)))];
    assert_eq!(run(r#"upper(prop("S"))"#, &sharp), Err(Error::TooBig));
    assert!(text_of(&row[1].1).len() <= MAX_TEXT);
}

proptest! {
    // the parser and evaluator take any text without panicking
    #[test]
    fn any_text_parses_or_is_refused(src in "[a-z0-9 ()\\[\\],+*/%<>=!&|\"-]{0,200}") {
        if let Ok(e) = parse(&src) {
            let values = BTreeMap::new();
            let formulas = BTreeMap::new();
            let _ = evaluate(&e, &Row { values: &values, formulas: &formulas, now_ms: 0 });
        }
    }
}
