//! A page's QR picture read (extension.md): every size and error level of our
//! own drawing (the app's sign-in code is drawn by the same), pictures by
//! other programs, and hostile ones, which end soon and never panic
use commonty_passwords::qr::{read, Picture, MOST};
use qrcode::{Color, EcLevel, QrCode, Version};
use std::time::{Duration, Instant};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

struct Drawn {
    side: usize,
    bits: Vec<u8>,
}

impl Drawn {
    // `dark` for each module, `size` dots a module, with a rim, or light on dark
    fn new(modules: usize, dark: &dyn Fn(usize, usize) -> bool, size: f32, rim: usize, turned: bool) -> Drawn {
        let side = ((modules + 2 * rim) as f32 * size).round() as usize;
        let mut d = Drawn { side, bits: vec![0; side.div_ceil(8) * side] };
        for y in 0..side {
            for x in 0..side {
                let of = |v: usize| (((v as f32 + 0.5) / size) as usize).checked_sub(rim).filter(|m| *m < modules);
                if of(x).zip(of(y)).is_some_and(|(x, y)| dark(x, y)) != turned {
                    d.turn(x, y);
                }
            }
        }
        d
    }
    fn turn(&mut self, x: usize, y: usize) {
        self.bits[y * self.side.div_ceil(8) + x / 8] ^= 128 >> (x % 8);
    }
    fn read(&self) -> Option<String> {
        read(&Picture::new(self.side, self.side, &self.bits)?).map(|s| s.to_string())
    }
}

fn drawn(q: &QrCode, size: f32, rim: usize, turned: bool) -> Drawn {
    let (n, c) = (q.width(), q.to_colors());
    Drawn::new(n, &|x, y| c[y * n + x] == Color::Dark, size, rim, turned)
}

const LEVELS: [EcLevel; 4] = [EcLevel::L, EcLevel::M, EcLevel::Q, EcLevel::H];

fn every(versions: impl Iterator<Item = i16>) {
    for v in versions {
        for level in LEVELS {
            // as many words as go in
            let (mut n, mut made) = (2953, None);
            while made.is_none() {
                let words: String = (0..n).map(|i| char::from(b"aZ9/:?=&otp"[(i * 7 + i / 11) % 11])).collect();
                made = QrCode::with_version(words.as_bytes(), Version::Normal(v), level).ok().map(|q| (q, words));
                n -= (n / 60).max(1);
            }
            let (q, words) = made.unwrap();
            for size in [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.5] {
                if (q.width() + 8) as f32 * size > MOST as f32 {
                    continue;
                }
                for (rim, turned) in [(4, false), (0, false), (4, true)] {
                    assert_eq!(drawn(&q, size, rim, turned).read().as_deref(), Some(&*words), "version {v} {level:?}, {size} dots, rim {rim}, light on dark: {turned}");
                }
            }
        }
    }
}

// side by side: each a part of the forty sizes
#[test]
fn our_own_drawing_is_read_at_small_sizes() {
    every(1..=16);
}
#[test]
fn our_own_drawing_is_read_at_middle_sizes() {
    every(17..=29);
}
#[test]
fn our_own_drawing_is_read_at_large_sizes() {
    every(30..=40);
}

#[test]
fn other_programs_pictures_are_read() {
    let mut n = 0;
    for l in include_str!("qr/others.txt").lines().filter(|l| !l.starts_with('#')) {
        let v: Vec<&str> = l.split('\t').collect();
        let side: usize = v[1].parse().unwrap();
        let bits: Vec<u8> = (0..v[3].len() / 2).map(|i| u8::from_str_radix(&v[3][2 * i..2 * i + 2], 16).unwrap()).collect();
        for size in [1.0, 2.0, 3.7] {
            let d = Drawn::new(side, &|x, y| bits[y * side.div_ceil(8) + x / 8] >> (7 - x % 8) & 1 == 1, size, 4, false);
            assert_eq!(d.read().as_deref(), Some(v[2]), "{} at {size}", v[0]);
        }
        n += 1;
    }
    assert!(n > 25, "{n}");
}

