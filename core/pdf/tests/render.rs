mod support;
use commonty_pdf::{Cancel, Document, Limits};

fn render(content: &str, extra: &[(u32, String)], scale: f64) -> commonty_pdf::raster::Bitmap {
    let c = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    let mut objs: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /X1 6 0 R >> /ExtGState << /G1 << /ca 0.5 >> >> >> >>".into()),
        (4, c),
    ];
    objs.extend(extra.iter().cloned());
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let d = Document::open(support::classic(&refs), Limits::default(), &Cancel::new()).unwrap();
    let p = d.pages(&Cancel::new()).unwrap();
    d.render_page(&p[0], scale, &Cancel::new()).unwrap()
}

const WHITE: [u8; 4] = [255, 255, 255, 255];

#[test]
fn a_filled_rectangle_in_the_right_place_with_y_up() {
    let b = render("1 0 0 rg 10 10 30 20 re f", &[], 1.0);
    assert_eq!((b.width, b.height), (100, 100));
    // user y 10..30 is rows 70..90 from the top
    assert_eq!(b.pixel(20, 80), [255, 0, 0, 255]);
    assert_eq!(b.pixel(20, 50), WHITE);
    assert_eq!(b.pixel(5, 80), WHITE);
    assert_eq!(b.pixel(45, 80), WHITE);
}

#[test]
fn colour_spaces_and_the_scale() {
    let b = render("0.5 g 0 0 100 100 re f 0 0 0 1 k 0 0 10 10 re f 1 0 0 0 k 90 90 10 10 re f", &[], 2.0);
    assert_eq!((b.width, b.height), (200, 200));
    assert_eq!(b.pixel(100, 100), [128, 128, 128, 255]);
    assert_eq!(b.pixel(5, 195), [0, 0, 0, 255]);
    assert_eq!(b.pixel(195, 5), [0, 255, 255, 255]);
}

#[test]
fn strokes_clips_and_even_odd() {
    let b = render("0 0 1 RG 10 w 0 50 m 100 50 l S", &[], 1.0);
    assert_eq!(b.pixel(50, 50), [0, 0, 255, 255]);
    assert_eq!(b.pixel(50, 40), WHITE);
    // a clip to the left half
    let b = render("0 0 50 100 re W n 0 1 0 rg 0 0 100 100 re f", &[], 1.0);
    assert_eq!(b.pixel(25, 50), [0, 255, 0, 255]);
    assert_eq!(b.pixel(75, 50), WHITE);
    // even-odd: the inner square is a hole
    let b = render("0 0 0 rg 10 10 80 80 re 30 30 40 40 re f*", &[], 1.0);
    assert_eq!(b.pixel(20, 50), [0, 0, 0, 255]);
    assert_eq!(b.pixel(50, 50), WHITE);
}

#[test]
fn alpha_state_save_and_restore() {
    let b = render("/G1 gs 0 g 0 0 100 100 re f", &[], 1.0);
    assert!((b.pixel(50, 50)[0] as i32 - 128).abs() <= 1);
    let b = render("q 1 0 0 rg 0 0 50 100 re f Q 0 0 1 rg 50 0 50 100 re f", &[], 1.0);
    assert_eq!(b.pixel(25, 50), [255, 0, 0, 255]);
    assert_eq!(b.pixel(75, 50), [0, 0, 255, 255]);
}

#[test]
fn a_form_xobject_with_its_matrix_and_box() {
    let form = "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Matrix [1 0 0 1 40 40] /Length 33 >>\nstream\n1 0 0 rg 0 0 100 100 re f\nendstream".to_string();
    let b = render("/X1 Do", &[(6, form)], 1.0);
    // 20 by 20 at (40, 40): rows 40..60
    assert_eq!(b.pixel(50, 50), [255, 0, 0, 255]);
    assert_eq!(b.pixel(30, 50), WHITE);
    assert_eq!(b.pixel(70, 50), WHITE);
}

#[test]
fn a_rotated_page_and_a_png() {
    let c = "<< /Length 28 >>\nstream\n1 0 0 rg 0 0 100 10 re f\nendstream";
    let objs: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Rotate 90 /Contents 4 0 R >>".into()),
        (4, c.into()),
    ];
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let d = Document::open(support::classic(&refs), Limits::default(), &Cancel::new()).unwrap();
    let p = d.pages(&Cancel::new()).unwrap();
    let b = d.render_page(&p[0], 1.0, &Cancel::new()).unwrap();
    // 100 wide by 50 high turned a quarter: 50 by 100, the bar along the bottom of the page is now at the left
    assert_eq!((b.width, b.height), (50, 100));
    assert_eq!(b.pixel(5, 50), [255, 0, 0, 255]);
    assert_eq!(b.pixel(40, 50), WHITE);
    let png = b.to_png().unwrap();
    assert_eq!(&png[1..4], b"PNG");
    // the same dots come out of it: one value a dot for a page without colours, three with, four if some are clear
    let read = |b: &[u8]| {
        let mut r = png::Decoder::new(std::io::Cursor::new(b)).read_info().unwrap();
        let mut dots = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut dots).unwrap();
        (r.info().color_type, dots)
    };
    let three: Vec<u8> = b.data.chunks(4).flat_map(|p| p[..3].to_vec()).collect();
    assert_eq!(read(&png), (png::ColorType::Rgb, three));
    let mut clear = b.clone();
    clear.data[3] = 0;
    assert_eq!(read(&clear.to_png().unwrap()), (png::ColorType::Rgba, clear.data.clone()));
    let mut plain = b.clone();
    plain.data.chunks_mut(4).enumerate().for_each(|(i, p)| p[..3].fill(i as u8));
    assert_eq!(read(&plain.to_png().unwrap()), (png::ColorType::Grayscale, plain.data.iter().step_by(4).copied().collect::<Vec<_>>()));
}

#[test]
fn hostile_pages_are_bounded() {
    let big = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100000 100000] >>".to_string();
    let objs: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, big),
    ];
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let d = Document::open(support::classic(&refs), Limits::default(), &Cancel::new()).unwrap();
    let p = d.pages(&Cancel::new()).unwrap();
    assert!(d.render_page(&p[0], 1.0, &Cancel::new()).is_err());
    // random content never panics
    let mut seed = 99u64;
    let mut next = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    let base = "q 1 0 0 rg 10 10 30 20 re f 0 0 1 RG 5 w 0 0 m 50 50 100 0 80 90 c S [3 2] 0 d 0 50 m 90 50 l S Q W n";
    for _ in 0..300 {
        let mut b = base.as_bytes().to_vec();
        for _ in 0..(1 + next() % 5) {
            let i = (next() as usize) % b.len();
            match next() % 3 { 0 => b[i] = next() as u8, 1 => { b.remove(i); } _ => b.insert(i, next() as u8) }
        }
        let s = String::from_utf8_lossy(&b).replace('\0', " ");
        let _ = render(&s, &[], 1.0);
    }
}

fn ink(b: &commonty_pdf::raster::Bitmap) -> Vec<(usize, usize)> {
    let mut v = vec![];
    for y in 0..b.height {
        for x in 0..b.width {
            if b.pixel(x, y)[0] < 128 {
                v.push((x, y));
            }
        }
    }
    v
}

