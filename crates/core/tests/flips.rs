use voozi_core::flips::*;

fn tok(b: &[u8], p: f32) -> Tok {
    Tok { bytes: b.to_vec(), p }
}

#[test]
fn watch_lookup_in_both_scripts() {
    assert_eq!(watch_entry("नहीं").unwrap().partners, &["ने"]);
    assert_eq!(watch_entry("Nahi").unwrap().word, "नहीं");
    assert_eq!(watch_entry("the").unwrap().word, "थे");
    assert!(watch_entry("नहीं,").is_none() && watch_entry("office").is_none());
    for w in WATCH {
        for p in w.partners {
            assert!(watch_entry(p).unwrap().partners.contains(&w.word), "{} {}", w.word, p);
        }
    }
}

#[test]
fn words_join_split_utf8_tokens() {
    let n = "नहीं".as_bytes();
    let w = words_from_tokens(&[
        tok(b" main", 0.9),
        tok(&[b" ", &n[..4]].concat(), 0.8),
        tok(&n[4..], 0.57),
        tok(",".as_bytes(), 0.2),
        tok(" है।".as_bytes(), 0.95),
    ]);
    assert_eq!(w.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["main", "नहीं", "है"]);
    assert_eq!(w[1].p, 0.57);
}

#[test]
fn split_or_lone_punctuation_counts_for_nothing() {
    let d = "।".as_bytes();
    let w = words_from_tokens(&[tok(" है".as_bytes(), 0.9), tok(&d[..2], 0.1), tok(&d[2..], 0.1), tok(b" .", 0.1)]);
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].text.as_str(), w[0].p), ("है", 0.9));
}

fn words(list: &[(&str, f32)]) -> Vec<Word> {
    list.iter().map(|&(t, p)| Word { text: t.into(), p }).collect()
}

fn ask(heard: &str, meant: &str, nth: usize) -> Ask {
    Ask { heard: heard.into(), meant: meant.into(), nth }
}

#[test]
fn asks_about_the_least_certain_partnered_watch_word() {
    let w = words(&[("ने", 0.6), ("मत", 0.1), ("ना", 0.2), ("है", 0.7), ("थी", 0.5), ("office", 0.1)]);
    assert_eq!(ask_for("ने मत ना है, थी। office", &w, 0.75), Some(ask("थी", "था", 0)));
    assert_eq!(ask_for("नहीं", &words(&[("नहीं", 0.75)]), 0.75), None);
    assert_eq!(ask_for("", &[], 0.75), None);
}

#[test]
fn ask_names_which_of_the_same_words() {
    let w = words(&[("ने", 0.9), ("कहा", 0.9), ("ने", 0.4)]);
    assert_eq!(ask_for("ने कहा ने।", &w, 0.75), Some(ask("ने", "नहीं", 1)));
    // The text splits differently from the tokens: the position cannot be trusted.
    assert_eq!(ask_for("ने कहाने।", &w, 0.75), None);
}

#[test]
fn splice_changes_only_the_nth_word() {
    let t = "Usne bola, ne? Main ne-kaha ne.";
    assert_eq!(count_words(t, &["ne"]), 2);
    assert_eq!(replace_nth_word(t, &["ne"], 1, "nahin").unwrap(), "Usne bola, ne? Main ne-kaha nahin.");
    assert_eq!(replace_nth_word("Ne bola", &["ne"], 0, "nahin").unwrap(), "Nahin bola");
    assert_eq!(replace_nth_word("मैं ने  कहा।", &["ने"], 0, "नहीं").unwrap(), "मैं नहीं  कहा।");
    assert!(replace_nth_word(t, &["ne"], 2, "nahin").is_none());
}

#[test]
fn fix_in_roman_after_cleanup() {
    let f = locate_fix("Maine bola tha ki main kal ne aaunga.", "मैंने बोला था कि मैं कल ने आऊँगा", &ask("ने", "नहीं", 0)).unwrap();
    assert_eq!(f, Fix { heard: "ne".into(), meant: "nahin".into(), corrected: "Maine bola tha ki main kal nahin aaunga.".into() });
    assert_eq!(locate_fix("Woh aaye the. The end.", "वो आए थे", &ask("थे", "थी", 0)), None);
}

