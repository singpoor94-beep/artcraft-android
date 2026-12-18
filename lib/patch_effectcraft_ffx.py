#!/usr/bin/env python3
"""Patch EffectCraft source to add After Effects .ffx preset support."""

from pathlib import Path


FFX_RS = r'''//! After Effects animation preset (`.ffx`) importer.

use effectcraft_keyframe::Value;
use effectcraft_project::build::Ids;
use effectcraft_project::{LayerId, PropGroup, Property as EcProp};
use effectcraft_time::FrameRate;

use crate::container::{
    Chunk, Effect as AepEffect, EffectDefinitions, PropGroup as AepPropGroup, PropNode,
    Property as AepProp, parse_ffx,
};
use crate::import::AepImportError;
use crate::import::effects::{LayerCtx, PendingLayerRef, import_ffx_effect};
use crate::import::props::{Kind, import_expression, import_keys};
use crate::import::report::Collector;
use crate::import::time::TimeMap;

pub struct FfxPreset {
    pub effects: Vec<PropGroup>,
    pub props: Vec<(String, EcProp)>,
    pub skipped: Vec<String>,
}

fn cstr_lossy(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

fn tdsp_segments(tdsp: &Chunk<'_>) -> Vec<String> {
    let mut out = Vec::new();
    for child in tdsp.children() {
        if child.is_list(b"tdsi") {
            if let Some(bytes) = child.child(b"tdmn").and_then(|c| c.bytes()) {
                let s = cstr_lossy(bytes);
                if !s.is_empty() {
                    out.push(s);
                }
            }
        }
    }
    out
}

fn transform_target(ae_name: &str, comp_size: (u32, u32)) -> Option<(&'static str, Kind, Value)> {
    let (w, h) = (f64::from(comp_size.0), f64::from(comp_size.1));
    match ae_name {
        "ADBE Anchor Point" => Some((
            "transform/anchor",
            Kind::Anchor(w, h),
            Value::Vec3([0.0, 0.0, 0.0]),
        )),
        "ADBE Position" => Some((
            "transform/position",
            Kind::Position,
            Value::Vec3([w * 0.5, h * 0.5, 0.0]),
        )),
        "ADBE Scale" => Some((
            "transform/scale",
            Kind::Scale,
            Value::Vec3([100.0, 100.0, 100.0]),
        )),
        "ADBE Rotate Z" | "ADBE Rotation" => {
            Some(("transform/rotation", Kind::Rotation, Value::Scalar(0.0)))
        }
        "ADBE Opacity" => Some(("transform/opacity", Kind::Opacity, Value::Scalar(100.0))),
        _ => None,
    }
}

fn import_tdbs_prop(
    node: &AepProp<'_, '_>,
    prop_path: &str,
    kind: Kind,
    default_val: Value,
    tm: &TimeMap,
    col: &mut Collector,
) -> (String, EcProp) {
    let base = node
        .static_value()
        .and_then(|v| kind.value(&v))
        .unwrap_or(default_val);
    let mut ec_prop = EcProp::new(0, "", "", base);
    if node.is_animated() {
        import_keys(node, kind, "Preset", prop_path, tm, &mut ec_prop, col);
    }
    import_expression(node, &mut ec_prop, col);
    (prop_path.to_string(), ec_prop)
}

pub fn import_ffx(
    bytes: &[u8],
    comp_size: (u32, u32),
    frame_rate: FrameRate,
    layer_id: LayerId,
) -> Result<FfxPreset, AepImportError> {
    let file = parse_ffx(bytes)?;
    let besc = file
        .chunks
        .iter()
        .find(|c| c.is_list(b"besc"))
        .ok_or(AepImportError::NoProject)?;

    let mut paths: Vec<Vec<String>> = Vec::new();
    let mut payloads: Vec<&Chunk<'_>> = Vec::new();
    let mut saw_sentinel = false;

    for child in besc.children() {
        if !saw_sentinel {
            if child.is_list(b"tdsp") {
                let segs = tdsp_segments(child);
                if segs.iter().any(|s| s == "ADBE End of path sentinel") {
                    saw_sentinel = true;
                } else if !segs.is_empty() {
                    paths.push(segs);
                }
            }
        } else if child.is_list(b"sspc") || child.is_list(b"tdbs") || child.is_list(b"tdgp") {
            payloads.push(child);
        }
    }

    let mut aep_effects: Vec<AepEffect<'_, '_>> = Vec::new();
    let mut non_effect_items: Vec<(&[String], &Chunk<'_>)> = Vec::new();

    for (path, chunk) in paths.iter().zip(payloads.iter()) {
        if chunk.is_list(b"sspc") {
            let match_name = path
                .last()
                .cloned()
                .unwrap_or_else(|| "Unknown".to_string());
            aep_effects.push(AepEffect::from_ffx_chunk(match_name, chunk));
        } else {
            non_effect_items.push((path.as_slice(), *chunk));
        }
    }

    let defs = EffectDefinitions::from_effects(&aep_effects);
    let fps = frame_rate.as_f64().max(1.0);
    let timescale = ((fps * 100.0).round() as u32).max(100);
    let tm = TimeMap {
        timescale,
        frame_duration: 100,
        rate: frame_rate,
    };
    let cx = LayerCtx {
        comp: "Preset",
        layer: "Preset",
        aep_id: 0,
        ec_id: layer_id,
        size: comp_size,
        tm: &tm,
    };

    let mut next_id = 1u64;
    let mut ids = Ids(&mut next_id);
    let mut refs: Vec<PendingLayerRef> = Vec::new();
    let mut col = Collector::default();

    let mut effects = Vec::new();
    let mut props = Vec::new();
    let mut skipped = Vec::new();

    for fx in &aep_effects {
        match import_ffx_effect(&defs, fx, &cx, &mut ids, &mut refs, &mut col) {
            Ok(group) => effects.push(group),
            Err(name) => skipped.push(name),
        }
    }

    for (path, chunk) in non_effect_items {
        let last = path.last().map(String::as_str).unwrap_or("");
        if chunk.is_list(b"tdbs") {
            if let Some((ec_path, kind, default_val)) = transform_target(last, comp_size) {
                if let Some(node) = AepProp::from_chunk(chunk) {
                    props.push(import_tdbs_prop(
                        &node,
                        ec_path,
                        kind,
                        default_val,
                        &tm,
                        &mut col,
                    ));
                }
            } else {
                skipped.push(path.join(" / "));
            }
        } else if chunk.is_list(b"tdgp") && last == "ADBE Transform Group" {
            if let Some(grp) = AepPropGroup::from_chunk(chunk) {
                for ae_name in [
                    "ADBE Anchor Point",
                    "ADBE Position",
                    "ADBE Scale",
                    "ADBE Rotate Z",
                    "ADBE Rotation",
                    "ADBE Opacity",
                ] {
                    if let Some(PropNode::Property(node)) = grp.get(ae_name) {
                        if let Some((ec_path, kind, default_val)) =
                            transform_target(ae_name, comp_size)
                        {
                            props.push(import_tdbs_prop(
                                &node,
                                ec_path,
                                kind,
                                default_val,
                                &tm,
                                &mut col,
                            ));
                        }
                    }
                }
            }
        } else {
            skipped.push(path.join(" / "));
        }
    }

    Ok(FfxPreset {
        effects,
        props,
        skipped,
    })
}
'''