fn text_page(font: &str, content: &str, extra: Vec<u8>) -> Vec<u8> {
    let mut f = b"%PDF-1.4\n".to_vec();
    let c = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    for (n, body) in [
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string()),
        (4, c),
        (5, font.to_string()),
    ] {
        f.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    f.extend_from_slice(&extra);
    f.extend_from_slice(b"trailer\n<< /Root 1 0 R /Size 8 >>\n%%EOF\n");
    f
}

fn draw(file: Vec<u8>) -> commonty_pdf::raster::Bitmap {
    let d = Document::open(file, Limits::default(), &Cancel::new()).unwrap();
    let p = d.pages(&Cancel::new()).unwrap();
    d.render_page(&p[0], 1.0, &Cancel::new()).unwrap()
}

#[test]
fn text_is_drawn_where_the_text_layer_says_it_is() {
    let helv = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    let b = draw(text_page(helv, "BT /F1 60 Tf 10 20 Td (H) Tj ET", vec![]));
    let pts = ink(&b);
    assert!(pts.len() > 200, "{}", pts.len());
    let (minx, maxx) = (pts.iter().map(|p| p.0).min().unwrap(), pts.iter().map(|p| p.0).max().unwrap());
    let (miny, maxy) = (pts.iter().map(|p| p.1).min().unwrap(), pts.iter().map(|p| p.1).max().unwrap());
    // the H starts a little right of the origin, stands on the baseline at user y 20 (row 80), and is cap high
    assert!((14..=20).contains(&minx), "{minx}");
    assert!(maxx < 60, "{maxx}");
    assert!((78..=81).contains(&maxy), "{maxy}");
    assert!((30..=45).contains(&(maxy - miny)), "{}", maxy - miny);
    // two stems and a bar: the middle column is only the bar
    let mid = (minx + maxx) / 2;
    assert!(pts.iter().filter(|p| p.0 == mid).count() < 12);
    assert!(pts.iter().filter(|p| p.0 == minx + 1).count() > 25);
}

#[test]
fn times_is_tinos_and_symbol_leaves_its_place_empty() {
    let helv = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    let times = "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>";
    let sym = "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol >>";
    let c = "BT /F1 40 Tf 10 20 Td (Rg) Tj ET";
    let (a, b, s) = (draw(text_page(helv, c, vec![])), draw(text_page(times, c, vec![])), draw(text_page(sym, c, vec![])));
    assert!(!ink(&a).is_empty() && !ink(&b).is_empty());
    assert_ne!(a, b);
    // a font with no stand-in leaves a visible place, not text
    let marked = (0..s.height).flat_map(|y| (0..s.width).map(move |x| (x, y))).filter(|(x, y)| s.pixel(*x, *y)[0] < 250).count();
    assert!(marked > 20 && s != a, "{marked}");
}

#[test]
fn an_embedded_truetype_program_is_drawn_like_the_same_font_standing_in() {
    let tinos = commonty_pdf::fonts::times(false, false);
    let mut prog = format!("6 0 obj\n<< /Length {} /Length1 {} >>\nstream\n", tinos.len(), tinos.len()).into_bytes();
    prog.extend_from_slice(tinos);
    prog.extend_from_slice(b"\nendstream\nendobj\n7 0 obj\n<< /Type /FontDescriptor /FontName /AAAAAA+Foo /Flags 32 /FontFile2 6 0 R >>\nendobj\n");
    let embedded = "<< /Type /Font /Subtype /TrueType /BaseFont /AAAAAA+Foo /Encoding /WinAnsiEncoding /FirstChar 82 /LastChar 82 /Widths [667] /FontDescriptor 7 0 R >>";
    let times = "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>";
    let c = "BT /F1 50 Tf 10 20 Td (R) Tj ET";
    let (a, b) = (draw(text_page(embedded, c, prog)), draw(text_page(times, c, vec![])));
    assert!(!ink(&a).is_empty());
    assert_eq!(a, b);
}

#[test]
fn text_state_scale_rise_and_spacing() {
    let helv = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    let plain = draw(text_page(helv, "BT /F1 30 Tf 10 20 Td (II) Tj ET", vec![]));
    let spaced = draw(text_page(helv, "BT /F1 30 Tf 10 Tc 10 20 Td (II) Tj ET", vec![]));
    let raised = draw(text_page(helv, "BT /F1 30 Tf 10 20 Td 20 Ts (II) Tj ET", vec![]));
    let wide = |b: &commonty_pdf::raster::Bitmap| { let p = ink(b); p.iter().map(|q| q.0).max().unwrap() - p.iter().map(|q| q.0).min().unwrap() };
    assert!(wide(&spaced) >= wide(&plain) + 9, "{} {}", wide(&spaced), wide(&plain));
    let top = |b: &commonty_pdf::raster::Bitmap| ink(b).iter().map(|q| q.1).min().unwrap();
    assert_eq!(top(&plain), top(&raised) + 20);
    // invisible text draws nothing
    assert!(ink(&draw(text_page(helv, "BT /F1 30 Tf 3 Tr 10 20 Td (II) Tj ET", vec![]))).is_empty());
}

