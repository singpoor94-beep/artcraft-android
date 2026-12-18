#!/usr/bin/env python3
"""Patch EffectCraft (v0.26+ with craft-aep) to add After Effects .ffx preset support."""

from __future__ import annotations

import json
import re
from pathlib import Path


def _find_matching(text: str, start: int, open_ch: str, close_ch: str) -> int:
    depth = 0
    in_str = False
    esc = False
    i = start
    n = len(text)
    while i < n:
        ch = text[i]
        if in_str:
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
        else:
            if ch == '"':
                in_str = True
            elif ch == "/" and i + 1 < n and text[i + 1] == "/":
                nl = text.find("\n", i)
                i = n if nl < 0 else nl
                continue
            elif ch == open_ch:
                depth += 1
            elif ch == close_ch:
                depth -= 1
                if depth == 0:
                    return i
        i += 1
    return -1


def _split_top_level(s: str) -> list[str]:
    parts: list[str] = []
    cur: list[str] = []
    depth = 0
    in_str = False
    esc = False
    for ch in s:
        if in_str:
            cur.append(ch)
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
            continue
        if ch == '"':
            in_str = True
            cur.append(ch)
        elif ch in "([{":
            depth += 1
            cur.append(ch)
        elif ch in ")]}":
            depth -= 1
            cur.append(ch)
        elif ch == "," and depth == 0:
            parts.append("".join(cur).strip())
            cur = []
        else:
            cur.append(ch)
    tail = "".join(cur).strip()
    if tail:
        parts.append(tail)
    return parts


def _conv_expr(ae_kind: str, conv_raw: str) -> str | None:
    if "Conv::Skip" in conv_raw:
        return None
    if "Conv::Checkbox" in conv_raw or ae_kind == "Checkbox":
        return "FfxConv::Bool"
    if "Conv::Color" in conv_raw or ae_kind == "Color":
        return "FfxConv::Color"
    if "Conv::Point" in conv_raw or ae_kind == "Point":
        return "FfxConv::Point"
    if "Conv::Popup" in conv_raw or ae_kind == "Popup":
        return "FfxConv::Popup"
    m_div = re.search(r"Conv::(?:Div|Divide)\s*\(\s*([0-9eE.+_-]+)\s*\)", conv_raw)
    if m_div:
        val = float(m_div.group(1).replace("_", ""))
        if val != 0.0:
            return f"FfxConv::Number({1.0 / val!r})"
    m_mul = re.search(r"Conv::(?:Scale|Mul|Factor)\s*\(\s*([0-9eE.+_-]+)\s*\)", conv_raw)
    if m_mul:
        val = float(m_mul.group(1).replace("_", ""))
        return f"FfxConv::Number({val!r})"
    return "FfxConv::Number(1.0)"


def _extract_params(params_blob: str) -> list[tuple[int, str, str]]:
    out: list[tuple[int, str, str]] = []
    pos = 0
    while True:
        m = re.search(r"\bpm\s*\(", params_blob[pos:])
        if not m:
            break
        open_idx = pos + m.end() - 1
        close_idx = _find_matching(params_blob, open_idx, "(", ")")
        if close_idx < 0:
            break
        args = _split_top_level(params_blob[open_idx + 1 : close_idx])
        pos = close_idx + 1
        if len(args) < 4:
            continue
        try:
            idx = int(args[0].replace("_", ""))
        except ValueError:
            continue
        k_match = re.search(r"::(\w+)\s*$", args[1])
        ae_kind = k_match.group(1) if k_match else ""
        p_match = re.match(r'^"([^"]*)"$', args[2])
        ec_param = p_match.group(1) if p_match else ""
        if not ec_param:
            continue
        conv = _conv_expr(ae_kind, args[3])
        if conv is None:
            continue
        out.append((idx, ec_param, conv))
    return out


