//! The walk's PDF: lease.pdf in Files, four pages made here, behind the
//! viewer's own rules (`Sessions`). A save changes the open one alone:
//! storage is not here, pdf.rs's own test has it
use commonty_shared_pdf::{Sessions, Viewer};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

// the JPEG 2000 picture of `scans`, 37 by 29 grays
const JPX: &str = "ff4fff5100290000000000250000001d0000000000000000000000250000001d00000000000000000001070101ff52000c06040001000104043f01ff5c00074040484850ff640025000143726561746564206279204f70656e4a5045472076657273696f6e20322e352e30ff90000a0000000003950001ff93ff9100040000df874358608af820c808120204808120204808ff920c6401bcb8092367c4386aea0d3b9512d92a0686ebff4ee37e83ce27e8f52f76ddbdbb9e0a8fde39903abc637a0a980679ec072fbeb1043dfcf26efad1642aac0058b1c4417e0cfa7c2920de8eb104b6d69431f328b5a4323270ca48f51dad264ce488e58a17a9db22a65c488e295eb5151e2014b6fb48b3e76b1e5d4f09a125d371436f51e9512bdcb9ce23d2a257aa257b895d561e413a0614b6880000800008000080a000000000000000000a000000000000000000a248049009201262b6dd5ff5d5ff2eaffaeae2aaff5557fd557fd5551557fd557fd557fd555127fb4ff69fed34b622d22d2d22d2d22d2d9aa5aa5a5aa5a5aa5a51aa5aa5a5aa5a5aa5a51b5daebb5d76bacab67788887888878888781ff0000f0000f0000f09ff00007800078000784ec0018003000615b6ff9100040001c7dbae36044d089219b8337066e0cfc32041b0a4114831886310c6218c430fb7686108c2118438387070e0e1ff921ce4c01852b6f428280486c29ce34b687989ca23ab3225abf2c2ca76271a1aa800000000000064abb51580400000000000000001a07b64abb50ccd9dab6376b54de26400000000000000000000000000000000000001ddddddd55555555555555492492a64000000000000000000000000000000000000012222222aaaaaaaaaaaaaab6db6aa64000000000000000000000000000000000000017777777fff7fff7fff7fff5b6db2646db5bc5c407761c827d2700c1a24b2c200a747440959b61b64e384906d0643c518ab87d33bd33e7b847d31320666bdb1320672dcd7b6ab8764ec001ec5531482744f3d34e2744f10986ab600000000000000000000000000000000020ff3fcff181fe7f9fe607f9fe7f987bde9b60000000000000000000000000000000002f3ccf33ccfcf33ccf33f3ccf33ccf6b5aab600000000000000000000000000000000020c330cc33c30cc330cf0c330cc33c94a5ab600000000000000000000000000000000020ff3fcff181fe7f9fe607f9fe7f987bde9b61ba5abe9de71ca03a56d3840748e8dc10863fac616150d676dc3a7a225f85fa7a2259d5fa7a2259d5f000000000000000000000000000000000000000000000002ff7fff7fff7ff55f0000000000000000000000000000000000000000000000020000000000002a5f0000000000000000000000000000000000000000000000020000000000002a5fffd9";

// the redacted PDF, made and not written yet
static MADE: Mutex<Option<Vec<u8>>> = Mutex::new(None);

fn sessions() -> &'static Sessions {
    static OPEN: OnceLock<Sessions> = OnceLock::new();
    OPEN.get_or_init(Sessions::new)
}

