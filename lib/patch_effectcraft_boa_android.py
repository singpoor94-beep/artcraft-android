#!/usr/bin/env python3
import pathlib
import re
import sys
import tomllib

def enable_jsvalue_enum(text: str) -> str:
    def repl_inline(m: re.Match) -> str:
        prefix, inner, suffix = m.group(1), m.group(2), m.group(3)
        if "jsvalue-enum" in inner:
            return m.group(0)
        if re.search(r"\bfeatures\s*=\s*\[", inner):
            def add_feat(fm: re.Match) -> str:
                body = fm.group(1).strip()
                if not body:
                    return 'features = ["jsvalue-enum"]'
                return f'features = [{body.rstrip(",")}, "jsvalue-enum"]'
            new_inner = re.sub(r"\bfeatures\s*=\s*\[([^\]]*)\]", add_feat, inner, count=1)
        else:
            trimmed = inner.rstrip()
            ws = inner[len(trimmed):]
            sep = "" if trimmed.endswith(",") else ","
            new_inner = f'{trimmed}{sep} features = ["jsvalue-enum"]{ws}'
        return f"{prefix}{new_inner}{suffix}"

    out = re.sub(r"(^boa_engine\s*=\s*\{)([^\n}]*)(\})", repl_inline, text, flags=re.MULTILINE)
    out = re.sub(
        r'^boa_engine\s*=\s*(["\'][^"\']+["\'])',
        r'boa_engine = { version = \1, features = ["jsvalue-enum"] }',
        out,
        flags=re.MULTILINE,
    )
    return out

def patch_repo(root: pathlib.Path) -> None:
    patched_tomls = 0
    for toml_path in sorted(root.rglob("Cargo.toml")):
        raw = toml_path.read_text(encoding="utf-8")
        if "boa_engine" not in raw:
            continue
        updated = enable_jsvalue_enum(raw)
        if updated != raw:
            tomllib.loads(updated)
            toml_path.write_text(updated, encoding="utf-8")
            print(f"[boa-patch] Enabled jsvalue-enum in {toml_path.relative_to(root)}")
            patched_tomls += 1
        elif "jsvalue-enum" in raw:
            print(f"[boa-patch] Already enabled in {toml_path.relative_to(root)}")
            patched_tomls += 1

    if patched_tomls == 0:
        raise SystemExit("[boa-patch] ERROR: No boa_engine dependency found in Cargo.toml files")

    diag = root / "crates/ui-egui/src/expression_diagnostics.rs"
    if diag.exists():
        src = diag.read_text(encoding="utf-8")
        target = 'std::thread::Builder::new().name("ec-expression-diagnostics".into())'
        replacement = 'std::thread::Builder::new().name("ec-expression-diagnostics".into()).stack_size(8 * 1024 * 1024)'
        if target in src and ".stack_size(" not in src:
            diag.write_text(src.replace(target, replacement, 1), encoding="utf-8")
            print("[boa-patch] Set 8 MiB stack size on ec-expression-diagnostics thread")

if __name__ == "__main__":
    if len(sys.argv) < 2:
        raise SystemExit("Usage: patch_effectcraft_boa_android.py <effectcraft_repo_dir>")
    patch_repo(pathlib.Path(sys.argv[1]).resolve())
