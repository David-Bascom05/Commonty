use commonty_monty_docs::chunk::{chunk_page, slug};
use commonty_monty_docs::page::parse_page;

fn page(body: &str) -> commonty_monty_docs::page::Page {
    parse_page("p", &format!("---\nhelp: true\ntitle: P\n---\n{body}")).unwrap().unwrap()
}

#[test]
fn a_page_without_help_true_or_a_closed_header_is_not_help() {
    assert!(parse_page("p", "# Hello").unwrap().is_none());
    assert!(parse_page("p", "---\nhelp: false\n---\n# x").unwrap().is_none());
    assert!(parse_page("p", "---\nhelp: true\n# never closed").unwrap().is_none());
}

#[test]
fn a_bad_id_in_the_header_is_refused_not_silently_replaced() {
    assert!(parse_page("p", "---\nhelp: true\nid: Bad Id!\n---\nx").is_err());
    assert!(parse_page("Bad File", "---\nhelp: true\n---\nx").is_err());
}

#[test]
fn headings_make_chunks_with_their_path() {
    let c = chunk_page(&page("# P\nintro\n## A\none\n### B\ntwo\n## C\nthree\n"), 1000);
    let got: Vec<(String, Vec<String>)> = c.iter().map(|c| (c.id.clone(), c.heading_path.clone())).collect();
    assert_eq!(got[0].0, "p#p");
    assert_eq!(got[2], ("p#b".into(), vec!["P".into(), "A".into(), "B".into()]));
    assert_eq!(got[3], ("p#c".into(), vec!["P".into(), "C".into()]));
}

#[test]
fn text_before_any_heading_is_kept_and_same_headings_get_distinct_ids() {
    let c = chunk_page(&page("lead\n## Same\na\n## Same\nb\n"), 1000);
    let ids: Vec<&str> = c.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["p#top", "p#same", "p#same-2"]);
}

#[test]
fn a_hash_line_inside_a_code_fence_is_not_a_heading() {
    let c = chunk_page(&page("## Real\n```\n# comment\n```\nafter\n"), 1000);
    assert_eq!(c.len(), 1);
    assert!(c[0].text.contains("# comment"));
}

#[test]
fn long_sections_split_on_boundaries_and_nothing_is_lost() {
    let para = "word ".repeat(60);
    let body = format!("## Long\n{para}\n\n{para}\n\n{para}\n");
    let c = chunk_page(&page(&body), 400);
    assert!(c.len() >= 3);
    assert!(c.iter().all(|c| c.text.len() <= 400), "{:?}", c.iter().map(|c| c.text.len()).collect::<Vec<_>>());
    assert_eq!(c.iter().map(|c| c.text.matches("word").count()).sum::<usize>(), 180);
    assert_eq!(c[1].id, "p#long-2");
}

#[test]
fn one_enormous_line_with_multibyte_text_splits_at_a_char_boundary() {
    let c = chunk_page(&page(&format!("## L\n{}\n", "é".repeat(500))), 300);
    assert!(c.len() > 1);
    assert_eq!(c.iter().map(|c| c.text.chars().count()).sum::<usize>(), 500);
}

#[test]
fn slugs_are_github_style() {
    assert_eq!(slug("What a family organisation sees!"), "what-a-family-organisation-sees");
    assert_eq!(slug("  --A & B--  "), "a-b");
}