fn picture_page(content: &str, image_dict: &str, data: &[u8], extra: &str) -> Vec<u8> {
    let mut f = b"%PDF-1.4\n".to_vec();
    let c = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    for (n, body) in [
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Im 5 0 R >> >> >>".to_string()),
        (4, c),
    ] {
        f.extend_from_slice(format!("{n} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    f.extend_from_slice(format!("5 0 obj\n<< /Type /XObject /Subtype /Image {image_dict} /Length {} >>\nstream\n", data.len()).as_bytes());
    f.extend_from_slice(data);
    f.extend_from_slice(b"\nendstream\nendobj\n");
    f.extend_from_slice(extra.as_bytes());
    f.extend_from_slice(b"trailer\n<< /Root 1 0 R /Size 9 >>\n%%EOF\n");
    f
}

const FULL: &str = "q 100 0 0 100 0 0 cm /Im Do Q";

#[test]
fn a_plain_rgb_picture_fills_its_square_with_its_corners_in_place() {
    // 2 by 2: red, green / blue, white (row by row from the top)
    let b = draw(picture_page(FULL, "/Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode", b"FF0000 00FF00 0000FF FFFFFF>", ""));
    assert_eq!(b.pixel(3, 3), [255, 0, 0, 255]);
    assert_eq!(b.pixel(96, 3), [0, 255, 0, 255]);
    assert_eq!(b.pixel(3, 96), [0, 0, 255, 255]);
    assert_eq!(b.pixel(96, 96), [255, 255, 255, 255]);
    // between the samples it is smoothed
    let m = b.pixel(50, 3);
    assert!(m[0] > 100 && m[1] > 100 && m[2] < 30, "{m:?}");
}

#[test]
fn indexed_gray_bits_and_decode() {
    // 1 bit gray, 8 wide: 10101010 then inverted by /Decode
    let b = draw(picture_page(FULL, "/Width 8 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /ASCIIHexDecode", b"AA>", ""));
    assert!(b.pixel(6, 50)[0] >= 240 && b.pixel(19, 50)[0] <= 15, "{:?} {:?}", b.pixel(6, 50), b.pixel(19, 50));
    let b = draw(picture_page(FULL, "/Width 8 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 1 /Decode [1 0] /Filter /ASCIIHexDecode", b"AA>", ""));
    assert!(b.pixel(6, 50)[0] <= 15);
    // indexed: two entries, red and blue
    let b = draw(picture_page(FULL, "/Width 2 /Height 1 /ColorSpace [/Indexed /DeviceRGB 1 <FF00000000FF>] /BitsPerComponent 8 /Filter /ASCIIHexDecode", b"0001>", ""));
    assert_eq!(b.pixel(5, 50), [255, 0, 0, 255]);
    assert_eq!(b.pixel(95, 50), [0, 0, 255, 255]);
}

#[test]
fn stencil_masks_take_the_fill_colour_and_soft_masks_give_alpha() {
    let b = draw(picture_page(&format!("0 0.5 0 rg {FULL}"), "/Width 2 /Height 1 /ImageMask true /BitsPerComponent 1 /Filter /ASCIIHexDecode", b"40>", ""));
    // bit 1 = not painted, 0 = painted: left sample 0 paints
    assert_eq!(b.pixel(5, 50), [0, 128, 0, 255]);
    assert_eq!(b.pixel(95, 50), [255, 255, 255, 255]);
    // a soft mask: left opaque, right clear
    let smask = "6 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 5 >>\nstream\nFF00>\nendstream\nendobj\n";
    let b = draw(picture_page(FULL, "/Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 6 0 R /Filter /ASCIIHexDecode", b"FF0000 FF0000>", smask));
    assert_eq!(b.pixel(5, 50), [255, 0, 0, 255]);
    assert_eq!(b.pixel(95, 50), [255, 255, 255, 255]);
}

#[test]
fn inline_images_and_jpeg() {
    let inline = "q 100 0 0 100 0 0 cm BI /W 1 /H 1 /CS /RGB /BPC 8 /F /AHx ID 0000FF> EI Q";
    let b = render(inline, &[], 1.0);
    assert_eq!(b.pixel(50, 50), [0, 0, 255, 255]);
    // a JPEG of one flat colour
    let mut jpg = vec![];
    let img = image::RgbImage::from_pixel(16, 16, image::Rgb([200, 30, 30]));
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 95).encode_image(&img).unwrap();
    let b = draw(picture_page(FULL, "/Width 16 /Height 16 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode", &jpg, ""));
    let p = b.pixel(50, 50);
    assert!((p[0] as i32 - 200).abs() < 12 && (p[1] as i32 - 30).abs() < 12 && (p[2] as i32 - 30).abs() < 12, "{p:?}");
}

#[test]
fn a_huge_or_broken_picture_draws_nothing_and_does_not_hurt() {
    let b = draw(picture_page(FULL, "/Width 100000 /Height 100000 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode", b"FF>", ""));
    assert_eq!(b.pixel(50, 50), WHITE);
    let b = draw(picture_page(FULL, "/Width 4 /Height 4 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode", b"not a jpeg", ""));
    assert_eq!(b.pixel(50, 50), WHITE);
    // short data: what is there is drawn, the rest is black
    let b = draw(picture_page(FULL, "/Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode", b"FF>", ""));
    assert_eq!(b.pixel(3, 3), [255, 255, 255, 255]);
    assert_eq!(b.pixel(96, 96), [0, 0, 0, 255]);
}

fn shading_page(content: &str, shading: &str, pattern: &str) -> commonty_pdf::raster::Bitmap {
    let c = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    let objs: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Shading << /S1 5 0 R >> /Pattern << /P1 6 0 R >> >> >>".into()),
        (4, c),
        (5, shading.to_string()),
        (6, pattern.to_string()),
    ];
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let d = Document::open(support::classic(&refs), Limits::default(), &Cancel::new()).unwrap();
    let p = d.pages(&Cancel::new()).unwrap();
    d.render_page(&p[0], 1.0, &Cancel::new()).unwrap()
}

const RED_BLUE: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >>";

#[test]
fn an_axial_shading_runs_from_one_colour_to_the_other_and_extends_only_when_asked() {
    let sh = format!("<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function {RED_BLUE} >>");
    let b = shading_page("/S1 sh", &sh, "<< >>");
    let (l, m, r) = (b.pixel(1, 50), b.pixel(50, 50), b.pixel(98, 50));
    assert!(l[0] > 240 && l[2] < 15, "{l:?}");
    assert!(r[2] > 240 && r[0] < 15, "{r:?}");
    assert!((m[0] as i32 - 128).abs() < 8 && (m[2] as i32 - 128).abs() < 8, "{m:?}");
    // the same colour all the way down a column
    assert_eq!(b.pixel(50, 5), b.pixel(50, 95));
    let short = format!("<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [25 0 75 0] /Function {RED_BLUE} >>");
    let b = shading_page("/S1 sh", &short, "<< >>");
    assert_eq!(b.pixel(10, 50), WHITE);
    let ext = format!("<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [25 0 75 0] /Extend [true true] /Function {RED_BLUE} >>");
    let b = shading_page("/S1 sh", &ext, "<< >>");
    assert_eq!(b.pixel(10, 50), [255, 0, 0, 255]);
    assert_eq!(b.pixel(90, 50), [0, 0, 255, 255]);
}

#[test]
fn a_radial_shading_and_a_stitched_function() {
    let sh = format!("<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [50 50 0 50 50 40] /Function {RED_BLUE} >>");
    let b = shading_page("/S1 sh", &sh, "<< >>");
    let c = b.pixel(50, 50);
    assert!(c[0] > 230, "{c:?}");
    let edge = b.pixel(50 + 38, 50);
    assert!(edge[2] > 200, "{edge:?}");
    assert_eq!(b.pixel(5, 5), WHITE);
    // two halves: red to green, then green to blue
    let st = "<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 0 1] /Functions [<< /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 1 0] /N 1 >> << /FunctionType 2 /Domain [0 1] /C0 [0 1 0] /C1 [0 0 1] /N 1 >>] >>";
    let sh = format!("<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function {st} >>");
    let b = shading_page("/S1 sh", &sh, "<< >>");
    let m = b.pixel(50, 50);
    assert!(m[1] > 240 && m[0] < 20 && m[2] < 20, "{m:?}");
}

#[test]
fn a_shading_pattern_fills_only_its_shape_and_the_clip_cuts_a_shading() {
    let pat = format!("<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function {RED_BLUE} >> >>");
    let b = shading_page("/Pattern cs /P1 scn 0 0 50 100 re f", "<< >>", &pat);
    assert!(b.pixel(2, 50)[0] > 200);
    assert_eq!(b.pixel(75, 50), WHITE);
    let sh = format!("<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function {RED_BLUE} >>");
    let b = shading_page("0 0 100 50 re W n /S1 sh", &sh, "<< >>");
    assert_eq!(b.pixel(50, 20), WHITE);
    assert_ne!(b.pixel(50, 80), WHITE);
    // a broken one is skipped
    let b = shading_page("/S1 sh", "<< /ShadingType 2 >>", "<< >>");
    assert_eq!(b.pixel(50, 50), WHITE);
}

#[test]
fn blend_modes_mix_with_what_is_under() {
    let page = |bm: &str| {
        let c = "1 1 0 rg 0 0 100 100 re f /G2 gs 0 1 1 rg 0 0 100 100 re f";
        let ext = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /ExtGState << /G2 << /BM /{bm} >> >> >> >>");
        let cc = format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len());
        let objs: Vec<(u32, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, ext),
            (4, cc),
        ];
        let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
        let d = Document::open(support::classic(&refs), Limits::default(), &Cancel::new()).unwrap();
        let p = d.pages(&Cancel::new()).unwrap();
        d.render_page(&p[0], 1.0, &Cancel::new()).unwrap().pixel(50, 50)
    };
    assert_eq!(page("Normal"), [0, 255, 255, 255]);
    assert_eq!(page("Multiply"), [0, 255, 0, 255]);
    assert_eq!(page("Screen"), [255, 255, 255, 255]);
    assert_eq!(page("Darken"), [0, 255, 0, 255]);
    assert_eq!(page("Difference"), [255, 0, 255, 255]);
}