/// `n` pages that say "Page 1" and on, the last with a form of one line; on
/// the first a link to the last and one to the web, and a contents list
pub fn file(n: usize) -> Vec<u8> {
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /Outlines {1} 0 R /AcroForm << /Fields [{0} 0 R] /DA (/F1 12 Tf 0 g) >> >>", 4 + 2 * n, 7 + 2 * n),
        format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> >>", kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for i in 0..n {
        let text = format!("BT /F1 40 Tf 72 720 Td (Page {}) Tj ET", i + 1);
        let mut on = String::new();
        if i == 0 {
            on += &format!("{} 0 R {} 0 R ", 5 + 2 * n, 6 + 2 * n);
        }
        if i + 1 == n {
            on += &format!("{} 0 R", 4 + 2 * n);
        }
        let form = if on.is_empty() { on } else { format!(" /Annots [{on}]") };
        objects.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R{form} >>", 5 + 2 * i));
        objects.push(format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()));
    }
    objects.push("<< /Type /Annot /Subtype /Widget /F 4 /FT /Tx /T (name) /TU (Full name) /Rect [72 600 300 624] >>".into());
    let last = 2 + 2 * n;
    objects.push(format!("<< /Type /Annot /Subtype /Link /Rect [72 640 200 660] /Dest [{last} 0 R /XYZ 0 700 0] >>"));
    objects.push("<< /Type /Annot /Subtype /Link /Rect [72 600 200 620] /A << /S /URI /URI (https://example.org/lease) >> >>".into());
    objects.push(format!("<< /First {} 0 R >>", 8 + 2 * n));
    objects.push(format!("<< /Title (Start) /Dest [4 0 R /Fit] /Next {} 0 R >>", 9 + 2 * n));
    objects.push(format!("<< /Title (Signing) /Dest [{last} 0 R /Fit] >>"));
    written(&objects)
}

// one page with one paragraph of three lines, and a line under it
// a plan: its walls, and two layers, the pipes shown and the wires not
fn plan() -> Vec<u8> {
    let text = "0 g 40 100 220 4 re f /OC /P BDC 0 0 1 rg 60 200 60 60 re f BT /F1 12 Tf 60 180 Td (Pipes here) Tj ET EMC /OC /W BDC 1 0 0 rg 180 200 60 60 re f BT /F1 12 Tf 180 180 Td (Wires here) Tj ET EMC";
    written(&["<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R 7 0 R] /D << /OFF [7 0 R] /Order [[(House) 6 0 R 7 0 R]] >> >> >>".into(),
        "<< /Type /Pages /Kids [4 0 R] /Count 1 /MediaBox [0 0 300 400] /Resources << /Font << /F1 3 0 R >> /Properties << /P 6 0 R /W 7 0 R >> >> >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>".into(),
        format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
        "<< /Type /OCG /Name (Pipes) >>".into(),
        "<< /Type /OCG /Name (Wires) >>".into()])
}

fn paragraph() -> Vec<u8> {
    said("BT /F1 12 Tf 15 TL 40 340 Td (The rent is 850 euros a month and is) Tj T* (paid on the first day of each month, by) Tj T* (bank or in cash.) Tj ET BT /F1 12 Tf 40 200 Td (Signed) Tj ET")
}

// words from corner to corner over a letter
fn aslant() -> Vec<u8> {
    said("BT /F1 12 Tf 40 340 Td (The rent is 850 euros.) Tj ET BT /F1 12 Tf 40 130 Td (It is paid on the first day of each month.) Tj ET q 0.7 g BT /F1 40 Tf 0.6 0.8 -0.8 0.6 80 60 Tm (DRAFT) Tj ET Q")
}

// the same before: another rent, not signed, and with a mark on the page that went
fn earlier() -> Vec<u8> {
    said("BT /F1 12 Tf 15 TL 40 340 Td (The rent is 800 euros a month and is) Tj T* (paid on the first day of each month, by) Tj T* (bank or in cash.) Tj ET 0.7 0.2 0.1 rg 200 60 60 40 re f")
}

fn said(text: &str) -> Vec<u8> {
    written(&["<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [4 0 R] /Count 1 /MediaBox [0 0 300 400] /Resources << /Font << /F1 3 0 R >> >> >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>".into(),
        format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len())])
}

