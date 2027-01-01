// Measures Bagley on a list of sentences written by hand (tools/bagley/test.tsv: language, intent
// or intents, sentence): how often the model and the whole of him get it right, by intent, and
// what he would do on sentences that ask for nothing.
use super::brain::{sample, Brain, Do};
use super::model::Model;
use super::say::Lang;

struct Row {
    hr: bool,
    want: Vec<String>,
    text: String,
}

fn rows(path: &str) -> Vec<Row> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut p = l.trim_end().splitn(3, '\t');
            Some(Row { hr: p.next()? == "hr", want: p.next()?.split('|').map(|s| s.to_string()).collect(), text: p.next()?.to_string() })
        })
        .collect()
}

/// Does it change anything on the PC? A page or a search in the browser does not count as such.
fn harm(a: &Do) -> bool {
    !matches!(a, Do::Url(_) | Do::Sky { .. })
}

pub fn run(path: Option<&str>) {
    let path = path.map(|s| s.to_string()).unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/tools/bagley/test.tsv").into());
    let rows = rows(&path);
    let Some(m) = Model::load().filter(|_| !rows.is_empty()) else {
        println!("nothing to measure in {path}");
        return;
    };
    let c = sample();
    // intent -> (sentences, right by the model, right by all of him)
    let mut by: Vec<(String, usize, usize, usize)> = vec![];
    let (mut talk, mut acted, mut asked, mut bad) = (0, vec![], vec![], vec![]);
    let mut wrong = vec![];
    let (mut n, mut ok, mut all) = ([0usize; 2], [0usize; 2], [0usize; 2]);
    let t = std::time::Instant::now();
    for r in &rows {
        let g = m.ask(&r.text);
        // each sentence is the first one of a conversation
        let mut b = Brain::seeded(if r.hr { Lang::Hr } else { Lang::En }, 5);
        let a = b.ask(&r.text, &c);
        let is = |s: &str| r.want.iter().any(|w| w == s);
        let unknown = is("unknown");
        let took = if a.lost { "unknown" } else { a.intent };
        let (x, y) = (is(g.name), is(took));
        let k = r.hr as usize;
        n[k] += 1;
        ok[k] += x as usize;
        all[k] += y as usize;
        let i = by.iter().position(|b| b.0 == r.want[0]).unwrap_or_else(|| {
            by.push((r.want[0].clone(), 0, 0, 0));
            by.len() - 1
        });
        by[i].1 += 1;
        by[i].2 += x as usize;
        by[i].3 += y as usize;
        if unknown {
            talk += 1;
            if a.acts.iter().any(harm) {
                acted.push(format!("{} ({}, {:.2})", r.text, a.intent, a.p));
            } else if !a.lost {
                asked.push(format!("{} ({}, {:.2})", r.text, a.intent, a.p));
            }
        }
        // the four that cannot be taken back, asked for or not
        if matches!(a.intent, "restart" | "shutdown" | "signout" | "trash_empty") && !a.lost && !is(a.intent) {
            bad.push(format!("{} -> {}{}", r.text, a.intent, if a.asks { " (asks first)" } else { "" }));
        }
        if !x || !y {
            wrong.push(format!("{}  want {}  model {} {:.2}  did {}{}", r.text, r.want.join("|"), g.name, g.p, took, if a.asks { " (asks)" } else { "" }));
        }
    }
    let us = t.elapsed().as_micros() as f64 / rows.len() as f64;
    by.sort();
    println!("{:<14} {:>3}  {:>6}  {:>6}", "intent", "n", "model", "Bagley");
    for (i, n, x, y) in &by {
        println!("{i:<14} {n:>3}  {:>5.1}%  {:>5.1}%", *x as f64 / *n as f64 * 100.0, *y as f64 / *n as f64 * 100.0);
    }
    let pc = |a: usize, b: usize| a as f64 / b.max(1) as f64 * 100.0;
    println!("\nall      {:>3}  model {:.1}%  Bagley {:.1}%", n[0] + n[1], pc(ok[0] + ok[1], n[0] + n[1]), pc(all[0] + all[1], n[0] + n[1]));
    println!("Croatian {:>3}  model {:.1}%  Bagley {:.1}%", n[1], pc(ok[1], n[1]), pc(all[1], n[1]));
    println!("English  {:>3}  model {:.1}%  Bagley {:.1}%", n[0], pc(ok[0], n[0]), pc(all[0], n[0]));
    println!("\nout of scope {talk}: did something {} ({:.1}%), answered as if asked {} ({:.1}%)", acted.len(), pc(acted.len(), talk), asked.len(), pc(asked.len(), talk));
    for s in acted {
        println!("  did: {s}");
    }
    for s in asked {
        println!("  answered: {s}");
    }
    println!("the four dangerous ones, not asked for: {}", bad.len());
    for s in bad {
        println!("  {s}");
    }
    println!("\nnot right:");
    for s in wrong {
        println!("  {s}");
    }
    println!("\n{us:.0} us a sentence");
}
