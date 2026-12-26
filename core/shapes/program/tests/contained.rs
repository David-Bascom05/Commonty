//! The program from the outside: what it draws of a file, and with
//! `--features probe` what it can't do though it tries.
#![cfg(target_os = "linux")]
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Output, Stdio};

const STAND: &[u8] = include_bytes!("stand.step");

fn run(args: &[&str], file: &[u8]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_commonty-shapes"))
        .args(args).env_clear().env("FORGECAD_THREADS", "2").env("MALLOC_ARENA_MAX", "2")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let _ = c.stdin.take().unwrap().write_all(file);
    c.wait_with_output().unwrap()
}

#[test]
fn an_assembly_is_drawn() {
    let o = run(&[], STAND);
    assert!(o.status.success(), "{:?}", o.status);
    assert_eq!(&o.stdout[..12], b"CSHP\x01\0\0\0\x02\0\0\0");
    let text = String::from_utf8_lossy(&o.stdout);
    for name in ["Plate", "Post", "Stand", "Left post", "Right post"] { assert!(text.contains(name), "{name}"); }
    assert_eq!(&o.stdout[o.stdout.len() - 4..], [0; 4], "every part is drawn");
}

// an IGES file of one block, 40 x 20 x 10 mm in inches, as a solid (186) or
// with nothing but surfaces (144) that make none
fn iges(solid: bool) -> Vec<u8> {
    let faces: [([usize; 4], [i32; 3]); 6] = [([0, 2, 3, 1], [0, 0, -1]), ([4, 5, 7, 6], [0, 0, 1]), ([0, 1, 5, 4], [0, -1, 0]), ([2, 6, 7, 3], [0, 1, 0]), ([0, 4, 6, 2], [-1, 0, 0]), ([1, 3, 7, 5], [1, 0, 0])];
    let at = |i: usize| [40.0, 20.0, 10.0].iter().enumerate().map(|(k, v)| format!("{:.12}", if i >> k & 1 == 1 { v / 25.4 } else { 0.0 })).collect::<Vec<_>>().join(",");
    let mut edges: Vec<(usize, usize)> = vec![];
    for (f, _) in faces { for k in 0..4 { let e = (f[k].min(f[(k + 1) % 4]), f[k].max(f[(k + 1) % 4])); if !edges.contains(&e) { edges.push(e); } } }
    // each by its number: 2n + 1 for the nth
    let mut all: Vec<(u32, String)> = edges.iter().map(|(a, b)| (110, format!("{},{}", at(*a), at(*b)))).collect();
    let (corners, sides) = (2 * all.len() + 1, 2 * all.len() + 3);
    all.push((502, format!("8,{}", (0..8).map(at).collect::<Vec<_>>().join(","))));
    all.push((504, format!("12,{}", edges.iter().enumerate().map(|(n, (a, b))| format!("{},{corners},{},{corners},{}", 2 * n + 1, a + 1, b + 1)).collect::<Vec<_>>().join(","))));
    let mut shell = String::from("6");
    for (f, n) in faces {
        let first = 2 * all.len() + 1;
        all.push((116, at(f[0])));
        all.push((123, format!("{},{},{}", n[0], n[1], n[2])));
        all.push((190, format!("{first},{}", first + 2)));
        let round: Vec<String> = (0..4).map(|k| { let (a, b) = (f[k], f[(k + 1) % 4]); format!("0,{sides},{},{},0", edges.iter().position(|e| *e == (a.min(b), a.max(b))).unwrap() + 1, u8::from(a < b)) }).collect();
        all.push((508, format!("4,{}", round.join(","))));
        all.push((510, format!("{},1,1,{}", first + 4, first + 6)));
        shell += &format!(",{},1", first + 8);
    }
    let last = 2 * all.len() + 1;
    all.push((514, shell));
    all.push(if solid { (186, format!("{last},1,0")) } else { (144, "1,1,0,1".into()) });
    let mut out = String::new();
    let mut lines = |letter: char, text: &str, wide: usize, back: usize| { let b: Vec<char> = text.chars().collect(); for (n, l) in b.chunks(wide).enumerate() { out += &format!("{:<wide$}{}{letter}{:>7}\n", l.iter().collect::<String>(), if back > 0 { format!("{back:>8}") } else { String::new() }, n + 1); } b.len().div_ceil(wide) };
    lines('S', "a block", 72, 0);
    lines('G', "1H,,1H;,5Hblock,5Hb.igs,3Hown,3Hown,32,38,6,308,15,5Hblock,1.0,1,2HIN,1,0.01,15H20261225.120000,1E-6,100.0,3Hown,3Hown,11,0;", 72, 0);
    let (mut entries, mut params, mut first) = (String::new(), vec![], 1);
    for (n, (kind, p)) in all.iter().enumerate() {
        let text = format!("{kind},{p};");
        let many = text.len().div_ceil(64);
        for l in [[*kind as usize, first, 0, 0, 0, 0, 0, 0, 0], [*kind as usize, 0, 0, many, 0, 0, 0, 0, 0]] { for v in l { entries += &format!("{v:>8}"); } }
        params.push((text, 2 * n + 1));
        first += many;
    }
    lines('D', &entries, 72, 0);
    for (text, n) in params { lines('P', &text, 64, n); }
    out.into_bytes()
}

