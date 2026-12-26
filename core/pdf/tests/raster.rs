use commonty_pdf::raster::{coverage, stroke, Bitmap, Cap, Join, Mask, Path, Rule, Stroke};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

#[test]
fn a_whole_pixel_rectangle_is_whole_and_edges_are_by_area() {
    let c = coverage(10, 10, &[rect(2.0, 3.0, 6.0, 7.0)], Rule::NonZero);
    assert_eq!(c[3 * 10 + 2], 255);
    assert_eq!(c[6 * 10 + 5], 255);
    assert_eq!(c[2 * 10 + 2], 0);
    assert_eq!(c[7 * 10 + 5], 0);
    assert_eq!(c[3 * 10 + 6], 0);
    // half a pixel across: half covered
    let h = coverage(10, 10, &[rect(2.5, 3.0, 6.0, 7.0)], Rule::NonZero);
    assert!((h[4 * 10 + 2] as i32 - 128).abs() <= 2, "{}", h[4 * 10 + 2]);
    // a quarter: half across and half down at the corner
    let q = coverage(10, 10, &[rect(2.5, 3.5, 6.0, 7.0)], Rule::NonZero);
    assert!((q[3 * 10 + 2] as i32 - 64).abs() <= 2, "{}", q[3 * 10 + 2]);
}

#[test]
fn the_winding_rules_differ_where_shapes_overlap() {
    let big = rect(1.0, 1.0, 9.0, 9.0);
    let small = rect(3.0, 3.0, 7.0, 7.0);
    let same = coverage(10, 10, &[big.clone(), small.clone()], Rule::NonZero);
    assert_eq!(same[5 * 10 + 5], 255);
    // the same way round, even-odd leaves a hole; non-zero does not
    let eo = coverage(10, 10, &[big.clone(), small.clone()], Rule::EvenOdd);
    assert_eq!(eo[5 * 10 + 5], 0);
    assert_eq!(eo[2 * 10 + 2], 255);
    // the other way round, non-zero leaves the hole too
    let mut rev = small;
    rev.reverse();
    let hole = coverage(10, 10, &[big, rev], Rule::NonZero);
    assert_eq!(hole[5 * 10 + 5], 0);
}

#[test]
fn shapes_past_the_bitmap_are_cut_not_wrapped() {
    let c = coverage(8, 8, &[rect(-20.0, -20.0, 4.0, 4.0)], Rule::NonZero);
    assert_eq!(c[0], 255);
    assert_eq!(c[3 * 8 + 3], 255);
    assert_eq!(c[4 * 8 + 4], 0);
    assert_eq!(c[7], 0);
    let far = coverage(8, 8, &[rect(100.0, 100.0, 200.0, 200.0)], Rule::NonZero);
    assert!(far.iter().all(|x| *x == 0));
    let nan = coverage(8, 8, &[vec![(f64::NAN, 0.0), (1.0, 1.0), (f64::INFINITY, 2.0)]], Rule::NonZero);
    assert!(nan.iter().all(|x| *x == 0));
}

#[test]
fn filling_paints_with_alpha_and_a_clip() {
    let mut b = Bitmap::new(10, 10, 1000).unwrap();
    b.fill(&[rect(0.0, 0.0, 10.0, 10.0)], Rule::NonZero, [255, 0, 0], 1.0, None);
    assert_eq!(b.pixel(5, 5), [255, 0, 0, 255]);
    let mut b = Bitmap::new(10, 10, 1000).unwrap();
    b.fill(&[rect(0.0, 0.0, 10.0, 10.0)], Rule::NonZero, [0, 0, 0], 0.5, None);
    assert!((b.pixel(5, 5)[0] as i32 - 128).abs() <= 1);
    let clip = Mask::from_fill(10, 10, &[rect(0.0, 0.0, 5.0, 10.0)], Rule::NonZero);
    let mut b = Bitmap::new(10, 10, 1000).unwrap();
    b.fill(&[rect(0.0, 0.0, 10.0, 10.0)], Rule::NonZero, [0, 0, 255], 1.0, Some(&clip));
    assert_eq!(b.pixel(2, 5), [0, 0, 255, 255]);
    assert_eq!(b.pixel(8, 5), [255, 255, 255, 255]);
}

