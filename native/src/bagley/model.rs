// Bagley's own small model: a sentence in Croatian or English -> which of 85 things it asks for,
// how sure that is, and the language. Letter pieces, words and pairs of words are hashed into rows
// of a table; their sum goes through one hidden layer. All whole numbers (the weights are int8),
// 0.8 MB, a few microseconds, nothing leaves the program. It is trained by tools/bagley (numpy);
// tools/bagley/model.py does the same steps and must come to the same bits (see the test).

static BLOB: &[u8] = include_bytes!("../../assets/bagley.bin");

const WORDS: usize = 32;
const LETTERS: usize = 24;

/// No diacritics, lower case: one letter, or what a ligature stands for.
pub fn fold(c: char) -> &'static str {
    const T: [(&str, &str); 25] = [
        ("*", "×"),
        ("-", "–—−‑"),
        ("/", "÷"),
        ("a", "áàâäãåāăą"),
        ("ae", "æ"),
        ("c", "čćçĉċ"),
        ("d", "đď"),
        ("e", "èéêëēėęě"),
        ("g", "ĝğġģ"),
        ("h", "ĥ"),
        ("i", "ìíîïīįı"),
        ("j", "ĵ"),
        ("k", "ķ"),
        ("l", "łĺļľ"),
        ("n", "ñńņň"),
        ("o", "øòóôöõōő"),
        ("oe", "œ"),
        ("r", "ŕŗř"),
        ("s", "śŝşš"),
        ("ss", "ß"),
        ("t", "ţť"),
        ("u", "ùúûüũūŭůűų"),
        ("w", "ŵ"),
        ("y", "ýŷÿ"),
        ("z", "źżž"),
    ];
    if (c as u32) < 0x80 {
        return "";
    }
    T.iter().find(|(_, from)| from.contains(c)).map(|t| t.0).unwrap_or("")
}

/// Lower case without diacritics, everything else as it is.
pub fn plain(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.to_lowercase().chars() {
        match fold(c) {
            "" => o.push(c),
            f => o.push_str(f),
        }
    }
    o
}

/// What the model reads: only letters, digits as zeros, a few signs, one space between.
pub fn normalize(text: &str) -> String {
    let cs: Vec<char> = plain(text).chars().collect();
    let n = cs.len();
    let digit = |c: char| c.is_ascii_digit();
    let alnum = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let mut out: Vec<char> = Vec::with_capacity(n + 8);
    for (i, &c) in cs.iter().enumerate() {
        if alnum(c) {
            out.push(c);
            continue;
        }
        match c {
            '\'' | '’' | '‘' | '`' | '´' | '\u{301}' | '\u{30c}' => {}
            '+' | '*' | '/' | '%' | '^' | '=' => out.extend([' ', c, ' ']),
            '.' | ',' | ':' => {
                let a = if i > 0 { cs[i - 1] } else { ' ' };
                let b = cs.get(i + 1).copied().unwrap_or(' ');
                out.push(if c == '.' && alnum(a) && alnum(b) {
                    '.'
                } else if c != '.' && digit(a) && digit(b) {
                    if c == ',' { '.' } else { ':' }
                } else {
                    ' '
                });
            }
            '-' => {
                let a = cs[..i].iter().rev().find(|c| **c != ' ');
                let b = cs[i + 1..].iter().find(|c| **c != ' ');
                if a.is_some_and(|a| digit(*a) || *a == ')') && b.is_some_and(|b| digit(*b) || *b == '(') {
                    out.extend([' ', '-', ' ']);
                } else {
                    out.push(' ');
                }
            }
            _ => out.push(' '),
        }
    }
    // 5min -> 0 min, every digit a zero, hallooo -> hallo
    let mut t = String::with_capacity(out.len() + 8);
    let (mut run, mut last) = (0, ' ');
    for c in out {
        if digit(c) {
            if last.is_ascii_lowercase() {
                t.push(' ');
            }
            t.push('0');
            (last, run) = ('0', 0);
        } else if c.is_ascii_lowercase() {
            if last == '0' {
                t.push(' ');
                run = 0;
            }
            run = if c == last { run + 1 } else { 1 };
            if run == 3 {
                t.pop();
            } else if run < 3 {
                t.push(c);
            }
            last = c;
        } else {
            t.push(c);
            (last, run) = (c, 0);
        }
    }
    let ws: Vec<&str> = t.split_whitespace().take(WORDS).map(|w| &w[..w.len().min(LETTERS)]).collect();
    ws.join(" ")
}