READ_FFX_ADDITION = r'''
pub fn parse_ffx(data: &[u8]) -> Result<AepFile<'_>, AepError> {
    parse_ffx_with_limits(data, Limits::default())
}

pub fn parse_ffx_with_limits(data: &[u8], limits: Limits) -> Result<AepFile<'_>, AepError> {
    if id4(data, 0) != Some(*b"RIFX") {
        return Err(AepError::NotRifx);
    }
    let declared = u64::from(be32(data, 4).ok_or(AepError::NotRifx)?);
    let form = id4(data, 8).ok_or(AepError::NotRifx)?;
    if &form != b"FaFX" {
        return Err(AepError::BadFormType(form));
    }
    let available = (data.len() as u64).saturating_sub(8);
    if declared < 4 || declared > available {
        return Err(AepError::Truncated { declared, available });
    }
    let end = usize::try_from(declared)
        .map_err(|_| AepError::TooLarge)?
        .checked_add(8)
        .ok_or(AepError::TooLarge)?;
    let mut parser = Parser {
        data,
        limits,
        count: 0,
    };
    let chunks = parser.sequence(12, end, 1)?;
    let trailer = data.get(end..).unwrap_or(&[]);
    Ok(AepFile {
        chunks,
        trailer: Cow::Borrowed(trailer),
    })
}
'''