fn written(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut rows = String::new();
    for (i, o) in objects.iter().enumerate() {
        rows += &format!("{:010} 00000 n \n", out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let (at, size) = (out.len(), objects.len() + 1);
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n{rows}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n").as_bytes());
    out
}

// a page another program marked: a filled cloud with a comment, a stamp, and an outline it locked
fn foreign() -> Vec<u8> {
    let look = |paint: &str| format!("<< /Type /XObject /Subtype /Form /BBox [0 0 100 50] /Length {} >>\nstream\n{paint}\nendstream", paint.len());
    let mark = |kind: &str, rect: &str, look: usize, more: &str| format!("<< /Type /Annot /Subtype /{kind} /Rect [{rect}] /T (Bo) /AP << /N {look} 0 R >> {more} >>");
    let text = "BT /F1 12 Tf 40 350 Td (The plan of the garden) Tj ET";
    written(&["<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [4 0 R] /Count 1 /MediaBox [0 0 300 400] /Resources << /Font << /F1 3 0 R >> >> >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Annots [6 0 R 7 0 R 8 0 R] >>".into(),
        format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
        mark("Polygon", "40 260 140 310", 9, "/IC [1 0.8 0] /BE << /S /C /I 1 >> /Vertices [40 260 140 260 140 310 40 310] /Contents (Is this the pond?)"),
        mark("Stamp", "160 260 260 310", 10, "/Name /Approved"),
        mark("Polygon", "40 120 140 170", 9, "/F 128 /Vertices [40 120 140 120 140 170 40 170]"),
        look("1 0.8 0 rg 0 0.4 0 RG 3 w 2 2 96 46 re B"),
        look("0.8 0 0 RG 0.8 0 0 rg 3 w 2 2 96 46 re S BT /F1 14 Tf 12 20 Td (LOOKS OK) Tj ET")])
}

// a page with one photo, 900 by 600 dots over 3 by 2 inches, as a program that packs nothing writes it
pub(crate) fn photo() -> Vec<u8> {
    let dots: Vec<u8> = (0..900 * 600u32).flat_map(|i| [(i % 900 / 4) as u8, (i / 900 / 3) as u8, 140]).collect();
    let mut out = b"%PDF-1.4\n".to_vec();
    let content = b"q 216 0 0 144 42 128 cm /P Do Q";
    let parts: [(&str, &[u8]); 5] = [
        ("<< /Type /Catalog /Pages 2 0 R >>", b""),
        ("<< /Type /Pages /Kids [3 0 R] /Count 1 >>", b""),
        ("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 4 0 R /Resources << /XObject << /P 5 0 R >> >> >>", b""),
        ("<< /Length 31 >>", content),
        ("<< /Type /XObject /Subtype /Image /Width 900 /Height 600 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Length 1620000 >>", &dots),
    ];
    let mut at = vec![];
    for (i, (head, data)) in parts.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{head}", i + 1).bytes());
        if !data.is_empty() {
            out.extend([b"\nstream\n", *data, b"\nendstream"].concat());
        }
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(b"xref\n0 6\n0000000000 65535 f \n");
    at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
    out.extend(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

// a scanned page in each of the three ways scanners pack one: fax, JBIG2 and
// JPEG 2000 (from core/pdf's own tests, support/scans.txt)
fn scans() -> Vec<u8> {
    let pages = [
        (61, 24, "CCITTFaxDecode", "/K -1 /Columns 61 /Rows 24 /BlackIs1 true", "37903e99b4990fa167d11d18b5fffd3086c373f8e4dc42723db9a2b4d7c21bba878ce47c5da6105d6b42c45db2382421117f9a45c330c47b051111066c43532e32e4474094254ec58e50e19e969a39f33ee90223d09baa7bc27a5dc111db88ed975da1618d7f17111180080080"),
        (220, 90, "JBIG2Decode", "/JBIG2Globals 3 0 R", "0000000130000100000013000000dc0000005a0000000000000000000000000000020622000100000029000000dc0000005a0000000000000000000000000000099df2fb1b593ed120185cbf8d04761607ffac"),
        (37, 29, "JPXDecode", "", JPX),
    ];
    let words = "00000000000100000000c0000003fffdff02fefefe00000008000000082a8b5adcc825c7d78d0e3bae2f9da1e9347301f7bfad3f405073e23fc88c35768a2265670a79e8e27c0b408607f03f83fd2434e2bb527ae9b48757bcaea80f882bdf2b277f30d77f7d9717a277c489252b00d7a49475d36af1e6d7ff7c5cd304a66886e07d57d49580b79a3f3a84c64444c4b7e609d47b2a3ebb6362de62901e226f8e98ea0456bf10e010df5d5cf95bb0dc1f0b157dafc6e96eff1be499873975f6468ca94563ff05bed6c3ffac>";
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [4 0 R 7 0 R 10 0 R] /Count 3 /MediaBox [0 0 595 842] >>".into(),
        format!("<< /Filter /ASCIIHexDecode /Length {} >>\nstream\n{words}\nendstream", words.len()),
    ];
    let paint = "q 495 0 0 400 50 390 cm /Im Do Q";
    for (i, (w, h, filter, how, data)) in pages.into_iter().enumerate() {
        let n = 4 + 3 * i;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /XObject << /Im {} 0 R >> >> >>", n + 1, n + 2));
        objects.push(format!("<< /Length {} >>\nstream\n{paint}\nendstream", paint.len()));
        objects.push(format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter [/ASCIIHexDecode /{filter}] /DecodeParms [null << {how} >>] /Length {} >>\nstream\n{data}>\nendstream", data.len() + 1));
    }
    written(&objects)
}

/// A page that says Secret, locked by qpdf with AES-256 and the password “open sesame”
const LOCKED: &str = "255044462d312e370a25bff7a2fe0a312030206f626a0a3c3c202f457874656e73696f6e73203c3c202f41444245203c3c202f4261736556657273696f6e202f312e37202f457874656e73696f6e4c6576656c2038203e3e203e3e202f5061676573203320302052202f54797065202f436174616c6f67203e3e0a656e646f626a0a322030206f626a0a3c3c202f5469746c65203c633131366235333436343664623665633833343564386661613663313462303436626438626339353036653130623662386261633662376462656431373535303e203e3e0a656e646f626a0a332030206f626a0a3c3c202f436f756e742031202f4b696473205b203420302052205d202f54797065202f5061676573203e3e0a656e646f626a0a342030206f626a0a3c3c202f436f6e74656e7473203520302052202f4d65646961426f78205b203020302033303020323030205d202f506172656e74203320302052202f5265736f7572636573203c3c202f466f6e74203c3c202f4631203620302052203e3e203e3e202f54797065202f50616765203e3e0a656e646f626a0a352030206f626a0a3c3c202f4c656e677468203634202f46696c746572202f466c6174654465636f6465203e3e0a73747265616d0ac20cc2168b4300109ac69a3d9df4d5aace2c8ecb557e3ca793e662dc74528732254246d0ec2bdc68a600bf0f3efe2b1abe8f37974aabb2ba71ee9e1505a95b48656e6473747265616d0a656e646f626a0a362030206f626a0a3c3c202f42617365466f6e74202f48656c766574696361202f53756274797065202f5479706531202f54797065202f466f6e74203e3e0a656e646f626a0a372030206f626a0a3c3c202f4346203c3c202f5374644346203c3c202f417574684576656e74202f446f634f70656e202f43464d202f4145535633202f4c656e677468203332203e3e203e3e202f46696c746572202f5374616e64617264202f4c656e67746820323536202f4f203c6233646435333839396530663431326236333739646138623866346238313963613865346434343137346261663634633634636361306534613934343361353265616565356234393333393934383238666666303463633166636466316631313e202f4f45203c366339616636303535663262623732383463316632313836663038376439656537386663373762323864366232323538616563313131613865613038666536383e202f50202d34202f5065726d73203c30643165393038323338633164333931623765366335396632653336303463393e202f522036202f53746d46202f5374644346202f53747246202f5374644346202f55203c3664336433326632343632663536363833653062353235663631613662636664353339666539366637363966393036376537653264323637333033316134383235636163383061653633323064323864353262336230376666353831353833313e202f5545203c643263343365646165356135396135386361363536393634386437653166316365353334623461663437343135623663626131626336306535633361323662663e202f562035203e3e0a656e646f626a0a787265660a3020380a303030303030303030302036353533352066200a30303030303030303135203030303030206e200a30303030303030313330203030303030206e200a30303030303030323235203030303030206e200a30303030303030323834203030303030206e200a30303030303030343132203030303030206e200a30303030303030353436203030303030206e200a30303030303030363136203030303030206e200a747261696c6572203c3c202f496e666f203220302052202f526f6f74203120302052202f53697a652038202f4944205b3c33313431353932363533353839373933323338343632363433333833323739353e3c33313431353932363533353839373933323338343632363433333833323739353e5d202f456e6372797074203720302052203e3e0a7374617274787265660a313136330a2525454f460a";

// a picture, 300 by 200: a sky, a sun and the sand
fn beach() -> Result<Vec<u8>, String> {
    let mut b = commonty_pdf::raster::Bitmap::new(300, 200, 1 << 20).map_err(|e| e.to_string())?;
    for (i, dot) in b.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % 300) as i32, (i / 300) as i32);
        let sun = (x - 220).pow(2) + (y - 50).pow(2) < 900;
        dot[..3].copy_from_slice(&if sun { [250, 210, 60] } else if y > 140 { [225, 195, 140] } else { [90, 160 + (y / 4) as u8, 230] });
    }
    b.to_png().map_err(|e| e.to_string())
}

/// The PDF of four pages, cut off in what the last one says
fn torn() -> Vec<u8> {
    let mut f = file(4);
    f.truncate(f.windows(8).position(|w| w == b"(Page 4)").unwrap_or(f.len()));
    f
}

/// How many pages were drawn since the walk began
static DRAWN: AtomicUsize = AtomicUsize::new(0);

pub fn open(name: &str, room: Option<(f64, f64)>) -> Result<Value, String> {
    let bytes = match name.rsplit('/').next() {
        Some("scans.pdf") => scans(),
        Some("photo.pdf") => photo(),
        Some("text.pdf") => paragraph(),
        Some("house.pdf") => plan(),
        Some("long.pdf") => file(300),
        Some("torn.pdf") => torn(),
        Some("aslant.pdf") => aslant(),
        Some("marked.pdf") => foreign(),
        Some("torn (mended).pdf") => Viewer::open(torn(), &commonty_pdf::Cancel::new()).and_then(|v| v.made_mended(&commonty_pdf::Cancel::new())).map_err(|e| e.to_string())?.0,
        Some("locked.pdf") => LOCKED.as_bytes().chunks(2).filter_map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()).collect(),
        _ => file(4),
    };
    let id = sessions().open(bytes, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
    if let Some(draw) = sessions().get(id).and_then(|v| v.begin(room)) {
        std::thread::spawn(draw);
    }
    Ok(json!(id))
}

pub fn handle(action: &Value) -> Result<Value, String> {
    if action["do"] == "walk_drawn" {
        return Ok(json!(DRAWN.load(Ordering::SeqCst)));
    }
    // how many dots of a page are dark, as its picture for the window is
    // drawn: whether a picture has anything on it no page can tell
    if action["do"] == "walk_ink" {
        let n = |k: &str| action[k].as_u64().unwrap_or(99);
        let viewer = sessions().get(n("session")).ok_or("this PDF is not open")?;
        let page = viewer.document().pages(&commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        let page = page.get(n("page") as usize).ok_or("no such page")?;
        let drawn = viewer.document().render_page(page, 0.5, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!(drawn.data.as_chunks::<4>().0.iter().filter(|p| p[0] < 128).count()));
    }
    if action["do"] == "openLink" {
        let n = |k: &str| action[k].as_u64().unwrap_or(99) as usize;
        let to = action["session"].as_u64().and_then(|id| sessions().get(id)?.address(n("page"), n("index")));
        return to.map(|to| json!({ "opened": to })).ok_or_else(|| "no such link".into());
    }
    if action["do"] == "copy" {
        let open = action["session"].as_u64().is_some_and(|id| sessions().get(id).is_some());
        return if open { Ok(json!({ "saved": true })) } else { Err("this PDF is not open".into()) };
    }
    if action["do"] == "redact" || action["do"] == "redacted" {
        let id = action["session"].as_u64().ok_or("no session")?;
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        if action["do"] == "redact" {
            let viewer = sessions().get(id).ok_or("this PDF is not open")?;
            let (bytes, left) = viewer.redacted(action, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
            *made = Some(bytes);
            return Ok(json!({ "left": left, "name": "lease (redacted).pdf" }));
        }
        let bytes = made.take().ok_or("nothing is redacted")?;
        if action["replace"] != true {
            return Ok(json!({ "name": "lease (redacted).pdf" }));
        }
        let new = sessions().get(id).ok_or("this PDF is not open")?.made(bytes, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        let pages = new.info().sizes();
        return Ok(json!({ "session": sessions().replace(id, new), "pages": pages, "beside": false }));
    }
    if action["do"] == "lock" || action["do"] == "unlocked" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        let cancel = commonty_pdf::Cancel::new();
        let (made, what) = match action["password"].as_str() {
            Some(p) if action["do"] == "lock" => (viewer.with_password(p, &[7; commonty_shared_pdf::SEAL_RANDOM], &cancel), "locked"),
            _ => (viewer.without_password(&cancel), "unlocked"),
        };
        made.map_err(|e| e.to_string())?;
        return Ok(json!({ "name": format!("lease ({what}).pdf"), "signed": false }));
    }
    if action["do"] == "bared" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        viewer.made_bare(&commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "name": "text (no hidden information).pdf", "signed": false }));
    }
    if action["do"] == "mended" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        let (_, lost, signed) = viewer.made_mended(&commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "name": "torn (mended).pdf", "signed": signed, "lost": lost }));
    }
    if action["do"] == "flat" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        viewer.made_flat(&commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "name": "lease (form fixed).pdf", "signed": false }));
    }
    if action["do"] == "sheets" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        let made = viewer.made_sheets(action["each"].as_u64().and_then(commonty_shared_pdf::Sheets::each).ok_or("no such sheet")?, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        let pages = Viewer::open(made, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?.info().sizes();
        return Ok(json!({ "name": format!("lease (booklet, {} sides).pdf", pages.as_array().map_or(0, Vec::len)), "signed": false }));
    }
    if action["do"] == "album" {
        commonty_shared_pdf::of_pictures([Ok(("beach.png".into(), beach()?))], &commonty_pdf::Cancel::new())?;
        return Ok(json!({ "name": "Taxes 2026/lease.pdf" }));
    }
    if action["do"] == "each" {
        let (name, cancel) = (action["name"].as_str().unwrap_or_default(), commonty_pdf::Cancel::new());
        let viewer = Viewer::open(file(2), &cancel).map_err(|e| e.to_string())?;
        // the second has a password already
        if name.ends_with("receipt.pdf") && action["what"] == "watermark" {
            return Err("This PDF is locked with a password.".into());
        }
        let what = match action["what"].as_str() {
            Some("locked") => viewer.with_password(action["password"].as_str().ok_or("no password")?, &[7; commonty_shared_pdf::SEAL_RANDOM], &cancel).map(|_| "locked"),
            Some("watermark") => viewer.watermarked(action["text"].as_str().ok_or("no words")?, &cancel).map(|_| "watermark"),
            _ => Ok("smaller"),
        }.map_err(|e| e.to_string())?;
        return Ok(json!({ "name": name.replace(".pdf", &format!(" ({what}).pdf")), "signed": false }));
    }
    if action["do"] == "numberable" || action["do"] == "numbered" {
        let (name, cancel) = (action["name"].as_str().unwrap_or_default(), commonty_pdf::Cancel::new());
        let viewer = Viewer::open(file(if name.ends_with("receipt.pdf") { 2 } else { 4 }), &cancel).map_err(|e| e.to_string())?;
        if action["do"] == "numberable" {
            return Ok(json!({ "pages": viewer.numberable(&cancel).map_err(|e| e.to_string())? }));
        }
        let next = viewer.numbered(action, &cancel).map_err(|e| e.to_string())?.1;
        return Ok(json!({ "name": name.replace(".pdf", " (numbered).pdf"), "next": next }));
    }
    if action["do"] == "asPicture" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        let page = action["page"].as_u64().ok_or("no page")?;
        let made = viewer.as_picture(page as usize, action["dots"].as_f64().ok_or("no size")?, action["jpeg"] == true, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "name": format!("lease (page {}).{}", page + 1, if made.starts_with(&[0xff, 0xd8]) { "jpg" } else { "png" }) }));
    }
    if action["do"] == "lighter" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        let made = viewer.made_lighter(action["low"] == true, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "name": "photo (smaller).pdf", "was": photo().len(), "now": made.len(), "signed": false }));
    }
    if action["do"] == "attach" || action["do"] == "detach" {
        let id = action["session"].as_u64().ok_or("no session")?;
        let (viewer, cancel) = (sessions().get(id).ok_or("this PDF is not open")?, commonty_pdf::Cancel::new());
        let new = if action["do"] == "detach" { viewer.changed(&json!({ "detach": action["n"] }), &Default::default(), &cancel) } else { viewer.with_file("receipt.pdf", &file(2), &cancel) }.map_err(|e| e.to_string())?;
        let (pages, files) = (new.info().sizes(), new.files(&cancel).map_err(|e| e.to_string())?);
        return Ok(json!({ "session": sessions().replace(id, new), "pages": pages, "beside": false, "files": files }));
    }
    if action["do"] == "attachment" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        return Ok(json!({ "name": viewer.file(action["n"].as_u64().ok_or("no such file")? as usize, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?.0 }));
    }
    if action["do"] == "addable" {
        let mut all = vec!["Taxes 2026/lease.pdf", "Taxes 2026/receipt.pdf", "torn.pdf"];
        if action["pictures"] == true {
            all.push("Holiday/beach.png");
        }
        return Ok(json!(all));
    }
    if action["do"] == "past" {
        return Ok(json!([{ "version": "1.2", "time": 1_764_770_700 }]));
    }
    if action["do"] == "pictures" {
        return Ok(json!(["Holiday/beach.png", "Holiday/lake.JPG", "film.png"]));
    }
    // the system's dialog is not here either: it gives the same one
    if action["do"] == "picture" || action["do"] == "pickPicture" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        let bytes = if action["name"] == "film.png" { b"no picture".to_vec() } else { beach()? };
        return viewer.hold(&bytes, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string());
    }
    if action["do"] == "add" {
        if action["name"] == "torn.pdf" {
            return Err("“torn.pdf” cannot be added: this PDF is damaged.".into());
        }
        // the paragraph as it was before a word and a line were changed
        let bytes = if action["name"] == "Holiday/beach.png" { commonty_shared_pdf::of_pictures([Ok(("beach.png".into(), beach()?))], &commonty_pdf::Cancel::new())? } else if action["version"].is_null() { file(2) } else { earlier() };
        let id = sessions().open(bytes, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "session": id, "pages": sessions().get(id).map(|v| v.info().sizes()) }));
    }
    if action["do"] == "extract" {
        let viewer = action["session"].as_u64().and_then(|id| sessions().get(id)).ok_or("this PDF is not open")?;
        let (_, what) = viewer.extracted(action, &sessions().guests(action).map_err(|e| e.to_string())?, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
        return Ok(json!({ "name": format!("lease ({what}).pdf"), "signed": false }));
    }
    if action["do"] != "save" {
        return sessions().handle(action);
    }
    let id = action["session"].as_u64().ok_or("no session")?;
    let viewer = sessions().get(id).ok_or("this PDF is not open")?;
    let new = viewer.changed(action, &sessions().guests(action).map_err(|e| e.to_string())?, &commonty_pdf::Cancel::new()).map_err(|e| e.to_string())?;
    let pages = new.info().sizes();
    Ok(json!({ "session": sessions().replace(id, new), "pages": pages, "beside": false }))
}

/// What the `pdf:` scheme answers in the walk, off the window's thread and a
/// few at a time as the app does
pub fn scheme(path: String, responder: tauri::UriSchemeResponder) {
    std::thread::spawn(move || {
        let _turn = crate::pdf::turn(|| true);
        DRAWN.fetch_add(1, Ordering::SeqCst);
        responder.respond(picture(&path));
    });
}

fn picture(path: &str) -> tauri::http::Response<Vec<u8>> {
    let png = commonty_shared_pdf::asked(path).and_then(|(id, which)| sessions().get(id)?.picture(which, &commonty_pdf::Cancel::new()).ok());
    let mut r = tauri::http::Response::new(png.unwrap_or_default());
    if r.body().is_empty() {
        *r.status_mut() = tauri::http::StatusCode::NOT_FOUND;
    } else {
        r.headers_mut().insert("content-type", tauri::http::HeaderValue::from_static("image/png"));
    }
    r
}
