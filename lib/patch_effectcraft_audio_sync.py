#!/usr/bin/env python3
"""Patch EffectCraft audio_out.rs and ui-egui/src/audio.rs for Android AAudio latency spikes."""
from pathlib import Path

HELPER = '''
const MAX_PLAUSIBLE_OUTPUT_LATENCY_SECS: f64 = 0.5;

fn sanitize_output_latency_frames(
    dev_lat_secs: f64,
    rate: f64,
    callback_frames: usize,
    last_valid_dev_frames: &mut u64,
) -> (u64, bool) {
    let buf_frames = callback_frames as u64;
    if dev_lat_secs.is_finite()
        && dev_lat_secs >= 0.0
        && dev_lat_secs <= MAX_PLAUSIBLE_OUTPUT_LATENCY_SECS
    {
        let dev_frames = (dev_lat_secs * rate).round() as u64;
        *last_valid_dev_frames = dev_frames;
        (dev_frames.saturating_add(buf_frames), false)
    } else {
        ((*last_valid_dev_frames).saturating_add(buf_frames), true)
    }
}
'''

def patch_audio_out(path: Path) -> None:
    text = path.read_text(encoding="utf-8")
    if "sanitize_output_latency_frames" in text:
        return

    # 1. Insert helper before #[cfg(test)] or at end of file
    if "#[cfg(test)]" in text:
        text = text.replace("#[cfg(test)]", HELPER + "\n#[cfg(test)]", 1)
    else:
        text = text + "\n" + HELPER

    # 2. Add callback state for last valid latency & single-shot warning
    stereo_decl = "let mut stereo: Vec<f32> = Vec::new();"
    if stereo_decl not in text:
        raise RuntimeError(f"Expected stereo buffer declaration missing in {path}")
    text = text.replace(
        stereo_decl,
        stereo_decl + "\n    let mut last_valid_dev_frames: u64 = 0;\n    let mut warned_bad_ts = false;",
        1,
    )

    # 3. Replace unbounded latency.store(...) in both cpal 0.16 and 0.18 variants
    old_store = "latency.store((dev_lat * rate) as u64 + frames as u64, Ordering::Relaxed);"
    if old_store not in text:
        raise RuntimeError(f"Expected latency.store line missing in {path}")
    new_store = (
        "let (lat_frames, bad_ts) = sanitize_output_latency_frames("
        "dev_lat, rate, frames, &mut last_valid_dev_frames);\n"
        "            if bad_ts && !warned_bad_ts {\n"
        "                warned_bad_ts = true;\n"
        '                log::warn!("audio output: ignoring invalid AAudio timestamp latency ({dev_lat:.3}s); fallback={lat_frames} frames");\n'
        "            }\n"
        "            latency.store(lat_frames, Ordering::Relaxed);"
    )
    text = text.replace(old_store, new_store, 1)

    # 4. Reset stored latency at the beginning of CpalOut::start()
    old_clone = "let latency = self.latency.clone();"
    if old_clone not in text:
        raise RuntimeError(f"Expected self.latency.clone() missing in {path}")
    text = text.replace(
        old_clone,
        "self.latency.store(0, Ordering::Relaxed);\n        " + old_clone,
        1,
    )

    path.write_text(text, encoding="utf-8")

def patch_ui_audio_clock(src_root: Path) -> None:
    audio_rs = src_root / "crates" / "ui-egui" / "src" / "audio.rs"
    if not audio_rs.is_file():
        return
    _run_boa_android_patch(src_root)
    text = audio_rs.read_text(encoding="utf-8")
    old_call = "clock_sample(&self.span, self.feed.consumed(), self.device.latency_frames())"
    new_call = "clock_sample(&self.span, self.feed.consumed(), self.device.latency_frames().min(self.rate as u64))"
    if new_call in text:
        return
    if old_call not in text:
        raise RuntimeError(f"Expected clock_sample call missing in {audio_rs}")
    audio_rs.write_text(text.replace(old_call, new_call, 1), encoding="utf-8")


def _run_boa_android_patch(src_root: Path) -> None:
    import importlib.util as _ilu
    boa_script = Path(__file__).resolve().parent / "patch_effectcraft_boa_android.py"
    if not boa_script.is_file():
        raise RuntimeError(f"Missing Boa Android patcher: {boa_script}")
    spec = _ilu.spec_from_file_location("_ec_boa", boa_script)
    mod = _ilu.module_from_spec(spec)
    spec.loader.exec_module(mod)
    mod.patch_repo(src_root)