#[test]
fn a_bitmap_past_the_limit_is_refused() {
    assert!(Bitmap::new(100_000, 100_000, 64_000_000).is_err());
    assert!(Bitmap::new(0, 5, 100).is_err());
}

#[test]
fn curves_close_up_and_a_circle_is_round() {
    let mut p = Path::default();
    let k = 0.5523 * 20.0;
    p.move_to((40.0, 20.0));
    p.curve_to((40.0, 20.0 + k), (20.0 + k, 40.0), (20.0, 40.0));
    p.curve_to((20.0 - k, 40.0), (0.0, 20.0 + k), (0.0, 20.0));
    p.curve_to((0.0, 20.0 - k), (20.0 - k, 0.0), (20.0, 0.0));
    p.curve_to((20.0 + k, 0.0), (40.0, 20.0 - k), (40.0, 20.0));
    p.close();
    let polys: Vec<_> = p.polys().into_iter().map(|(p, _)| p).collect();
    let c = coverage(40, 40, &polys, Rule::NonZero);
    let area: f64 = c.iter().map(|x| *x as f64 / 255.0).sum();
    assert!((area - std::f64::consts::PI * 400.0).abs() < 6.0, "{area}");
    assert_eq!(c[20 * 40 + 20], 255);
    assert_eq!(c[0], 0);
}

fn st(width: f64) -> Stroke {
    Stroke { width, cap: Cap::Butt, join: Join::Miter, miter_limit: 10.0, dash: vec![], phase: 0.0 }
}

#[test]
fn a_stroke_has_its_width_its_caps_and_its_joins() {
    let line = [(vec![(2.0, 5.0), (8.0, 5.0)], false)];
    let area = |s: &Stroke, subs: &[(Vec<(f64, f64)>, bool)]| -> f64 { coverage(12, 12, &stroke(subs, s), Rule::NonZero).iter().map(|x| *x as f64 / 255.0).sum() };
    assert!((area(&st(2.0), &line) - 12.0).abs() < 0.2);
    let mut sq = st(2.0);
    sq.cap = Cap::Square;
    assert!((area(&sq, &line) - 16.0).abs() < 0.2);
    let mut rd = st(2.0);
    rd.cap = Cap::Round;
    assert!((area(&rd, &line) - (12.0 + std::f64::consts::PI)).abs() < 0.3);
    // a hairline still shows
    assert!(area(&st(0.0), &line) > 3.0);
    // a closed square, mitred: the outer square less the inner
    let square = [(vec![(3.0, 3.0), (9.0, 3.0), (9.0, 9.0), (3.0, 9.0)], true)];
    let a = area(&st(2.0), &square);
    assert!((a - (8.0 * 8.0 - 4.0 * 4.0)).abs() < 0.5, "{a}");
    // bevelled: the four corners cut
    let mut bv = st(2.0);
    bv.join = Join::Bevel;
    assert!(area(&bv, &square) < a);
}

#[test]
fn dashes() {
    let line = [(vec![(0.0, 5.0), (12.0, 5.0)], false)];
    let mut s = st(2.0);
    s.dash = vec![2.0, 2.0];
    let c = coverage(12, 12, &stroke(&line, &s), Rule::NonZero);
    assert_eq!(c[5 * 12 + 1], 255);
    assert_eq!(c[5 * 12 + 3], 0);
    assert_eq!(c[5 * 12 + 4], 255);
    s.phase = 2.0;
    let c = coverage(12, 12, &stroke(&line, &s), Rule::NonZero);
    assert_eq!(c[5 * 12 + 1], 0);
    assert_eq!(c[5 * 12 + 2], 255);
}
