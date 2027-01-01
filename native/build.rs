// The exe's icon, name and version as Windows shows them (Explorer, Task Manager, the question
// before a download runs). The .res file is written here: no resource compiler is needed.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = vec![];
    entry(&mut res, 0, 0, &[]);
    // the pictures of the icon, then the list of them (the app's icon has the number 1)
    let ico = std::fs::read("assets/icon.ico").expect("assets/icon.ico");
    let n = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    for i in 0..n as usize {
        let e = &ico[6 + 16 * i..22 + 16 * i];
        let at = |k: usize| u32::from_le_bytes(e[k..k + 4].try_into().unwrap()) as usize;
        entry(&mut res, 3, i as u16 + 1, &ico[at(12)..at(12) + at(8)]);
        group.extend(&e[..12]);
        group.extend((i as u16 + 1).to_le_bytes());
    }
    entry(&mut res, 14, 1, &group);
    entry(&mut res, 16, 1, &version(&std::env::var("CARGO_PKG_VERSION").unwrap()));

    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.res");
    std::fs::write(&out, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// One resource, its type and its name given as numbers. The file begins with an empty one.
fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let (flags, lang) = if kind == 0 { (0, 0) } else { (0x1030u16, 0x409u16) };
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for v in [0xffff, kind, 0xffff, id, 0, 0, flags, lang, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(data);
    pad(out);
}

fn version(v: &str) -> Vec<u8> {
    let mut n = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (a, b, c) = (n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0));
    let (high, low) = (a << 16 | b, c << 16);
    let fixed: Vec<u8> = [0xfeef04bd, 0x10000, high, low, high, low, 0x3f, 0, 0x40004, 1, 0, 0, 0].iter().flat_map(|d: &u32| d.to_le_bytes()).collect();
    let text = [("FileDescription", "Mac Desktop"), ("FileVersion", v), ("InternalName", "MacDesktop"), ("OriginalFilename", "MacDesktop.exe"), ("ProductName", "Mac Desktop"), ("ProductVersion", v)];
    let text: Vec<Vec<u8>> = text.iter().map(|(k, s)| block(k, true, &wide(s), &[])).collect();
    let names = block("StringFileInfo", true, &[], &[block("040904b0", true, &[], &text)]);
    let langs = block("VarFileInfo", true, &[], &[block("Translation", false, &[9, 4, 0xb0, 4], &[])]);
    block("VS_VERSION_INFO", false, &fixed, &[names, langs])
}
/// Its length, that of its value (in letters if it is text), 1 for text, its name, the value
/// and the blocks in it, each on a multiple of four.
fn block(name: &str, text: bool, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0; 6];
    b.extend(wide(name));
    pad(&mut b);
    b.extend(value);
    for i in inside {
        pad(&mut b);
        b.extend(i);
    }
    let len = [b.len(), if text { value.len() / 2 } else { value.len() }, text as usize];
    for (i, l) in len.iter().enumerate() {
        b[i * 2..i * 2 + 2].copy_from_slice(&(*l as u16).to_le_bytes());
    }
    b
}
fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
}
fn pad(b: &mut Vec<u8>) {
    while b.len() % 4 != 0 {
        b.push(0);
    }
}
