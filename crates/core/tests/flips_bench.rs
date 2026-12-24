//! Clip gate for meaning flips: what Whisper makes of a fixed set of clips, against a
//! saved baseline. Run it before and after every change to speech decoding.
//! VOOZI_MODEL=<ggml Whisper model> FLIPS_CLIPS=<folder with refs.tsv and <id>.wav>
//! refs.tsv lines: id<TAB>english|hindi|hinglish<TAB>reference text
//! FLIPS_SAVE=<file> writes the rows; FLIPS_BASELINE=<file> asserts against saved rows;
//! FLIPS_MUST_FIX=<id,id> requires every watch word of those clips to be right under Auto.
//! Row: id setting lang cer watch_bits text_hash main_ms rechecks recheck_ms asked
//! Privacy: clips may be private recordings. Only ids, numbers and hashes are ever printed
//! or saved, never reference or heard text.
//!
//! Synthetic set: scripts/make-flip-clips.sh <dir>, then FLIPS_CLIPS=<dir>.
//! Run on a quiet machine (main_ms is checked):
//! cargo test --release -p voozi-core --test flips_bench -- --ignored --nocapture flips_gate
mod common;
use common::cer::{cer, read_wav};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Instant;
use voozi_core::asr::{Transcriber, WhisperAsr};
use voozi_core::flips::{WATCH, count_words};
use voozi_core::settings::Language;

// Gate knobs. Never loosen one to make a run pass.
/// Percentage points of CER a clip may get worse by.
const CER_SLACK: f32 = 1.0;
const MAIN_SLACK: f64 = 1.05;
const MAIN_NOISE_MS: f64 = 200.0;
const RECHECK_BUDGET_MS: u64 = 500;

struct Row {
    id: String,
    setting: String,
    lang: String,
    cer: f32,
    watch_bits: String,
    text_hash: String,
    main_ms: u64,
    rechecks: usize,
    recheck_ms: u64,
    asked: bool,
}

impl Row {
    fn to_tsv(&self) -> String {
        format!(
            "{}\t{}\t{}\t{:.1}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.id, self.setting, self.lang, self.cer, self.watch_bits, self.text_hash,
            self.main_ms, self.rechecks, self.recheck_ms, self.asked
        )
    }

    fn from_tsv(line: &str) -> Row {
        let c: Vec<&str> = line.split('\t').collect();
        assert_eq!(c.len(), 10, "bad row: {line}");
        Row {
            id: c[0].into(),
            setting: c[1].into(),
            lang: c[2].into(),
            cer: c[3].parse().unwrap(),
            watch_bits: c[4].into(),
            text_hash: c[5].into(),
            main_ms: c[6].parse().unwrap(),
            rechecks: c[7].parse().unwrap(),
            recheck_ms: c[8].parse().unwrap(),
            asked: c[9].parse().unwrap(),
        }
    }
}

/// One `1`/`0` per watch word in the reference, in watch-list order: `1` when the
/// hypothesis has it the same number of times.
fn watch_bits(reference: &str, hyp: &str) -> String {
    WATCH
        .iter()
        .filter_map(|w| {
            let want = count_words(reference, &[w.word]);
            (want > 0).then(|| if count_words(hyp, &[w.word]) == want { '1' } else { '0' })
        })
        .collect()
}

