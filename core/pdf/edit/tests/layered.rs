//! The layers a PDF opens with, changed, as poppler sees them too; and what a redaction takes over
mod support;
use commonty_pdf::layers::Layers;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{keep_layers, redact, Refused};
use support::{objects, open, shown, stream, table, told};

// one page with "Pipes" on a layer that is on and "Wires" on one that is not
fn plan(first: &str) -> Vec<(usize, String)> {
    let mut o = objects(1);
    let n = o.len();
    o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [{0} 0 R {1} 0 R] /D << {2} >> >> >>", n + 1, n + 2, first.replace("PIPES", &format!("{} 0 R", n + 1)).replace("WIRES", &format!("{} 0 R", n + 2)));
    let page = o.iter().position(|(_, s)| s.contains("/Type /Page ")).unwrap();
    let was = o[page].1.trim_end().trim_end_matches(">>").to_string();
    o[page].1 = format!("{was} /Resources << /Font << /F1 3 0 R >> /Properties << /P {} 0 R /W {} 0 R >> >> >>", n + 1, n + 2);
    let text = "/OC /P BDC BT /F1 12 Tf 40 300 Td (Pipes) Tj ET EMC /OC /W BDC BT /F1 12 Tf 40 200 Td (Wires) Tj ET EMC BT /F1 12 Tf 40 100 Td (Wall) Tj ET";
    o[n - 1].1 = format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
    o.push((n + 1, "<< /Type /OCG /Name (Pipes) >>".into()));
    o.push((n + 2, "<< /Type /OCG /Name (Wires) >>".into()));
    o
}
fn says(d: &Document) -> String {
    shown(d)[0].0.split_whitespace().collect()
}
fn ids(d: &Document) -> (u32, u32) {
    let all: Vec<u32> = d.layers().iter().filter_map(|l| Some(l.layer?.0)).collect();
    (all[0], all[1])
}

#[test]
fn the_layers_shown_now_are_those_it_opens_with() {
    let c = Cancel::new();
    for first in ["/OFF [WIRES]", "/BaseState /OFF /ON [PIPES] /AS [<< /Event /View /OCGs [WIRES] /Category [/View] >> << /Event /Print /OCGs [WIRES] /Category [/Print] >>]"] {
        for f in [table(&plan(first)), stream(&plan(first))] {
            let d = open(f);
            assert_eq!(says(&d), "PipesWall");
            assert_eq!(keep_layers(&d, &c).err(), Some(Refused::Unchanged));
            let (pipes, wires) = ids(&d);
            assert!(d.show_layer(pipes, false) && d.show_layer(wires, true));
            let new = keep_layers(&d, &c).unwrap();
            assert!(new.data().starts_with(d.data()));
            let new = open(new.data().to_vec());
            assert_eq!((says(&new), Layers::told(&new).off().collect::<Vec<_>>()), ("WiresWall".into(), vec![pipes]));
            support::other(new.data(), "qpdf", &["--check", "FILE"]);
            if let Some(read) = told(new.data(), "pdftotext", &["FILE", "-"]) {
                assert_eq!(read.split_whitespace().collect::<Vec<_>>(), ["Wires", "Wall"]);
            }
        }
    }
}

#[test]
fn a_redaction_takes_over_what_is_shown_and_nothing_that_is_not() {
    let c = Cancel::new();
    for (on, off, there, gone) in [(true, false, "Wires", "Pipes"), (false, true, "Pipes", "Wires")] {
        let d = open(table(&plan("/OFF [WIRES]")));
        let (pipes, wires) = ids(&d);
        assert!(d.show_layer(wires, on) && d.show_layer(pipes, off));
        let new = redact(&d, &[(0, vec![[30.0, 285.0, 120.0, 310.0]])], &c).unwrap().doc;
        assert_eq!(says(&open(new.data().to_vec())), there);
        if let Some(all) = support::apart(new.data()) {
            assert!(!all.contains(gone) && !all.contains("Wall"), "{all}");
        }
    }
}
