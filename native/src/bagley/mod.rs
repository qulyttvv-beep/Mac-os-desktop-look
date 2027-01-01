// Bagley, the assistant: a small model of our own that understands what is asked in Croatian and
// in English (model.rs), rules that find the numbers, times and names in it (parse.rs, names.rs),
// what he does (brain.rs) and how he says it (say.rs), and what he keeps an eye on (timers.rs).
pub mod brain;
mod eval;
pub mod llm;
pub mod model;
pub mod names;
pub mod parse;
pub mod say;
pub mod timers;
pub mod voice;

/// Switches for a look at him from the outside, with a made-up PC (brain::sample):
/// --bagley-ask "<sentence>" ["<next one>" ...] prints what was understood, said and would be done;
/// --bagley-voices says in which languages he can speak aloud here;
/// --bagley-eval [file] measures him on a list of sentences (tools/bagley/test.tsv).
pub fn cli(args: &[String]) -> bool {
    if let Some(i) = args.iter().position(|a| a == "--bagley-ask") {
        let mut c = brain::sample();
        let mut b = brain::Brain::seeded(say::Lang::Hr, 7);
        for s in &args[i + 1..] {
            let t = std::time::Instant::now();
            let r = b.ask(s, &c);
            let us = t.elapsed().as_micros();
            println!("> {s}");
            println!("  {} {:.3}{}{}  hr {:.1}  ({us} us)", r.intent, r.p, if r.lost { "  lost" } else { "" }, if r.asks { "  asks" } else { "" }, b.croatian(s));
            println!("  {}", r.say.replace('\u{a0}', " "));
            for a in &r.acts {
                println!("  -> {a:?}");
                brain::pretend(&mut c, a);
            }
            if let Some(c) = &r.card {
                println!("  [] {c:?}");
            }
            if !r.chips.is_empty() {
                println!("  () {}", r.chips.join(" | "));
            }
        }
        return true;
    }
    if args.iter().any(|a| a == "--bagley-voices") {
        let [hr, en] = voice::known();
        println!("Croatian: {hr}, English: {en}");
        return true;
    }
    if let Some(i) = args.iter().position(|a| a == "--bagley-eval") {
        eval::run(args.get(i + 1).map(|s| s.as_str()));
        return true;
    }
    false
}