/// One message per broken rule; empty when `new` passes against `base`.
fn gate(base: &[Row], new: &[Row], must_fix: &[&str]) -> Vec<String> {
    let mut bad = Vec::new();
    let same = |a: &Row, b: &Row| a.id == b.id && a.setting == b.setting;
    for n in new {
        let at = format!("{} {}", n.id, n.setting);
        let Some(b) = base.iter().find(|b| same(b, n)) else {
            bad.push(format!("{at}: not in the baseline"));
            continue;
        };
        // "-" is a baseline recorded before the decoder reported its language.
        if b.lang != "-" && n.lang != b.lang {
            bad.push(format!("{at}: lang {} was {}", n.lang, b.lang));
        }
        if n.cer > b.cer + CER_SLACK {
            bad.push(format!("{at}: cer {:.1} was {:.1}", n.cer, b.cer));
        }
        if n.watch_bits.len() != b.watch_bits.len() || b.watch_bits.chars().zip(n.watch_bits.chars()).any(|p| p == ('1', '0')) {
            bad.push(format!("{at}: watch bits {} were {}", n.watch_bits, b.watch_bits));
        }
        if n.rechecks == 0 && (n.text_hash != b.text_hash || n.recheck_ms != 0) {
            bad.push(format!("{at}: nothing re-listened, but hash {} was {}, recheck_ms {}", n.text_hash, b.text_hash, n.recheck_ms));
        }
        if n.recheck_ms > RECHECK_BUDGET_MS * n.rechecks as u64 {
            bad.push(format!("{at}: recheck_ms {} over budget for {} rechecks", n.recheck_ms, n.rechecks));
        }
    }
    for b in base.iter().filter(|b| !new.iter().any(|n| same(b, n))) {
        bad.push(format!("{} {}: in the baseline, not run", b.id, b.setting));
    }
    let sum = |rows: &[Row]| rows.iter().map(|r| r.main_ms).sum::<u64>() as f64;
    let limit = sum(base) * MAIN_SLACK + MAIN_NOISE_MS;
    if sum(new) > limit {
        bad.push(format!("main_ms sum {} over {limit:.0}", sum(new)));
    }
    for id in must_fix {
        let fixed = new.iter().any(|r| r.id == *id && r.setting == "auto" && !r.watch_bits.is_empty() && !r.watch_bits.contains('0'));
        if !fixed {
            bad.push(format!("{id}: a watch word is still wrong or missing under auto"));
        }
    }
    bad
}