EFFECTS_CONTAINER_ADDITION = r'''
impl<'f, 'a> Effect<'f, 'a> {
    pub fn from_ffx_chunk(match_name: String, chunk: &'f Chunk<'a>) -> Self {
        Self { match_name, chunk }
    }
}

impl<'f, 'a> EffectDefinitions<'f, 'a> {
    pub fn from_effects(effects: &[Effect<'f, 'a>]) -> Self {
        let mut instances = HashMap::new();
        for fx in effects {
            if fx.has_own_definitions() {
                if let Some(part) = fx.chunk().child_list(b"parT") {
                    instances
                        .entry(fx.match_name().to_string())
                        .or_insert(part);
                }
            }
        }
        Self {
            by_name: HashMap::new(),
            instances,
        }
    }
}
'''


IMPORT_FFX_EFFECT_FN = r'''
fn import_plugin_fallback<'f, 'a>(
    defs: &EffectDefinitions<'f, 'a>,
    fx: &AepEffect<'f, 'a>,
    cx: &LayerCtx<'_>,
    ids: &mut Ids<'_>,
    shown: &str,
    col: &mut Collector,
) -> Option<PropGroup> {
    let size = [f64::from(cx.size.0), f64::from(cx.size.1)];
    match fx.match_name() {
        "S_Sharpen" => {
            let spec = effectcraft_effects::find("ec.blur.sharpen")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            if let Some(on) = fx.enabled() {
                group.enabled = on;
            }
            for p in defs.params(fx) {
                let lname = p.name.to_ascii_lowercase();
                if matches!(
                    p.kind,
                    ParamKind::FloatSlider | ParamKind::FixedSlider | ParamKind::IntSlider
                ) && (lname.contains("sharpen") || lname.contains("amount"))
                {
                    if let Some(node) = p.stored() {
                        if let Some(prop) = group.get_mut("amount") {
                            if let Some(vals) = node.static_value() {
                                if let Some(&raw) = vals.first() {
                                    if raw.is_finite() {
                                        let scaled = if raw.abs() <= 5.0 {
                                            raw * 100.0
                                        } else {
                                            raw
                                        };
                                        prop.value = Value::Scalar(scaled.clamp(0.0, 500.0));
                                    }
                                }
                            }
                            if node.is_animated() {
                                crate::import::props::import_keys(
                                    &node,
                                    Kind::EffectNumber(100.0),
                                    cx.layer,
                                    "amount",
                                    cx.tm,
                                    prop,
                                    col,
                                );
                            }
                        }
                        break;
                    }
                }
            }
            Some(group)
        }
        "S_Glow" | "Deep Glow" => {
            let spec = effectcraft_effects::find("ec.stylize.glow")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            if let Some(on) = fx.enabled() {
                group.enabled = on;
            }
            Some(group)
        }
        _ => None,
    }
}

pub(crate) fn import_ffx_effect<'f, 'a>(
    defs: &EffectDefinitions<'f, 'a>,
    fx: &AepEffect<'f, 'a>,
    cx: &LayerCtx<'_>,
    ids: &mut Ids<'_>,
    refs: &mut Vec<PendingLayerRef>,
    col: &mut Collector,
) -> Result<PropGroup, String> {
    let shown = fx
        .display_name()
        .unwrap_or_else(|| fx.match_name().to_string());
    if let Some(map) = EFFECTS.iter().find(|m| m.match_name == fx.match_name()) {
        let Some(spec) = effectcraft_effects::find(map.effect) else {
            return Err(format!("{shown} ({})", fx.match_name()));
        };
        if defs.source(fx) == DefinitionSource::Missing {
            return Err(format!("{shown} ({})", fx.match_name()));
        }
        let size = [f64::from(cx.size.0), f64::from(cx.size.1)];
        let mut group = effectcraft_effects::instantiate(spec, ids, &shown, size);
        if let Some(on) = fx.enabled() {
            group.enabled = on;
        }
        let params = defs.params(fx);
        if map.extra == Extra::Lumetri {
            crate::import::lumetri::import_lumetri(
                fx,
                &params,
                cx,
                &shown,
                ParamOut {
                    group: &mut group,
                    refs: &mut *refs,
                    col: &mut *col,
                },
            );
        } else if map.extra == Extra::Cryptomatte {
            import_cryptomatte(fx, &params, cx, &shown, &mut group, col);
        } else {
            for p in &params {
                import_param(
                    fx,
                    map,
                    p,
                    cx,
                    &shown,
                    ParamOut {
                        group: &mut group,
                        refs: &mut *refs,
                        col: &mut *col,
                    },
                );
            }
        }
        return Ok(group);
    }
    if let Some(group) = import_plugin_fallback(defs, fx, cx, ids, &shown, col) {
        return Ok(group);
    }
    Err(format!("{shown} ({})", fx.match_name()))
}
'''