// a bare CFF program of two glyphs by hand: .notdef and "A" (SID 34), the square from (100,100) to (600,600)
fn tiny_cff() -> Vec<u8> {
    let num = |n: i16| [28u8, (n >> 8) as u8, n as u8];
    let mut a = vec![];
    for (n, op) in [(100, None), (100, Some(21u8)), (500, Some(6)), (500, Some(7)), (-500, Some(6))] {
        a.extend_from_slice(&num(n));
        if let Some(op) = op { a.push(op) }
    }
    a.push(14);
    let mut cs = vec![0, 2, 1, 1, 2, (2 + a.len()) as u8];
    cs.push(14);
    cs.extend_from_slice(&a);
    let charset = 31u32;
    let charstrings = 34u32;
    let mut f = vec![1, 0, 4, 1];
    f.extend_from_slice(&[0, 1, 1, 1, 2, b'T']);
    f.extend_from_slice(&[0, 1, 1, 1, 13]);
    f.push(29); f.extend_from_slice(&charset.to_be_bytes()); f.push(15);
    f.push(29); f.extend_from_slice(&charstrings.to_be_bytes()); f.push(17);
    f.extend_from_slice(&[0, 0, 0, 0]);
    assert_eq!(f.len(), 31);
    f.extend_from_slice(&[0, 0, 34]);
    assert_eq!(f.len(), 34);
    f.extend_from_slice(&cs);
    f
}

#[test]
fn a_bare_cff_program_is_drawn_by_glyph_name() {
    let cff = tiny_cff();
    let mut prog = format!("6 0 obj\n<< /Length {} /Subtype /Type1C >>\nstream\n", cff.len()).into_bytes();
    prog.extend_from_slice(&cff);
    prog.extend_from_slice(b"\nendstream\nendobj\n7 0 obj\n<< /Type /FontDescriptor /FontName /AAAAAA+T /Flags 4 /FontFile3 6 0 R >>\nendobj\n");
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /AAAAAA+T /Encoding /WinAnsiEncoding /FirstChar 65 /LastChar 65 /Widths [600] /FontDescriptor 7 0 R >>";
    let b = draw(text_page(font, "BT /F1 50 Tf 10 20 Td (A) Tj ET", prog));
    let pts = ink(&b);
    assert!(!pts.is_empty());
    let (x0, x1) = (pts.iter().map(|p| p.0).min().unwrap(), pts.iter().map(|p| p.0).max().unwrap());
    let (y0, y1) = (pts.iter().map(|p| p.1).min().unwrap(), pts.iter().map(|p| p.1).max().unwrap());
    // 100..600 of 1000 at 50 points: 5 to 30 right of x 10, and 5 to 30 above the baseline (row 80)
    assert!((14..=16).contains(&x0) && (39..=41).contains(&x1), "{x0} {x1}");
    assert!((49..=51).contains(&y0) && (74..=76).contains(&y1), "{y0} {y1}");
    // a program that is not CFF falls back to the stand-in instead of failing
    let bad = b"6 0 obj\n<< /Length 4 /Subtype /Type1C >>\nstream\nJUNK\nendstream\nendobj\n7 0 obj\n<< /Type /FontDescriptor /FontName /AAAAAA+T /Flags 4 /FontFile3 6 0 R >>\nendobj\n".to_vec();
    let b = draw(text_page(font, "BT /F1 50 Tf 10 20 Td (A) Tj ET", bad));
    assert!(!ink(&b).is_empty() && ink(&b) != pts);
}

fn t1_encrypt(data: &[u8], mut r: u16) -> Vec<u8> {
    data.iter().map(|&p| { let c = p ^ (r >> 8) as u8; r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719); c }).collect()
}

// a Type 1 program by hand: the square "A" from (100,100) to (600,600) of 1000, and a subroutine used by "B" to draw the same
fn tiny_type1() -> Vec<u8> {
    let num = |n: i32| -> Vec<u8> {
        match n {
            -107..=107 => vec![(n + 139) as u8],
            108..=1131 => { let v = n - 108; vec![247 + (v / 256) as u8, (v % 256) as u8] }
            _ => { let v = -n - 108; vec![251 + (v / 256) as u8, (v % 256) as u8] }
        }
    };
    let cs = |parts: Vec<Vec<u8>>| -> Vec<u8> { let mut b = vec![0u8; 4]; b.extend(parts.into_iter().flatten()); t1_encrypt(&b, 4330) };
    let square = |first: Vec<u8>| -> Vec<Vec<u8>> {
        vec![num(0), num(600), vec![13], num(100), num(100), vec![21], first, num(500), vec![6], num(500), vec![7], num(-500), vec![6], vec![9], vec![14]]
    };
    let a = cs(square(vec![]));
    // "B" calls subr 0, which is "500 hlineto"... as the first side
    let sub0 = cs(vec![num(500), vec![6], vec![11]]);
    let b = cs(vec![num(0), num(600), vec![13], num(100), num(100), vec![21], num(0), vec![10], num(500), vec![7], num(-500), vec![6], vec![9], vec![14]]);
    // the call is "0 callsubr": its number is pushed first
    let _ = b;
    let b = cs(vec![num(0), num(600), vec![13], num(100), num(100), vec![21], num(0), vec![10], num(500), vec![7], num(-500), vec![6], vec![9], vec![14]]);
    let notdef = cs(vec![num(0), num(500), vec![13], vec![14]]);
    let mut private = Vec::new();
    private.extend_from_slice(b"dup /Private 8 dict dup begin\n/RD {string currentfile exch readstring pop} executeonly def\n/ND {noaccess def} executeonly def\n/NP {noaccess put} executeonly def\n/lenIV 4 def\n/Subrs 1 array\n");
    private.extend_from_slice(format!("dup 0 {} RD ", sub0.len()).as_bytes());
    private.extend_from_slice(&sub0);
    private.extend_from_slice(b" NP\nND\n2 index /CharStrings 3 dict dup begin\n");
    for (n, d) in [(".notdef", &notdef), ("A", &a), ("B", &b)] {
        private.extend_from_slice(format!("/{n} {} RD ", d.len()).as_bytes());
        private.extend_from_slice(d);
        private.extend_from_slice(b" ND\n");
    }
    private.extend_from_slice(b"end\nend\nreadonly put\nnoaccess put\ndup /FontName get exch definefont pop\nmark currentfile closefile\n");
    let mut plain = vec![b' '; 4];
    plain.extend_from_slice(&private);
    let mut f = b"%!PS-AdobeFont-1.0: T 1.0\n/FontName /T def\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 65 /A put\ndup 66 /B put\nreadonly def\ncurrentfile eexec\n".to_vec();
    f.extend_from_slice(&t1_encrypt(&plain, 55665));
    f.extend_from_slice(&[b'0'; 64]);
    f.extend_from_slice(b"\ncleartomark\n");
    f
}

