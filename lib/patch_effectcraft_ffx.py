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


def detect_set_expr_fn(src: Path) -> str:
    proj_dir = src / "crates/project/src"
    if proj_dir.is_dir():
        for f in sorted(proj_dir.rglob("*.rs")):
            t = f.read_text(encoding="utf-8", errors="ignore")
            m = re.search(r"pub\s+struct\s+Expression\s*\{", t)
            if not m:
                continue
            close_idx = _find_matching(t, m.end() - 1, "{", "}")
            if close_idx < 0:
                continue
            body = t[m.end() : close_idx]
            inits: list[str] = []
            for raw_line in body.splitlines():
                line = raw_line.split("//", 1)[0].strip()
                if not line or line.startswith("#"):
                    continue
                fm = re.match(
                    r"(?:pub(?:\([^)]*\))?\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([^,]+)",
                    line,
                )
                if not fm:
                    continue
                fname, ftype = fm.group(1), fm.group(2).strip().rstrip(",")
                if ftype == "String":
                    inits.append(f"{fname}: src")
                elif ftype == "bool":
                    inits.append(f"{fname}: true")
                elif ftype.startswith("Option<"):
                    inits.append(f"{fname}: None")
                else:
                    inits.append(f"{fname}: Default::default()")
            if inits:
                fields = ", ".join(inits)
                return (
                    "fn set_prop_expr(prop: &mut EcProp, src: String) { "
                    f"prop.expr = Some(effectcraft_project::Expression {{ {fields} }}); }}"
                )

    props_rs = src / "crates/aep/src/import/props.rs"
    if props_rs.is_file():
        t = props_rs.read_text(encoding="utf-8", errors="ignore")
        m = re.search(r"prop\.expr\s*=\s*Some\(([^;]+)\)\s*;", t)
        if m:
            rhs = m.group(1).strip()
            if "Expression" in rhs or "Expr" in rhs:
                ctor = re.search(r"([A-Za-z0-9_:]+::new)\s*\(", rhs)
                if ctor:
                    return f"fn set_prop_expr(prop: &mut EcProp, src: String) {{ prop.expr = Some(effectcraft_project::{ctor.group(1)}(src)); }}"
                if "{" in rhs:
                    body = re.sub(
                        r"\b(source|src|text|expr|code|body|script)\b\s*(?!:)",
                        r"\1: src",
                        rhs,
                        count=1,
                    )
                    body = re.sub(
                        r"\benabled\b(?:\s*:\s*[^,}\s]+)?", "enabled: true", body
                    )
                    return f"fn set_prop_expr(prop: &mut EcProp, src: String) {{ prop.expr = Some(effectcraft_project::{body}); }}"
    return "fn set_prop_expr(prop: &mut EcProp, src: String) { prop.expr = Some(src); }"


def detect_tick_to_secs_fn(src: Path) -> str:
    time_dir = src / "crates/time/src"
    if time_dir.is_dir():
        joined = "\n".join(
            p.read_text(encoding="utf-8", errors="ignore")
            for p in sorted(time_dir.rglob("*.rs"))
        )
        for meth in ("as_secs_f64", "to_seconds", "as_seconds", "seconds"):
            if re.search(rf"pub\s+fn\s+{meth}\s*\(\s*&?self\s*\)\s*->\s*f64", joined):
                return f"fn tick_to_secs(tk: effectcraft_time::Tick) -> f64 {{ tk.{meth}() }}"
        for const_name in ("TICKS_PER_SECOND", "TICKS_PER_SEC", "TPS"):
            if re.search(rf"pub\s+const\s+{const_name}\b", joined):
                return f"fn tick_to_secs(tk: effectcraft_time::Tick) -> f64 {{ tk.0 as f64 / effectcraft_time::{const_name} as f64 }}"
    return "fn tick_to_secs(tk: effectcraft_time::Tick) -> f64 { tk.0 as f64 / 600_000.0 }"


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

__SET_EXPR_FN__

__TICK_TO_SECS_FN__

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

fn find_aep_prop<'f, 'a>(
    grp: &AepPropGroup<'f, 'a>,
    defs: &[ParamDef],
    match_names: &[&str],
    name_hints: &[&str],
) -> Option<AepProp<'f, 'a>> {
    for mn in match_names {
        if let Some(PropNode::Property(node)) = grp.get(mn) {
            return Some(node);
        }
    }
    for hint in name_hints {
        let h = hint.to_ascii_lowercase();
        for d in defs {
            if d.name.to_ascii_lowercase() == h {
                if let Some(PropNode::Property(node)) = grp.get(&d.match_name) {
                    return Some(node);
                }
            }
        }
    }
    for hint in name_hints {
        let h = hint.to_ascii_lowercase();
        for d in defs {
            if d.name.to_ascii_lowercase().contains(&h) {
                if let Some(PropNode::Property(node)) = grp.get(&d.match_name) {
                    return Some(node);
                }
            }
        }
    }
    None
}