APPLY_FFX_HELPER = r'''
fn apply_ffx_preset(s: &mut Session, p: &Value, path: &str, bytes: &[u8]) -> Result<Value> {
    let (cid, ids) = layers_p(s, p)?;
    if ids.is_empty() {
        return Err(bad("anim.applyPreset", "select a layer"));
    }
    s.prefs.push_recent_preset(path);
    s.save_prefs();
    s.prefs_revision += 1;

    let t = s.time();
    let comp = s.project.comp(cid).ok_or(EngineError::NoComp)?;
    let frame_rate = comp.frame_rate;
    let sizes: BTreeMap<LayerId, [f64; 2]> = ids
        .iter()
        .filter_map(|lid| {
            comp.layer(*lid)
                .map(|l| (*lid, effectcraft_render::effect_bounds(&s.project, comp, l).0))
        })
        .collect();
    let first_sz = sizes.get(&ids[0]).copied().unwrap_or([1920.0, 1080.0]);
    let comp_size = (
        first_sz[0].max(1.0).round() as u32,
        first_sz[1].max(1.0).round() as u32,
    );

    let mut ffx = effectcraft_aep::import::import_ffx(bytes, comp_size, frame_rate, ids[0])
        .map_err(|e| bad("anim.applyPreset", format!("invalid .ffx preset: {e}")))?;

    if let Some(first) = earliest_key(&ffx.effects) {
        for g in &mut ffx.effects {
            retime_effect(g, 1.0, "anim.applyPreset", |tk| {
                Ok(Tick(
                    tk.0.checked_sub(first.0)
                        .ok_or_else(|| effect_time_error("anim.applyPreset"))?,
                ))
            })?;
        }
    }
    let first_prop_key = ffx
        .props
        .iter()
        .flat_map(|(_, pr)| pr.keys.iter().map(|k| k.time))
        .min();
    if let Some(first) = first_prop_key {
        for (_, pr) in &mut ffx.props {
            for k in &mut pr.keys {
                k.time = Tick(k.time.0.saturating_sub(first.0));
            }
        }
    }

    if ffx.effects.is_empty() && ffx.props.is_empty() {
        let msg = if ffx.skipped.is_empty() {
            "no supported effects or properties found in .ffx".to_string()
        } else {
            format!(
                "no supported effects in .ffx (unsupported: {})",
                ffx.skipped.join(", ")
            )
        };
        return Err(bad("anim.applyPreset", msg));
    }

    let mut applied = 0;
    let mut skipped = ffx.skipped;
    s.edit("Apply Animation Preset", None, |proj, _| {
        let mut next = proj.next_id;
        for lid in &ids {
            let size = sizes.get(lid).copied().unwrap_or([100.0, 100.0]);
            let l = layer_mut(proj, cid, *lid)?;
            let lt = l.layer_time(t);
            if let Some(fx) = l.props.sub_mut("effects") {
                for g in &ffx.effects {
                    let mut g = g.clone();
                    let spec = match &g.kind {
                        GroupKind::Effect { effect } => effectcraft_effects::find(effect),
                        _ => None,
                    };
                    if let Some(spec) = spec {
                        effectcraft_effects::migrate::upgrade_instance(
                            spec,
                            &mut g,
                            &mut Ids(&mut next),
                            size,
                        );
                    }
                    retime_effect(&mut g, 1.0, "anim.applyPreset", |tk| {
                        Ok(Tick(
                            tk.0.checked_add(lt.0)
                                .ok_or_else(|| effect_time_error("anim.applyPreset"))?,
                        ))
                    })?;
                    g.reassign_uids(&mut next);
                    next += 1;
                    fx.children.push(Node::Group(g));
                    applied += 1;
                }
            }
            for (prop_path, src) in &ffx.props {
                let resolved = resolve_effect_path(l, prop_path);
                match l.props.prop_mut(&resolved) {
                    Some(pr)
                        if std::mem::discriminant(&pr.value)
                            == std::mem::discriminant(&src.value) =>
                    {
                        pr.value = src.value.clone();
                        pr.keys = src
                            .keys
                            .iter()
                            .cloned()
                            .map(|mut k| {
                                k.time += lt;
                                k
                            })
                            .collect();
                        if src.expr.is_some() {
                            pr.expr = src.expr.clone();
                        }
                        applied += 1;
                    }
                    _ => skipped.push(prop_path.clone()),
                }
            }
        }
        proj.next_id = next;
        Ok(())
    })?;
    Ok(json!({"applied": applied, "skipped": skipped}))
}
'''