/// How many parts are placed, the box round all of them where they stand, and
/// how many are left out
fn drawn(o: &Output) -> (u32, [f64; 6], u32) {
    assert!(o.status.success(), "{:?}", o.status);
    let b = &o.stdout;
    let number = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let (mut at, mut parts) = (12, vec![]);
    for _ in 0..number(8) {
        at += 4 + number(at) as usize + 4;
        let corners = number(at) as usize;
        parts.push((0..corners).map(|c| [0, 1, 2].map(|k| f64::from(f32::from_le_bytes(b[at + 4 + (c * 3 + k) * 4..][..4].try_into().unwrap())))).collect::<Vec<_>>());
        at += 4 + corners * 12;
        let triangles = number(at) as usize;
        at += 4 + triangles * 12;
        let shades = number(at) as usize;
        at += 4 + shades * 3 + if shades > 0 { triangles } else { 0 };
    }
    let (uses, mut span) = (number(at), [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN]);
    at += 4;
    for _ in 0..uses {
        let m: Vec<f64> = b[at + 4..at + 100].chunks(8).map(|v| f64::from_le_bytes(v.try_into().unwrap())).collect();
        for p in &parts[number(at) as usize] { for k in 0..3 { let v = p[0] * m[k] + p[1] * m[3 + k] + p[2] * m[6 + k] + m[9 + k]; span[k] = span[k].min(v); span[3 + k] = span[3 + k].max(v); } }
        at += 100;
        let names = number(at);
        at += 4;
        for _ in 0..names { at += 4 + number(at) as usize; }
    }
    (uses, span.map(|v| (v * 1000.0).round() / 1000.0), number(at))
}

