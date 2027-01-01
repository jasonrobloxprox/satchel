//! Draws the icon and packs it with the manifest and version details into a resource object,
//! so building needs nothing beyond Rust itself.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=satchel.manifest");
    let manifest = fs::read("satchel.manifest").unwrap();
    let sizes = [16u32, 24, 32, 48];
    let mut res: Vec<(u32, u32, Vec<u8>)> = Vec::new(); // type, id, data
    let mut group = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    for (i, &s) in sizes.iter().enumerate() {
        let dib = icon(s);
        group.extend([s as u8, s as u8, 0, 0, 1, 0, 32, 0]);
        group.extend((dib.len() as u32).to_le_bytes());
        group.extend((i as u16 + 1).to_le_bytes());
        res.push((3, i as u32 + 1, dib));
    }
    res.push((14, 1, group));
    res.push((16, 1, version()));
    res.push((24, 1, manifest));
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("resources.o");
    fs::write(&out, coff(&res)).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// A satchel: handle, body, flap and one amber buckle, smoothed by sampling each pixel 64 times.
fn icon(n: u32) -> Vec<u8> {
    let rounded = |x: f32, y: f32, l: f32, t: f32, r: f32, b: f32, q: f32| {
        let (dx, dy) = ((l + q - x).max(x - (r - q)).max(0.0), (t + q - y).max(y - (b - q)).max(0.0));
        x >= l && x <= r && y >= t && y <= b && dx * dx + dy * dy <= q * q
    };
    let colour = |x: f32, y: f32| -> Option<[f32; 3]> {
        if rounded(x, y, 0.42, 0.50, 0.58, 0.68, 0.03) { return Some([245.0, 158.0, 30.0]) }
        if rounded(x, y, 0.06, 0.26, 0.94, 0.60, 0.12) { return Some([176.0, 176.0, 181.0]) }
        if rounded(x, y, 0.10, 0.30, 0.90, 0.92, 0.10) { return Some([112.0, 112.0, 117.0]) }
        if rounded(x, y, 0.30, 0.08, 0.70, 0.40, 0.12) && !rounded(x, y, 0.39, 0.17, 0.61, 0.40, 0.05) { return Some([112.0, 112.0, 117.0]) }
        None
    };
    let mut d = Vec::new();
    for v in [40, n, n * 2] { d.extend(v.to_le_bytes()) }
    d.extend([1, 0, 32, 0]);
    d.extend([0; 24]);
    for y in (0..n).rev() {
        for x in 0..n {
            let (mut c, mut hits) = ([0f32; 3], 0f32);
            for k in 0..64 {
                let at = |p: u32, k: u32| (p as f32 + (k as f32 + 0.5) / 8.0) / n as f32;
                if let Some(p) = colour(at(x, k % 8), at(y, k / 8)) { for i in 0..3 { c[i] += p[i] } hits += 1.0 }
            }
            let h = hits.max(1.0);
            d.extend([(c[2] / h) as u8, (c[1] / h) as u8, (c[0] / h) as u8, (hits * 255.0 / 64.0) as u8]);
        }
    }
    d.extend(vec![0; (n.div_ceil(32) * 4 * n) as usize]);
    d
}