def replace_once(path: Path, old: str, new: str, label: str) -> None:
    text = path.read_text(encoding="utf-8")
    if old not in text:
        raise RuntimeError(f"[{label}] anchor not found in {path}")
    path.write_text(text.replace(old, new, 1), encoding="utf-8")


def patch_aep_container(src: Path) -> None:
    read_rs = src / "crates/aep/src/container/read.rs"
    text = read_rs.read_text(encoding="utf-8")
    if "pub fn parse_ffx(" not in text:
        anchor = "fn be32(data: &[u8], at: usize) -> Option<u32> {"
        replace_once(read_rs, anchor, READ_FFX_ADDITION + "\n" + anchor, "read.rs")

    container_rs = src / "crates/aep/src/container.rs"
    text = container_rs.read_text(encoding="utf-8")
    if "parse_ffx" not in text:
        replace_once(
            container_rs,
            "pub use read::{Limits, parse, parse_with_limits};",
            "pub use read::{Limits, parse, parse_ffx, parse_ffx_with_limits, parse_with_limits};",
            "container.rs",
        )

    effects_rs = src / "crates/aep/src/container/effects.rs"
    text = effects_rs.read_text(encoding="utf-8")
    if "pub fn from_ffx_chunk(" not in text:
        anchor = "pub struct EffectDefinitions<'f, 'a> {"
        replace_once(
            effects_rs,
            anchor,
            EFFECTS_CONTAINER_ADDITION + "\n" + anchor,
            "container/effects.rs",
        )

    effect_map_rs = src / "crates/aep/src/container/effect_map.rs"
    text = effect_map_rs.read_text(encoding="utf-8")
    if '"ADBE Vibrance"' not in text:
        anchor = 'fx("ADBE Sharpen", "ec.blur.sharpen", &[pm(1, K::IntSlider, "amount", Conv::Plain { valid_max: 4000.0 })]),'
        vibrance = (
            anchor
            + '\n    fx("ADBE Vibrance", "ec.color.vibrance", &[\n'
            + '        pm(1, K::FloatSlider, "vibrance", Conv::Plain { valid_max: 100.0 }),\n'
            + '        pm(2, K::FloatSlider, "saturation", Conv::Plain { valid_max: 100.0 }),\n'
            + '    ]),'
        )
        replace_once(effect_map_rs, anchor, vibrance, "effect_map.rs")


def patch_aep_import(src: Path) -> None:
    imp_effects = src / "crates/aep/src/import/effects.rs"
    text = imp_effects.read_text(encoding="utf-8")
    if "pub(crate) fn import_ffx_effect" not in text:
        anchor = "pub(crate) fn carries_nothing("
        replace_once(
            imp_effects,
            anchor,
            IMPORT_FFX_EFFECT_FN + "\n" + anchor,
            "import/effects.rs",
        )

    ffx_rs = src / "crates/aep/src/import/ffx.rs"
    ffx_rs.write_text(FFX_RS, encoding="utf-8")

    import_rs = src / "crates/aep/src/import.rs"
    text = import_rs.read_text(encoding="utf-8")
    if "pub mod ffx;" not in text:
        anchor = "pub use effects::supported_effects;"
        replace_once(
            import_rs,
            anchor,
            "pub mod ffx;\npub use ffx::{FfxPreset, import_ffx};\n" + anchor,
            "import.rs",
        )


