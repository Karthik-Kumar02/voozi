//! Prints `prompt::system_prompt(lang, hints, Natural)`. Hints JSON on stdin: [["Karthik", ["kartik"]], ...].
//! usage: print_prompt <auto|hinglish|hindi|english>
use std::io::Read;
use voozi_core::prompt::system_prompt;
use voozi_core::settings::{Language, Punctuation};

fn main() {
    let lang = match std::env::args().nth(1).as_deref() {
        Some("auto") => Language::Auto,
        Some("hinglish") => Language::Hinglish,
        Some("hindi") => Language::Hindi,
        Some("english") => Language::English,
        _ => {
            eprintln!("usage: print_prompt <auto|hinglish|hindi|english> < hints.json");
            std::process::exit(2);
        }
    };
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).unwrap();
    let hints: Vec<(String, Vec<String>)> = serde_json::from_str(&s).expect("hints must be [[word, [heard...]], ...]");
    print!("{}", system_prompt(lang, &hints, Punctuation::Natural));
}