// a drawing by ForgeCAD's own writer
fn plate() -> Vec<u8> {
    use forge_dwg::{Doc, Entity, HAlign, Layer, Shape, Weight};
    let layer = |name: &str, colour| Layer { name: name.into(), colour, line_type: "Continuous".into(), weight: Weight::Default };
    let on = |layer: &str, shape| Entity { layer: layer.into(), shape };
    forge_dwg::write(&Doc {
        layers: vec![layer("0", 7), layer("Outline", 7), layer("Holes", 1)],
        entities: vec![
            on("Outline", Shape::Polyline { points: vec![[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [0.0, 40.0]], closed: true }),
            on("Holes", Shape::Circle { c: [10.0, 10.0], r: 3.0 }),
            on("0", Shape::Text { at: [20.0, 20.0], h: 5.0, angle: 0.0, align: HAlign::Left, text: "PLATE".into() }),
        ],
        limits: ([0.0, 0.0], [60.0, 40.0]),
        font: "txt".into(),
        ..Doc::default()
    })
}

#[test]
fn a_dwg_drawing_is_drawn() {
    let o = run(&["dwg"], &plate());
    assert!(o.status.success(), "{:?}", o.status);
    let b = &o.stdout;
    assert_eq!((&b[..8], f64::from_le_bytes(b[8..16].try_into().unwrap()), b.last_chunk().unwrap()), (&b"CDWG\x01\0\0\0"[..], 1.0, &[0u8; 4]));
    for name in ["Outline", "Holes"] { assert!(b.windows(name.len()).any(|w| w == name.as_bytes()), "{name}"); }
    // every point is on the plate, and its far corner is one
    let number = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let mut at = 20;
    for _ in 0..number(16) { at += 4 + number(at) + 4; }
    let (items, mut far) = (number(at), [0f64; 2]);
    at += 4;
    for _ in 0..items {
        let rings = number(at + 12);
        at += 16;
        for _ in 0..rings { let n = number(at); at += 4; for k in 0..n * 2 { let v = f64::from_le_bytes(b[at..at + 8].try_into().unwrap()); assert!((-1e-9..=60.0 + 1e-9).contains(&v), "{v}"); far[k % 2] = far[k % 2].max(v); at += 8; } }
    }
    assert!(items > 6, "its letters too: {items}");
    assert_eq!((far.map(f64::round), at + 4), ([60.0, 40.0], b.len()));
    // one older than this reads says so; what is none doesn't
    let o = run(&["dwg"], b"AC1012 and more");
    assert_eq!((o.status.code(), String::from_utf8_lossy(&o.stdout).contains("before AutoCAD 2000")), (Some(8), true));
    for no in [&b""[..], b"AC1015", b"AC9999 and more", STAND] { assert_eq!(run(&["dwg"], no).status.code(), Some(5)); }
}

#[test]
fn a_spoiled_drawing_ends_plainly() {
    let mut seed = 3u64;
    let mut next = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
    let whole = plate();
    for i in 0..400 {
        let mut b = whole.clone();
        for _ in 0..=next(6) { let at = next(b.len()); if next(8) == 0 { b.truncate(at.max(6)); } else { b[at] = next(256) as u8; } }
        let end = run(&["dwg"], &b).status;
        assert!(matches!(end.code(), Some(0 | 5 | 6 | 8)), "{i}: {end:?} {:?}", end.signal());
    }
}

// what is no STEP file is told by itself, not by its name
#[test]
fn iges_and_parasolid_are_drawn_in_their_own_measure() {
    assert_eq!(drawn(&run(&[], &iges(true))), (1, [0.0, 0.0, 0.0, 40.0, 20.0, 10.0], 0));
    // surfaces that aren't sewn to a solid: said, not drawn
    let o = run(&[], &iges(false));
    assert_eq!((o.status.code(), &o.stdout[8..12], o.stdout.last_chunk().unwrap()), (Some(0), &[0u8; 4][..], &1u32.to_le_bytes()));
    // in metres, about the middle of its foot
    let (many, span, left) = drawn(&run(&[], include_bytes!("cylinder.x_t")));
    assert_eq!((many, span[2], span[5], left), (1, 0.0, 25.0, 0));
    assert!(span[3] > 9.9 && span[3] <= 10.0 && span[0] < -9.9, "{span:?}");
    // an assembly in an assembly: as text and as bytes the same
    let (text, bytes) = (run(&[], include_bytes!("nested.x_t")), run(&[], include_bytes!("nested.x_b")));
    // the second pair stands 100 mm from the first, not in it
    let (many, span, left) = drawn(&text);
    assert_eq!((many, span[0], span[3], span[2], span[5], left), (4, 0.0, 52.0, 0.0, 10.0, 0));
    assert!(span[1] < -1.9 && span[4] > 109.9, "{span:?}");
    assert_eq!(drawn(&text), drawn(&bytes));
}

#[test]
fn spoiled_iges_and_parasolid_end_plainly() {
    let mut seed = 5u64;
    let mut next = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
    let all = [iges(true), include_bytes!("cylinder.x_t").to_vec(), include_bytes!("nested.x_t").to_vec(), include_bytes!("nested.x_b").to_vec()];
    for i in 0..400 {
        let mut b = all[i % 4].clone();
        for _ in 0..=next(4) {
            let at = next(b.len());
            match next(4) {
                0 => b[at] = next(256) as u8,
                1 => b[at] = b'0' + next(10) as u8,
                2 => { let to = (at + next(20)).min(b.len()); b.drain(at..to); if b.is_empty() { b.push(b' '); } }
                _ => { let to = (at + next(60)).min(b.len()); let part = b[at..to].to_vec(); let there = next(b.len()); b.splice(there..there, part); }
            }
        }
        let end = run(&[], &b).status;
        assert!(matches!(end.code(), Some(0 | 5 | 6)), "{i}: {end:?} {:?}", end.signal());
    }
}

fn bundle(all: &[(&str, &str)]) -> Vec<u8> {
    let mut b = (all.len() as u32).to_le_bytes().to_vec();
    for (path, text) in all { for part in [path, text] { b.extend((part.len() as u32).to_le_bytes()); b.extend(part.as_bytes()); } }
    b
}
const PLATE: &str = "properties(material: \"1008 cold rolled\")\nshared t = 4\nsketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (60, 40))\n}\nplate = extrude(s, t)\n";
const TWO: &str = "assembly\nbase = part(\"parts/plate.fg\", ground: true)\nlid = part(\"parts/plate.fg\", with: {t: 2}, at: pose(at: (0, 0, 20)))\n";

#[test]
fn a_document_is_built_and_drawn() {
    let o = run(&["fg"], &bundle(&[("parts/plate.fg", PLATE)]));
    assert!(o.status.success(), "{:?}: {}", o.status, String::from_utf8_lossy(&o.stdout));
    assert_eq!(&o.stdout[..12], b"CSHP\x01\0\0\0\x01\0\0\0");
    // an assembly and the part it names, twice: each by its name
    let o = run(&["fg"], &bundle(&[("two.fg", TWO), ("parts/plate.fg", PLATE)]));
    let said = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{:?}: {said}", o.status);
    for name in ["base", "lid"] { assert!(said.contains(name), "{name}"); }
    // and that part of its material's colour, once
    assert!(o.stdout.windows(9).any(|w| w == b"plate\x01\x8c\x8f\x93"), "{:?}", &o.stdout[..60]);
    // a part made in the shape of another body that stays, of its project's own material
    let cup = "sketch foot(on: xy) {\n  r = circle((0, 0), 20)\n}\nmould = extrude(foot, -10)\npart = thermoform(mould, t: 1, material: \"PETG\", tool: \"female\")\n";
    let o = run(&["fg"], &bundle(&[("cup.fg", cup)]));
    assert!(o.status.success(), "{:?}: {}", o.status, String::from_utf8_lossy(&o.stdout));
    // a project's own material: its colour, of a part alone and of one that is placed
    let (own, made) = ("[[material]]\nname = \"our orange\"\nfamily = \"aluminium\"\ndensity = 2700\ncolour = \"#E8742A\"\nsource = \"ours\"\n", PLATE.replace("1008 cold rolled", "our orange"));
    let o = run(&["fg"], &bundle(&[("two.fg", TWO), ("parts/plate.fg", &made), ("parts/materials/own.toml", own)]));
    assert!(o.stdout.windows(9).any(|w| w == b"plate\x01\xe8\x74\x2a"), "{}", String::from_utf8_lossy(&o.stdout[..100]));
    let o = run(&["fg"], &bundle(&[("parts/plate.fg", &made), ("parts/materials/own.toml", own)]));
    assert!(o.stdout.windows(4).any(|w| w == b"\x01\xe8\x74\x2a"), "{}", String::from_utf8_lossy(&o.stdout[..100]));
    // without that part it is said, and nothing is looked for elsewhere
    assert_eq!(run(&["fg"], &bundle(&[("two.fg", TWO)])).status.code(), Some(8));
    // one that doesn't build says where
    let o = run(&["fg"], &bundle(&[("bad.fg", "a = 1\nb = nothing_of_this_name(3)\n")]));
    assert_eq!(o.status.code(), Some(8));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("Line 2: "), "{}", String::from_utf8_lossy(&o.stdout));
    // and one that needs a table that is left out
    let o = run(&["fg"], &bundle(&[("shop.fg", "sketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (60, 40))\n}\nb = sheet(s, t: 0.063in, vendor: \"sendcutsend\", material: \"5052-H32 aluminum\")\n")]));
    assert_eq!(o.status.code(), Some(8));
    assert!(String::from_utf8_lossy(&o.stdout).contains("sendcutsend"), "{}", String::from_utf8_lossy(&o.stdout));
    // files it was not handed are not there, wherever they are said to be
    for path in ["../other.fg", "/etc/passwd", ""] { assert_eq!(run(&["fg"], &bundle(&[(path, PLATE)])).status.code(), Some(8), "{path}"); }
}