#[test]
fn a_type_1_program_is_drawn_with_its_subroutines_and_its_own_encoding() {
    let prog1 = tiny_type1();
    let mut prog = format!("6 0 obj\n<< /Length {} >>\nstream\n", prog1.len()).into_bytes();
    prog.extend_from_slice(&prog1);
    prog.extend_from_slice(b"\nendstream\nendobj\n7 0 obj\n<< /Type /FontDescriptor /FontName /AAAAAA+T /Flags 4 /FontFile 6 0 R >>\nendobj\n");
    // no /Encoding in the PDF: the program's own names the glyphs
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /AAAAAA+T /FirstChar 65 /LastChar 66 /Widths [600 600] /FontDescriptor 7 0 R >>";
    for ch in ["A", "B"] {
        let b = draw(text_page(font, &format!("BT /F1 50 Tf 10 20 Td ({ch}) Tj ET"), prog.clone()));
        let pts = ink(&b);
        assert!(!pts.is_empty(), "{ch}");
        let (x0, x1) = (pts.iter().map(|p| p.0).min().unwrap(), pts.iter().map(|p| p.0).max().unwrap());
        let (y0, y1) = (pts.iter().map(|p| p.1).min().unwrap(), pts.iter().map(|p| p.1).max().unwrap());
        assert!((14..=16).contains(&x0) && (39..=41).contains(&x1) && (49..=51).contains(&y0) && (74..=76).contains(&y1), "{ch}: {x0} {x1} {y0} {y1}");
    }
}

#[test]
fn a_damaged_type_1_or_cff_program_never_panics() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for base in [tiny_type1(), tiny_cff()] {
        let is_cff = base[0] == 1;
        for _ in 0..300 {
            let mut b = base.clone();
            for _ in 0..(1 + next() % 8) {
                let i = (next() as usize) % b.len();
                match next() % 3 { 0 => b[i] = next() as u8, 1 => { b.remove(i); } _ => b.insert(i, next() as u8) }
            }
            let key = if is_cff { "/FontFile3 6 0 R" } else { "/FontFile 6 0 R" };
            let sub = if is_cff { " /Subtype /Type1C" } else { "" };
            let mut prog = format!("6 0 obj\n<< /Length {}{sub} >>\nstream\n", b.len()).into_bytes();
            prog.extend_from_slice(&b);
            prog.extend_from_slice(format!("\nendstream\nendobj\n7 0 obj\n<< /Type /FontDescriptor /FontName /AAAAAA+T /Flags 4 {key} >>\nendobj\n").as_bytes());
            let font = "<< /Type /Font /Subtype /Type1 /BaseFont /AAAAAA+T /FirstChar 65 /LastChar 66 /Widths [600 600] /FontDescriptor 7 0 R >>";
            let _ = draw(text_page(font, "BT /F1 30 Tf 10 20 Td (AB) Tj ET", prog));
        }
    }
}

fn type0(program_key: &str, subtype: &str, program: &[u8], cid_font: &str, extra_objs: &[u8], content: &str) -> commonty_pdf::raster::Bitmap {
    let mut prog = format!("6 0 obj\n<< /Length {}{subtype} >>\nstream\n", program.len()).into_bytes();
    prog.extend_from_slice(program);
    prog.extend_from_slice(format!("\nendstream\nendobj\n7 0 obj\n<< /Type /FontDescriptor /FontName /AAAAAA+T /Flags 4 /{program_key} 6 0 R >>\nendobj\n8 0 obj\n{cid_font}\nendobj\n").as_bytes());
    prog.extend_from_slice(extra_objs);
    let font = "<< /Type /Font /Subtype /Type0 /BaseFont /AAAAAA+T /Encoding /Identity-H /DescendantFonts [8 0 R] >>";
    draw(text_page(font, content, prog))
}

#[test]
fn composite_fonts_with_a_cid_to_gid_map_and_a_cff_program() {
    // TrueType with the map: CID 1 is the glyph of "R"
    let tinos = commonty_pdf::fonts::times(false, false);
    let gid = ttf_parser::Face::parse(tinos, 0).unwrap().glyph_index('R').unwrap().0;
    let mut map = vec![0u8; 4];
    map[2..4].copy_from_slice(&gid.to_be_bytes());
    let mut map_obj = format!("9 0 obj\n<< /Length {} >>\nstream\n", map.len()).into_bytes();
    map_obj.extend_from_slice(&map);
    map_obj.extend_from_slice(b"\nendstream\nendobj\n");
    let cid = "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /AAAAAA+T /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 7 0 R /DW 600 /CIDToGIDMap 9 0 R >>";
    let a = type0("FontFile2", "", tinos, cid, &map_obj, "BT /F1 50 Tf 10 20 Td <0001> Tj ET");
    assert!(!ink(&a).is_empty());
    // the same glyph as the simple font draws
    let mut prog = format!("6 0 obj\n<< /Length {} /Length1 {} >>\nstream\n", tinos.len(), tinos.len()).into_bytes();
    prog.extend_from_slice(tinos);
    prog.extend_from_slice(b"\nendstream\nendobj\n7 0 obj\n<< /Type /FontDescriptor /FontName /AAAAAA+Foo /Flags 32 /FontFile2 6 0 R >>\nendobj\n");
    let simple = "<< /Type /Font /Subtype /TrueType /BaseFont /AAAAAA+Foo /Encoding /WinAnsiEncoding /FirstChar 82 /LastChar 82 /Widths [600] /FontDescriptor 7 0 R >>";
    let b = draw(text_page(simple, "BT /F1 50 Tf 10 20 Td (R) Tj ET", prog));
    assert_eq!(a, b);
    // a CFF program of a CID font, glyph 1 for CID 1
    let c = type0("FontFile3", " /Subtype /CIDFontType0C", &tiny_cff(), "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /AAAAAA+T /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 7 0 R /DW 600 >>", b"", "BT /F1 50 Tf 10 20 Td <0001> Tj ET");
    let pts = ink(&c);
    let (x0, x1) = (pts.iter().map(|p| p.0).min().unwrap(), pts.iter().map(|p| p.0).max().unwrap());
    assert!((14..=16).contains(&x0) && (39..=41).contains(&x1), "{x0} {x1}");
}