const OFF: u32 = 0x811C9DC5;
const PRIME: u32 = 0x01000193;

fn mix(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EBCA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2AE35);
    h ^ (h >> 16)
}

/// The rows of the table a normalized sentence adds up: the pieces of 2 to 5 letters of every
/// word (its ends marked), the word itself, and every pair of neighbours.
fn features(norm: &str, bits: u32) -> Vec<u32> {
    let mask = (1u32 << bits) - 1;
    let mut f = Vec::with_capacity(norm.len() * 5);
    let mut prev = 1u32;
    let mut b: Vec<u8> = Vec::with_capacity(LETTERS + 2);
    for w in norm.split_whitespace() {
        b.clear();
        b.push(b'<');
        b.extend_from_slice(w.as_bytes());
        b.push(b'>');
        for i in 0..b.len() - 1 {
            let mut h = (OFF ^ b[i] as u32).wrapping_mul(PRIME);
            for &c in &b[i + 1..(i + 5).min(b.len())] {
                h = (h ^ c as u32).wrapping_mul(PRIME);
                f.push(mix(h) & mask);
            }
        }
        let h = w.bytes().fold(0x5BD1E995u32, |h, c| (h ^ c as u32).wrapping_mul(PRIME));
        f.push(mix(h) & mask);
        f.push(mix(prev.wrapping_mul(0x9E3779B1).wrapping_add(h)) & mask);
        prev = h;
    }
    f.push(mix(prev.wrapping_mul(0x9E3779B1).wrapping_add(2)) & mask);
    f
}

/// e to the x for x <= 0, out of plain sums and products, so that every computer agrees.
fn ex(x: f64) -> f64 {
    if x < -60.0 {
        return 0.0;
    }
    let mut y = 1.0 + x / 1024.0;
    for _ in 0..10 {
        y *= y;
    }
    y
}

pub struct Model {
    bits: u32,
    d: usize,
    h: usize,
    shift: u32,
    gain: f64,
    pub labels: Vec<&'static str>,
    b1: Vec<i64>,
    b2: Vec<i64>,
    w1: &'static [i8],
    w2: &'static [i8],
    e: &'static [i8],
}

/// What a sentence asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guess {
    pub name: &'static str,
    pub label: usize,
    /// how sure, 0..1
    pub p: f64,
    /// the runner-up
    pub next: &'static str,
    pub next_p: f64,
    /// Croatian above 0, English below; close to 0 it cannot tell
    pub hr: f64,
}

impl Model {
    /// None if the file is not one of ours (it is part of the program, so it always is).
    pub fn load() -> Option<Model> {
        Model::read(BLOB)
    }

