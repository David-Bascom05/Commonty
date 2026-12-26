// A row deleted by the released 0.14, which took its cells out of the table
use commonty_pages_core::formula::Value;
use commonty_pages_engine::Doc;

const ID: [u8; 16] = [9; 16];

// what `Doc::delete_row` did in 0.14, on another device
fn deletes(bytes: &[u8], row: &str) -> loro::LoroDoc {
    let old = loro::LoroDoc::new();
    old.import(bytes).unwrap();
    let order = old.get_movable_list("order");
    let at = (0..order.len()).find(|i| order.get(*i).unwrap().get_deep_value().as_string().is_some_and(|s| s.as_str() == row)).unwrap();
    order.delete(at, 1).unwrap();
    old.get_map("rows").delete(row).unwrap();
    old.commit();
    old
}
fn table() -> Doc {
    let mut a = Doc::new(ID, &[1; 32]).unwrap();
    for r in ["r1", "r2"] {
        a.add_row(r, usize::MAX).unwrap();
        a.set_cell(r, "name", &Value::Text(format!("name {r}"))).unwrap();
        a.set_cell(r, "cost", &Value::Num(4.5)).unwrap();
    }
    a.set_cell("r1", "cost", &Value::Num(7.0)).unwrap();
    a
}

#[test]
fn a_row_an_older_app_deleted_comes_back_with_its_cells() {
    let mut a = table();
    let was = a.rows();
    assert!(a.gone_rows().is_empty());
    a.import(&deletes(&a.snapshot().unwrap(), "r1").export(loro::ExportMode::all_updates()).unwrap()).unwrap();
    assert_eq!((a.order(), a.gone_rows().get("r1")), (vec!["r2".to_string()], was.get("r1")));
    // also on a device that only reads what was saved then
    let mut b = Doc::load(ID, &[2; 32], &a.snapshot().unwrap()).unwrap();
    for d in [&mut a, &mut b] {
        assert!(d.put_back_row("r1").unwrap());
        assert_eq!((d.order(), d.rows(), d.gone_rows().len()), (vec!["r2".to_string(), "r1".to_string()], was.clone(), 0));
        assert!(d.put_back_row("r9").is_err());
    }
    // both put it back at once: it is there once
    a.import(&b.snapshot().unwrap()).unwrap();
    assert_eq!((a.order().len(), a.rows()), (2, was.clone()));
    // and deleted by it once more, after a change
    a.set_cell("r1", "cost", &Value::Num(8.0)).unwrap();
    a.import(&deletes(&a.snapshot().unwrap(), "r1").export(loro::ExportMode::all_updates()).unwrap()).unwrap();
    assert!(a.put_back_row("r1").unwrap());
    assert_eq!(a.rows()["r1"]["cost"], Value::Num(8.0));
}

#[test]
fn a_row_whose_cells_are_cut_off_comes_back_empty_and_says_so() {
    let a = table();
    // a copy without history, which then hears of the deletion
    let short = a.shallow().unwrap();
    let mut b = Doc::load(ID, &[2; 32], &short).unwrap();
    b.import(&deletes(&short, "r1").export(loro::ExportMode::all_updates()).unwrap()).unwrap();
    // and one whose history begins after it
    let mut c = Doc::load(ID, &[3; 32], &b.shallow().unwrap()).unwrap();
    for d in [&mut b, &mut c] {
        assert!(d.gone_rows()["r1"].is_empty());
        assert!(!d.put_back_row("r1").unwrap(), "its cells are not known");
        assert_eq!((d.order(), d.rows()["r1"].len(), d.rows()["r2"].len()), (vec!["r2".to_string(), "r1".to_string()], 0, 2));
    }
}
