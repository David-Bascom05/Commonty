//! What is found in pictures, drawn on them, to be looked at:
//! look <models folder> <out folder> <picture>...
//! What was found is written beside them, as an edit keeps it.
use commonty_photos_core::found::*;
use commonty_photos_portrait::{find::*, models};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let f: Vec<Vec<u8>> = models::ALL.iter().map(|m| std::fs::read(format!("{}/{}", a[0], m.name)).unwrap()).collect();
    let m = Models::read([&f[0], &f[1], &f[2], &f[3]]).unwrap();
    for p in &a[2..] {
        let img = image::open(p).unwrap();
        let img = if img.width().max(img.height()) > LOOK { img.resize(LOOK, LOOK, image::imageops::FilterType::Triangle) } else { img }.into_rgb8();
        let (w, h) = img.dimensions();
        let t = std::time::Instant::now();
        let found = m.find(&Seen { w: w as usize, h: h as usize, rgb: img.as_raw() }).unwrap();
        let t = t.elapsed();
        found.check().unwrap();
        let name = std::path::Path::new(p).file_stem().unwrap().to_string_lossy().to_string();
        println!("{name} {w}x{h} {} people, {} faces, {} bodies, {t:?}, {} bytes kept", found.people.len(), found.people.iter().filter(|p| p.face.is_some()).count(), found.people.iter().filter(|p| p.body.is_some()).count(), serde_json::to_string(&found).unwrap().len());
        std::fs::write(format!("{}/{name}.json", a[1]), serde_json::to_string(&found).unwrap()).unwrap();
        // the same picture mirrored: how far its points are from these, a part of the eyes' distance,
        // and the skin's own colour
        let flip = image::imageops::flip_horizontal(&img);
        let other = m.find(&Seen { w: w as usize, h: h as usize, rgb: flip.as_raw() }).unwrap();
        for f in found.people.iter().filter_map(|p| p.face.as_ref()) {
            let px = |p: &At| (p.x * w as f32, p.y * h as f32);
            let eye = { let (a, b) = (px(&f.at[468]), px(&f.at[473])); (a.0 - b.0).hypot(a.1 - b.1) };
            // points on the middle line and the eyes' corners, and who each is in a mirror
            let pairs = [(1, 1), (152, 152), (10, 10), (0, 0), (17, 17), (33, 263), (133, 362), (61, 291), (234, 454), (468, 473), (105, 334), (172, 397)];
            let off = other.people.iter().filter_map(|p| p.face.as_ref()).map(|g| pairs.iter().flat_map(|&(a, b)| [(a, b), (b, a)]).map(|(a, b)| { let (p, q) = (px(&f.at[a]), px(&g.at[b])); (p.0 - (w as f32 - q.0)).hypot(p.1 - q.1) }).sum::<f32>() / 24.0 / eye).fold(f32::MAX, f32::min);
            let mut skin: Vec<[u8; 3]> = [50, 280, 205, 425, 101, 330].iter().flat_map(|&i| { let p = px(&f.at[i]); let r = (eye * 0.05).max(1.0) as i32; (-r..=r).flat_map(move |dy| (-r..=r).map(move |dx| (p.0 as i32 + dx, p.1 as i32 + dy))) }).filter(|p| p.0 >= 0 && p.1 >= 0 && p.0 < w as i32 && p.1 < h as i32).map(|p| img.get_pixel(p.0 as u32, p.1 as u32).0).collect();
            skin.sort_by_key(|c| c.iter().map(|&v| u32::from(v)).sum::<u32>());
            let c = skin.get(skin.len() / 2).copied().unwrap_or_default();
            // how much of the middle of the face is called skin
            let (fa, bo, asp) = (f.round.part(Part::Face), f.round.part(Part::Body), h as f32 / w as f32);
            let call: f32 = (0..468).map(|i| { let q = f.round.within(At { x: f.at[1].x + (f.at[i].x - f.at[1].x) * 0.85, y: f.at[1].y + (f.at[i].y - f.at[1].y) * 0.85 }, asp); let k = (q.y.clamp(0.0, 0.99) * f.round.side as f32) as usize * f.round.side + (q.x.clamp(0.0, 0.99) * f.round.side as f32) as usize; (fa[k] + bo[k]).min(1.0) }).sum::<f32>() / 468.0;
            println!("  face eyes {eye:.0} mirror {:.4} skin {} {} {} called {call:.2}", if off == f32::MAX { 9.0 } else { off }, c[0], c[1], c[2]);
        }
        let mut out = img.clone();
        let aspect = h as f32 / w as f32;
        for person in &found.people {
            for area in [person.face.as_ref().map(|f| &f.round), person.body.as_ref().map(|b| &b.round)].into_iter().flatten().take(1) {
                for (part, col) in [(Part::Hair, [255u8, 0, 200]), (Part::Body, [255, 200, 0]), (Part::Face, [0, 200, 255]), (Part::Clothes, [0, 90, 255]), (Part::Other, [0, 255, 0])] {
                    let v = area.part(part);
                    for (x, y, px) in out.enumerate_pixels_mut() {
                        let q = area.within(At { x: x as f32 / w as f32, y: y as f32 / h as f32 }, aspect);
                        if !(0.0..1.0).contains(&q.x) || !(0.0..1.0).contains(&q.y) { continue; }
                        let k = v[(q.y * area.side as f32) as usize * area.side + (q.x * area.side as f32) as usize] * 0.45;
                        for c in 0..3 { px[c] = (f32::from(px[c]) * (1.0 - k) + f32::from(col[c]) * k) as u8; }
                    }
                }
            }
            let mut dot = |p: &At, r: i32, col: [u8; 3]| for dy in -r..=r { for dx in -r..=r { let (x, y) = ((p.x * w as f32) as i32 + dx, (p.y * h as f32) as i32 + dy); if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 { out.put_pixel(x as u32, y as u32, image::Rgb(col)); } } };
            if let Some(f) = &person.face { f.at.iter().enumerate().for_each(|(i, p)| dot(p, 0, if i >= 468 { [255, 0, 0] } else { [255, 255, 255] })); }
            if let Some(b) = &person.body { b.at.iter().zip(&b.seen).for_each(|(p, s)| dot(p, 4, if *s > 0.5 { [0, 255, 0] } else { [255, 0, 0] })); }
        }
        image::DynamicImage::ImageRgb8(out).resize(700, 700, image::imageops::FilterType::Triangle).into_rgb8().save(format!("{}/{name}.jpg", a[1])).unwrap();
    }
}