#[test]
fn type_3_fonts_draw_their_glyph_streams_and_advance_by_their_widths() {
    // glyph "a" is a 600x600 square, glyph "b" a 300x600 bar; the font matrix is 0.001
    let procs = "6 0 obj\n<< /Length 38 >>\nstream\n600 0 0 0 600 600 d1 0 0 600 600 re f\nendstream\nendobj\n7 0 obj\n<< /Length 36 >>\nstream\n300 0 0 0 300 600 d1 0 0 300 600 re f\nendstream\nendobj\n";
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 600 600] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /sq 6 0 R /bar 7 0 R >> /Encoding << /Type /Encoding /Differences [97 /sq /bar] >> /FirstChar 97 /LastChar 98 /Widths [700 400] >>";
    let b = draw(text_page(font, "BT /F1 100 Tf 0 0 Td (ab) Tj ET", procs.as_bytes().to_vec()));
    let pts = ink(&b);
    assert!(!pts.is_empty());
    // the square: x 0..60, y 0..60 from the bottom; the bar starts at 70 and is 30 wide
    let sq = pts.iter().filter(|p| p.0 < 65).count();
    let bar = pts.iter().filter(|p| p.0 >= 65).count();
    assert!((3400..=3800).contains(&sq), "{sq}");
    assert!((1700..=1900).contains(&bar), "{bar}");
    let min_bar = pts.iter().filter(|p| p.0 >= 65).map(|p| p.0).min().unwrap();
    assert!((69..=71).contains(&min_bar), "{min_bar}");
    // a glyph that draws a font that draws itself ends at the depth limit, not in a stack overflow
    let looped = "6 0 obj\n<< /Length 40 >>\nstream\n600 0 0 0 600 600 d1 BT /F1 1 Tf (a) Tj ET\nendstream\nendobj\n";
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 600 600] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /sq 6 0 R >> /Encoding << /Type /Encoding /Differences [97 /sq] >> /FirstChar 97 /LastChar 97 /Widths [700] /Resources << /Font << /F1 5 0 R >> >> >>";
    let _ = draw(text_page(font, "BT /F1 100 Tf 0 0 Td (a) Tj ET", looped.as_bytes().to_vec()));
}

#[test]
fn soft_masks_let_the_paint_through_by_luminosity_or_alpha() {
    // the group: left half white, right half black, and (for alpha) only the left half painted at all
    let page = |kind: &str, group: &str, content: &str| {
        let res = format!("<< /ExtGState << /M << /SMask << /S /{kind} /G 5 0 R >> >> /N << /SMask /None >> >> >>");
        let cc = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
        let g = format!("<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Group << /S /Transparency /CS /DeviceRGB >> /Length {} >>\nstream\n{group}\nendstream", group.len());
        let objs: Vec<(u32, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources {res} >>")),
            (4, cc),
            (5, g),
        ];
        let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
        draw(support::classic(&refs))
    };
    let lum = page("Luminosity", "1 g 0 0 50 100 re f 0 g 50 0 50 100 re f", "/M gs 1 0 0 rg 0 0 100 100 re f");
    assert_eq!(lum.pixel(20, 50), [255, 0, 0, 255]);
    assert_eq!(lum.pixel(80, 50), WHITE);
    // half grey is half through
    let grey = page("Luminosity", "0.5 g 0 0 100 100 re f", "/M gs 1 0 0 rg 0 0 100 100 re f");
    let p = grey.pixel(50, 50);
    assert!(p[0] == 255 && (120..=135).contains(&p[1]), "{p:?}");
    // alpha: only where the group painted
    let al = page("Alpha", "0 g 0 0 50 100 re f", "/M gs 1 0 0 rg 0 0 100 100 re f");
    assert_eq!(al.pixel(20, 50), [255, 0, 0, 255]);
    assert_eq!(al.pixel(80, 50), WHITE);
    // /None takes it away again
    let none = page("Luminosity", "0 g 0 0 100 100 re f", "/M gs /N gs 1 0 0 rg 0 0 100 100 re f");
    assert_eq!(none.pixel(50, 50), [255, 0, 0, 255]);
}

#[test]
fn tiling_patterns_repeat_their_cell_over_the_shape() {
    // a 20x20 step with a 10x10 red square in each cell's lower left; the shape is 0..60 by 0..60
    let page = |paint: i32, set: &str| {
        let cell = if paint == 1 { "1 0 0 rg 0 0 10 10 re f" } else { "0 0 10 10 re f" };
        let pat = format!("<< /Type /Pattern /PatternType 1 /PaintType {paint} /TilingType 1 /BBox [0 0 20 20] /XStep 20 /YStep 20 /Resources << >> /Length {} >>\nstream\n{cell}\nendstream", cell.len());
        let c = format!("/Pattern cs {set} /P1 scn 0 0 60 60 re f");
        let cc = format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len());
        let objs: Vec<(u32, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Pattern << /P1 5 0 R >> >> >>".into()),
            (4, cc),
            (5, pat),
        ];
        let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
        draw(support::classic(&refs))
    };
    let b = page(1, "");
    // page y 100 is the top: the shape's bottom row of cells is at pixel rows 90..100 (and 70..80, 50..60 above it)
    for (x, y, red) in [(5, 95, true), (15, 95, false), (25, 95, true), (45, 75, true), (45, 85, false), (65, 95, false), (5, 45, false)] {
        assert_eq!(b.pixel(x, y) == [255, 0, 0, 255], red, "{x} {y}");
    }
    // an uncoloured pattern takes the colour given with it
    let g = page(2, "0 0 1");
    assert_eq!(g.pixel(5, 95), [0, 0, 255, 255]);
    assert_eq!(g.pixel(15, 95), WHITE);
}

#[test]
fn colour_spaces_set_by_cs_paint_in_their_own_components() {
    let page = |res_cs: &str, content: &str| {
        let cc = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
        let objs: Vec<(u32, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /ColorSpace << {res_cs} >> >> >>")),
            (4, cc),
            (5, "<< /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>".into()),
            (6, "<< /N 1 /Length 0 >>\nstream\n\nendstream".into()),
            (7, "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 0 0 0] /N 1 >>".into()),
        ];
        let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
        draw(support::classic(&refs)).pixel(50, 50)
    };
    // a tint of 1 in a Separation is the darkest the alternate has (here a gray that goes to black)
    assert_eq!(page("/S [/Separation /Black /DeviceGray 5 0 R]", "/S cs 1 scn 0 0 100 100 re f"), [0, 0, 0, 255]);
    assert_eq!(page("/S [/Separation /Black /DeviceGray 5 0 R]", "/S cs 0 scn 0 0 100 100 re f"), WHITE);
    // the same for the stroke operators
    assert_eq!(page("/S [/Separation /Black /DeviceGray 5 0 R]", "/S CS 1 SCN 0 0 100 100 re f /S cs 1 scn 0 0 100 100 re f"), [0, 0, 0, 255]);
    // a spot colour that goes through CMYK
    assert_eq!(page("/S [/Separation /Cyan /DeviceCMYK 7 0 R]", "/S cs 1 scn 0 0 100 100 re f"), [0, 255, 255, 255]);
    // ICCBased with one component is a gray: 1 is white; with three, RGB
    assert_eq!(page("/I [/ICCBased 6 0 R]", "/I cs 0.2 sc 0 0 100 100 re f"), [51, 51, 51, 255]);
    // Indexed: component 1 is the second entry of the table
    assert_eq!(page("/X [/Indexed /DeviceRGB 1 <ff0000 0000ff>]", "/X cs 1 sc 0 0 100 100 re f"), [0, 0, 255, 255]);
    // the starting colour of Indexed is its first entry, and of a Separation the full tint
    assert_eq!(page("/X [/Indexed /DeviceRGB 1 <ff0000 0000ff>]", "/X cs 0 0 100 100 re f"), [255, 0, 0, 255]);
    assert_eq!(page("/S [/Separation /Black /DeviceGray 5 0 R]", "/S cs 0 0 100 100 re f"), [0, 0, 0, 255]);
}

