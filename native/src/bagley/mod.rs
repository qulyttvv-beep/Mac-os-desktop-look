// Bagley, the assistant: a small model of our own that understands what is asked in Croatian and
// in English (model.rs), rules that find the numbers, times and names in it (parse.rs), what he
// does and says (brain.rs).
pub mod model;
pub mod parse;

pub fn cli(_: &[String]) -> bool {
    false
}