#[test]
fn fix_in_devanagari_when_pasted_in_hindi() {
    let f = locate_fix("उसने कहा कि वो ने आएगा।", "उसने कहा कि वो ने आएगा", &ask("ने", "नहीं", 0)).unwrap();
    assert_eq!(f.corrected, "उसने कहा कि वो नहीं आएगा।");
    assert_eq!((f.heard.as_str(), f.meant.as_str()), ("ने", "नहीं"));
}

#[test]
fn fix_refused_when_counts_differ() {
    assert_eq!(locate_fix("Na, it is the na.", "ना", &ask("ना", "ने", 0)), None);
    assert_eq!(locate_fix("Main ne kaha.", "मैं ने कहा ने", &ask("ने", "नहीं", 1)), None);
    assert_eq!(locate_fix("Main ne कहा ने", "मैं ने कहा ने", &ask("ने", "नहीं", 1)), None);
}

#[test]
fn fix_never_lands_on_an_english_the() {
    let a = ask("थे", "था", 0);
    let raw = "the files वो लाए थे";
    assert_eq!(locate_fix("The files woh laaye the.", raw, &a), None);
    // Cleanup dropped the Hindi word: the one "the" left is the English article.
    assert_eq!(locate_fix("The files woh laaye.", raw, &a), None);
}

#[test]
fn fix_picks_the_asked_one_of_two_same_words() {
    let (raw, pasted) = ("वो ने आया और ये ने आएगा", "Woh ne aaya aur ye ne aayega.");
    assert_eq!(locate_fix(pasted, raw, &ask("ने", "नहीं", 0)).unwrap().corrected, "Woh nahin aaya aur ye ne aayega.");
    assert_eq!(locate_fix(pasted, raw, &ask("ने", "नहीं", 1)).unwrap().corrected, "Woh ne aaya aur ye nahin aayega.");
    assert_eq!(locate_fix(pasted, raw, &ask("ने", "नहीं", 2)), None);
}

#[test]
fn fix_keeps_punctuation_and_capitals() {
    assert_eq!(locate_fix("Ne, main nahi jaunga.", "ने मैं नहीं जाऊँगा", &ask("ने", "नहीं", 0)).unwrap().corrected, "Nahin, main nahi jaunga.");
    let f = locate_fix("Usne kaha, “Nahi!” Phir chala gaya.", "उसने कहा नहीं फिर चला गया", &ask("नहीं", "ने", 0)).unwrap();
    assert_eq!(f, Fix { heard: "nahi".into(), meant: "ne".into(), corrected: "Usne kaha, “Ne!” Phir chala gaya.".into() });
}

#[test]
fn fix_needs_text_on_both_sides() {
    let a = ask("ने", "नहीं", 0);
    for (pasted, raw) in [("", ""), ("", "मैं ने कहा"), ("Main ne kaha.", "")] {
        assert_eq!(locate_fix(pasted, raw, &a), None);
    }
}

#[test]
fn fix_tells_words_apart_by_their_marks() {
    let text = "वो हैं, यह है।";
    assert_eq!(locate_fix(text, text, &ask("है", "हैं", 0)).unwrap().corrected, "वो हैं, यह हैं।");
    assert_eq!(locate_fix(text, text, &ask("हैं", "है", 0)).unwrap().corrected, "वो है, यह है।");
    // ना inside नाम, and नहीं spelt with another nasal mark, are other words.
    assert_eq!(locate_fix("नाम नहीँ", "नाम नहीँ", &ask("ना", "ने", 0)), None);
    assert_eq!(locate_fix("नाम नहीँ", "नाम नहीँ", &ask("नहीं", "ने", 0)), None);
}

#[test]
fn fix_finds_the_spellings_mini_writes() {
    let f = locate_fix("Wo lunch par gaye thhe.", "वो lunch पर गए थे", &ask("थे", "था", 0)).unwrap();
    assert_eq!(f.corrected, "Wo lunch par gaye tha.");
    assert_eq!(locate_fix("Flight late thie.", "flight late थी", &ask("थी", "था", 0)).unwrap().heard, "thie");
}
