use voozi_core::flips::*;

fn tok(b: &[u8], p: f32, t0: i64, t1: i64) -> Tok {
    Tok { bytes: b.to_vec(), p, t0, t1 }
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
        tok(b" main", 0.9, 0, 30),
        tok(&[b" ", &n[..4]].concat(), 0.8, 30, 50),
        tok(&n[4..], 0.57, 50, 70),
        tok(",".as_bytes(), 0.2, 70, 72),
        tok(" है।".as_bytes(), 0.95, 72, 90),
    ]);
    assert_eq!(w.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["main", "नहीं", "है"]);
    assert_eq!((w[1].p, w[1].t0, w[1].t1), (0.57, 0.30, 0.72));
}

#[test]
fn split_or_lone_punctuation_counts_for_nothing() {
    let d = "।".as_bytes();
    let w = words_from_tokens(&[tok(" है".as_bytes(), 0.9, 0, 30), tok(&d[..2], 0.1, 30, 31), tok(&d[2..], 0.1, 31, 32), tok(b" .", 0.1, 32, 33)]);
    assert_eq!(w.len(), 1);
    assert_eq!((w[0].text.as_str(), w[0].p), ("है", 0.9));
}

#[test]
fn unsure_picks_partnered_watch_words_lowest_first() {
    let w = |t: &str, p| Word { text: t.into(), p, t0: 0.0, t1: 0.1 };
    let words = [w("ने", 0.6), w("मत", 0.1), w("ना", 0.2), w("है", 0.7), w("थी", 0.5), w("office", 0.1)];
    assert_eq!(unsure(&words, 0.75), vec![4, 0]);
    assert!(unsure(&[w("नहीं", 0.75)], 0.75).is_empty());
}

#[test]
fn window_clamps_at_both_ends() {
    assert_eq!(window(0.4, 0.7, 5.0), (0.0, 2.2));
    assert_eq!(window(4.0, 4.6, 5.0), (2.5, 5.0));
    assert_eq!(sample_range((0.0, 2.2), 16_000), 0..16_000);
    assert_eq!(sample_range((2.5, 5.0), 64_000), 40_000..64_000);
    assert_eq!(sample_range((3.0, 2.0), 64_000).len(), 0);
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
