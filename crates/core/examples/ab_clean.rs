//! Cleans raw transcripts exactly as the app does with a bundled model: dictionary swaps, prompt, final punctuation.
//! usage: ab_clean <auto|hinglish|hindi|english> <dictionary.json> < raws.json > cleaned.json
//! Env: AB_URL, AB_TOKEN. Fails if any reply was skipped, so a dead engine never looks like a bad model.
use async_trait::async_trait;
use std::io::Read;
use voozi_core::dictionary::Dictionary;
use voozi_core::pipeline::{clean, finish_sentence_from};
use voozi_core::providers::{CleanupProvider, OpenAiProvider};
use voozi_core::settings::Language;

struct Bundled(OpenAiProvider);

#[async_trait]
impl CleanupProvider for Bundled {
    fn base_timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(8)
    }
    async fn clean(&self, system: &str, text: &str) -> anyhow::Result<String> {
        self.0.clean(system, text).await.map(|t| finish_sentence_from(&t, text))
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    anyhow::ensure!(args.len() == 3, "usage: ab_clean <language> <dictionary.json> < raws.json");
    let lang: Language = serde_json::from_value(args[1].as_str().into())?;
    let dict: Dictionary = serde_json::from_str(&std::fs::read_to_string(&args[2])?)?;
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s)?;
    let raws: Vec<String> = serde_json::from_str(&s)?;
    let p = Bundled(OpenAiProvider { base_url: std::env::var("AB_URL")?, token: std::env::var("AB_TOKEN")?, model: "mlx".into() });
    p.clean("Reply with OK.", "OK").await?; // load the model before the first timed reply
    let mut out = Vec::new();
    for (i, raw) in raws.iter().enumerate() {
        let c = clean(raw, &dict, lang, &p).await;
        anyhow::ensure!(c.skipped.is_none(), "item {i}: cleanup skipped ({:?})", c.skipped);
        out.push(c.text);
    }
    println!("{}", serde_json::to_string(&out)?);
    Ok(())
}