def extract_effect_table(effect_map_rs: Path) -> str:
    text = effect_map_rs.read_text(encoding="utf-8")
    entries: dict[str, tuple[str, list[tuple[int, str, str]]]] = {}

    # 1. fx("ADBE ...", "ec....", &[...])
    pos = 0
    while True:
        m = re.search(r"\bfx\s*\(", text[pos:])
        if not m:
            break
        open_idx = pos + m.end() - 1
        close_idx = _find_matching(text, open_idx, "(", ")")
        if close_idx < 0:
            break
        args = _split_top_level(text[open_idx + 1 : close_idx])
        pos = close_idx + 1
        if len(args) >= 3:
            m1 = re.match(r'^"([^"]+)"$', args[0])
            m2 = re.match(r'^"([^"]+)"$', args[1])
            if m1 and m2:
                entries[m1.group(1)] = (m2.group(1), _extract_params(args[2]))

    # 2. EffectMap { match_name: "...", effect: "...", params: &[...], ... }
    pos = 0
    while True:
        m = re.search(r"\bEffectMap\s*\{", text[pos:])
        if not m:
            break
        open_idx = pos + m.end() - 1
        close_idx = _find_matching(text, open_idx, "{", "}")
        if close_idx < 0:
            break
        body = text[open_idx + 1 : close_idx]
        pos = close_idx + 1
        mm = re.search(r'match_name\s*:\s*"([^"]+)"', body)
        ef = re.search(r'effect\s*:\s*"([^"]+)"', body)
        pm = re.search(r"params\s*:\s*&\[", body)
        if mm and ef:
            params: list[tuple[int, str, str]] = []
            if pm:
                b_open = body.find("[", pm.start())
                b_close = _find_matching(body, b_open, "[", "]")
                if b_close > b_open:
                    params = _extract_params(body[b_open + 1 : b_close])
            entries[mm.group(1)] = (ef.group(1), params)

    # Always include ADBE Vibrance -> ec.color.vibrance
    entries.setdefault(
        "ADBE Vibrance",
        (
            "ec.color.vibrance",
            [
                (1, "vibrance", "FfxConv::Number(1.0)"),
                (2, "saturation", "FfxConv::Number(1.0)"),
            ],
        ),
    )

    lines = ["const FFX_EFFECTS: &[FfxEffectSpec] = &["]
    for match_name, (ec_id, params) in sorted(entries.items()):
        p_strs = ", ".join(
            f"FfxParamSpec {{ index: {idx}, ec_param: {json.dumps(ep)}, conv: {conv} }}"
            for idx, ep, conv in params
        )
        lines.append(
            f"    FfxEffectSpec {{ match_name: {json.dumps(match_name)}, ec_effect: {json.dumps(ec_id)}, params: &[{p_strs}] }},"
        )
    lines.append("];")
    return "\n".join(lines)


