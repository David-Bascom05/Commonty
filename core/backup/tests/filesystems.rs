// Used-block maps on real filesystems, made by their own mkfs tools on image
// files (no loop devices, nothing mounted): the map must equal the tool's own
// account, and an image restored onto a second file must pass the
// filesystem's check and equal the first over every used block.
//
// The tools come from nixpkgs (dosfstools, e2fsprogs, ntfs3g, xfsprogs,
// btrfs-progs, cryptsetup). Without them these tests say so and pass, so a
// bare `cargo test` stays hermetic; the Nix check puts them on PATH and sets
// COMMONTY_BACKUP_TOOLS=require, so in CI a missing tool fails instead.

use commonty_backup::bytes::{FileDev, RangeSet, ReadAt};
use commonty_backup::check::{completeness, Expect};
use commonty_backup::image::{read_back, read_image_file, restore_volume, write_streams, FileMap, VolumeImage};
use commonty_backup::snapshot::{BackupKind, Snapshot};
use commonty_backup::store::MemStore;
use commonty_backup::tree::{Entry, Kind};
use commonty_backup::usedmap::{self, FsKind, Opener};
use std::path::{Path, PathBuf};
use std::process::Command;

const TOOLS_HINT: &str = "nix shell nixpkgs#dosfstools nixpkgs#e2fsprogs nixpkgs#ntfs3g nixpkgs#xfsprogs nixpkgs#btrfs-progs nixpkgs#cryptsetup nixpkgs#util-linux -c cargo test -p commonty-backup";

fn on_path(t: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(t).is_file()))
}

fn need(tools: &[&str]) -> bool {
    let missing: Vec<&str> = tools.iter().copied().filter(|t| !on_path(t)).collect();
    if missing.is_empty() {
        return true;
    }
    if std::env::var("COMMONTY_BACKUP_TOOLS").as_deref() == Ok("require") {
        panic!("missing {missing:?}, which the check must have");
    }
    eprintln!("skipped: {missing:?} not found; run under `{TOOLS_HINT}`");
    false
}

