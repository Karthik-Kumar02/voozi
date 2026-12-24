//! Cleanup model catalog (spec section 2): every file pinned to a Hugging Face commit with
//! its size and sha256.

/// Tried when a catalog file's primary URL fails. Voozi Mini's primary URLs are in this same repo,
/// so for it this is only a second try, not a second host.
pub const MIRROR_BASE: &str = "https://huggingface.co/Karthik-Kumar02/voozi-models/resolve/main";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    Mlx,
}

#[derive(Debug)]
pub struct ModelFile {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// Primary URL, pinned to a commit so a repo update never changes the bytes.
    pub url: &'static str,
}

#[derive(Debug)]
pub struct ModelSpec {
    pub id: &'static str,
    pub engine: EngineKind,
    pub files: &'static [ModelFile],
    /// Memory in use while loaded, in GB.
    pub ram_gb: f32,
}

const fn f(name: &'static str, size: u64, sha256: &'static str, url: &'static str) -> ModelFile {
    ModelFile {
        name,
        size,
        sha256,
        url,
    }
}

// Voozi Mini 1: Qwen3-1.7B fine-tuned for dictation cleanup, MLX 4-bit (training/MODEL_CARD.md).
const VOOZI_MINI: &[ModelFile] = &[
    f(
        "chat_template.jinja",
        4168,
        "a55ee1b1660128b7098723e0abcd92caa0788061051c62d51cbe87d9cf1974d8",
        "https://huggingface.co/Karthik-Kumar02/voozi-models/resolve/f12d0babe31a43e6b92b8dac0e0650c00a93155c/mlx-voozi-mini-1/chat_template.jinja",
    ),
    f(
        "config.json",
        1021,
        "60eef70aeb7fa7d1f9a6d45069cc7ff0f5a11139155a96aaf9d3991c5d24e58a",
        "https://huggingface.co/Karthik-Kumar02/voozi-models/resolve/f12d0babe31a43e6b92b8dac0e0650c00a93155c/mlx-voozi-mini-1/config.json",
    ),
    f(
        "generation_config.json",
        239,
        "2325da0f15bb848e018c5ae071b7943332e9f871d6b60e2ed22ca97d4cb993d2",
        "https://huggingface.co/Karthik-Kumar02/voozi-models/resolve/f12d0babe31a43e6b92b8dac0e0650c00a93155c/mlx-voozi-mini-1/generation_config.json",
    ),
    f(
        "model.safetensors",
        968080400,
        "b574b9d3238c42b23310ddc77186add29de493bdc1189c7884fe294a708065c8",
        "https://huggingface.co/Karthik-Kumar02/voozi-models/resolve/f12d0babe31a43e6b92b8dac0e0650c00a93155c/mlx-voozi-mini-1/model.safetensors",
    ),
    f(
        "model.safetensors.index.json",
        49771,
        "b2e5b0437ba3dd97c262018713af2fea5c010a8a95d6e24ee6dd045f4cac8ce0",
        "https://huggingface.co/Karthik-Kumar02/voozi-models/resolve/f12d0babe31a43e6b92b8dac0e0650c00a93155c/mlx-voozi-mini-1/model.safetensors.index.json",
    ),
    f(
        "tokenizer.json",
        11422650,
        "be75606093db2094d7cd20f3c2f385c212750648bd6ea4fb2bf507a6a4c55506",
        "https://huggingface.co/Karthik-Kumar02/voozi-models/resolve/f12d0babe31a43e6b92b8dac0e0650c00a93155c/mlx-voozi-mini-1/tokenizer.json",
    ),
    f(
        "tokenizer_config.json",
        728,
        "5aa5069e1b0c0d623ce38e0df387e506b843e5c4d612a36d2e79e46a400e6450",
        "https://huggingface.co/Karthik-Kumar02/voozi-models/resolve/f12d0babe31a43e6b92b8dac0e0650c00a93155c/mlx-voozi-mini-1/tokenizer_config.json",
    ),
];

pub static CATALOG: &[ModelSpec] = &[ModelSpec {
    id: "mlx-voozi-mini-1",
    engine: EngineKind::Mlx,
    files: VOOZI_MINI,
    ram_gb: 1.7,
}];

/// The one bundled cleanup model. MLX needs macOS 14, which the bundle config enforces.
pub fn model() -> &'static ModelSpec {
    &CATALOG[0]
}

pub fn mirror_url(spec: &ModelSpec, f: &ModelFile) -> String {
    format!("{MIRROR_BASE}/{}/{}", spec.id, f.name)
}

pub fn total_bytes(spec: &ModelSpec) -> u64 {
    spec.files.iter().map(|f| f.size).sum()
}