const WORDS: &str = "otpauth://totp/Shop:ana?secret=GEZDGNBVGY3TQOJQ&issuer=Shop";

// spoiled modules are put right, or nothing is read: never other words
#[test]
fn a_damaged_picture_is_read_right_or_not_at_all() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for level in LEVELS {
        let q = QrCode::with_error_correction_level(WORDS, level).unwrap();
        let mut right = 0;
        for spoiled in 0..240 {
            let mut d = drawn(&q, 1.0, 4, false);
            for _ in 0..spoiled {
                let (x, y) = (4 + r.below(q.width()), 4 + r.below(q.width()));
                d.turn(x, y);
            }
            match d.read() {
                Some(w) => {
                    assert_eq!(w, WORDS, "{level:?}, {spoiled} spoiled");
                    right += 1;
                }
                None => assert!(spoiled > 0),
            }
        }
        assert!(right > 1 || level == EcLevel::L, "{level:?} {right}");
    }
}

#[test]
fn only_a_picture_with_all_its_dots_and_no_more_is_looked_at() {
    for (w, h, n) in [(0, 0, 0), (20, 21, 63), (21, 20, 60), (21, 21, 62), (21, 21, 64), (MOST + 1, 21, 21 * 129), (21, MOST + 1, 3 * (MOST + 1)), (usize::MAX, usize::MAX, 9)] {
        assert!(Picture::new(w, h, &vec![0; n]).is_none(), "{w} {h} {n}");
    }
    assert!(Picture::new(MOST, 21, &vec![0; 21 * 128]).is_some_and(|p| read(&p).is_none()));
}

// noise, plain dots, pictures full of corners, and good ones spoiled at random:
// each of the largest ends soon, whatever it is
#[test]
fn hostile_pictures_end_soon() {
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    let most = |what: &str, wide: usize, high: usize, bits: &[u8]| {
        let t = Instant::now();
        let _ = read(&Picture::new(wide, high, bits).unwrap());
        assert!(t.elapsed() < Duration::from_secs(5), "{what}: {:?}", t.elapsed());
    };
    let all = MOST * MOST / 8;
    for fill in [0x00, 0xff, 0xaa, 0xcc, 0xb7] {
        most("one byte", MOST, MOST, &vec![fill; all]);
    }
    for thin in 0..12 {
        let bits: Vec<u8> = (0..all).map(|_| (0..thin % 4).fold(r.next() as u8, |b, _| b & r.next() as u8)).collect();
        most("noise", MOST, MOST, &bits);
    }
    for size in 1..=6 {
        let step = 8 * size + r.below(3);
        let d = Drawn::new(MOST, &|x, y| {
            let (x, y) = (x % step / size, y % step / size);
            x < 7 && y < 7 && (x == 0 || x == 6 || y == 0 || y == 6 || ((2..5).contains(&x) && (2..5).contains(&y)))
        }, 1.0, 0, false);
        most("corners", MOST, MOST, &d.bits);
    }
    // three true corners and dotted lines, and anything between them
    for v in [1, 2, 6, 7, 14, 40] {
        for _ in 0..60 {
            let q = QrCode::with_version(b"A", Version::Normal(v), LEVELS[r.below(4)]).unwrap();
            let n = q.width();
            let mut d = drawn(&q, 1.0, 0, false);
            for _ in 0..r.below(n * n) {
                let (x, y) = (r.below(n), r.below(n));
                if x != 6 && y != 6 && !(x < 8 && (y < 8 || y > n - 9)) && !(y < 8 && x > n - 9) {
                    d.turn(x, y);
                }
            }
            most("between the corners", n, n, &d.bits);
        }
    }
    for _ in 0..400 {
        let (w, h) = (21 + r.below(60), 21 + r.below(60));
        let bits: Vec<u8> = (0..w.div_ceil(8) * h).map(|_| r.next() as u8).collect();
        most("small", w, h, &bits);
    }
}
