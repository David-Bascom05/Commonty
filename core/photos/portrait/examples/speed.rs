//! How long each network takes: the middle of nine runs, after one to warm up.
//! speed <folder with the four files>
use commonty_photos_portrait::{find::Models, models::ALL, run::Model};
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let f: Vec<Vec<u8>> = ALL.iter().map(|m| std::fs::read(dir.join(m.name)).expect(m.name)).collect();
    let began = std::time::Instant::now();
    let m = Models::read([&f[0], &f[1], &f[2], &f[3]]).expect("the models");
    println!("read in {:?}", began.elapsed());
    for (name, net) in [("faces", &m.faces), ("near", &m.near), ("points", &m.points), ("parts", &m.parts), ("bodies", &m.bodies), ("joints", &m.joints)] as [(&str, &Model); 6] {
        let x = vec![0.5; net.input().iter().product()];
        let mut t: Vec<_> = (0..10).map(|_| { let t = std::time::Instant::now(); net.run(&x).expect(name); t.elapsed() }).skip(1).collect();
        t.sort();
        println!("{name:<8} {:?}", t[4]);
    }
}
