//! Machine probes: free disk, and a helper to run system tools.
use std::path::Path;
use std::process::Command;

pub(crate) fn run(program: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    let out = cmd.output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Some(text)
}

/// Free space on the volume holding `dir`; 0 when unknown, so a download is refused rather than
/// started on a full disk.
pub fn free_bytes(dir: &Path) -> u64 {
    fs4::available_space(dir).unwrap_or(0)
}