// a TrueType font whose only character table is the Macintosh one, by the code itself (what many
// subsetters write): Tinos with its `cmap` replaced
fn mac_only(font: &[u8], codes: &[(u8, u16)]) -> Vec<u8> {
    let n = u16::from_be_bytes([font[4], font[5]]) as usize;
    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![];
    for i in 0..n {
        let e = 12 + 16 * i;
        let tag: [u8; 4] = font[e..e + 4].try_into().unwrap();
        let (off, len) = (u32::from_be_bytes(font[e + 8..e + 12].try_into().unwrap()) as usize, u32::from_be_bytes(font[e + 12..e + 16].try_into().unwrap()) as usize);
        if &tag == b"cmap" {
            let mut sub = vec![0u8, 0, 1, 6, 0, 0, 0, 0]; // format 0, length 262, language 0
            sub.splice(2..4, 262u16.to_be_bytes());
            let mut ids = vec![0u8; 256];
            for (c, g) in codes { ids[*c as usize] = *g as u8; }
            sub.extend_from_slice(&ids);
            let mut t = vec![0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 12];
            t.extend_from_slice(&sub);
            tables.push((tag, t));
        } else {
            tables.push((tag, font[off..off + len].to_vec()));
        }
    }
    let mut out = font[..12].to_vec();
    let mut at = 12 + 16 * n;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        at += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.extend(std::iter::repeat_n(0, data.len().div_ceil(4) * 4 - data.len()));
    }
    out
}

#[test]
fn a_truetype_font_with_only_a_macintosh_table_is_drawn_by_the_code() {
    let tinos = commonty_pdf::fonts::times(false, false);
    let face = ttf_parser::Face::parse(tinos, 0).unwrap();
    let gid = face.glyph_index('R').unwrap().0;
    let font_file = mac_only(tinos, &[(82, gid)]);
    // no Unicode table is left: the glyph can only come from the code
    assert!(ttf_parser::Face::parse(&font_file, 0).unwrap().glyph_index('R').is_none());
    let draw_with = |enc: &str| {
        let mut prog = format!("6 0 obj\n<< /Length {} /Length1 {} >>\nstream\n", font_file.len(), font_file.len()).into_bytes();
        prog.extend_from_slice(&font_file);
        prog.extend_from_slice(b"\nendstream\nendobj\n7 0 obj\n<< /Type /FontDescriptor /FontName /AAAAAA+Foo /Flags 32 /FontFile2 6 0 R >>\nendobj\n");
        let font = format!("<< /Type /Font /Subtype /TrueType /BaseFont /AAAAAA+Foo {enc} /FirstChar 82 /LastChar 82 /Widths [600] /FontDescriptor 7 0 R >>");
        draw(text_page(&font, "BT /F1 50 Tf 10 20 Td (R) Tj ET", prog))
    };
    let mac = draw_with("/Encoding /MacRomanEncoding");
    assert!(!ink(&mac).is_empty());
    // symbolic fonts without an encoding take the same way
    assert_eq!(mac, draw_with(""));
}

#[test]
fn a_sans_stand_in_follows_the_weight_and_slant_the_name_asks_for() {
    let draw_named = |name: &str| {
        let font = format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>");
        ink(&draw(text_page(&font, "BT /F1 40 Tf 5 30 Td (Hxl) Tj ET", vec![])))
    };
    let (regular, bold, oblique) = (draw_named("Helvetica"), draw_named("Helvetica-Bold"), draw_named("Helvetica-Oblique"));
    // heavier strokes: clearly more ink
    assert!(bold.len() * 100 > regular.len() * 115, "{} vs {}", bold.len(), regular.len());
    // the same glyphs slanted: the top moves right, the baseline stays
    let top = |v: &[(usize, usize)]| { let y0 = v.iter().map(|p| p.1).min().unwrap(); v.iter().filter(|p| p.1 == y0).map(|p| p.0).sum::<usize>() / v.iter().filter(|p| p.1 == y0).count() };
    assert!(top(&oblique) > top(&regular) + 3, "{} vs {}", top(&oblique), top(&regular));
}

#[test]
fn text_modes_four_to_seven_paint_like_zero_to_three_and_clip() {
    let helv = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    let ink_of = |c: &str| ink(&draw(text_page(helv, c, vec![]))).len();
    let plain = ink_of("BT /F1 60 Tf 10 20 Td (H) Tj ET");
    assert!(plain > 200);
    // 4: fill and clip; the clip closes at ET, a later fill shows only inside the glyph
    assert_eq!(ink_of("BT /F1 60 Tf 10 20 Td 4 Tr (H) Tj ET"), plain);
    // 7: only the clip: nothing yet, then the page painted through the letter
    assert_eq!(ink_of("BT /F1 60 Tf 10 20 Td 7 Tr (H) Tj ET"), 0);
    let through = ink_of("BT /F1 60 Tf 10 20 Td 7 Tr (H) Tj ET 0 0 100 100 re f");
    assert!(through.abs_diff(plain) * 50 < plain, "{through} vs {plain}");
    // 3: invisible, and no clip
    assert_eq!(ink_of("BT /F1 60 Tf 10 20 Td 3 Tr (H) Tj ET"), 0);
    assert!(ink_of("BT /F1 60 Tf 10 20 Td 3 Tr (H) Tj ET 0 0 100 100 re f") > 9000);
}

#[test]
fn annotations_are_drawn_by_their_appearance_stream_fitted_into_their_rectangle() {
    let page = |annot: &str| {
        let ap = "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 25 >>\nstream\n1 0 0 rg 0 0 10 10 re f\nendstream";
        let off = "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 25 >>\nstream\n0 0 1 rg 0 0 10 10 re f\nendstream";
        let objs: Vec<(u32, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [6 0 R] >>".into()),
            (5, ap.into()),
            (6, annot.into()),
            (7, off.into()),
        ];
        let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
        draw(support::classic(&refs))
    };
    // a 10 x 10 form stretched into a 40 x 20 rectangle at (30, 60): page y runs up, the bitmap's down
    let b = page("<< /Type /Annot /Subtype /Stamp /Rect [30 60 70 80] /AP << /N 5 0 R >> >>");
    assert_eq!(b.pixel(50, 30), [255, 0, 0, 255]);
    assert_eq!(b.pixel(32, 21), [255, 0, 0, 255]);
    assert_eq!(b.pixel(75, 30), WHITE);
    assert_eq!(b.pixel(50, 50), WHITE);
    // states: the one /AS names
    let on = page("<< /Type /Annot /Subtype /Widget /Rect [30 60 70 80] /AS /On /AP << /N << /On 5 0 R /Off 7 0 R >> >> >>");
    assert_eq!(on.pixel(50, 30), [255, 0, 0, 255]);
    let off = page("<< /Type /Annot /Subtype /Widget /Rect [30 60 70 80] /AS /Off /AP << /N << /On 5 0 R /Off 7 0 R >> >> >>");
    assert_eq!(off.pixel(50, 30), [0, 0, 255, 255]);
    // hidden, and with no appearance, they draw nothing
    assert_eq!(page("<< /Type /Annot /Subtype /Stamp /F 2 /Rect [30 60 70 80] /AP << /N 5 0 R >> >>").pixel(50, 30), WHITE);
    assert_eq!(page("<< /Type /Annot /Subtype /Link /Rect [30 60 70 80] >>").pixel(50, 30), WHITE);
}