fn version() -> Vec<u8> {
    fn block(key: &str, value: &[u8], words: u16, text: u16, kids: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0, 0];
        b.extend(words.to_le_bytes());
        b.extend(text.to_le_bytes());
        b.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        let pad = |b: &mut Vec<u8>| while b.len() % 4 != 0 { b.push(0) };
        pad(&mut b);
        b.extend(value);
        for k in kids { pad(&mut b); b.extend(k) }
        let n = b.len() as u16;
        b[..2].copy_from_slice(&n.to_le_bytes());
        b
    }
    let v = env::var("CARGO_PKG_VERSION").unwrap();
    let n: Vec<u32> = v.split('.').map(|p| p.parse().unwrap()).collect();
    let (hi, lo) = (n[0] << 16 | n[1], n[2] << 16);
    let fixed: Vec<u8> = [0xFEEF04BDu32, 0x10000, hi, lo, hi, lo, 0x3F, 0, 0x40004, 1, 0, 0, 0].iter().flat_map(|x| x.to_le_bytes()).collect();
    let s = |k: &str, t: &str| { let w: Vec<u16> = t.encode_utf16().chain([0]).collect(); block(k, &w.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<_>>(), w.len() as u16, 1, &[]) };
    let strings = [s("FileDescription", "Satchel"), s("ProductName", "Satchel"), s("FileVersion", &v), s("ProductVersion", &v), s("OriginalFilename", "Satchel.exe")];
    let table = block("StringFileInfo", &[], 0, 1, &[block("040904B0", &[], 0, 1, &strings)]);
    let vars = block("VarFileInfo", &[], 0, 1, &[block("Translation", &[9, 4, 0xB0, 4], 4, 0, &[])]);
    block("VS_VERSION_INFO", &fixed, 52, 0, &[table, vars])
}

/// Minimal COFF object with one `.rsrc` section: type, then ID, then language.
fn coff(res: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut types: Vec<u32> = res.iter().map(|r| r.0).collect();
    types.dedup();
    let n = res.len() as u32;
    let dir = |count: u32| { let mut d = vec![0u8; 14]; d.extend((count as u16).to_le_bytes()); d };
    let (l2, l3) = (16 + 8 * types.len() as u32, 16 + 8 * types.len() as u32 + 16 * types.len() as u32 + 8 * n);
    let (entries, data) = (l3 + 24 * n, l3 + 24 * n + 16 * n);
    let mut s = dir(types.len() as u32);
    let mut at = l2;
    for t in &types { s.extend(t.to_le_bytes()); s.extend((at | 1 << 31).to_le_bytes()); at += 16 + 8 * res.iter().filter(|r| r.0 == *t).count() as u32 }
    let mut k = 0;
    for t in &types {
        let of: Vec<_> = res.iter().filter(|r| r.0 == *t).collect();
        s.extend(dir(of.len() as u32));
        for r in of { s.extend(r.1.to_le_bytes()); s.extend((l3 + 24 * k | 1 << 31).to_le_bytes()); k += 1 }
    }
    for i in 0..n { s.extend(dir(1)); s.extend(1033u32.to_le_bytes()); s.extend((entries + 16 * i).to_le_bytes()) }
    let mut off = data;
    for r in res { for v in [off, r.2.len() as u32, 0, 0] { s.extend(v.to_le_bytes()) } off += (r.2.len() as u32).next_multiple_of(8) }
    for r in res { s.extend(&r.2); while s.len() % 8 != 0 { s.push(0) } }
    // Offsets above assume the data area is 8-aligned relative to the section start.
    assert_eq!(data % 8, 0);
    let (raw, rel) = (60u32, 60 + s.len() as u32);
    let sym = rel + 10 * n;
    let mut o = Vec::new();
    o.extend(0x8664u16.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend(0u32.to_le_bytes());
    o.extend(sym.to_le_bytes()); o.extend(1u32.to_le_bytes()); o.extend([0; 4]);
    o.extend(b".rsrc\0\0\0"); o.extend([0; 8]);
    for v in [s.len() as u32, raw, rel, 0] { o.extend(v.to_le_bytes()) }
    o.extend((n as u16).to_le_bytes()); o.extend(0u16.to_le_bytes()); o.extend(0x4030_0040u32.to_le_bytes());
    o.extend(&s);
    for i in 0..n { o.extend((entries + 16 * i).to_le_bytes()); o.extend(0u32.to_le_bytes()); o.extend(3u16.to_le_bytes()) }
    o.extend(b".rsrc\0\0\0"); o.extend(0u32.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend([0, 0, 3, 0]);
    o.extend(4u32.to_le_bytes());
    o
}