def patch_engine_animation(src: Path) -> None:
    patched = False
    for rel in (
        "crates/engine/src/cmd/animation.rs",
        "crates/engine/src/commands/animation.rs",
    ):
        anim_rs = src / rel
        if not anim_rs.is_file():
            continue
        text = anim_rs.read_text(encoding="utf-8")
        if "fn apply_preset(" not in text:
            continue
        if "fn apply_ffx_preset(" not in text:
            old_head = (
                "fn apply_preset(s: &mut Session, p: &Value) -> Result<Value> {\n"
                '    let doc: Value = match (p.get("preset"), str_p(p, "path")) {\n'
                "        (Some(v), _) => v.clone(),\n"
                "        (None, Some(path)) => {\n"
                '            let bytes = s.services.read_file(path).map_err(|e| EngineError::Other(format!("cannot read {path}: {e}")))?;\n'
                '            serde_json::from_slice(&bytes).map_err(|e| bad("anim.applyPreset", format!("not a preset: {e}")))?\n'
                "        }\n"
                '        _ => return Err(bad("anim.applyPreset", "missing `path` (or inline `preset`)")),\n'
                "    };"
            )
            new_head = (
                APPLY_FFX_HELPER
                + "\nfn apply_preset(s: &mut Session, p: &Value) -> Result<Value> {\n"
                '    let doc: Value = match (p.get("preset"), str_p(p, "path")) {\n'
                "        (Some(v), _) => v.clone(),\n"
                "        (None, Some(path)) => {\n"
                '            let bytes = s.services.read_file(path).map_err(|e| EngineError::Other(format!("cannot read {path}: {e}")))?;\n'
                '            if bytes.len() >= 12 && &bytes[0..4] == b"RIFX" && &bytes[8..12] == b"FaFX" {\n'
                "                return apply_ffx_preset(s, p, path, &bytes);\n"
                "            }\n"
                '            serde_json::from_slice(&bytes).map_err(|e| bad("anim.applyPreset", format!("not a preset: {e}")))?\n'
                "        }\n"
                '        _ => return Err(bad("anim.applyPreset", "missing `path` (or inline `preset`)")),\n'
                "    };"
            )
            replace_once(anim_rs, old_head, new_head, rel)
        patched = True
    if not patched:
        raise RuntimeError("Could not locate apply_preset in crates/engine")


def patch_ui(src: Path) -> None:
    frontend = src / "crates/ui-egui/src/menus/frontend.rs"
    text = frontend.read_text(encoding="utf-8")
    if '"ecpreset", "ffx"' not in text:
        replace_once(
            frontend,
            '"anim.applyPreset" => ("path", Ask::Open(&["ecpreset", "json"])),',
            '"anim.applyPreset" => ("path", Ask::Open(&["ecpreset", "ffx", "json"])),',
            "frontend.rs",
        )

    presets_panel = src / "crates/ui-egui/src/panels/effects_presets.rs"
    text = presets_panel.read_text(encoding="utf-8")
    if 'eq_ignore_ascii_case("ffx")' not in text:
        replace_once(
            presets_panel,
            '.filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ecpreset")))',
            '.filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ecpreset") || x.eq_ignore_ascii_case("ffx")))',
            "effects_presets.rs",
        )


def patch_all(src_dir: Path) -> None:
    src = Path(src_dir)
    patch_aep_container(src)
    patch_aep_import(src)
    patch_engine_animation(src)
    patch_ui(src)
    print("[patch_effectcraft_ffx] Applied .ffx preset support")


if __name__ == "__main__":
    import sys

    if len(sys.argv) != 2:
        raise SystemExit("Usage: patch_effectcraft_ffx.py <effectcraft_src_dir>")
    patch_all(Path(sys.argv[1]))