// what others measured or printed as a table is not handed on with the program
#[test]
fn the_numbers_for_cutting_are_left_out() {
    let all = std::fs::read(env!("CARGO_BIN_EXE_commonty-shapes")).unwrap();
    let has = |what: &[u8]| all.windows(what.len()).any(|w| w == what);
    assert!(has(b"\nname = \"1008 cold rolled\"\n"), "the materials are there");
    for not in ["iscar.com", "arxiv.org/abs/2209.04197", "\nmachining."] { assert!(!has(not.as_bytes()), "{not}"); }
}

// a file whose first shape is a curve on a surface, which has no units: its
// parts stand where they stood. One of a place that can't be read is left out
// and counted, and the others stand
#[test]
fn a_part_stands_in_its_place_or_nowhere() {
    let text = std::str::from_utf8(STAND).unwrap();
    // (first is the lowest number)
    let flat = "DATA;\n#1=(GEOMETRIC_REPRESENTATION_CONTEXT(2)PARAMETRIC_REPRESENTATION_CONTEXT()REPRESENTATION_CONTEXT('2D',''));\n#2=DEFINITIONAL_REPRESENTATION('',(#900017),#1);\n";
    let whole = run(&[], STAND);
    assert_eq!(run(&[], text.replace('#', "#9000").replacen("DATA;\n", flat, 1).as_bytes()).stdout, whole.stdout);
    let bad = |n: usize| ["#17,#25", "#21,#29", "#21,#33"].iter().take(n).fold(text.to_string(), |t, p| { assert!(t.contains(p)); t.replacen(p, "#1,#2", 1) });
    let left = |n: usize| { let o = run(&[], bad(n).as_bytes()).stdout; (u32::from_le_bytes(*o.last_chunk().unwrap()), String::from_utf8_lossy(&o).contains("Right post")) };
    assert_eq!((left(0), left(1), left(3)), ((0, true), (1, true), (2, false)));
}