fn scalar_val(
    grp: &AepPropGroup<'_, '_>,
    defs: &[ParamDef],
    match_names: &[&str],
    name_hints: &[&str],
    default: f64,
) -> f64 {
    find_aep_prop(grp, defs, match_names, name_hints)
        .and_then(|n| n.static_value())
        .and_then(|v| v.first().copied())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

fn scalar_keys(
    node: &AepProp<'_, '_>,
    tm: &TimeMap,
    col: &mut Collector,
) -> Vec<(f64, f64)> {
    if !node.is_animated() {
        return Vec::new();
    }
    let mut tmp = EcProp::new(0, "", "", Value::Scalar(0.0));
    import_keys(node, Kind::EffectNumber(1.0), "Preset", "tmp", tm, &mut tmp, col);
    let mut pts: Vec<(f64, f64)> = tmp
        .keys
        .iter()
        .filter_map(|k| match k.value {
            Value::Scalar(v) if v.is_finite() => Some((tick_to_secs(k.time), v)),
            _ => None,
        })
        .collect();
    if let Some(&(t0, _)) = pts.first() {
        for (t, _) in &mut pts {
            *t = (*t - t0).max(0.0);
        }
    }
    pts
}

fn apply_mapped_scalar(
    node: &AepProp<'_, '_>,
    ec_param: &str,
    tm: &TimeMap,
    prop: &mut EcProp,
    col: &mut Collector,
    map_fn: impl Fn(f64) -> f64,
) {
    if let Some(vals) = node.static_value() {
        if let Some(&raw) = vals.first() {
            if raw.is_finite() {
                prop.value = Value::Scalar(map_fn(raw));
            }
        }
    }
    if node.is_animated() {
        import_keys(node, Kind::EffectNumber(1.0), "Preset", ec_param, tm, prop, col);
        for k in &mut prop.keys {
            if let Value::Scalar(v) = k.value {
                if v.is_finite() {
                    k.value = Value::Scalar(map_fn(v));
                }
            }
        }
    }
    import_expression(node, prop, col);
}

fn js_envelope(keys: &[(f64, f64)], base: f64) -> String {
    if keys.is_empty() {
        return format!("var a = {:.5};", base);
    }
    let pairs: Vec<String> = keys
        .iter()
        .map(|(t, v)| format!("[{:.5},{:.5}]", t, v))
        .collect();
    format!(
        "var k=[{}];var a=k[k.length-1][1];if(time<=k[0][0]){{a=k[0][1];}}else{{for(var i=0;i+1<k.length;i++){{if(time>=k[i][0]&&time<=k[i+1][0]){{var u=(time-k[i][0])/Math.max(1e-6,k[i+1][0]-k[i][0]);a=k[i][1]+(k[i+1][1]-k[i][1])*u;break;}}}}}}",
        pairs.join(",")
    )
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
    let (w, h) = (size[0], size[1]);

    match match_name {
        "ADBE Tile" => {
            let spec = effectcraft_effects::find("ec.stylize.motiontile")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            group.enabled = enabled;
            if let Some(grp) = tdgp {
                let mappings: &[(&[&str], &[&str], &str, Kind)] = &[
                    (&["ADBE Tile-0001"], &["tile center"], "tileCenter", Kind::EffectPoint(w, h)),
                    (&["ADBE Tile-0002"], &["tile width"], "tileWidth", Kind::EffectNumber(1.0)),
                    (&["ADBE Tile-0003"], &["tile height"], "tileHeight", Kind::EffectNumber(1.0)),
                    (&["ADBE Tile-0004"], &["output width"], "outputWidth", Kind::EffectNumber(1.0)),
                    (&["ADBE Tile-0005"], &["output height"], "outputHeight", Kind::EffectNumber(1.0)),
                    (&["ADBE Tile-0006"], &["mirror edges"], "mirrorEdges", Kind::EffectBool),
                    (&["ADBE Tile-0007"], &["phase"], "phase", Kind::EffectNumber(1.0)),
                    (&["ADBE Tile-0008"], &["horizontal phase shift"], "horizontalPhaseShift", Kind::EffectBool),
                ];
                for &(mns, hints, ec_param, kind) in mappings {
                    if let Some(node) = find_aep_prop(grp, defs, mns, hints) {
                        if let Some(prop) = group.get_mut(ec_param) {
                            apply_node_to_prop(&node, kind, ec_param, tm, prop, col);
                        }
                    }
                }
            }
            Some(group)
        }

        "S_HueSatBright" => {
            let spec = effectcraft_effects::find("ec.color.huesaturation")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            group.enabled = enabled;
            if let Some(grp) = tdgp {
                if let Some(node) = find_aep_prop(grp, defs, &["S_HueSatBright-0050"], &["hue shift", "hue"]) {
                    if let Some(prop) = group.get_mut("hue") {
                        apply_mapped_scalar(&node, "hue", tm, prop, col, |v| {
                            if v.abs() <= 2.0 { v * 360.0 } else { v }
                        });
                    }
                }
                if let Some(node) = find_aep_prop(grp, defs, &["S_HueSatBright-0051"], &["saturation"]) {
                    if let Some(prop) = group.get_mut("saturation") {
                        apply_mapped_scalar(&node, "saturation", tm, prop, col, |v| {
                            ((v - 1.0) * 100.0).clamp(-100.0, 100.0)
                        });
                    }
                }
                if let Some(node) = find_aep_prop(grp, defs, &["S_HueSatBright-0052"], &["brightness", "bright"]) {
                    if let Some(prop) = group.get_mut("lightness") {
                        apply_mapped_scalar(&node, "lightness", tm, prop, col, |v| {
                            ((v - 1.0) * 100.0).clamp(-100.0, 100.0)
                        });
                    }
                }
            }
            Some(group)
        }

        m if m.contains("LensBlur") || m == "ADBE Camera Lens Blur" => {
            let spec = effectcraft_effects::find("ec.blur.cameralens")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            group.enabled = enabled;
            if let Some(grp) = tdgp {
                if let Some(node) = find_aep_prop(
                    grp,
                    defs,
                    &["BCC6LensBlur-9961714", "ADBE Camera Lens Blur-0001"],
                    &["iris scale", "blur radius", "scale"],
                ) {
                    if let Some(prop) = group.get_mut("blurRadius") {
                        apply_mapped_scalar(&node, "blurRadius", tm, prop, col, |v| {
                            v.abs().clamp(0.0, 500.0)
                        });
                    }
                }
                if let Some(node) = find_aep_prop(
                    grp,
                    defs,
                    &["BCC6LensBlur-6029344"],
                    &["iris curvature", "roundness"],
                ) {
                    if let Some(prop) = group.get_mut("irisProperties/irisRoundness") {
                        apply_mapped_scalar(&node, "irisProperties/irisRoundness", tm, prop, col, |v| {
                            v.clamp(0.0, 100.0)
                        });
                    }
                }
            }
            Some(group)
        }

        "S_Shake" => {
            let spec = effectcraft_effects::find("ec.distort.transform")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            group.enabled = enabled;
            if let Some(grp) = tdgp {
                let amp_node = find_aep_prop(grp, defs, &["S_Shake-0050"], &["amplitude"]);
                let amp_base = amp_node
                    .as_ref()
                    .and_then(|n| n.static_value())
                    .and_then(|v| v.first().copied())
                    .filter(|v| v.is_finite())
                    .unwrap_or(1.0);
                let amp_keys = amp_node
                    .as_ref()
                    .map(|n| scalar_keys(n, tm, col))
                    .unwrap_or_default();

                let freq = scalar_val(grp, defs, &["S_Shake-0051"], &["frequency"], 8.0).max(0.05);
                let phase = scalar_val(grp, defs, &["S_Shake-0052"], &["phase"], 0.0);
                let z_dist = scalar_val(grp, defs, &["S_Shake-0053"], &["z dist"], 1.0);

                let x_rand = scalar_val(grp, defs, &["S_Shake-0059"], &["x rand amp"], 100.0);
                let x_rfreq = scalar_val(grp, defs, &["S_Shake-0060"], &["x rand freq"], 1.0);
                let x_wave = scalar_val(grp, defs, &["S_Shake-0061"], &["x wave amp"], 0.0);
                let x_wfreq = scalar_val(grp, defs, &["S_Shake-0062"], &["x wave freq"], 0.5);
                let x_phase = scalar_val(grp, defs, &["S_Shake-0063"], &["x phase"], 0.0);

                let y_rand = scalar_val(grp, defs, &["S_Shake-0064"], &["y rand amp"], 100.0);
                let y_rfreq = scalar_val(grp, defs, &["S_Shake-0065"], &["y rand freq"], 1.0);
                let y_wave = scalar_val(grp, defs, &["S_Shake-0066"], &["y wave amp"], 0.0);
                let y_wfreq = scalar_val(grp, defs, &["S_Shake-0067"], &["y wave freq"], 0.5);
                let y_phase = scalar_val(grp, defs, &["S_Shake-0068"], &["y phase"], 0.0);

                let z_rand = scalar_val(grp, defs, &["S_Shake-0069"], &["z rand amp"], 0.0);
                let z_rfreq = scalar_val(grp, defs, &["S_Shake-0070"], &["z rand freq"], 1.0);
                let z_wave = scalar_val(grp, defs, &["S_Shake-0071"], &["z wave amp"], 0.0);
                let z_wfreq = scalar_val(grp, defs, &["S_Shake-0072"], &["z wave freq"], 0.5);
                let z_phase = scalar_val(grp, defs, &["S_Shake-0073"], &["z phase"], 0.0);

                let tilt_rand = scalar_val(grp, defs, &["S_Shake-0074"], &["tilt rand amp"], 0.0);
                let tilt_rfreq = scalar_val(grp, defs, &["S_Shake-0075"], &["tilt rand freq"], 1.0);
                let tilt_wave = scalar_val(grp, defs, &["S_Shake-0076"], &["tilt wave amp"], 0.0);
                let tilt_wfreq = scalar_val(grp, defs, &["S_Shake-0077"], &["tilt wave freq"], 0.5);
                let tilt_phase = scalar_val(grp, defs, &["S_Shake-0078"], &["tilt phase"], 0.0);

                let env_js = js_envelope(&amp_keys, amp_base);

                // Sapphire X/Y amp is typically in pixels (e.g. 50..300) or normalized (<= 2.0)
                let scale_xy = |v: f64, dim: f64| if v.abs() <= 2.0 && v.abs() > 0.0 { v * dim * 0.25 } else { v * 0.5 };
                let xr = scale_xy(x_rand, w);
                let xw = scale_xy(x_wave, w);
                let yr = scale_xy(y_rand, h);
                let yw = scale_xy(y_wave, h);

                if (xr.abs() + xw.abs() + yr.abs() + yw.abs()) > 1e-4 {
                    if let Some(prop) = group.get_mut("position") {
                        let expr = format!(
                            "{env_js}\nvar tx=time*{:.4}+{:.4};var ty=time*{:.4}+{:.4};\nvar dx=a*({:.4}*(Math.sin(tx*6.28318+0.7)*0.55+Math.sin(tx*14.137+2.1)*0.30+Math.cos(tx*23.81+4.3)*0.15)+{:.4}*Math.sin(time*{:.4}*6.28318+{:.4}));\nvar dy=a*({:.4}*(Math.cos(ty*6.28318+1.9)*0.55+Math.sin(ty*11.938+3.4)*0.30+Math.sin(ty*19.47+0.5)*0.15)+{:.4}*Math.sin(time*{:.4}*6.28318+{:.4}));\n[value[0]+dx,value[1]+dy];",
                            freq * x_rfreq.max(0.05),
                            phase + x_phase,
                            freq * y_rfreq.max(0.05),
                            phase + y_phase,
                            xr,
                            xw,
                            freq * x_wfreq,
                            x_phase,
                            yr,
                            yw,
                            freq * y_wfreq,
                            y_phase
                        );
                        set_prop_expr(prop, expr);
                    }
                }

                if (tilt_rand.abs() + tilt_wave.abs()) > 1e-4 {
                    if let Some(prop) = group.get_mut("rotation") {
                        let expr = format!(
                            "{env_js}\nvar tt=time*{:.4}+{:.4};\nvalue+a*({:.4}*(Math.sin(tt*6.28318+1.1)*0.6+Math.cos(tt*13.7+2.8)*0.4)+{:.4}*Math.sin(time*{:.4}*6.28318+{:.4}));",
                            freq * tilt_rfreq.max(0.05),
                            phase + tilt_phase,
                            tilt_rand,
                            tilt_wave,
                            freq * tilt_wfreq,
                            tilt_phase
                        );
                        set_prop_expr(prop, expr);
                    }
                }

                let base_scale = if z_dist.abs() > 0.05 { (100.0 / z_dist).clamp(5.0, 800.0) } else { 100.0 };
                let has_z = (z_rand.abs() + z_wave.abs()) > 1e-4;
                let z_expr = if has_z {
                    Some(format!(
                        "{env_js}\nvar tz=time*{:.4}+{:.4};\nvar dz=a*({:.4}*(Math.sin(tz*6.28318+0.4)*0.6+Math.cos(tz*12.3+1.7)*0.4)+{:.4}*Math.sin(time*{:.4}*6.28318+{:.4}));\nMath.max(5.0,value+dz*100.0);",
                        freq * z_rfreq.max(0.05),
                        phase + z_phase,
                        z_rand,
                        z_wave,
                        freq * z_wfreq,
                        z_phase
                    ))
                } else {
                    None
                };

                for key in ["scaleWidth", "scaleHeight"] {
                    if let Some(prop) = group.get_mut(key) {
                        prop.value = Value::Scalar(base_scale);
                        if let Some(ref expr) = z_expr {
                            set_prop_expr(prop, expr.clone());
                        }
                    }
                }
            }
            Some(group)
        }

        "S_BlurMoCurves" => {
            let spec = effectcraft_effects::find("ec.distort.transform")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            group.enabled = enabled;
            if let Some(grp) = tdgp {
                if let Some(node) = find_aep_prop(grp, defs, &["S_BlurMoCurves-0050"], &["z dist"]) {
                    for key in ["scaleWidth", "scaleHeight"] {
                        if let Some(prop) = group.get_mut(key) {
                            apply_mapped_scalar(&node, key, tm, prop, col, |v| {
                                if v.abs() > 0.05 { (100.0 / v).clamp(5.0, 800.0) } else { 100.0 }
                            });
                        }
                    }
                }
                if let Some(node) = find_aep_prop(grp, defs, &["S_BlurMoCurves-0051"], &["rotate"]) {
                    if let Some(prop) = group.get_mut("rotation") {
                        apply_node_to_prop(&node, Kind::EffectNumber(1.0), "rotation", tm, prop, col);
                    }
                }
            }
            Some(group)
        }

        "S_Sharpen" => {
            let spec = effectcraft_effects::find("ec.blur.sharpen")?;
            let mut group = effectcraft_effects::instantiate(spec, ids, shown, size);
            group.enabled = enabled;
            if let Some(grp) = tdgp {
                if let Some(node) = find_aep_prop(grp, defs, &["S_Sharpen-0050"], &["sharpen", "amount"]) {
                    if let Some(prop) = group.get_mut("amount") {
                        apply_mapped_scalar(&node, "amount", tm, prop, col, |raw| {
                            let scaled = if raw.abs() <= 5.0 { raw * 100.0 } else { raw };
                            scaled.clamp(0.0, 500.0)
                        });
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


def _build_apply_ffx_helper(
    has_retime: bool, has_bounds: bool, has_recent: bool, has_resolve: bool
) -> str:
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
        """    s.prefs.push_recent_preset(path);
    s.save_prefs();
    s.prefs_revision += 1;"""
        if has_recent
        else ""
    )
    resolve_line = (
        "let resolved = resolve_effect_path(l, prop_path);"
        if has_resolve
        else "let resolved = prop_path.to_string();"
    )

    return f'''
fn apply_ffx_preset(s: &mut Session, p: &Value, path: &str, bytes: &[u8]) -> Result<Value> {{
    let (cid, ids) = layers_p(s, p)?;
    if ids.is_empty() {{
        return Err(bad("anim.applyPreset", "select a layer"));
    }}
{recent_block}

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
                {resolve_line}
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
    set_expr_rs = detect_set_expr_fn(src)
    tick_secs_rs = detect_tick_to_secs_fn(src)

    ffx_rs = src / "crates/aep/src/import/ffx.rs"
    ffx_rs.write_text(
        FFX_RS_TEMPLATE.replace("__FFX_EFFECTS_TABLE__", table_rs)
        .replace("__SET_EXPR_FN__", set_expr_rs)
        .replace("__TICK_TO_SECS_FN__", tick_secs_rs),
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
            helper = _build_apply_ffx_helper(
                has_retime, has_bounds, has_recent, has_resolve
            )

            fn_idx = text.find("fn apply_preset(")
            json_idx = text.find("serde_json::from_slice(&bytes)", fn_idx)
            if json_idx < 0:
                raise RuntimeError(
                    f"Could not find serde_json::from_slice(&bytes) in {anim_rs}"
                )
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
    print("[patch_effectcraft_ffx] Applied .ffx preset support (with shake/tile/blur/color fallbacks)")


if __name__ == "__main__":
    import sys

    if len(sys.argv) != 2:
        raise SystemExit("Usage: patch_effectcraft_ffx.py <effectcraft_src_dir>")
    patch_all(Path(sys.argv[1]))