FFX_RS_TEMPLATE = r'''//! After Effects animation preset (`.ffx`) importer.

use std::collections::HashMap;

use effectcraft_keyframe::Value;
use effectcraft_project::build::Ids;
use effectcraft_project::{PropGroup, Property as EcProp};
use effectcraft_time::FrameRate;

use crate::container::{
    Body, Chunk, PropGroup as AepPropGroup, PropNode, Property as AepProp, parse,
};
use crate::import::props::{Kind, import_expression, import_keys};
use crate::import::report::Collector;
use crate::import::time::TimeMap;

pub struct FfxPreset {
    pub effects: Vec<PropGroup>,
    pub props: Vec<(String, EcProp)>,
    pub skipped: Vec<String>,
}

#[derive(Clone, Copy)]
enum FfxConv {
    Number(f64),
    Bool,
    Color,
    Point,
    Popup,
}

struct FfxParamSpec {
    index: usize,
    ec_param: &'static str,
    conv: FfxConv,
}

struct FfxEffectSpec {
    match_name: &'static str,
    ec_effect: &'static str,
    params: &'static [FfxParamSpec],
}

__FFX_EFFECTS_TABLE__

#[derive(Clone)]
struct ParamDef {
    index: usize,
    match_name: String,
    kind: u32,
    name: String,
    popup_count: u32,
}

fn chunk_children<'f, 'a>(c: &'f Chunk<'a>) -> &'f [Chunk<'a>] {
    match &c.body {
        Body::List { children, .. } | Body::Chunks(children) => children.as_slice(),
        _ => &[],
    }
}

fn chunk_bytes<'f, 'a>(c: &'f Chunk<'a>) -> Option<&'f [u8]> {
    match &c.body {
        Body::Data(b) | Body::OpaqueList { data: b, .. } => Some(b.as_ref()),
        _ => None,
    }
}

fn is_list(c: &Chunk<'_>, tag: &[u8; 4]) -> bool {
    matches!(&c.body, Body::List { list_type, .. } if list_type == tag)
}

fn child_by_id<'f, 'a>(c: &'f Chunk<'a>, id: &[u8; 4]) -> Option<&'f Chunk<'a>> {
    chunk_children(c).iter().find(|ch| &ch.id == id)
}

fn child_list<'f, 'a>(c: &'f Chunk<'a>, tag: &[u8; 4]) -> Option<&'f Chunk<'a>> {
    chunk_children(c).iter().find(|ch| is_list(ch, tag))
}

fn cstr_lossy(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

fn utf8_child_text(c: &Chunk<'_>) -> Option<String> {
    let bytes = child_by_id(c, b"Utf8").and_then(chunk_bytes)?;
    let s = cstr_lossy(bytes);
    if s.is_empty() { None } else { Some(s) }
}

fn tdsp_segments(tdsp: &Chunk<'_>) -> Vec<String> {
    let mut out = Vec::new();
    for child in chunk_children(tdsp) {
        if is_list(child, b"tdsi") {
            if let Some(bytes) = child_by_id(child, b"tdmn").and_then(chunk_bytes) {
                let s = cstr_lossy(bytes);
                if !s.is_empty() {
                    out.push(s);
                }
            }
        }
    }
    out
}

fn parse_part_defs(sspc: &Chunk<'_>) -> Vec<ParamDef> {
    let Some(part) = child_list(sspc, b"parT") else {
        return Vec::new();
    };
    let mut defs: Vec<ParamDef> = Vec::new();
    let mut pending_match: Option<String> = None;
    let mut index = 0usize;

    for ch in chunk_children(part) {
        if &ch.id == b"tdmn" {
            pending_match = chunk_bytes(ch).map(cstr_lossy);
        } else if &ch.id == b"pard" {
            if let Some(bytes) = chunk_bytes(ch) {
                if bytes.len() >= 48 {
                    let kind = u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
                    let name = cstr_lossy(&bytes[16..48]);
                    defs.push(ParamDef {
                        index,
                        match_name: pending_match.take().unwrap_or_default(),
                        kind,
                        name,
                        popup_count: 16,
                    });
                    index += 1;
                }
            }
        } else if &ch.id == b"pdnm" {
            if let Some(last) = defs.last_mut() {
                if let Some(s) = utf8_child_text(ch).or_else(|| chunk_bytes(ch).map(cstr_lossy)) {
                    let count = s.split('|').count() as u32;
                    if count > 0 {
                        last.popup_count = count;
                    }
                }
            }
        }
    }
    defs
}

fn sspc_display_name(sspc: &Chunk<'_>, match_name: &str) -> String {
    if let Some(tdgp) = child_list(sspc, b"tdgp") {
        if let Some(tdsn) = child_by_id(tdgp, b"tdsn") {
            if let Some(name) = utf8_child_text(tdsn) {
                if name != "-_0_/-" {
                    return name;
                }
            }
        }
    }
    if let Some(fnam) = child_by_id(sspc, b"fnam") {
        if let Some(name) = utf8_child_text(fnam) {
            return name;
        }
    }
    match_name.to_string()
}

fn sspc_enabled(sspc: &Chunk<'_>) -> bool {
    let Some(tdgp) = child_list(sspc, b"tdgp") else {
        return true;
    };
    let Some(bytes) = child_by_id(tdgp, b"tdsb").and_then(chunk_bytes) else {
        return true;
    };
    if bytes.len() >= 4 {
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) != 0
    } else {
        true
    }
}

fn apply_node_to_prop(
    node: &AepProp<'_, '_>,
    kind: Kind,
    ec_param: &str,
    tm: &TimeMap,
    prop: &mut EcProp,
    col: &mut Collector,
) {
    if let Some(vals) = node.static_value() {
        if let Some(val) = kind.value(&vals) {
            if std::mem::discriminant(&prop.value) == std::mem::discriminant(&val) {
                prop.value = val;
            }
        }
    }
    if node.is_animated() {
        import_keys(node, kind, "Preset", ec_param, tm, prop, col);
    }
    import_expression(node, prop, col);
}

fn import_plugin_fallback(
    match_name: &str,
    shown: &str,
    enabled: bool,
    defs: &[ParamDef],
    tdgp: Option<&AepPropGroup<'_, '_>>,
    comp_size: (u32, u32),
    tm: &TimeMap,
    ids: &mut Ids<'_>,
    col: &mut Collector,
) -> Option<PropGroup> {
    let size = [f64::from(comp_size.0), f64::from(comp_size.1)];
    match match_name {
        "S_Sharpen" => {
            let spec = effectcraft_effects::find("ec.blur.sharpen")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            group.enabled = enabled;
            if let Some(grp) = tdgp {
                for pdef in defs {
                    let lname = pdef.name.to_ascii_lowercase();
                    if matches!(pdef.kind, 1 | 2 | 10)
                        && (lname.contains("sharpen") || lname.contains("amount"))
                    {
                        if let Some(PropNode::Property(node)) = grp.get(&pdef.match_name) {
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
                                    import_keys(
                                        &node,
                                        Kind::EffectNumber(100.0),
                                        "Preset",
                                        "amount",
                                        tm,
                                        prop,
                                        col,
                                    );
                                }
                                import_expression(&node, prop, col);
                            }
                            break;
                        }
                    }
                }
            }
            Some(group)
        }
        "S_Glow" | "Deep Glow" => {
            let spec = effectcraft_effects::find("ec.stylize.glow")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            group.enabled = enabled;
            Some(group)
        }
        _ => None,
    }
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
) -> Result<FfxPreset, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFX" || &bytes[8..12] != b"FaFX" {
        return Err("not a valid After Effects .ffx preset".to_string());
    }
    let mut egg = bytes.to_vec();
    egg[8..12].copy_from_slice(b"Egg!");
    let file = parse(&egg).map_err(|e| format!("cannot parse .ffx container: {e}"))?;

    let besc = file
        .chunks
        .iter()
        .find(|c| is_list(c, b"besc"))
        .ok_or_else(|| "missing preset data (LIST:besc) in .ffx".to_string())?;

    let mut paths: Vec<Vec<String>> = Vec::new();
    let mut payloads: Vec<&Chunk<'_>> = Vec::new();
    let mut saw_sentinel = false;

    for child in chunk_children(besc) {
        if !saw_sentinel {
            if is_list(child, b"tdsp") {
                let segs = tdsp_segments(child);
                if segs.iter().any(|s| s == "ADBE End of path sentinel") {
                    saw_sentinel = true;
                } else if !segs.is_empty() {
                    paths.push(segs);
                }
            }
        } else if is_list(child, b"sspc") || is_list(child, b"tdbs") || is_list(child, b"tdgp") {
            payloads.push(child);
        }
    }

    let fps = frame_rate.as_f64().max(1.0);
    let timescale = ((fps * 100.0).round() as u32).max(100);
    let tm = TimeMap {
        timescale,
        frame_duration: 100,
        rate: frame_rate,
    };

    let mut next_id = 1u64;
    let mut ids = Ids(&mut next_id);
    let mut col = Collector::default();
    let mut borrowed_defs: HashMap<String, Vec<ParamDef>> = HashMap::new();

    let mut effects = Vec::new();
    let mut props = Vec::new();
    let mut skipped = Vec::new();

    let size = [f64::from(comp_size.0), f64::from(comp_size.1)];
    let (w, h) = (size[0], size[1]);

    for (path, &chunk) in paths.iter().zip(payloads.iter()) {
        if is_list(chunk, b"sspc") {
            let match_name = path
                .last()
                .cloned()
                .unwrap_or_else(|| "Unknown".to_string());
            let shown = sspc_display_name(chunk, &match_name);
            let enabled = sspc_enabled(chunk);

            let own_defs = parse_part_defs(chunk);
            if !own_defs.is_empty() {
                borrowed_defs
                    .entry(match_name.clone())
                    .or_insert_with(|| own_defs.clone());
            }
            let defs = if !own_defs.is_empty() {
                own_defs
            } else {
                borrowed_defs.get(&match_name).cloned().unwrap_or_default()
            };
            let tdgp = child_list(chunk, b"tdgp").and_then(AepPropGroup::from_chunk);

            if let Some(map) = FFX_EFFECTS.iter().find(|m| m.match_name == match_name) {
                if let Some(spec) = effectcraft_effects::find(map.ec_effect) {
                    let mut group = effectcraft_effects::instantiate(spec, &mut ids, &shown, size);
                    group.enabled = enabled;
                    if let Some(ref grp) = tdgp {
                        for pm in map.params {
                            let Some(pdef) = defs.iter().find(|d| d.index == pm.index) else {
                                continue;
                            };
                            let Some(PropNode::Property(node)) = grp.get(&pdef.match_name) else {
                                continue;
                            };
                            let Some(prop) = group.get_mut(pm.ec_param) else {
                                continue;
                            };
                            let kind = match pm.conv {
                                FfxConv::Number(f) => Kind::EffectNumber(f),
                                FfxConv::Bool => Kind::EffectBool,
                                FfxConv::Color => Kind::EffectColor,
                                FfxConv::Point => Kind::EffectPoint(w, h),
                                FfxConv::Popup => Kind::EffectPopup(pdef.popup_count.max(2)),
                            };
                            apply_node_to_prop(&node, kind, pm.ec_param, &tm, prop, &mut col);
                        }
                    }
                    effects.push(group);
                    continue;
                }
            }

            if let Some(group) = import_plugin_fallback(
                &match_name,
                &shown,
                enabled,
                &defs,
                tdgp.as_ref(),
                comp_size,
                &tm,
                &mut ids,
                &mut col,
            ) {
                effects.push(group);
            } else {
                skipped.push(format!("{shown} ({match_name})"));
            }
        } else if is_list(chunk, b"tdbs") {
            let last = path.last().map(String::as_str).unwrap_or("");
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
        } else if is_list(chunk, b"tdgp")
            && path.last().map(String::as_str) == Some("ADBE Transform Group")
        {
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


def _build_apply_ffx_helper(has_retime: bool, has_bounds: bool, has_recent: bool, has_resolve: bool) -> str:
    sizes_block = (
        """    let sizes: std::collections::BTreeMap<LayerId, [f64; 2]> = ids
        .iter()
        .filter_map(|lid| {
            comp.layer(*lid)
                .map(|l| (*lid, effectcraft_render::effect_bounds(&s.project, comp, l).0))
        })
        .collect();
    let first_sz = sizes.get(&ids[0]).copied().unwrap_or([1920.0, 1080.0]);"""
        if has_bounds
        else """    let first_sz = [1920.0_f64, 1080.0_f64];"""
    )

    retime_pre = (
        """    if let Some(first) = earliest_key(&ffx.effects) {
        for g in &mut ffx.effects {
            retime_effect(g, 1.0, "anim.applyPreset", |tk| {
                Ok(Tick(
                    tk.0.checked_sub(first.0)
                        .ok_or_else(|| effect_time_error("anim.applyPreset"))?,
                ))
            })?;
        }
    }"""
        if has_retime
        else ""
    )

    retime_apply = (
        """                    retime_effect(&mut g, 1.0, "anim.applyPreset", |tk| {
                        Ok(Tick(
                            tk.0.checked_add(lt.0)
                                .ok_or_else(|| effect_time_error("anim.applyPreset"))?,
                        ))
                    })?;"""
        if has_retime
        else ""
    )

    recent_block = (
        """{recent_block}"""
        if has_recent
        else ""
    )
    resolve_line = (
        "{resolve_line}"
        if has_resolve
        else "let resolved = prop_path.to_string();"
    )

    return f'''