// whatever is done to a file: an answer, or one of the ends its caller has
// words for, and never a call it may not make
#[test]
fn a_spoiled_document_ends_plainly() {
    let mut seed = 11u64;
    let mut next = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
    for i in 0..200 {
        let mut b = if i % 2 == 0 { PLATE } else { TWO }.as_bytes().to_vec();
        for _ in 0..=next(4) {
            let at = next(b.len());
            match next(3) {
                0 => b[at] = b' ' + next(95) as u8,
                1 => { let to = (at + next(20)).min(b.len()); b.drain(at..to); if b.is_empty() { b.push(b' '); } }
                _ => { let to = (at + next(60)).min(b.len()); let part = b[at..to].to_vec(); let there = next(b.len()); b.splice(there..there, part); }
            }
        }
        let text = String::from_utf8(b).unwrap();
        let end = run(&["fg"], &bundle(&[("two.fg", &text), ("parts/plate.fg", PLATE)])).status;
        assert!(matches!(end.code(), Some(0 | 5 | 6 | 8)), "{i}: {end:?} {:?}\n{text}", end.signal());
    }
}

#[test]
fn a_spoiled_file_ends_plainly() {
    let mut seed = 7u64;
    let mut next = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
    for i in 0..400 {
        let mut b = STAND.to_vec();
        for _ in 0..=next(6) {
            let at = next(b.len());
            match next(5) {
                0 => b[at] = next(256) as u8,
                1 => b.truncate(at.max(1)),
                2 => { let to = (at + next(400)).min(b.len()); let part = b[at..to].to_vec(); let there = next(b.len()); b.splice(there..there, part); }
                3 => { let to = (at + next(80)).min(b.len()); b.drain(at..to); if b.is_empty() { b.push(b' '); } }
                // another number, very often another thing's
                _ => if let Some(d) = b[at..].iter().position(u8::is_ascii_digit) { b[at + d] = b'0' + next(10) as u8; },
            }
        }
        let end = run(&[], &b).status;
        assert!(matches!(end.code(), Some(0 | 5 | 6)), "{i}: {end:?} {:?}", end.signal());
    }
}

#[cfg(feature = "probe")]
#[test]
fn it_can_do_nothing_else() {
    let tries = |what: &str| run(&[what], b"").status;
    for what in ["nothing", "threads"] { assert!(tries(what).success(), "{what}"); }
    for what in ["network", "socket", "home", "write", "program", "signal", "code", "fork", "memory"] {
        let end = tries(what);
        // refused, or ended by the system for asking
        assert!(end.code() == Some(1) || end.signal() == Some(libc::SIGSYS), "{what}: {end:?}");
    }
}

#[cfg(feature = "probe")]
#[test]
fn its_memory_and_its_time_end() {
    assert_eq!(run(&["too much memory"], b"").status.signal(), Some(libc::SIGABRT));
    assert!(matches!(run(&["time"], b"").status.signal(), Some(libc::SIGKILL | libc::SIGXCPU)));
}