#[test]
#[ignore]
fn flips_gate() {
    let model = std::env::var("VOOZI_MODEL").expect("set VOOZI_MODEL");
    let dir = PathBuf::from(std::env::var("FLIPS_CLIPS").expect("set FLIPS_CLIPS"));
    let refs = std::fs::read_to_string(dir.join("refs.tsv")).unwrap();
    let asr = WhisperAsr::load(Path::new(&model)).unwrap();
    let mut rows: Vec<Row> = Vec::new();
    let mut warm = false;
    for line in refs.lines().filter(|l| !l.trim().is_empty()) {
        let mut cols = line.splitn(3, '\t');
        let (id, setting, reference) = (cols.next().unwrap(), cols.next().unwrap_or(""), cols.next().unwrap_or(""));
        let own = match setting {
            "english" => Language::English,
            "hindi" => Language::Hindi,
            "hinglish" => Language::Hinglish,
            _ => panic!("{id}: setting must be english, hindi or hinglish"),
        };
        let pcm = read_wav(&dir.join(format!("{id}.wav")));
        // The first decode pays for one-off GPU setup; keep it out of main_ms.
        if !warm {
            asr.transcribe(&pcm, Language::Auto).unwrap();
            warm = true;
        }
        for (name, lang) in [("auto", Language::Auto), (setting, own)] {
            let t = Instant::now();
            let text = asr.transcribe(&pcm, lang).unwrap();
            let main_ms = t.elapsed().as_millis() as u64;
            let row = Row {
                id: id.into(),
                setting: name.into(),
                lang: "-".into(),
                cer: (cer(reference, &text) * 100.0) as f32,
                watch_bits: watch_bits(reference, &text),
                text_hash: Sha256::digest(text.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect(),
                main_ms,
                rechecks: 0,
                recheck_ms: 0,
                asked: false,
            };
            println!("CLIP {}", row.to_tsv());
            rows.push(row);
        }
    }
    assert!(!rows.is_empty(), "no clips in refs.tsv");
    let bits = || rows.iter().flat_map(|r| r.watch_bits.chars());
    println!(
        "FLIPS n {} mean_cer {:.2} watch_ok {}/{} rechecks {} asked {}",
        rows.len(),
        rows.iter().map(|r| r.cer).sum::<f32>() / rows.len() as f32,
        bits().filter(|&c| c == '1').count(),
        bits().count(),
        rows.iter().map(|r| r.rechecks).sum::<usize>(),
        rows.iter().filter(|r| r.asked).count()
    );
    if let Ok(path) = std::env::var("FLIPS_SAVE") {
        std::fs::write(path, rows.iter().map(|r| r.to_tsv() + "\n").collect::<String>()).unwrap();
    }
    if let Ok(path) = std::env::var("FLIPS_BASELINE") {
        let base: Vec<Row> = std::fs::read_to_string(path).unwrap().lines().map(Row::from_tsv).collect();
        let must_fix = std::env::var("FLIPS_MUST_FIX").unwrap_or_default();
        let bad = gate(&base, &rows, &must_fix.split(',').filter(|s| !s.is_empty()).collect::<Vec<_>>());
        for m in &bad {
            println!("GATE {m}");
        }
        assert!(bad.is_empty(), "clip gate failed: {} rule(s)", bad.len());
    }
}

#[test]
fn watch_bits_count_each_word() {
    assert_eq!(watch_bits("मैं नहीं आऊँगा, वो भी नहीं", "मैं ने आऊँगा, वो भी नहीं"), "0");
    assert_eq!(watch_bits("वो आई थी और खुश थी", "वो आई थी और खुश थी"), "1");
    assert_eq!(watch_bits("see you at five", "see you at 5"), "");
    assert_eq!(watch_bits("ने कहा था", "ने कहा थे"), "10");
}

#[test]
fn gate_flags_each_rule() {
    let r = |id: &str, lang: &str, cer: f32, bits: &str, hash: &str, rechecks: usize, recheck_ms: u64| Row {
        id: id.into(), setting: "auto".into(), lang: lang.into(), cer, watch_bits: bits.into(),
        text_hash: hash.into(), main_ms: 1400, rechecks, recheck_ms, asked: false,
    };
    let base = [r("a", "hi", 10.0, "10", "aaa", 0, 0), r("hg1", "en", 12.0, "0", "bbb", 0, 0)];
    assert!(gate(&base, &[r("a", "hi", 10.9, "11", "ccc", 1, 450), r("hg1", "en", 9.0, "1", "ddd", 1, 400)], &["hg1"]).is_empty());
    assert_eq!(gate(&base, &[r("a", "en", 10.0, "10", "aaa", 0, 0), r("hg1", "en", 12.0, "0", "bbb", 0, 0)], &[]).len(), 1);
    assert_eq!(gate(&base, &[r("a", "hi", 11.5, "00", "aaa", 0, 0), r("hg1", "en", 12.0, "0", "zzz", 0, 0)], &["hg1"]).len(), 4);
    assert_eq!(gate(&base, &[r("a", "hi", 10.0, "10", "ccc", 1, 900), r("hg1", "en", 12.0, "0", "bbb", 0, 0)], &[]).len(), 1);
}

#[test]
fn gate_flags_slow_runs_and_missing_rows() {
    let line = |id: &str, ms: u64| format!("{id}\tauto\t-\t0.0\t\taaa\t{ms}\t0\t0\tfalse");
    let rows = |l: &[(&str, u64)]| l.iter().map(|&(id, ms)| Row::from_tsv(&line(id, ms))).collect::<Vec<_>>();
    let base = rows(&[("a", 1000), ("b", 1000)]);
    assert!(gate(&base, &rows(&[("a", 1300), ("b", 1000)]), &[]).is_empty());
    assert_eq!(gate(&base, &rows(&[("a", 1301), ("b", 1000)]), &[]).len(), 1);
    assert_eq!(gate(&base, &rows(&[("a", 1000)]), &[]).len(), 1);
    assert_eq!(gate(&base, &rows(&[("a", 1000), ("c", 1000)]), &[]).len(), 2);
}

#[test]
fn rows_round_trip_and_clips_parse() {
    let line = "hg1\tauto\ten\t12.0\t10\tabcdef012345\t1400\t1\t420\ttrue";
    assert_eq!(Row::from_tsv(line).to_tsv(), line);
    let clips = include_str!("fixtures/flips/clips.tsv");
    assert!(clips.lines().count() >= 24);
    for l in clips.lines() {
        assert_eq!(l.split('\t').count(), 4, "{l}");
    }
}
