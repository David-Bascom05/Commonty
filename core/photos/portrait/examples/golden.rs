use commonty_photos_portrait::net::Net;
fn main() {
    let f = |p: String| -> Vec<f32> { std::fs::read(p).unwrap().chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect() };
    let a: Vec<String> = std::env::args().skip(1).collect();
    for m in &a[1..] {
        let n = std::path::Path::new(m).file_stem().unwrap().to_str().unwrap();
        let net = match Net::read(&std::fs::read(m).unwrap()) { Ok(n) => n, Err(e) => { println!("{n}: {e}"); continue } };
        let x = f(format!("{}/{n}.in", a[0]));
        net.run(&x).unwrap();
        let t = std::time::Instant::now();
        let out = net.run(&x).unwrap();
        let t = t.elapsed();
        for (i, o) in out.iter().enumerate() {
            let g = f(format!("{}/{n}.out{i}", a[0]));
            let big = g.iter().fold(0f32, |a, b| a.max(b.abs()));
            let d = g.iter().zip(o).fold(0f32, |a, (x, y)| a.max((x - y).abs()));
            println!("{n} out{i} len {} {} largest {big:.3} off by {d:.6} in {t:?}", g.len(), o.len());
        }
    }
}