fn apply_ffx_preset(s: &mut Session, p: &Value, path: &str, bytes: &[u8]) -> Result<Value> {{
    let (cid, ids) = layers_p(s, p)?;
    if ids.is_empty() {{
        return Err(bad("anim.applyPreset", "select a layer"));
    }}
    s.prefs.push_recent_preset(path);
    s.save_prefs();
    s.prefs_revision += 1;

    let t = s.time();
    let comp = s.project.comp(cid).ok_or(EngineError::NoComp)?;
    let frame_rate = comp.frame_rate;
{sizes_block}
    let comp_size = (
        first_sz[0].max(1.0).round() as u32,
        first_sz[1].max(1.0).round() as u32,
    );

    let mut ffx = effectcraft_aep::import::import_ffx(bytes, comp_size, frame_rate)
        .map_err(|e| bad("anim.applyPreset", e))?;

{retime_pre}
    let first_prop_key = ffx
        .props
        .iter()
        .flat_map(|(_, pr)| pr.keys.iter().map(|k| k.time))
        .min();
    if let Some(first) = first_prop_key {{
        for (_, pr) in &mut ffx.props {{
            for k in &mut pr.keys {{
                k.time = Tick(k.time.0.saturating_sub(first.0));
            }}
        }}
    }}

    if ffx.effects.is_empty() && ffx.props.is_empty() {{
        let msg = if ffx.skipped.is_empty() {{
            "no supported effects or properties found in .ffx".to_string()
        }} else {{
            format!(
                "no supported effects in .ffx (unsupported: {{}})",
                ffx.skipped.join(", ")
            )
        }};
        return Err(bad("anim.applyPreset", msg));
    }}

    let mut applied = 0;
    let mut skipped = ffx.skipped;
    s.edit("Apply Animation Preset", None, |proj, _| {{
        let mut next = proj.next_id;
        for lid in &ids {{
            let l = layer_mut(proj, cid, *lid)?;
            let lt = l.layer_time(t);
            if let Some(fx) = l.props.sub_mut("effects") {{
                for g in &ffx.effects {{
                    let mut g = g.clone();
{retime_apply}
                    g.reassign_uids(&mut next);
                    next += 1;
                    fx.children.push(Node::Group(g));
                    applied += 1;
                }}
            }}
            for (prop_path, src) in &ffx.props {{
                let resolved = resolve_effect_path(l, prop_path);
                match l.props.prop_mut(&resolved) {{
                    Some(pr)
                        if std::mem::discriminant(&pr.value)
                            == std::mem::discriminant(&src.value) =>
                    {{
                        pr.value = src.value.clone();
                        pr.keys = src
                            .keys
                            .iter()
                            .cloned()
                            .map(|mut k| {{
                                k.time += lt;
                                k
                            }})
                            .collect();
                        if src.expr.is_some() {{
                            pr.expr = src.expr.clone();
                        }}
                        applied += 1;
                    }}
                    _ => skipped.push(prop_path.clone()),
                }}
            }}
        }}
        proj.next_id = next;
        Ok(())
    }})?;
    Ok(json!({{"applied": applied, "skipped": skipped}}))
}}
'''


def patch_aep_import(src: Path) -> None:
    effect_map_rs = src / "crates/aep/src/container/effect_map.rs"
    table_rs = extract_effect_table(effect_map_rs)
    ffx_rs = src / "crates/aep/src/import/ffx.rs"
    ffx_rs.write_text(
        FFX_RS_TEMPLATE.replace("__FFX_EFFECTS_TABLE__", table_rs),
        encoding="utf-8",
    )

    import_rs = src / "crates/aep/src/import.rs"
    text = import_rs.read_text(encoding="utf-8")
    if "pub mod ffx;" not in text:
        anchor = "pub use effects::supported_effects;"
        if anchor in text:
            text = text.replace(
                anchor,
                "pub mod ffx;\npub use ffx::{FfxPreset, import_ffx};\n" + anchor,
                1,
            )
        else:
            text = "pub mod ffx;\npub use ffx::{FfxPreset, import_ffx};\n" + text
        import_rs.write_text(text, encoding="utf-8")


def patch_engine_animation(src: Path) -> None:
    engine_cargo = src / "crates/engine/Cargo.toml"
    if engine_cargo.is_file():
        ctext = engine_cargo.read_text(encoding="utf-8")
        if "effectcraft-aep" not in ctext and "[dependencies]" in ctext:
            ctext = ctext.replace(
                "[dependencies]\n",
                "[dependencies]\neffectcraft-aep = { workspace = true }\n",
                1,
            )
            engine_cargo.write_text(ctext, encoding="utf-8")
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
            has_retime = (
                "retime_effect(" in text
                and "earliest_key(" in text
                and "effect_time_error(" in text
            )
            has_bounds = "effectcraft_render::effect_bounds(" in text
            has_recent = "push_recent_preset(" in text
            has_resolve = "resolve_effect_path(" in text
            helper = _build_apply_ffx_helper(has_retime, has_bounds, has_recent, has_resolve)

            fn_idx = text.find("fn apply_preset(")
            json_idx = text.find("serde_json::from_slice(&bytes)", fn_idx)
            if json_idx < 0:
                raise RuntimeError(f"Could not find serde_json::from_slice(&bytes) in {anim_rs}")
            line_start = text.rfind("\n", 0, json_idx) + 1
            indent = text[line_start:json_idx]
            ffx_branch = (
                f'{indent}if bytes.len() >= 12 && &bytes[0..4] == b"RIFX" && &bytes[8..12] == b"FaFX" {{\n'
                f"{indent}    return apply_ffx_preset(s, p, path, &bytes);\n"
                f"{indent}}}\n"
            )
            text = text[:line_start] + ffx_branch + text[line_start:]
            text = text[:fn_idx] + helper + "\n" + text[fn_idx:]
            anim_rs.write_text(text, encoding="utf-8")
        patched = True
    if not patched:
        raise RuntimeError("Could not locate apply_preset in crates/engine")


def patch_ui(src: Path) -> None:
    frontend = src / "crates/ui-egui/src/menus/frontend.rs"
    if frontend.is_file():
        text = frontend.read_text(encoding="utf-8")
        if '"ecpreset", "ffx"' not in text:
            new_text, count = re.subn(
                r'("anim\.applyPreset"\s*=>\s*\("path",\s*Ask::Open\(&\[)"ecpreset",\s*"json"(\]\)\))',
                r'\1"ecpreset", "ffx", "json"\2',
                text,
                count=1,
            )
            if count:
                frontend.write_text(new_text, encoding="utf-8")

    presets_panel = src / "crates/ui-egui/src/panels/effects_presets.rs"
    if presets_panel.is_file():
        text = presets_panel.read_text(encoding="utf-8")
        if 'eq_ignore_ascii_case("ffx")' not in text:
            new_text, count = re.subn(
                r'x\.eq_ignore_ascii_case\("ecpreset"\)',
                'x.eq_ignore_ascii_case("ecpreset") || x.eq_ignore_ascii_case("ffx")',
                text,
                count=1,
            )
            if count:
                presets_panel.write_text(new_text, encoding="utf-8")


def patch_all(src_dir: Path) -> None:
    src = Path(src_dir)
    patch_aep_import(src)
    patch_engine_animation(src)
    patch_ui(src)
    print("[patch_effectcraft_ffx] Applied .ffx preset support")


if __name__ == "__main__":
    import sys

    if len(sys.argv) != 2:
        raise SystemExit("Usage: patch_effectcraft_ffx.py <effectcraft_src_dir>")
    patch_all(Path(sys.argv[1]))
