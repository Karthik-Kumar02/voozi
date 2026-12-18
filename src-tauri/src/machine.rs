//! Machine probes (spec section 2): RAM, free disk, and the model they choose.
use voozi_core::models::{DEFAULT_SPEED, ModelSpec, best_offered, pick};
use voozi_core::settings::{Settings, Speed};
use std::path::Path;
use std::process::Command;

const GB: u64 = 1 << 30;

/// Bytes to whole GB, rounded to the nearest.
pub fn parse_gb(bytes: u64) -> u64 {
    (bytes + GB / 2) / GB
}

pub(crate) fn run(program: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    let out = cmd.output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Some(text)
}

/// Installed RAM in GB. `VOOZI_RAM_GB` overrides the probe; 0 when the probe fails.
pub fn ram_gb() -> u64 {
    if let Some(gb) = std::env::var("VOOZI_RAM_GB").ok().and_then(|v| v.trim().parse().ok()) {
        return gb;
    }
    parse_gb(total_ram_bytes())
}

#[cfg(target_os = "macos")]
fn total_ram_bytes() -> u64 {
    run(Path::new("/usr/sbin/sysctl"), &["-n", "hw.memsize"])
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// Free space on the volume holding `dir`; 0 when unknown, so a download is refused rather than
/// started on a full disk.
pub fn free_bytes(dir: &Path) -> u64 {
    fs4::available_space(dir).unwrap_or(0)
}

/// The saved speed (or the default), dropped to Fast when this machine no longer qualifies for Best.
pub fn chosen_spec(s: &Settings) -> &'static ModelSpec {
    let mut speed = s.speed.unwrap_or(DEFAULT_SPEED);
    if speed == Speed::Best && !best_offered(ram_gb()) {
        speed = Speed::Fast;
    }
    pick(speed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gb_rounds_to_nearest() {
        assert_eq!(parse_gb(8_589_934_592), 8);
        assert_eq!(parse_gb(17_179_869_184), 16);
        assert_eq!(parse_gb(16_850_000_000), 16);
    }

    #[test]
    fn ram_override_wins() {
        // SAFETY: no other test in this crate reads or writes VOOZI_RAM_GB.
        unsafe { std::env::set_var("VOOZI_RAM_GB", "8") };
        assert_eq!(ram_gb(), 8);
    }
}