fn run(cmd: &str, args: &[&str]) -> String {
    let out = Command::new(cmd).args(args).output().unwrap_or_else(|e| panic!("{cmd}: {e}"));
    assert!(out.status.success(), "{cmd} {args:?} failed:\n{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn run_bytes(cmd: &str, args: &[&str]) -> Vec<u8> {
    let out = Command::new(cmd).args(args).output().unwrap();
    assert!(out.status.success(), "{cmd} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

fn tmp() -> tempfile::TempDir {
    // beside the build, not in a memory-backed /tmp
    let base = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}

fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

// the files every filesystem is filled with
fn source(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let files = vec![
        ("big.bin".to_string(), noise(300_000, 1)),
        ("small.txt".to_string(), b"hello\n".to_vec()),
        ("sub/mid.bin".to_string(), noise(100_000, 2)),
        ("sub/deeper/zeros.bin".to_string(), vec![0u8; 70_000]),
    ];
    for (p, d) in &files {
        let p = dir.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, d).unwrap();
    }
    files
}

fn empty_file(p: &Path, size: u64) {
    std::fs::File::create(p).unwrap().set_len(size).unwrap();
}

// image the volume, check it, restore it onto a fresh file, read it back,
// and compare every used block
fn image_and_restore(img: &Path, files: &[FileMap]) -> (PathBuf, usedmap::UsedMap, VolumeImage, MemStore) {
    let dev = FileDev::open(img).unwrap();
    let map = usedmap::used_map(&dev).unwrap();
    let mut store = MemStore::new([7; 32]);
    let st = write_streams(&mut store, "s", &dev, &map, files, &[]).unwrap();
    let mut vol = VolumeImage::empty(map.fs, dev.size());
    vol.used = map.used.total();
    vol.streams = st.streams;
    vol.extents = st.extents;
    vol.index = st.index;
    vol.dropped = st.dropped;
    let mut snap = Snapshot::new("pc", "t", BackupKind::Computer);
    snap.volumes.push(vol.clone());
    completeness(&store, &snap, &Expect { volumes: vec![map.used.clone()], ..Default::default() }).unwrap();
    let out = img.with_extension("restored");
    empty_file(&out, dev.size());
    let mut w = FileDev::open_rw(&out).unwrap();
    let written = restore_volume(&store, &vol, &mut w).unwrap();
    let mut all = map.used.clone();
    all.union(&map.zeros);
    assert_eq!(written, all);
    let r = FileDev::open(&out).unwrap();
    assert!(read_back(&store, &vol, &r).unwrap().is_empty());
    for (a, b) in map.used.iter() {
        let mut at = a;
        while at < b {
            let n = (b - at).min(1 << 20) as usize;
            assert_eq!(dev.read_vec(at, n).unwrap(), r.read_vec(at, n).unwrap(), "used block at {at} differs");
            at += n as u64;
        }
    }
    (out, map, vol, store)
}

fn ranges_total(r: &RangeSet, start: u64, end: u64) -> u64 {
    r.intersect(start, end).total()
}

// dumpe2fs's free ranges, as block numbers
fn dumpe2fs_free(img: &Path) -> (u64, Vec<(u64, u64)>) {
    let out = run("dumpe2fs", &[img.to_str().unwrap()]);
    let bs: u64 = out.lines().find_map(|l| l.strip_prefix("Block size:")).unwrap().trim().parse().unwrap();
    let mut free = Vec::new();
    for l in out.lines().filter_map(|l| l.trim().strip_prefix("Free blocks:")) {
        for r in l.split(',').map(str::trim).filter(|r| !r.is_empty()) {
            let (a, b) = r.split_once('-').unwrap_or((r, r));
            free.push((a.parse::<u64>().unwrap(), b.parse::<u64>().unwrap() + 1));
        }
    }
    (bs, free)
}

// the walk: debugfs's stat lists each file's blocks as (logical):physical
// ranges, the indirect blocks of ext2/3 files marked apart
fn ext_files(img: &Path, files: &[(String, Vec<u8>)], bs: u64) -> Vec<FileMap> {
    let range = |r: &str| -> (u64, u64) {
        let (a, b) = r.split_once('-').unwrap_or((r, r));
        (a.trim().parse().unwrap(), b.trim().parse().unwrap())
    };
    files
        .iter()
        .map(|(p, d)| {
            let stat = run("debugfs", &["-R", &format!("stat /{p}"), img.to_str().unwrap()]);
            let mut extents: Vec<(u64, u64, u64)> = Vec::new();
            let list = stat.split_once("EXTENTS:").or_else(|| stat.split_once("BLOCKS:")).map(|x| x.1).unwrap_or("");
            for item in list.split(',').map(str::trim).filter(|i| i.starts_with('(')) {
                let Some((lr, pr)) = item[1..].split_once("):") else { continue };
                if lr.contains("IND") || lr.starts_with("ETB") {
                    continue;
                }
                let (l0, l1) = range(lr);
                let (p0, _) = range(pr.split_whitespace().next().unwrap());
                extents.push((l0 * bs, p0 * bs, (l1 - l0 + 1) * bs));
            }
            let mut e = Entry::new(p.rsplit('/').next().unwrap().as_bytes(), Kind::File);
            e.size = d.len() as u64;
            FileMap { path: p.split('/').map(|c| c.as_bytes().to_vec()).collect(), entry: e, extents }
        })
        .collect()
}

fn check_ext(mkfs: &str, extra: &[&str], size: u64, want: FsKind) {
    if !need(&[mkfs, "dumpe2fs", "e2fsck", "debugfs"]) {
        return;
    }
    let dir = tmp();
    let src = dir.path().join("src");
    let files = source(&src);
    let img = dir.path().join("fs.img");
    empty_file(&img, size);
    let mut args = vec!["-q", "-F", "-d", src.to_str().unwrap()];
    args.extend_from_slice(extra);
    args.push(img.to_str().unwrap());
    run(mkfs, &args);
    let (bs, free) = dumpe2fs_free(&img);
    let dev = FileDev::open(&img).unwrap();
    let map = usedmap::used_map(&dev).unwrap();
    assert_eq!(map.fs, want);
    let sb = commonty_backup::usedmap::ext::read_super(&dev).unwrap();
    // used = every block of the filesystem but the ones dumpe2fs calls free
    let mut want_used = RangeSet::from_ranges([(0, sb.blocks * bs)]);
    for (a, b) in &free {
        want_used.remove(a * bs, b * bs);
    }
    assert_eq!(map.used, want_used, "{mkfs} {extra:?}: our map differs from dumpe2fs");
    let fm = ext_files(&img, &files, bs);
    let (out, _, vol, store) = image_and_restore(&img, &fm);
    run("e2fsck", &["-fn", out.to_str().unwrap()]);
    for (p, d) in &files {
        assert_eq!(&run_bytes("debugfs", &["-R", &format!("cat /{p}"), out.to_str().unwrap()]), d, "{p}");
    }
    // single files from the image's index alone
    let mut n = 0;
    commonty_backup::tree::walk(&store, vol.index.as_ref().unwrap(), &mut |path, e| {
        if e.kind == Kind::File {
            let want = &files.iter().find(|(p, _)| p.as_bytes() == path.join(&b'/').as_slice()).unwrap().1;
            let mut got = Vec::new();
            read_image_file(&store, &vol, e, &mut got).unwrap();
            assert_eq!(&got, want);
            n += 1;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(n, files.len());
}

#[test]
fn ext4_small_blocks() {
    check_ext("mkfs.ext4", &[], 16 << 20, FsKind::Ext(4));
}

#[test]
fn ext4_uninit_groups_and_flex_bg() {
    // many groups, most never written: BLOCK_UNINIT, with flex_bg's metadata in group 0
    check_ext("mkfs.ext4", &["-b", "4096", "-g", "2048", "-N", "256"], 64 << 20, FsKind::Ext(4));
}

#[test]
fn ext4_meta_bg() {
    check_ext("mkfs.ext4", &["-b", "1024", "-g", "1024", "-O", "meta_bg,^resize_inode"], 24 << 20, FsKind::Ext(4));
}

#[test]
fn ext3_and_ext2() {
    check_ext("mkfs.ext3", &[], 16 << 20, FsKind::Ext(3));
    check_ext("mkfs.ext2", &["-b", "4096"], 16 << 20, FsKind::Ext(2));
}

// FAT: mkfs.vfat cannot fill a filesystem, so one file is written by hand,
// as an OS would: its cluster chain in every FAT, its data, its root entry
fn fat_add_file(img: &Path, data: &[u8]) {
    let mut d = std::fs::read(img).unwrap();
    let g = commonty_backup::usedmap::fat::geometry(&d[..512]).unwrap();
    let fat_at = (g.reserved * g.bps) as usize;
    let fat_len = (g.fat_sectors * g.bps) as usize;
    let cb = g.cluster_bytes() as usize;
    let need = data.len().div_ceil(cb);
    let mut free = Vec::new();
    let mut n = 3;
    while free.len() < need {
        if commonty_backup::usedmap::fat::entry(&d[fat_at..fat_at + fat_len], g.bits, n) == 0 {
            free.push(n);
        }
        n += 2; // fragmented on purpose
    }
    let eoc = match g.bits {
        12 => 0xfff,
        16 => 0xffff,
        _ => 0x0fff_ffff,
    };
    for copy in 0..g.fats as usize {
        let fat = &mut d[fat_at + copy * fat_len..fat_at + (copy + 1) * fat_len];
        for (i, &c) in free.iter().enumerate() {
            let v = free.get(i + 1).map(|&x| x as u32).unwrap_or(eoc);
            match g.bits {
                12 => {
                    let o = (c + c / 2) as usize;
                    if c % 2 == 0 {
                        fat[o] = v as u8;
                        fat[o + 1] = (fat[o + 1] & 0xf0) | ((v >> 8) as u8 & 0x0f);
                    } else {
                        fat[o] = (fat[o] & 0x0f) | ((v << 4) as u8 & 0xf0);
                        fat[o + 1] = (v >> 4) as u8;
                    }
                }
                16 => fat[c as usize * 2..c as usize * 2 + 2].copy_from_slice(&(v as u16).to_le_bytes()),
                _ => fat[c as usize * 4..c as usize * 4 + 4].copy_from_slice(&v.to_le_bytes()),
            }
        }
    }
    let data_start = g.data_start() as usize;
    for (i, &c) in free.iter().enumerate() {
        let part = &data[i * cb..((i + 1) * cb).min(data.len())];
        let at = data_start + (c as usize - 2) * cb;
        d[at..at + part.len()].copy_from_slice(part);
    }
    let root = if g.bits == 32 {
        let rc = u32::from_le_bytes(d[44..48].try_into().unwrap()) as usize;
        data_start + (rc - 2) * cb
    } else {
        fat_at + g.fats as usize * fat_len
    };
    let mut e = [0u8; 32];
    e[..11].copy_from_slice(b"BIG     BIN");
    e[11] = 0x20;
    e[20..22].copy_from_slice(&((free[0] >> 16) as u16).to_le_bytes());
    e[26..28].copy_from_slice(&(free[0] as u16).to_le_bytes());
    e[28..32].copy_from_slice(&(data.len() as u32).to_le_bytes());
    let slot = (0..).map(|i| root + i * 32).find(|&o| d[o] == 0).unwrap();
    d[slot..slot + 32].copy_from_slice(&e);
    if g.bits == 32 {
        // the free-cluster hint in FSInfo
        let fsi = u16::from_le_bytes([d[48], d[49]]) as usize * g.bps as usize;
        let count = u32::from_le_bytes(d[fsi + 488..fsi + 492].try_into().unwrap());
        if count != u32::MAX {
            d[fsi + 488..fsi + 492].copy_from_slice(&(count - need as u32).to_le_bytes());
        }
    }
    std::fs::write(img, d).unwrap();
}

fn check_fat(bits: &str, size: u64, extra: &[&str]) {
    if !need(&["mkfs.vfat", "fsck.fat"]) {
        return;
    }
    let dir = tmp();
    let img = dir.path().join("fat.img");
    empty_file(&img, size);
    let mut args = vec!["-F", bits];
    args.extend_from_slice(extra);
    args.push(img.to_str().unwrap());
    run("mkfs.vfat", &args);
    fat_add_file(&img, &noise(50_000, 3));
    let report = run("fsck.fat", &["-n", "-v", img.to_str().unwrap()]);
    let line = report.lines().last().unwrap();
    let used_clusters: u64 = line.rsplit(", ").next().unwrap().split('/').next().unwrap().parse().unwrap();
    let dev = FileDev::open(&img).unwrap();
    let map = usedmap::used_map(&dev).unwrap();
    assert_eq!(map.fs, FsKind::Fat(bits.parse().unwrap()));
    let g = commonty_backup::usedmap::fat::geometry(&dev.read_vec(0, 512).unwrap()).unwrap();
    let ours = ranges_total(&map.used, g.data_start(), g.data_start() + g.clusters * g.cluster_bytes()) / g.cluster_bytes();
    assert_eq!(ours, used_clusters, "FAT{bits}: {line}");
    let (out, _, _, _) = image_and_restore(&img, &[]);
    run("fsck.fat", &["-n", out.to_str().unwrap()]);
}

#[test]
fn fat12_16_32() {
    check_fat("12", 2 << 20, &[]);
    check_fat("16", 32 << 20, &[]);
    check_fat("32", 40 << 20, &[]);
}

#[test]
fn ntfs() {
    if !need(&["mkntfs", "ntfscp", "ntfsinfo", "ntfsfix", "ntfscat"]) {
        return;
    }
    let dir = tmp();
    let src = dir.path().join("src");
    let files = source(&src);
    let img = dir.path().join("ntfs.img");
    empty_file(&img, 24 << 20);
    run("mkntfs", &["-q", "-F", "-f", "-L", "Windows", img.to_str().unwrap()]);
    for (p, _) in files.iter().filter(|(p, _)| !p.contains('/')) {
        run("ntfscp", &["-f", img.to_str().unwrap(), src.join(p).to_str().unwrap(), p]);
    }
    let info = run("ntfsinfo", &["-m", "-f", img.to_str().unwrap()]);
    let free: u64 = info.lines().find_map(|l| l.trim().strip_prefix("Free Clusters:")).unwrap().split_whitespace().next().unwrap().parse().unwrap();
    let dev = FileDev::open(&img).unwrap();
    assert_eq!(usedmap::ntfs::free_clusters(&dev).unwrap(), free);
    let map = usedmap::used_map(&dev).unwrap();
    assert_eq!(map.fs, FsKind::Ntfs);
    assert_eq!(map.label, "Windows");
    let (out, _, _, _) = image_and_restore(&img, &[]);
    run("ntfsfix", &["-n", out.to_str().unwrap()]);
    for (p, d) in files.iter().filter(|(p, _)| !p.contains('/')) {
        assert_eq!(&run_bytes("ntfscat", &["-f", out.to_str().unwrap(), p]), d);
    }
}

#[test]
fn xfs() {
    if !need(&["mkfs.xfs", "xfs_db", "xfs_repair"]) {
        return;
    }
    let dir = tmp();
    let src = dir.path().join("src");
    let files = source(&src);
    let proto = dir.path().join("proto");
    let mut p = String::from("boot\n0 0\nd--755 0 0\n");
    for (name, _) in files.iter().filter(|(n, _)| !n.contains('/')) {
        p += &format!("{name} ---644 0 0 {}\n", src.join(name).display());
    }
    p += "$\n";
    std::fs::write(&proto, p).unwrap();
    let img = dir.path().join("xfs.img");
    empty_file(&img, 300 << 20);
    run("mkfs.xfs", &["-q", "-f", "-L", "data", "-p", proto.to_str().unwrap(), img.to_str().unwrap()]);
    let out = run("xfs_db", &["-r", "-c", "freesp -d", img.to_str().unwrap()]);
    let dev = FileDev::open(&img).unwrap();
    let sb = usedmap::xfs::read_super(&dev).unwrap();
    let mut want: Vec<(u64, u64)> = out
        .lines()
        .filter_map(|l| {
            let v: Vec<u64> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            (v.len() == 3).then(|| (v[0] * sb.agblocks + v[1], v[2]))
        })
        .collect();
    let mut ours: Vec<(u64, u64)> = (0..sb.agcount).flat_map(|ag| usedmap::xfs::free_extents(&dev, &sb, ag).unwrap().into_iter().map(move |(s, l)| (ag * sb.agblocks + s, l))).collect();
    // `freesp` also lists each block of an AG's free list (the AGFL) as a free block of its own, which
    // the free-space btree does not hold, whether mkfs filled that list depends on the xfsprogs: those
    // blocks are kept as used, so what is compared is `freesp` without them, and every one of them must
    // have been there to leave out
    let agfl: std::collections::BTreeSet<u64> = (0..sb.agcount).flat_map(|ag| usedmap::xfs::agfl_blocks(&dev, &sb, ag).unwrap().into_iter().map(move |b| ag * sb.agblocks + b)).collect();
    let listed: Vec<(u64, u64)> = want.iter().copied().filter(|&(s, l)| l == 1 && agfl.contains(&s)).collect();
    assert!(listed.len() <= agfl.len());
    want.retain(|w| !listed.contains(w));
    want.sort();
    ours.sort();
    assert_eq!(ours, want);
    let map = usedmap::used_map(&dev).unwrap();
    assert_eq!(map.label, "data");
    assert_eq!(map.used.total() / sb.block, sb.dblocks - want.iter().map(|w| w.1).sum::<u64>());
    // and the free-list blocks are used, never lost
    for b in &agfl {
        assert!(map.used.contains_range(b * sb.block, (b + 1) * sb.block), "free-list block {b} is kept as used");
    }
    let (restored, _, _, _) = image_and_restore(&img, &[]);
    run("xfs_repair", &["-n", "-f", restored.to_str().unwrap()]);
}

#[test]
fn btrfs() {
    if !need(&["mkfs.btrfs", "btrfs"]) {
        return;
    }
    let dir = tmp();
    let src = dir.path().join("src");
    let files = source(&src);
    let img = dir.path().join("btrfs.img");
    empty_file(&img, 128 << 20);
    run("mkfs.btrfs", &["-q", "-f", "-L", "home", "--rootdir", src.to_str().unwrap(), img.to_str().unwrap()]);
    let dump = run("btrfs", &["inspect-internal", "dump-tree", "-t", "dev", img.to_str().unwrap()]);
    let mut want = Vec::new();
    let mut start = None;
    for l in dump.lines() {
        if let Some(rest) = l.trim().strip_prefix("item ") {
            start = rest.split_once("DEV_EXTENT ").map(|(_, r)| r.split(')').next().unwrap().parse::<u64>().unwrap());
        }
        if let (Some(s), Some(len)) = (start, l.split("length ").nth(1)) {
            want.push((s, len.trim().parse::<u64>().unwrap()));
            start = None;
        }
    }
    let dev = FileDev::open(&img).unwrap();
    let mut ours = usedmap::btrfs::dev_extents(&dev).unwrap();
    ours.sort();
    want.sort();
    assert!(!want.is_empty());
    assert_eq!(ours, want);
    // FIEMAP's logical addresses through the chunk map, as the chunk tree says
    let chunks = run("btrfs", &["inspect-internal", "dump-tree", "-t", "chunk", img.to_str().unwrap()]);
    let mut logical = None;
    let mut mapped = 0;
    for l in chunks.lines() {
        if let Some((_, r)) = l.split_once("CHUNK_ITEM ") {
            logical = r.split(')').next().and_then(|x| x.parse::<u64>().ok());
        }
        if let (Some(lg), Some(r)) = (logical, l.trim().strip_prefix("stripe 0 devid 1 offset ")) {
            let phys: u64 = r.trim().parse().unwrap();
            assert_eq!(usedmap::btrfs::to_physical(&dev, &[(0, lg + 4096, 4096)]).unwrap(), vec![(0, phys + 4096, 4096)]);
            logical = None;
            mapped += 1;
        }
    }
    assert!(mapped > 0);
    let map = usedmap::used_map(&dev).unwrap();
    assert_eq!(map.label, "home");
    let (restored, _, _, _) = image_and_restore(&img, &[]);
    run("btrfs", &["check", "--readonly", restored.to_str().unwrap()]);
    let back = dir.path().join("back");
    std::fs::create_dir(&back).unwrap();
    run("btrfs", &["restore", restored.to_str().unwrap(), back.to_str().unwrap()]);
    for (p, d) in &files {
        assert_eq!(&std::fs::read(back.join(p)).unwrap(), d, "{p}");
    }
}

// opens a LUKS container by handing over an inner image, as the restore USB
// hands over the opened mapping
struct InnerImage(PathBuf);

impl Opener for InnerImage {
    fn open_luks<'a>(&'a mut self, _at: &usedmap::Place) -> Option<Box<dyn ReadAt + 'a>> {
        Some(Box::new(FileDev::open(&self.0).unwrap()))
    }
}

#[test]
fn luks_header_raw_and_content_through_the_mapping() {
    if !need(&["cryptsetup", "mkfs.ext4"]) {
        return;
    }
    let dir = tmp();
    let inner = dir.path().join("inner.img");
    empty_file(&inner, 8 << 20);
    let src = dir.path().join("src");
    source(&src);
    run("mkfs.ext4", &["-q", "-F", "-d", src.to_str().unwrap(), inner.to_str().unwrap()]);
    let inner_map = usedmap::used_map(&FileDev::open(&inner).unwrap()).unwrap();
    for (ty, extra) in [("luks2", vec!["--pbkdf", "pbkdf2", "--pbkdf-force-iterations", "1000"]), ("luks1", vec!["--iter-time", "1"])] {
        let img = dir.path().join(format!("{ty}.img"));
        empty_file(&img, 24 << 20);
        let pw = dir.path().join("pw");
        std::fs::write(&pw, "not a real passphrase").unwrap();
        let mut args = vec!["luksFormat", "-q", "--type", ty, "--key-file", pw.to_str().unwrap()];
        args.extend(extra.iter().copied());
        args.push(img.to_str().unwrap());
        run("cryptsetup", &args);
        let dump = run("cryptsetup", &["luksDump", img.to_str().unwrap()]);
        let offset: u64 = if ty == "luks2" {
            dump.lines().find_map(|l| l.trim().strip_prefix("offset:")).unwrap().split_whitespace().next().unwrap().parse().unwrap()
        } else {
            dump.lines().find_map(|l| l.trim().strip_prefix("Payload offset:")).unwrap().trim().parse::<u64>().unwrap() * 512
        };
        let dev = FileDev::open(&img).unwrap();
        let h = usedmap::luks::header(&dev).unwrap();
        assert_eq!(h.data_offset, offset);
        let uuid = run("cryptsetup", &["luksUUID", img.to_str().unwrap()]);
        assert_eq!(h.uuid, uuid.trim());
        let vm = usedmap::map_volume(&dev, &mut InnerImage(inner.clone())).unwrap();
        assert_eq!(vm.map.used, RangeSet::from_ranges([(0, offset)]));
        let (at, im) = vm.inner.unwrap();
        assert_eq!(at, offset);
        assert_eq!(im.map.used, inner_map.used);
        // without the passphrase: kept as ciphertext, said so
        let closed = usedmap::map_volume(&dev, &mut usedmap::NoOpener).unwrap();
        assert!(closed.inner.is_none() && !closed.note.is_empty());
    }
}

// each filesystem with its own mark of an end that was not orderly: all of it
// is copied then, and that is said
#[test]
fn a_filesystem_not_shut_down_cleanly_is_copied_whole() {
    if !need(&["mkfs.ext4", "debugfs", "mkfs.xfs", "mkntfs", "mkfs.vfat"]) {
        return;
    }
    let dir = tmp();
    let img = dir.path().join("fs.img");
    let path = img.to_str().unwrap().to_string();
    // a block nothing holds, by the map of the filesystem as it was made
    let told = |spoil: &dyn Fn(&mut Vec<u8>)| {
        let clean = std::fs::read(&img).unwrap();
        let map = usedmap::used_map(&clean).unwrap();
        assert!(map.note.is_empty(), "{:?} as it was made: {}", map.fs, map.note);
        let free = (0..clean.len() as u64 / 4096).rev().map(|b| b * 4096).find(|b| !map.used.overlaps(*b, b + 4096)).unwrap();
        let mut d = clean.clone();
        d[free as usize] = 9;
        assert!(!usedmap::used_map(&d).unwrap().used.contains_range(free, free + 1));
        spoil(&mut d);
        let m = usedmap::used_map(&d).unwrap();
        assert!(m.used.contains_range(free, free + 1), "{:?}: a block was left out", m.fs);
        assert_eq!(m.fs, map.fs);
        m.note
    };
    let le32 = |d: &[u8], o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    let be = |d: &[u8], o: usize, n: usize| d[o..o + n].iter().fold(0u64, |a, b| a << 8 | *b as u64);

    empty_file(&img, 32 << 20);
    run("mkfs.ext4", &["-q", "-F", &path]);
    for (what, at, bits) in [("cleanly", 1024 + 96, 4u8), ("errors", 1024 + 58, 2)] {
        assert!(told(&|d| d[at] |= bits).contains(what));
    }
    assert!(told(&|d| d[1024 + 58] &= !1).contains("cleanly"));

    for bits in ["16", "32"] {
        empty_file(&img, 64 << 20);
        run("mkfs.vfat", &["-F", bits, "-s", if bits == "16" { "4" } else { "1" }, &path]);
        let note = told(&|d| {
            let reserved = u16::from_le_bytes([d[14], d[15]]) as usize * 512;
            let len = if bits == "16" { u16::from_le_bytes([d[22], d[23]]) as usize } else { le32(d, 36) as usize } * 512;
            for t in [reserved, reserved + len] {
                if bits == "16" { d[t + 3] &= 0x7f } else { d[t + 7] &= 0xf7 }
            }
        });
        assert!(note.contains("cleanly"), "FAT{bits}: {note}");
    }

    empty_file(&img, 400 << 20);
    run("mkfs.xfs", &["-q", "-f", &path]);
    let note = told(&|d| {
        // the last record of the log, no unmount's any more
        let (block, log2) = (be(d, 4, 4), d[124] as u64);
        let (start, ag) = (be(d, 48, 8), be(d, 84, 4));
        let at = (((start >> log2) * ag + (start & ((1 << log2) - 1))) * block) as usize;
        assert_eq!(be(d, at, 4), 0xfeed_babe);
        d[at + 512 + 9] &= !0x20;
    });
    assert!(note.contains("cleanly"), "{note}");

    empty_file(&img, 16 << 20);
    run("mkntfs", &["-q", "-F", &path]);
    let b = usedmap::ntfs::boot(&std::fs::read(&img).unwrap()).unwrap();
    let mft = (b.mft_lcn * b.cluster) as usize;
    // $LogFile's first run, from its record's run list
    let at = {
        let d = std::fs::read(&img).unwrap();
        let r = usedmap::ntfs::record(&d, &b, 2).unwrap();
        let mut o = u16::from_le_bytes([r[20], r[21]]) as usize;
        while le32(&r, o) != 0x80 {
            o += le32(&r, o + 4) as usize;
        }
        let runs = usedmap::ntfs::runs(&r[o..o + le32(&r, o + 4) as usize]).unwrap();
        (runs[0].0.unwrap() * b.cluster) as usize
    };
    let journal = |d: &mut Vec<u8>, lsns: [u64; 2], open: [bool; 2]| {
        for (i, (lsn, open)) in lsns.into_iter().zip(open).enumerate() {
            let p = at + i * 4096;
            d[p..p + 4096].fill(0);
            d[p..p + 4].copy_from_slice(b"RSTR");
            d[p + 16..p + 20].copy_from_slice(&4096u32.to_le_bytes());
            d[p + 24..p + 26].copy_from_slice(&0x30u16.to_le_bytes());
            d[p + 0x30..p + 0x38].copy_from_slice(&lsn.to_le_bytes());
            d[p + 0x3c..p + 0x3e].copy_from_slice(&if open { 0u16 } else { 0xffff }.to_le_bytes());
        }
    };
    assert!(told(&|d| journal(d, [5, 9], [false, true])).contains("fully"));
    let mut d = std::fs::read(&img).unwrap();
    journal(&mut d, [9, 5], [false, true]);
    assert!(usedmap::used_map(&d).unwrap().note.is_empty(), "the later page says it was put away");
    // the mark that has Windows check the volume: in $Volume, record 3
    assert!(told(&|d| {
        let r = mft + 3 * b.record as usize;
        let mut o = r + u16::from_le_bytes([d[r + 20], d[r + 21]]) as usize;
        while le32(d, o) != 0x70 {
            o += le32(d, o + 4) as usize;
        }
        let v = o + u16::from_le_bytes([d[o + 20], d[o + 21]]) as usize;
        d[v + 10] |= 1;
    })
    .contains("checked"));
}

// A whole made-up computer: a disk with a table and a filesystem in each
// partition, by their own tools, saved and put back onto a used disk of the
// same size and onto a larger one. Then those tools look at what came back
#[test]
fn a_whole_disk_comes_back_with_every_filesystem_in_order() {
    use commonty_backup::computer::{put_back, save, Computer, SourceDisk};
    use commonty_backup::permit::{check_storage, confirm_skip, shown_size, BootSession, Candidate, DiskIdentity, Target};
    use commonty_backup::snapshot::Source;
    if !need(&["sfdisk", "mkfs.vfat", "fsck.fat", "mkfs.ext4", "e2fsck", "debugfs", "mkntfs", "ntfscp", "ntfsfix", "ntfscat", "mkswap"]) {
        return;
    }
    const MIB: u64 = 1 << 20;
    let dir = tmp();
    let at = |n: &str| dir.path().join(n).to_str().unwrap().to_string();
    let files = source(&dir.path().join("src"));
    // one image for each kind, then copied into its partition
    let made = [("fat", 40), ("ext4", 32), ("ntfs", 24), ("swap", 8)];
    for (n, mib) in made {
        empty_file(Path::new(&at(n)), mib * MIB);
    }
    run("mkfs.vfat", &["-F", "32", &at("fat")]);
    fat_add_file(Path::new(&at("fat")), &noise(50_000, 3));
    run("mkfs.ext4", &["-q", "-F", "-d", &at("src"), &at("ext4")]);
    run("mkntfs", &["-q", "-F", "-f", &at("ntfs")]);
    run("ntfscp", &["-f", &at("ntfs"), &at("src/big.bin"), "big.bin"]);
    run("mkswap", &[&at("swap")]);

    let tables = [
        // unpartitioned room between and after
        ("gpt", "label: gpt\nstart=2048, size=40MiB, type=uefi\nstart=94208, size=32MiB, type=linux\nsize=24MiB\nsize=8MiB, type=swap\n", ["1", "2", "3", "4"]),
        // one partition of its own, the others inside an extended one
        ("dos", "label: dos\nstart=2048, size=40MiB, type=c\nsize=80MiB, type=5\nx5 : size=32MiB, type=83\nx6 : size=24MiB, type=7\nx7 : size=8MiB, type=82\n", ["1", "5", "6", "7"]),
    ];
    for (label, script, numbers) in tables {
        let disk = at(label);
        empty_file(Path::new(&disk), 128 * MIB);
        std::fs::write(at("script"), script).unwrap();
        run("sh", &["-c", &format!("sfdisk -q '{disk}' < '{}'", at("script"))]);
        // where each partition is, as sfdisk says
        let places = |disk: &str| -> Vec<(u64, u64)> {
            let dump = run("sfdisk", &["--dump", disk]);
            let num = |l: &str, k: &str| l.split(k).nth(1).unwrap().trim_start().split(',').next().unwrap().trim().parse::<u64>().unwrap() * 512;
            numbers.iter().map(|n| dump.lines().find(|l| l.starts_with(&format!("{disk}{n} "))).map(|l| (num(l, "start="), num(l, "size="))).unwrap()).collect()
        };
        let mut d = std::fs::read(&disk).unwrap();
        for ((n, _), (start, len)) in made.iter().zip(places(&disk)) {
            let fs = std::fs::read(at(n)).unwrap();
            assert_eq!(fs.len() as u64, len);
            d[start as usize..(start + len) as usize].copy_from_slice(&fs);
        }
        // and something that is in no partition
        let stray = 125 * MIB as usize;
        d[stray..stray + 6].copy_from_slice(b"stray!");
        std::fs::write(&disk, &d).unwrap();

        let dev = FileDev::open(Path::new(&disk)).unwrap();
        let mut store = MemStore::new([7; 32]);
        let from = SourceDisk { serial: "A".into(), model: "M".into(), sector: 512, dev: &dev };
        let pc = Computer { device: "pc".into(), time: 100, about: Source::default(), disks: vec![from], not_saved: vec![] };
        let snap = save(&mut store, "s", pc, &mut usedmap::NoOpener, &|| 1).unwrap();
        let kinds: Vec<FsKind> = snap.volumes.iter().filter(|v| v.partition.is_some()).map(|v| v.fs).collect();
        assert_eq!(kinds, [FsKind::Fat(32), FsKind::Ext(4), FsKind::Ntfs, FsKind::Swap], "{label}");
        assert!(snap.volumes.iter().all(|v| v.partition.is_none() || v.note.is_empty()), "none had to be copied whole");
        assert!(store.uploaded < 20 * MIB, "only what is used: {}", store.uploaded);
        // the disk is all in it
        let boot = BootSession::new();
        let id = DiskIdentity::read("A", "M", &dev, 512).unwrap();
        check_storage(&boot, &store, "pc", "100", &[Candidate { id, dev: &dev, sector: 512 }], &mut usedmap::NoOpener).unwrap();

        for size in [128 * MIB, 200 * MIB] {
            let out = at("out");
            std::fs::write(&out, vec![0xee; size as usize]).unwrap();
            let mut to = FileDev::open_rw(Path::new(&out)).unwrap();
            let id = DiskIdentity::read("T", "N", &to, 512).unwrap();
            let permit = confirm_skip(&boot, &[id], &[shown_size(size)]).unwrap().remove(0);
            let mut target = Target::new(&boot, permit, "T", "N", 512, &mut to, &[]).unwrap();
            put_back(&store, &snap, 0, &mut target, &[], true, &mut |_| unreachable!()).unwrap();

            run("sfdisk", &["--verify", &out]);
            assert_eq!(places(&out), places(&disk));
            let same = |a: &str| run("sfdisk", &["--dump", a]).lines().filter(|l| !l.starts_with("last-lba") && !l.starts_with("device")).map(|l| l.replace(a, "")).collect::<Vec<_>>();
            assert_eq!(same(&out), same(&disk), "every id and name");
            let back = std::fs::read(&out).unwrap();
            assert_eq!(&back[stray..stray + 6], b"stray!");
            for ((n, _), (start, len)) in made.iter().zip(places(&out)) {
                std::fs::write(at(&format!("{n}.back")), &back[start as usize..(start + len) as usize]).unwrap();
            }
            run("fsck.fat", &["-n", &at("fat.back")]);
            run("e2fsck", &["-fn", &at("ext4.back")]);
            for (p, d) in &files {
                assert_eq!(&run_bytes("debugfs", &["-R", &format!("cat /{p}"), &at("ext4.back")]), d, "{p}");
            }
            run("ntfsfix", &["-n", &at("ntfs.back")]);
            assert_eq!(run_bytes("ntfscat", &["-f", &at("ntfs.back"), "big.bin"]), files[0].1);
            assert_eq!(std::fs::read(at("swap.back")).unwrap()[..4096], std::fs::read(at("swap")).unwrap()[..4096]);
        }
    }
}

// A made-up disk that is really mounted: an image file as a loop device. It
// needs root and loop devices, so it runs where COMMONTY_BACKUP_LOOP is set
#[cfg(target_os = "linux")]
#[test]
fn a_disk_with_anything_mounted_or_open_is_not_opened_to_be_written() {
    if std::env::var_os("COMMONTY_BACKUP_LOOP").is_none() {
        eprintln!("skipped: COMMONTY_BACKUP_LOOP is not set");
        return;
    }
    // undone whatever happens
    struct Undo(Vec<Vec<String>>);
    impl Drop for Undo {
        fn drop(&mut self) {
            for c in self.0.iter().rev() {
                let _ = Command::new(&c[0]).args(&c[1..]).output();
            }
        }
    }
    let dir = tmp();
    let at = |n: &str| dir.path().join(n).to_str().unwrap().to_string();
    empty_file(Path::new(&at("disk")), 96 << 20);
    std::fs::write(at("script"), "label: gpt\nsize=32MiB\nsize=32MiB\n").unwrap();
    run("sh", &["-c", &format!("sfdisk -q '{}' < '{}'", at("disk"), at("script"))]);
    let mut undo = Undo(vec![]);
    let disk = run("losetup", &["--find", "--show", "--partscan", &at("disk")]).trim().to_string();
    undo.0.push(vec!["losetup".into(), "-d".into(), disk.clone()]);
    // told of the partitions by hand, where the kernel does not read tables,
    // and the name made here, where nothing else makes it
    let part = at("part2");
    let known = format!("/sys/class/block/{}p2/dev", disk.rsplit('/').next().unwrap());
    if !Path::new(&known).exists() {
        run("partx", &["--add", &disk]);
    }
    let number = std::fs::read_to_string(&known).unwrap_or_else(|e| panic!("{known}: {e}"));
    let (major, minor) = number.trim().split_once(':').unwrap();
    run("mknod", &[&part, "b", major, minor]);
    let busy = |p: &str| FileDev::open_rw(Path::new(p)).err().map(|e| e.kind());
    assert_eq!((busy(&disk), busy(&part)), (None, None));

    run("mkfs.ext4", &["-q", "-F", &part]);
    std::fs::create_dir(at("mnt")).unwrap();
    run("mount", &[&part, &at("mnt")]);
    undo.0.push(vec!["umount".into(), at("mnt")]);
    let in_use = Some(std::io::ErrorKind::ResourceBusy);
    // the partition, and the whole disk for the sake of it
    assert_eq!((busy(&disk), busy(&part)), (in_use, in_use));
    // it can still be read, for a backup
    FileDev::open(Path::new(&disk)).unwrap();
    run("umount", &[&at("mnt")]);
    assert_eq!(busy(&disk), None);

    // while it is held to be written, nothing on it can be mounted
    let held = FileDev::open_rw(Path::new(&disk)).unwrap();
    let mount = Command::new("mount").args([&part, &at("mnt")]).output().unwrap();
    assert!(!mount.status.success(), "mounted under the restore");
    drop(held);
    run("mount", &[&part, &at("mnt")]);
}