#[test]
fn an_ext_g_state_sets_the_line_cap_join_miter_and_dash() {
    let page = |gs: &str| {
        let c = "/G gs 10 w 10 50 m 90 50 l S";
        let cc = format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len());
        let objs: Vec<(u32, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /ExtGState << /G << {gs} >> >> >> >>")),
            (4, cc),
        ];
        let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
        draw(support::classic(&refs))
    };
    // zero-length dashes with round caps are dots, every 20 units
    let dots = page("/LC 1 /D [[0 20] 0]");
    assert_eq!(dots.pixel(30, 50), [0, 0, 0, 255]);
    assert_eq!(dots.pixel(20, 50), WHITE);
    assert_eq!(dots.pixel(50, 50), [0, 0, 0, 255]);
    // a butt cap ends the line at its end point; a square one 5 units past it
    assert_eq!(page("/LC 0").pixel(93, 50), WHITE);
    assert_eq!(page("/LC 2").pixel(93, 50), [0, 0, 0, 255]);
}

#[test]
fn the_rest_of_the_blend_modes_mix_with_what_is_under() {
    let page = |bm: &str| {
        let c = "1 1 0 rg 0 0 100 100 re f /G2 gs 0 1 1 rg 0 0 100 100 re f";
        let ext = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /ExtGState << /G2 << /BM /{bm} >> >> >> >>");
        let cc = format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len());
        let objs: Vec<(u32, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, ext),
            (4, cc),
        ];
        let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
        draw(support::classic(&refs)).pixel(50, 50)
    };
    // backdrop yellow (1 1 0), source cyan (0 1 1), channel by channel (11.3.5)
    assert_eq!(page("HardLight"), [0, 255, 255, 255]);
    assert_eq!(page("SoftLight"), [255, 255, 0, 255]);
    assert_eq!(page("ColorDodge"), [255, 255, 0, 255]);
    assert_eq!(page("ColorBurn"), [255, 255, 0, 255]);
    // the non-separable ones: luminosity of the source on the colour of the backdrop (0.89 to 0.7, clipped back into range)
    let l = page("Luminosity");
    assert!((l[0] as i32 - 201).abs() <= 1 && l[0] == l[1] && l[2] == 0, "{l:?}");
    // a gray source changes the saturation and keeps the hue's luminosity: no colour left of the yellow
    let page_gray = |bm: &str| {
        let c = "1 1 0 rg 0 0 100 100 re f /G2 gs 0.5 g 0 0 100 100 re f";
        let ext = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /ExtGState << /G2 << /BM /{bm} >> >> >> >>");
        let cc = format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len());
        let objs: Vec<(u32, String)> = vec![
            (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
            (3, ext),
            (4, cc),
        ];
        let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
        draw(support::classic(&refs)).pixel(50, 50)
    };
    let s = page_gray("Saturation");
    assert!(s[0] == s[1] && s[1] == s[2], "{s:?}");
    let c = page_gray("Color");
    assert!(c[0] == c[1] && c[1] == c[2], "{c:?}");
    // Hue of a gray source over yellow: no hue to take, so the backdrop's luminosity stands as a gray
    let h = page_gray("Hue");
    assert!(h[0] == h[1] && h[1] == h[2], "{h:?}");
}

// what a hostile file may cost: the time of a page and the memory of its bitmap are limits of the crate
#[test]
fn a_page_that_would_take_for_ever_stops_at_its_time_limit() {
    // two million fills of a 4000 x 4000 page: seconds of work at the least
    let content = "0 0 4000 4000 re f ".repeat(2_000_000);
    let cc = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    let objs: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 4000 4000] /Contents 4 0 R >>".into()),
        (4, cc),
    ];
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let limits = Limits { page_ms: 300, ..Limits::default() };
    let d = Document::open(support::classic(&refs), limits, &Cancel::new()).unwrap();
    let p = d.pages(&Cancel::new()).unwrap();
    let t = std::time::Instant::now();
    let r = d.render_page(&p[0], 1.0, &Cancel::new());
    assert!(matches!(r, Err(commonty_pdf::Error::Limit(_))), "{:?}", r.err());
    assert!(t.elapsed().as_millis() < 2000, "{} ms", t.elapsed().as_millis());
}

#[test]
fn a_page_of_a_size_no_bitmap_could_hold_is_refused_before_it_is_drawn() {
    let objs: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200000 200000] >>".into()),
    ];
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let d = Document::open(support::classic(&refs), Limits::default(), &Cancel::new()).unwrap();
    let p = d.pages(&Cancel::new()).unwrap();
    let r = d.render_page(&p[0], 2.0, &Cancel::new());
    assert!(matches!(r, Err(commonty_pdf::Error::Limit(_))));
}

#[test]
fn a_picture_made_smaller_is_the_mean_of_what_it_covers_however_the_rows_are_shared() {
    // 800 by 800 samples on 400 by 400 dots, enough for more than one core: each dot stands for four samples
    let (w, h) = (800usize, 800usize);
    let at = |x: usize, y: usize| ((x * 7 + y * 13) % 256) as u8;
    let hex: String = (0..h).flat_map(|y| (0..w).map(move |x| format!("{:02x}", at(x, y)))).collect();
    let image = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}>\nendstream", hex.len() + 1);
    let b = render("q 100 0 0 100 0 0 cm /X1 Do Q", &[(6, image)], 4.0);
    assert_eq!((b.width, b.height), (400, 400));
    for y in 0..400 {
        for x in 0..400 {
            let sum: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(i, j)| u32::from(at(x * 2 + i, y * 2 + j))).sum();
            let is = i32::from(b.pixel(x, y)[0]);
            assert!((is - (sum as f32 / 4.0).round() as i32).abs() <= 1, "{x} {y}: {is}, not {}", sum / 4);
        }
    }
}

#[test]
fn a_page_drawn_again_with_the_fonts_that_were_kept_is_the_same() {
    let c = "BT /F1 40 Tf 5 40 Td (Hag) Tj ET";
    let objs: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R 7 0 R] /Count 2 >>".into()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into()),
        (4, format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len())),
        (5, "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".into()),
        (6, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".into()),
        // the same letters by the same name, in another font
        (7, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Font << /F1 6 0 R >> >> >>".into()),
    ];
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    let open = || Document::open(support::classic(&refs), Limits::default(), &Cancel::new()).unwrap();
    let draw = |d: &Document, n: usize| d.render_page(&d.pages(&Cancel::new()).unwrap()[n], 2.0, &Cancel::new()).unwrap().data;
    let kept = open();
    let (first, other) = (draw(&kept, 0), draw(&kept, 1));
    assert!(first.iter().any(|d| *d < 128), "the letters are drawn");
    assert_ne!(first, other);
    assert_eq!(draw(&kept, 0), first);
    // as in a document that has drawn nothing else
    assert_eq!(draw(&open(), 1), other);
}