    fn read(b: &'static [u8]) -> Option<Model> {
        if b.get(..4)? != b"BGL1" {
            return None;
        }
        let (bits, d, h, k, shift) = (b[4] as u32, b[5] as usize, b[6] as usize, b[7] as usize, b[8] as u32);
        let gain = f64::from_le_bytes(b.get(12..20)?.try_into().ok()?);
        let n = u32::from_le_bytes(b.get(20..24)?.try_into().ok()?) as usize;
        let labels: Vec<&str> = std::str::from_utf8(b.get(24..24 + n)?).ok()?.split('\n').collect();
        let mut at = 24 + n;
        let mut take = |n: usize| {
            at += n;
            b.get(at - n..at)
        };
        let ints = |s: &[u8]| s.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as i64).collect::<Vec<_>>();
        let b1 = ints(take(h * 4)?);
        let b2 = ints(take((k + 1) * 4)?);
        // bytes as they are, only signed
        let signed = |s: &'static [u8]| unsafe { std::slice::from_raw_parts(s.as_ptr() as *const i8, s.len()) };
        let w1 = signed(take(d * h)?);
        let w2 = signed(take(h * (k + 1))?);
        let e = signed(take((1 << bits) * d)?);
        (labels.len() == k && at == b.len()).then_some(Model { bits, d, h, shift, gain, labels, b1, b2, w1, w2, e })
    }

    /// One number per label, and the last one for the language.
    fn raw(&self, text: &str) -> Vec<i64> {
        let f = features(&normalize(text), self.bits);
        let mut acc = vec![0i32; self.d];
        for &r in &f {
            let row = &self.e[r as usize * self.d..][..self.d];
            for (a, v) in acc.iter_mut().zip(row) {
                *a += *v as i32;
            }
        }
        // divided by the root of how many there were, four bits finer
        let recip = (65536.0 / (f.len().min(2047) as f64).sqrt()) as i64;
        let x: Vec<i64> = acc.iter().map(|a| (*a as i64 * recip) >> 12).collect();
        let mut hid = self.b1.clone();
        for (i, xi) in x.iter().enumerate() {
            for (a, w) in hid.iter_mut().zip(&self.w1[i * self.h..][..self.h]) {
                *a += *w as i64 * xi;
            }
        }
        let k = self.b2.len();
        let mut z = self.b2.clone();
        for (j, a) in hid.iter().enumerate() {
            let a = (*a).max(0) >> self.shift;
            if a != 0 {
                for (o, w) in z.iter_mut().zip(&self.w2[j * k..][..k]) {
                    *o += *w as i64 * a;
                }
            }
        }
        z
    }

    pub fn ask(&self, text: &str) -> Guess {
        self.judge(&self.raw(text))
    }

    fn judge(&self, z: &[i64]) -> Guess {
        let k = self.labels.len();
        let mut best = 0;
        for i in 1..k {
            if z[i] > z[best] {
                best = i;
            }
        }
        let mut sum = 0.0;
        let (mut second, mut second_e) = (best, 0.0);
        for (i, v) in z[..k].iter().enumerate() {
            let e = ex((v - z[best]) as f64 * self.gain);
            sum += e;
            if i != best && e > second_e {
                (second, second_e) = (i, e);
            }
        }
        Guess { name: self.labels[best], label: best, p: 1.0 / sum, next: self.labels[second], next_p: second_e / sum, hr: z[k] as f64 * self.gain }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_like_the_trainer() {
        for (a, b) in [
            ("Čestitam, Đuro!", "cestitam duro"),
            ("7:30 i 1,5 kg", "0:00 i 0.0 kg"),
            ("wi-fi", "wi fi"),
            ("youtube.com", "youtube.com"),
            ("5min", "0 min"),
            ("hallooo", "hallo"),
            ("(3+4)*2 - 1", "0 + 0 * 0 - 0"),
            ("what's up?", "whats up"),
            ("cs2 www.index.hr", "cs 0 w.index.hr"),
            ("20 -5", "00 - 0"),
        ] {
            assert_eq!(normalize(a), b, "{a}");
        }
    }

    /// The same numbers as the trainer's reference, to the last bit, on every sentence of both sets.
    #[test]
    fn it_comes_to_the_same_bits() {
        let m = Model::load().expect("assets/bagley.bin");
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tools/bagley/");
        let read = |f: &str| std::fs::read_to_string(format!("{dir}{f}")).unwrap();
        let expect = read("test.expect");
        let mut want = expect.lines().filter(|l| !l.starts_with(';'));
        let mut n = 0;
        for f in ["dev.tsv", "test.tsv"] {
            for l in read(f).lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
                let s = l.split('\t').nth(2).unwrap();
                let z = m.raw(s);
                let g = m.judge(&z);
                let digest = z.iter().fold(0xCBF29CE484222325u64, |h, v| (h ^ (*v as u64 & 0xFFFF_FFFF)).wrapping_mul(0x100000001B3));
                let got = format!("{} {:016x} {:016x} {:016x}", g.label, g.p.to_bits(), g.hr.to_bits(), digest);
                assert_eq!(got, want.next().unwrap_or(""), "{s}");
                n += 1;
            }
        }
        assert!(n > 900 && want.next().is_none());
    }
}
