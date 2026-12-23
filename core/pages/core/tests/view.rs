use commonty_pages_core::formula::Value;
use commonty_pages_core::view::*;
use std::collections::BTreeMap;
use std::time::Instant;

fn rows(n: usize) -> BTreeMap<RowId, Values> {
    (0..n)
        .map(|i| {
            let mut v = Values::new();
            v.insert("Title".into(), Value::Text(format!("Task {i}")));
            v.insert("Status".into(), Value::Text(["Todo", "Doing", "Done"][i % 3].into()));
            v.insert("Points".into(), if i % 10 == 0 { Value::Empty } else { Value::Num((i % 13) as f64) });
            v.insert("Tags".into(), Value::List(vec![Value::Text(["a", "b"][i % 2].into())]));
            (format!("r{i:05}"), v)
        })
        .collect()
}

#[test]
fn filters_sorts_and_manual_order() {
    let r = rows(30);
    let manual: Vec<RowId> = r.keys().rev().cloned().collect();
    let v = View {
        filter: Some(Filter::All { of: vec![Filter::Is { prop: "Status".into(), value: Value::Text("Todo".into()) }, Filter::NotEmpty { prop: "Points".into() }] }),
        sorts: vec![Sort { prop: "Points".into(), descending: true }],
        group_by: None,
    };
    let g = compute(&r, &manual, &v);
    let pts: Vec<f64> = g[0].rows.iter().map(|id| match r[id]["Points"] { Value::Num(x) => x, _ => -1.0 }).collect();
    assert!(pts.windows(2).all(|w| w[0] >= w[1]), "{pts:?}");
    assert!(g[0].rows.iter().all(|id| r[id]["Status"] == Value::Text("Todo".into())));
    // no sort: the manual order
    let all = compute(&r, &manual, &View::default());
    assert_eq!(all[0].rows, manual);
}

#[test]
fn empty_values_sort_last_both_ways() {
    let r = rows(20);
    for d in [false, true] {
        let g = compute(&r, &[], &View { sorts: vec![Sort { prop: "Points".into(), descending: d }], ..Default::default() });
        let last = g[0].rows.last().unwrap();
        assert_eq!(r[last]["Points"], Value::Empty);
    }
}

#[test]
fn boards_group_by_a_property_and_multi_select_rows_sit_in_each_group() {
    let mut r = rows(9);
    r.get_mut("r00000").unwrap().insert("Tags".into(), Value::List(vec![Value::Text("a".into()), Value::Text("b".into())]));
    let g = compute(&r, &[], &View { group_by: Some("Tags".into()), ..Default::default() });
    assert_eq!(g.len(), 2);
    assert!(g.iter().all(|x| x.rows.contains(&"r00000".to_string())));
    let s = compute(&r, &[], &View { group_by: Some("Status".into()), ..Default::default() });
    assert_eq!(s.iter().map(|x| x.rows.len()).sum::<usize>(), 9);
}

// a 10,000-row view within a frame on a laptop (Goals); generous for CI
#[test]
fn ten_thousand_rows_filter_sort_and_group_quickly() {
    let r = rows(10_000);
    let manual: Vec<RowId> = r.keys().cloned().collect();
    let v = View {
        filter: Some(Filter::Contains { prop: "Title".into(), text: "1".into() }),
        sorts: vec![Sort { prop: "Status".into(), descending: false }, Sort { prop: "Points".into(), descending: true }],
        group_by: Some("Status".into()),
    };
    let t = Instant::now();
    let g = compute(&r, &manual, &v);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(g.len(), 3);
    assert!(ms < 400.0, "{ms} ms");
    eprintln!("10k rows: {ms:.1} ms");
}
