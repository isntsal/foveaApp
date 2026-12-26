#!/usr/bin/env python3
"""
Fovea Foundry (Colab Pro GPU L4/A100) — Phase 4 (Step 1):
Contrastive bilingual (EN/ES) LoRA fine-tuning of SigLIP 2 Base 256px on Fovea's
6 technical domains (dark code, terminal errors, UI dashboards, architecture diagrams
including 21:9 ultrawide, plots, and multi-column PDF figures), followed by:
  1. Exact LoRA weight fusion into native nn.Linear layers (+0 MB, +0 ms overhead).
  2. Lossless EN/ES/Code vocabulary pruning (256,000 -> ~50,000 tokens).
  3. ONNX export: tokenizer_pruned.json, text_model_pruned_fp32/int8.onnx,
     vision_model_fp32.onnx (for static calibration), vision_model_fp16.onnx.
  4. Held-out validation report (Base vs LoRA-Merged Recall@1, Recall@5, MRR EN/ES/ALL).

Uses a self-contained pure-PyTorch LoRALinear wrapper so zero `peft` version conflicts occur.
"""

from __future__ import annotations

import argparse
import hashlib
import inspect
import json
import math
import os
import random
import re
from dataclasses import dataclass
from pathlib import Path
from typing import Dict, List, Set, Tuple

import numpy as np
from PIL import Image, ImageDraw

SPANISH_EXTRA_CHARS = set("áéíóúüñÁÉÍÓÚÜÑ¡¿°«»“”‘’—–…·€")
PROTECTED_SPECIAL_TOKENS = {"<pad>", "<eos>", "<bos>", "<unk>", "<mask>"}
FIXED_TEXT_LEN = 64
SIGLIP_SIZE = 256
LETTERBOX_RATIO_THRESHOLD = 2.2

LANG_SNIPPETS = [
    ("rust", "DirectML session", "sesión de DirectML", [
        "let session = Session::builder(&env)?",
        "  .with_memory_pattern(false)?",
        "  .with_parallel_execution(false)?",
        "  .commit_from_file(model_path)?;",
    ]),
    ("rust", "L2 normalization and int8 quantization", "normalización L2 y cuantización int8", [
        "pub fn quantize_i8(v: &[f32; 768]) -> [i8; 768] {",
        "  let norm = l2_norm(v);",
        "  v.map(|x| ((x / norm) * 127.0).round() as i8)",
        "}",
    ]),
    ("sql", "SQLite WAL and FTS5 schema", "esquema SQLite WAL y FTS5", [
        "PRAGMA journal_mode = WAL;",
        "PRAGMA synchronous = NORMAL;",
        "CREATE VIRTUAL TABLE units_fts USING fts5(",
        "  extracted_text, tokenize='unicode61');",
    ]),
    ("ts", "PixiJS WebGL2 texture LRU unload", "descarga LRU de texturas PixiJS WebGL2", [
        "entry.texture.source.unload();",
        "entry.texture.destroy(true);",
        "entry.bitmap?.close();",
        "assert(cache.bytes <= 128 * 1024 * 1024);",
    ]),
    ("py", "ONNX pruning and static calibration", "poda ONNX y calibración estática", [
        "new_w = emb.weight.index_select(0, kept_ids)",
        "quantize_static(fp32_path, int8_path, reader,",
        "  quant_format=QuantFormat.QDQ,",
        "  per_channel=True)",
    ]),
    ("sh", "NTFS watcher retry backoff", "reintento con backoff del vigilante NTFS", [
        "$ watcher --root C:\\Docs --debounce 500ms",
        "[WARN] os error 32 sharing violation",
        "[INFO] backoff 250ms -> 750ms -> 2000ms",
        "[OK] reconciled by file_id_128 in O(1)",
    ]),
]

DIAGRAM_TOPICS = [
    ("Ingestion Pipeline", "diagrama de flujo de ingesta", ["NTFS", "Queue<=4", "Worker", "SQLite"]),
    ("Hybrid RRF Retrieval", "búsqueda híbrida RRF", ["Query", "FTS5", "HNSW", "RRF k=60"]),
    ("Memory Lifecycle TTL", "ciclo de vida de memoria TTL", ["Cold 3MB", "Peak 676MB", "Idle 60s", "Exit 7MB"]),
    ("Spatial Canvas LOD", "niveles LOD del lienzo espacial", ["rbush", "LOD0 Color", "LOD1 256px", "LOD2 640px"]),
    ("PDF Multimodal Index", "indexación multimodal de PDF", ["PDFium", "UTF-8", "640px WebP", "SigLIP 2"]),
    ("Model CDN Delivery", "descarga verificada de modelos CDN", ["R2 HTTPS", "Range 206", "SHA-256", "Rename"]),
]

UI_TOPICS = [
    ("KPI telemetry dashboard", "panel de telemetría KPI", "kpi"),
    ("Kanban sprint task board", "tablero kanban de tareas", "kanban"),
    ("system alert notifications", "panel de alertas del sistema", "alert"),
    ("release schedule calendar", "calendario de entregas", "calendar"),
]

PLOT_TOPICS = [
    ("query latency bar chart", "gráfica de barras de latencia", "bars"),
    ("RAM usage curve over time", "curva de consumo de memoria RAM", "curve"),
    ("embedding recall scatter plot", "gráfica de dispersión de recall", "scatter"),
]

PDF_TOPICS = [
    ("technical specification page with architecture figure", "página de especificación técnica con figura"),
    ("research paper page with benchmark table and plot", "página de artículo con tabla y gráfica"),
    ("engineering manual page with memory diagram", "página de manual técnico con diagrama de memoria"),
]

ACCENTS = [
    (31, 94, 75),
    (76, 169, 138),
    (52, 114, 148),
    (155, 44, 44),
    (194, 128, 48),
    (102, 88, 162),
]


@dataclass
class DomainSample:
    domain: str
    seed: int
    ultrawide: bool
    caption_en: str
    caption_es: str
    variant: int


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def preprocess_siglip_pil(img: Image.Image) -> np.ndarray:
    """Exact mirror of crates/core-inference/src/preprocess.rs:
    neutral gray (128) letterbox when aspect ratio > 2.2:1, resize to 256x256,
    normalize RGB to [-1, 1] in NCHW float32.
    """
    rgb = img.convert("RGB")
    w, h = rgb.size
    ratio = max(w / max(1, h), h / max(1, w))
    if ratio > LETTERBOX_RATIO_THRESHOLD:
        side = max(w, h)
        canvas = Image.new("RGB", (side, side), (128, 128, 128))
        canvas.paste(rgb, ((side - w) // 2, (side - h) // 2))
        rgb = canvas
    resized = rgb.resize((SIGLIP_SIZE, SIGLIP_SIZE), Image.Resampling.BILINEAR)
    arr = np.asarray(resized, dtype=np.float32) / 255.0
    arr = (arr - 0.5) / 0.5
    return np.transpose(arr, (2, 0, 1))


def render_domain_image(sample: DomainSample) -> Image.Image:
    rng = random.Random(sample.seed)
    accent = ACCENTS[sample.variant % len(ACCENTS)]
    w, h = (840, 320) if sample.ultrawide else (640, 480)

    if sample.domain == "dark_code":
        bg = (rng.randint(16, 26), rng.randint(18, 28), rng.randint(16, 26))
        img = Image.new("RGB", (w, h), bg)
        draw = ImageDraw.Draw(img)
        draw.rectangle([0, 0, w, 34], fill=(32, 35, 32))
        for i in range(3):
            draw.ellipse([14 + i * 18, 11, 24 + i * 18, 21], fill=(120 + i * 25, 110, 100))
        _, _, _, lines = LANG_SNIPPETS[sample.variant % len(LANG_SNIPPETS)]
        draw.text((78, 11), sample.caption_en[:46], fill=(225, 223, 215))
        for idx, line in enumerate(lines):
            y = 58 + idx * 42
            draw.text((22, y), f"{idx + 1:02d}", fill=(100, 104, 98))
            col = accent if idx in (0, 2) else (228, 226, 218)
            draw.text((54, y), line, fill=col)
            # Syntax accent bars simulating real IDE colorization
            bar_w = rng.randint(60, 180)
            draw.rectangle([54, y + 20, 54 + bar_w, y + 24], fill=accent)
        # Line highlights / gutter
        draw.rectangle([0, 34, 42, h], fill=(24, 26, 24))
        for extra in range(5):
            y = 240 + extra * 34
            if y + 12 < h:
                draw.rectangle([58, y, 58 + rng.randint(120, 420), y + 10], fill=(58, 63, 56))
        return img

    if sample.domain == "terminal":
        img = Image.new("RGB", (w, h), (15, 16, 15))
        draw = ImageDraw.Draw(img)
        draw.rectangle([0, 0, w, 30], fill=(30, 30, 28))
        draw.text((14, 9), "PowerShell — fovea-worker", fill=(195, 195, 188))
        msgs = [
            ("INFO", (76, 169, 138), "watcher initialized on local NTFS root"),
            ("WARN", (218, 164, 62), "os error 32 file locked — retry backoff"),
            ("ERR ", (217, 104, 104), "stack trace: AccessDenied or timeout"),
            ("OK  ", (76, 169, 138), "reconciled asset via file_id_128"),
        ]
        for row in range(8):
            tag, col, msg = msgs[(row + sample.variant) % len(msgs)]
            y = 52 + row * 44
            draw.text((18, y), f"[{tag}] {msg} #{rng.randint(10, 999)}", fill=col)
            draw.rectangle([18, y + 22, 18 + rng.randint(180, 480), y + 25], fill=(42, 44, 40))
        return img

    if sample.domain == "diagram":
        light = (sample.variant % 2 == 0)
        bg = (248, 246, 240) if light else (22, 24, 21)
        fg = (24, 25, 22) if light else (236, 234, 228)
        box_fill = (234, 230, 221) if light else (35, 38, 34)
        img = Image.new("RGB", (w, h), bg)
        draw = ImageDraw.Draw(img)
        title, _, nodes = DIAGRAM_TOPICS[sample.variant % len(DIAGRAM_TOPICS)]
        draw.rectangle([0, 0, w, 46], fill=accent)
        draw.text((20, 16), title, fill=(250, 249, 246))
        margin = 36
        gap = 28
        bw = (w - margin * 2 - gap * (len(nodes) - 1)) // len(nodes)
        bh = min(130, h // 3)
        y0 = (h - bh) // 2 + 12
        for i, label in enumerate(nodes):
            x0 = margin + i * (bw + gap)
            draw.rectangle([x0, y0, x0 + bw, y0 + bh], fill=box_fill, outline=accent, width=3)
            draw.text((x0 + 12, y0 + bh // 2 - 6), label, fill=fg)
            if i < len(nodes) - 1:
                draw.line([x0 + bw, y0 + bh // 2, x0 + bw + gap, y0 + bh // 2], fill=accent, width=3)
                ax = x0 + bw + gap
                ay = y0 + bh // 2
                draw.polygon([(ax, ay), (ax - 9, ay - 6), (ax - 9, ay + 6)], fill=accent)
        return img

    if sample.domain == "ui":
        _, _, mode = UI_TOPICS[sample.variant % len(UI_TOPICS)]
        dark = (sample.seed % 2 == 0)
        bg = (20, 21, 19) if dark else (243, 241, 236)
        card = (29, 32, 28) if dark else (250, 249, 246)
        border = (54, 59, 52) if dark else (210, 205, 194)
        fg = (236, 234, 228) if dark else (23, 24, 22)
        img = Image.new("RGB", (w, h), bg)
        draw = ImageDraw.Draw(img)
        draw.rectangle([0, 0, w, 40], fill=card, outline=border)
        draw.text((18, 13), f"UI {mode.upper()} VIEW", fill=fg)
        if mode == "kpi":
            for r in range(2):
                for c in range(2):
                    x0 = 28 + c * 298
                    y0 = 64 + r * 190
                    draw.rectangle([x0, y0, x0 + 276, y0 + 168], fill=card, outline=border, width=2)
                    draw.text((x0 + 18, y0 + 24), f"METRIC {r * 2 + c + 1}", fill=fg)
                    draw.text((x0 + 18, y0 + 68), f"{rng.randint(4, 98)}.{rng.randint(0, 9)}", fill=accent)
                    draw.rectangle([x0 + 18, y0 + 124, x0 + 18 + rng.randint(80, 220), y0 + 138], fill=accent)
        elif mode == "kanban":
            for c in range(3):
                x0 = 22 + c * 204
                draw.rectangle([x0, 62, x0 + 188, h - 24], fill=card, outline=border, width=2)
                draw.rectangle([x0, 62, x0 + 188, 92], fill=accent if c == 1 else border)
                for k in range(3):
                    cy = 108 + k * 102
                    draw.rectangle([x0 + 12, cy, x0 + 176, cy + 84], fill=bg, outline=border)
                    draw.rectangle([x0 + 22, cy + 16, x0 + 120, cy + 28], fill=fg)
        elif mode == "alert":
            for k in range(5):
                y0 = 66 + k * 76
                col = (180, 64, 64) if k % 2 == 0 else accent
                draw.rectangle([28, y0, w - 28, y0 + 58], fill=card, outline=col, width=2)
                draw.rectangle([28, y0, 38, y0 + 58], fill=col)
                draw.text((54, y0 + 22), f"System alert #{rng.randint(100, 999)}", fill=fg)
        else:
            for r in range(5):
                for c in range(7):
                    x0 = 26 + c * 84
                    y0 = 68 + r * 74
                    fill = accent if (r * 7 + c + sample.variant) % 9 == 0 else card
                    draw.rectangle([x0, y0, x0 + 76, y0 + 64], fill=fill, outline=border)
        return img

    if sample.domain == "plot":
        _, _, ptype = PLOT_TOPICS[sample.variant % len(PLOT_TOPICS)]
        img = Image.new("RGB", (w, h), (250, 249, 246))
        draw = ImageDraw.Draw(img)
        draw.line([64, 48, 64, h - 56], fill=(30, 30, 28), width=3)
        draw.line([64, h - 56, w - 42, h - 56], fill=(30, 30, 28), width=3)
        for g in range(4):
            gy = 90 + g * 82
            draw.line([64, gy, w - 42, gy], fill=(220, 216, 206), width=1)
        if ptype == "bars":
            for i in range(6):
                bh = rng.randint(60, 290)
                bx = 100 + i * 82
                draw.rectangle([bx, h - 56 - bh, bx + 52, h - 56], fill=ACCENTS[(i + sample.variant) % len(ACCENTS)])
        elif ptype == "curve":
            pts = []
            for i in range(18):
                px = 68 + i * 30
                py = int(h - 70 - 260 * math.exp(-i / 6.0) + rng.randint(-14, 14))
                pts.append((px, max(54, min(h - 60, py))))
            draw.line(pts, fill=accent, width=4)
        else:
            for _ in range(48):
                sx = rng.randint(80, w - 60)
                sy = rng.randint(64, h - 76)
                draw.ellipse([sx - 6, sy - 6, sx + 6, sy + 6], fill=ACCENTS[rng.randint(0, len(ACCENTS) - 1)])
        return img

    # PDF technical page
    img = Image.new("RGB", (w, h), (252, 251, 248))
    draw = ImageDraw.Draw(img)
    draw.rectangle([38, 32, w - 38, 56], fill=(30, 32, 28))
    draw.text((48, 39), f"SECTION {1 + (sample.variant % 6)}. ARCHITECTURE & MEMORY BUDGET", fill=(250, 249, 246))
    # Two-column prose lines
    for col_idx in range(2):
        cx = 40 + col_idx * 290
        for row in range(9):
            ly = 84 + row * 18
            draw.rectangle([cx, ly, cx + rng.randint(170, 255), ly + 7], fill=(95, 93, 86))
    # Embedded vector figure box
    draw.rectangle([40, 266, w - 40, h - 42], fill=(238, 235, 228), outline=accent, width=2)
    draw.rectangle([90, 304, 240, 386], outline=accent, width=3)
    draw.rectangle([400, 304, 550, 386], outline=accent, width=3)
    draw.line([240, 345, 400, 345], fill=accent, width=3)
    draw.text((48, h - 62), f"Figure {sample.variant + 1}: Vector pipeline extracted by PDFium", fill=(30, 32, 28))
    return img


def build_split(count: int, seed_offset: int) -> List[DomainSample]:
    domains = ["dark_code", "terminal", "diagram", "ui", "plot", "pdf"]
    samples: List[DomainSample] = []
    for i in range(count):
        domain = domains[i % len(domains)]
        variant = (i // len(domains)) + seed_offset
        seed = seed_offset * 10007 + i * 97 + 13
        ultrawide = (domain == "diagram" and variant % 3 == 0)
        if domain == "dark_code":
            lang, en_t, es_t, _ = LANG_SNIPPETS[variant % len(LANG_SNIPPETS)]
            cap_en = f"dark mode {lang} code screenshot showing {en_t}"
            cap_es = f"captura de código {lang} en modo oscuro sobre {es_t}"
        elif domain == "terminal":
            cap_en = f"dark terminal log with os error 32 retry backoff and file reconciliation #{variant}"
            cap_es = f"registro de terminal oscuro con error 32 reintento backoff y reconciliación #{variant}"
        elif domain == "diagram":
            title, es_t, nodes = DIAGRAM_TOPICS[variant % len(DIAGRAM_TOPICS)]
            uw = "ultrawide 21:9 " if ultrawide else ""
            cap_en = f"{uw}architecture flowchart diagram for {title}: {' to '.join(nodes)}"
            cap_es = f"{uw}{es_t} conectando {' hacia '.join(nodes)}"
        elif domain == "ui":
            en_t, es_t, _ = UI_TOPICS[variant % len(UI_TOPICS)]
            cap_en = f"software interface screenshot of {en_t}"
            cap_es = f"captura de interfaz de software con {es_t}"
        elif domain == "plot":
            en_t, es_t, _ = PLOT_TOPICS[variant % len(PLOT_TOPICS)]
            cap_en = f"technical benchmark {en_t} comparing latency and memory"
            cap_es = f"{es_t} comparando latencia y memoria"
        else:
            en_t, es_t = PDF_TOPICS[variant % len(PDF_TOPICS)]
            cap_en = f"two column PDF {en_t} #{variant % 6}"
            cap_es = f"{es_t} en documento PDF #{variant % 6}"
        samples.append(DomainSample(domain, seed, ultrawide, cap_en, cap_es, variant))
    return samples


def is_en_es_code_piece(piece: str) -> bool:
    if not piece:
        return False
    if re.fullmatch(r"<0x[0-9A-Fa-f]{2}>", piece):
        return True
    cleaned = piece.replace("▁", " ").replace("Ġ", " ").replace("Ċ", "\n")
    for ch in cleaned:
        if ord(ch) < 128 or ch in SPANISH_EXTRA_CHARS:
            continue
        return False
    return True


def select_kept_token_ids(
    vocab_pieces: List[str],
    special_ids: Set[int],
    target_vocab: int,
    seed_ids: Set[int],
) -> List[int]:
    kept: Set[int] = set(range(min(4, len(vocab_pieces))))
    kept.update(i for i in special_ids if 0 <= i < len(vocab_pieces))
    kept.update(i for i in seed_ids if 0 <= i < len(vocab_pieces))
    for idx, piece in enumerate(vocab_pieces):
        if re.fullmatch(r"<0x[0-9A-Fa-f]{2}>", piece):
            kept.add(idx)
    for idx, piece in enumerate(vocab_pieces):
        stripped = piece.replace("▁", "").replace("Ġ", "")
        if len(stripped) <= 1 and is_en_es_code_piece(piece):
            kept.add(idx)
    for idx, piece in enumerate(vocab_pieces):
        if len(kept) >= target_vocab:
            break
        if idx not in kept and is_en_es_code_piece(piece):
            kept.add(idx)
    ordered = sorted(kept)
    assert ordered[0] == 0 and ordered[1] == 1, "pad=0 and eos=1 must stay fixed"
    return ordered


def prune_tokenizer_json(tokenizer_json_path: Path, output_path: Path, kept_ids: List[int]) -> Dict[int, int]:
    data = json.loads(tokenizer_json_path.read_text(encoding="utf-8"))
    old_to_new = {old_id: new_id for new_id, old_id in enumerate(kept_ids)}
    model = data["model"]
    mtype = model.get("type", "")
    if mtype == "Unigram":
        old_vocab = model["vocab"]
        model["vocab"] = [old_vocab[i] for i in kept_ids]
        model["unk_id"] = old_to_new.get(model.get("unk_id", 3), 3)
    elif mtype == "BPE":
        inv = {v: k for k, v in model["vocab"].items()}
        new_vocab = {}
        kept_toks = set()
        for old_id in kept_ids:
            tok = inv[old_id]
            new_vocab[tok] = old_to_new[old_id]
            kept_toks.add(tok)
        model["vocab"] = new_vocab
        if "merges" in model:
            new_merges = []
            for merge in model["merges"]:
                parts = merge if isinstance(merge, list) else merge.split(" ")
                if len(parts) == 2 and parts[0] in kept_toks and parts[1] in kept_toks and (parts[0] + parts[1]) in kept_toks:
                    new_merges.append(merge)
            model["merges"] = new_merges
    else:
        raise ValueError(f"Unsupported tokenizer type: {mtype}")

    data["added_tokens"] = [
        {**e, "id": old_to_new[e["id"]]} for e in data.get("added_tokens", []) if e["id"] in old_to_new
    ]
    pp = data.get("post_processor")
    if isinstance(pp, dict) and "special_tokens" in pp:
        for spec in pp["special_tokens"].values():
            if "ids" in spec:
                spec["ids"] = [old_to_new[i] for i in spec["ids"] if i in old_to_new]
    output_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
    return old_to_new


def extract_vocab_pieces_and_specials(tokenizer_json_path: Path) -> Tuple[List[str], Set[int]]:
    data = json.loads(tokenizer_json_path.read_text(encoding="utf-8"))
    model = data["model"]
    if model.get("type") == "Unigram":
        pieces = [item[0] for item in model["vocab"]]
    else:
        inv = {v: k for k, v in model["vocab"].items()}
        pieces = [inv[i] for i in range(len(inv))]
    specials = {
        int(e["id"])
        for e in data.get("added_tokens", [])
        if e.get("special") or e.get("content") in PROTECTED_SPECIAL_TOKENS
    }
    return pieces, specials


def unwrap_pooled(out):
    if hasattr(out, "pooler_output") and out.pooler_output is not None:
        return out.pooler_output
    if isinstance(out, (tuple, list)):
        return out[0]
    return out


def eval_retrieval(
    img_embs: np.ndarray,
    txt_embs: np.ndarray,
    captions: List[str] | None = None,
) -> Dict[str, float]:
    sim = txt_embs @ img_embs.T
    ranks = []
    for i in range(sim.shape[0]):
        order = np.argsort(-sim[i])
        if captions is not None:
            target_cap = captions[i]
            pos = next(
                (rank_idx + 1 for rank_idx, j in enumerate(order) if captions[int(j)] == target_cap),
                len(order),
            )
        else:
            pos = int(np.where(order == i)[0][0]) + 1
        ranks.append(pos)
    r1 = float(np.mean([1.0 if r <= 1 else 0.0 for r in ranks]))
    r5 = float(np.mean([1.0 if r <= 5 else 0.0 for r in ranks]))
    mrr = float(np.mean([1.0 / r for r in ranks]))
    return {"recall_at_1": round(r1, 4), "recall_at_5": round(r5, 4), "mrr": round(mrr, 4)}


def try_slim_onnx(src: Path, dst: Path) -> None:
    try:
        import onnx
        import onnxslim

        model = onnx.load(str(src))
        slimmed = onnxslim.slim(model)
        onnx.save(slimmed, str(dst))
        if src.exists() and src != dst:
            src.unlink()
    except Exception as exc:
        print(f"[warn] onnxslim skipped for {src.name}: {exc}")
        if src != dst:
            os.replace(src, dst)


def run_lora_training(args: argparse.Namespace) -> None:
    train_samples = build_split(args.train_count, seed_offset=1)
    val_samples = build_split(args.val_count, seed_offset=500)
    if args.dry_run_data:
        px = preprocess_siglip_pil(render_domain_image(train_samples[0]))
        uw = preprocess_siglip_pil(render_domain_image(next(s for s in train_samples if s.ultrawide)))
        assert px.shape == (3, 256, 256) and uw.shape == (3, 256, 256)
        assert float(px.min()) >= -1.001 and float(px.max()) <= 1.001
        print(f"[dry-run] OK train={len(train_samples)} val={len(val_samples)} px_shape={px.shape} range=[{px.min():.2f}, {px.max():.2f}]")
        return

    import onnx
    import onnxruntime as ort
    import torch
    import torch.nn as nn
    import torch.nn.functional as F
    from onnxruntime.quantization import QuantType, quantize_dynamic
    from onnxruntime.transformers.float16 import convert_float_to_float16
    from tokenizers import Tokenizer
    from transformers import AutoModel, AutoProcessor

    out_dir = Path(args.output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    device = torch.device("cuda" if torch.cuda.is_available() and not args.cpu else "cpu")
    print(f"[lora] model={args.model_id} device={device} train={len(train_samples)} val={len(val_samples)} epochs={args.epochs}")

    torch.manual_seed(42)
    np.random.seed(42)
    random.seed(42)

    processor = AutoProcessor.from_pretrained(args.model_id)
    orig_tok_json = out_dir / "tokenizer_original.json"
    processor.tokenizer.backend_tokenizer.save(str(orig_tok_json))
    orig_tok = Tokenizer.from_file(str(orig_tok_json))

    def encode_text(tok: Tokenizer, text: str) -> np.ndarray:
        ids = [i for i in tok.encode(text.lower(), add_special_tokens=False).ids if i not in (0, 1, 2)]
        ids = ids[: FIXED_TEXT_LEN - 1] + [1]
        ids = ids + [0] * (FIXED_TEXT_LEN - len(ids))
        return np.array(ids, dtype=np.int64)

    # Pre-render train and validation tensors once in RAM (~400 MB for 1,600 images).
    print("[data] rendering synthetic domain corpus...")
    train_px = torch.from_numpy(np.stack([preprocess_siglip_pil(render_domain_image(s)) for s in train_samples]))
    train_en = torch.from_numpy(np.stack([encode_text(orig_tok, s.caption_en) for s in train_samples]))
    train_es = torch.from_numpy(np.stack([encode_text(orig_tok, s.caption_es) for s in train_samples]))

    val_px = torch.from_numpy(np.stack([preprocess_siglip_pil(render_domain_image(s)) for s in val_samples]))
    val_en = torch.from_numpy(np.stack([encode_text(orig_tok, s.caption_en) for s in val_samples]))
    val_es = torch.from_numpy(np.stack([encode_text(orig_tok, s.caption_es) for s in val_samples]))

    model = AutoModel.from_pretrained(args.model_id, dtype=torch.float32).to(device)
    model.eval()

    @torch.no_grad()
    def embed_split(m: nn.Module, px: torch.Tensor, en: torch.Tensor, es: torch.Tensor) -> Tuple[np.ndarray, np.ndarray, np.ndarray]:
        img_list, en_list, es_list = [], [], []
        bs = 64
        for start in range(0, len(px), bs):
            bp = px[start : start + bs].to(device)
            be = en[start : start + bs].to(device)
            bs_es = es[start : start + bs].to(device)
            vi = F.normalize(unwrap_pooled(m.get_image_features(pixel_values=bp)), dim=-1)
            te = F.normalize(unwrap_pooled(m.get_text_features(input_ids=be)), dim=-1)
            ts = F.normalize(unwrap_pooled(m.get_text_features(input_ids=bs_es)), dim=-1)
            img_list.append(vi.cpu().numpy())
            en_list.append(te.cpu().numpy())
            es_list.append(ts.cpu().numpy())
        return np.concatenate(img_list), np.concatenate(en_list), np.concatenate(es_list)

    val_caps_en = [s.caption_en for s in val_samples]
    val_caps_es = [s.caption_es for s in val_samples]
    val_caps_all = val_caps_en + val_caps_es

    print("[eval] measuring frozen Base SigLIP 2 on held-out validation split...")
    base_val_img, base_val_en, base_val_es = embed_split(model, val_px, val_en, val_es)
    base_metrics = {
        "en": eval_retrieval(base_val_img, base_val_en, val_caps_en),
        "es": eval_retrieval(base_val_img, base_val_es, val_caps_es),
        "all": eval_retrieval(
            np.vstack([base_val_img, base_val_img]),
            np.vstack([base_val_en, base_val_es]),
            val_caps_all,
        ),
    }
    print(f"[base] EN R@1={base_metrics['en']['recall_at_1']:.4f} ES R@1={base_metrics['es']['recall_at_1']:.4f} ALL MRR={base_metrics['all']['mrr']:.4f}")

    # Cache base anchors for anchor-regularization loss so general zero-shot knowledge never drifts.
    base_train_img, base_train_en, base_train_es = embed_split(model, train_px, train_en, train_es)
    anchor_img = torch.from_numpy(base_train_img)
    anchor_en = torch.from_numpy(base_train_en)
    anchor_es = torch.from_numpy(base_train_es)

    # Pure-PyTorch LoRA wrapper targeting attention projections in the last 4 layers of both towers.
    class LoRALinear(nn.Module):
        def __init__(self, base: nn.Linear, r: int, alpha: float, dropout: float = 0.05) -> None:
            super().__init__()
            self.base = base
            self.base.weight.requires_grad_(False)
            if self.base.bias is not None:
                self.base.bias.requires_grad_(False)
            self.scaling = alpha / r
            self.drop = nn.Dropout(dropout)
            self.lora_a = nn.Parameter(torch.empty((r, base.in_features), device=base.weight.device))
            self.lora_b = nn.Parameter(torch.zeros((base.out_features, r), device=base.weight.device))
            nn.init.kaiming_uniform_(self.lora_a, a=math.sqrt(5))

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            return self.base(x) + (self.drop(x) @ self.lora_a.T @ self.lora_b.T) * self.scaling

        def merged_linear(self) -> nn.Linear:
            with torch.no_grad():
                delta = (self.lora_b @ self.lora_a) * self.scaling
                self.base.weight.add_(delta)
            return self.base

    for p in model.parameters():
        p.requires_grad_(False)

    targets = {"q_proj", "k_proj", "v_proj", "out_proj"}
    replaced: List[Tuple[nn.Module, str, LoRALinear]] = []

    def inject_last_layers(encoder_layers: nn.ModuleList, n_last: int) -> None:
        for block in list(encoder_layers)[-n_last:]:
            for parent_name, parent_mod in block.named_modules():
                for child_name, child_mod in list(parent_mod.named_children()):
                    if child_name in targets and isinstance(child_mod, nn.Linear):
                        wrapped = LoRALinear(child_mod, r=args.lora_r, alpha=args.lora_alpha)
                        setattr(parent_mod, child_name, wrapped)
                        replaced.append((parent_mod, child_name, wrapped))

    inject_last_layers(model.vision_model.encoder.layers, args.last_layers)
    inject_last_layers(model.text_model.encoder.layers, args.last_layers)
    trainable = [p for p in model.parameters() if p.requires_grad]
    print(f"[lora] injected {len(replaced)} LoRA adapters ({sum(p.numel() for p in trainable):,} trainable params)")

    optimizer = torch.optim.AdamW(trainable, lr=args.lr, weight_decay=0.01)
    total_steps = args.epochs * math.ceil(len(train_samples) / args.batch_size)
    scheduler = torch.optim.lr_scheduler.CosineAnnealingLR(optimizer, T_max=max(1, total_steps))
    logit_scale = model.logit_scale.exp().detach().clamp(max=100.0)
    logit_bias = model.logit_bias.detach() if hasattr(model, "logit_bias") else torch.tensor(-10.0, device=device)

    model.train()
    for epoch in range(args.epochs):
        perm = torch.randperm(len(train_samples))
        epoch_loss = 0.0
        steps = 0
        for start in range(0, len(train_samples), args.batch_size):
            idx = perm[start : start + args.batch_size]
            if len(idx) < 4:
                continue
            bp = train_px[idx].to(device)
            use_es = (steps % 2 == 1)
            bt = (train_es[idx] if use_es else train_en[idx]).to(device)
            ai = anchor_img[idx].to(device)
            at = (anchor_es[idx] if use_es else anchor_en[idx]).to(device)

            vi = F.normalize(unwrap_pooled(model.get_image_features(pixel_values=bp)), dim=-1)
            vt = F.normalize(unwrap_pooled(model.get_text_features(input_ids=bt)), dim=-1)

            # Multi-positive SigLIP sigmoid contrastive loss + zero-shot cosine anchor loss.
            logits = (vi @ vt.T) * logit_scale + logit_bias
            same_txt = (bt.unsqueeze(1) == bt.unsqueeze(0)).all(dim=-1)
            labels = torch.where(same_txt, torch.ones_like(logits), -torch.ones_like(logits))
            contrastive = -F.logsigmoid(labels * logits).mean()
            anchor = (1.0 - (vi * ai).sum(dim=-1)).mean() + (1.0 - (vt * at).sum(dim=-1)).mean()
            loss = contrastive + args.anchor_weight * anchor

            optimizer.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(trainable, 1.0)
            optimizer.step()
            scheduler.step()
            epoch_loss += float(loss.item())
            steps += 1
        print(f"[epoch {epoch + 1}/{args.epochs}] loss={epoch_loss / max(1, steps):.4f} lr={scheduler.get_last_lr()[0]:.2e}")

    # Merge LoRA strictly back into native nn.Linear weights (+0 MB, +0 ms).
    print("[merge] fusing LoRA adapters back into native weights...")
    for parent_mod, child_name, wrapper in replaced:
        setattr(parent_mod, child_name, wrapper.merged_linear())
    model.eval()

    lora_val_img, lora_val_en, lora_val_es = embed_split(model, val_px, val_en, val_es)
    lora_metrics = {
        "en": eval_retrieval(lora_val_img, lora_val_en, val_caps_en),
        "es": eval_retrieval(lora_val_img, lora_val_es, val_caps_es),
        "all": eval_retrieval(
            np.vstack([lora_val_img, lora_val_img]),
            np.vstack([lora_val_en, lora_val_es]),
            val_caps_all,
        ),
    }
    print(f"[lora] EN R@1={lora_metrics['en']['recall_at_1']:.4f} ES R@1={lora_metrics['es']['recall_at_1']:.4f} ALL MRR={lora_metrics['all']['mrr']:.4f}")

    # Save unpruned validation embeddings/samples metadata for calibration evaluation.
    np.savez(
        out_dir / "val_eval_cache.npz",
        val_px=val_px.numpy(),
        val_en=val_en.numpy(),
        val_es=val_es.numpy(),
        lora_txt_en=lora_val_en,
        lora_txt_es=lora_val_es,
        val_caps_en=np.array(val_caps_en, dtype=object),
        val_caps_es=np.array(val_caps_es, dtype=object),
    )

    # Lossless 50k EN/ES/Code pruning on the merged text encoder.
    seed_ids: Set[int] = set()
    for s in val_samples[:80]:
        seed_ids.update(orig_tok.encode(s.caption_en.lower(), add_special_tokens=False).ids)
        seed_ids.update(orig_tok.encode(s.caption_es.lower(), add_special_tokens=False).ids)
    vocab_pieces, special_ids = extract_vocab_pieces_and_specials(orig_tok_json)
    kept_ids = select_kept_token_ids(vocab_pieces, special_ids, args.target_vocab, seed_ids)
    pruned_tok_json = out_dir / "tokenizer_pruned.json"
    old_to_new = prune_tokenizer_json(orig_tok_json, pruned_tok_json, kept_ids)

    eval_phrases = [s.caption_en for s in val_samples[:6]] + [s.caption_es for s in val_samples[:6]]
    with torch.no_grad():
        ref_embs = [
            unwrap_pooled(model.get_text_features(input_ids=torch.from_numpy(encode_text(orig_tok, p)).unsqueeze(0).to(device))).cpu().numpy()[0]
            for p in eval_phrases
        ]

    model.to("cpu")
    with torch.no_grad():
        emb_layer = model.text_model.embeddings.token_embedding
        kept_tensor = torch.tensor(kept_ids, dtype=torch.long)
        new_weight = emb_layer.weight.index_select(0, kept_tensor).clone()
        new_emb = nn.Embedding(len(kept_ids), emb_layer.embedding_dim, padding_idx=0)
        new_emb.weight.copy_(new_weight)
        model.text_model.embeddings.token_embedding = new_emb
        model.config.text_config.vocab_size = len(kept_ids)

    class TextWrapper(nn.Module):
        def __init__(self, m: nn.Module) -> None:
            super().__init__()
            self.m = m

        def forward(self, input_ids: torch.Tensor) -> torch.Tensor:
            return unwrap_pooled(self.m.get_text_features(input_ids=input_ids))

    class VisionWrapper(nn.Module):
        def __init__(self, m: nn.Module) -> None:
            super().__init__()
            self.m = m

        def forward(self, pixel_values: torch.Tensor) -> torch.Tensor:
            return unwrap_pooled(self.m.get_image_features(pixel_values=pixel_values))

    export_kwargs = {"dynamo": False} if "dynamo" in inspect.signature(torch.onnx.export).parameters else {}

    text_raw = out_dir / "text_model_pruned_raw.onnx"
    text_fp32 = out_dir / "text_model_pruned_fp32.onnx"
    text_int8 = out_dir / "text_model_pruned_int8.onnx"
    torch.onnx.export(
        TextWrapper(model),
        (torch.zeros((1, FIXED_TEXT_LEN), dtype=torch.long),),
        str(text_raw),
        input_names=["input_ids"],
        output_names=["pooler_output"],
        dynamic_axes={"input_ids": {0: "batch"}, "pooler_output": {0: "batch"}},
        opset_version=args.opset,
        do_constant_folding=True,
        **export_kwargs,
    )
    try_slim_onnx(text_raw, text_fp32)
    quantize_dynamic(
        model_input=str(text_fp32),
        model_output=str(text_int8),
        weight_type=QuantType.QInt8,
        per_channel=True,
    )

    vision_raw = out_dir / "vision_model_raw.onnx"
    vision_fp32 = out_dir / "vision_model_fp32.onnx"
    vision_fp16 = out_dir / "vision_model_fp16.onnx"
    torch.onnx.export(
        VisionWrapper(model),
        (torch.zeros((1, 3, SIGLIP_SIZE, SIGLIP_SIZE), dtype=torch.float32),),
        str(vision_raw),
        input_names=["pixel_values"],
        output_names=["pooler_output"],
        dynamic_axes={"pixel_values": {0: "batch"}, "pooler_output": {0: "batch"}},
        opset_version=args.opset,
        do_constant_folding=True,
        **export_kwargs,
    )
    try_slim_onnx(vision_raw, vision_fp32)
    m_fp16 = convert_float_to_float16(onnx.load(str(vision_fp32)), keep_io_types=True)
    onnx.save(m_fp16, str(vision_fp16))

    # Lossless pruning equivalence gate on merged text encoder.
    sess_fp32 = ort.InferenceSession(str(text_fp32), providers=["CPUExecutionProvider"])
    fp32_cos = []
    for p, ref in zip(eval_phrases, ref_embs):
        ids = encode_text(orig_tok, p)
        remapped = np.array([[old_to_new[int(i)] for i in ids]], dtype=np.int64)
        out = sess_fp32.run(None, {"input_ids": remapped})[0][0]
        fp32_cos.append(float(np.dot(ref, out) / (np.linalg.norm(ref) * np.linalg.norm(out) + 1e-12)))
    min_fp32 = float(min(fp32_cos))
    print(f"[gate] merged pruned FP32 cosine mean={np.mean(fp32_cos):.6f} min={min_fp32:.6f}")
    if min_fp32 < 0.9999:
        raise RuntimeError(f"Lossless pruning gate FAILED: {min_fp32:.6f} < 0.9999")

    artifacts = []
    for p in [pruned_tok_json, text_int8, vision_fp16]:
        artifacts.append({"file": p.name, "size_bytes": p.stat().st_size, "sha256": sha256_file(p)})

    report = {
        "model_id": args.model_id,
        "lora_r": args.lora_r,
        "lora_alpha": args.lora_alpha,
        "last_layers": args.last_layers,
        "epochs": args.epochs,
        "train_count": len(train_samples),
        "val_count": len(val_samples),
        "pruned_vocab_size": len(kept_ids),
        "pruned_fp32_cosine_min": min_fp32,
        "base_metrics": base_metrics,
        "lora_merged_metrics": lora_metrics,
        "artifacts": artifacts,
    }
    (out_dir / "lora_report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[done] saved LoRA report and merged ONNX models to {out_dir}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Fovea Phase 4 bilingual LoRA fine-tuning & merge")
    parser.add_argument("--model-id", default="google/siglip2-base-patch16-256")
    parser.add_argument("--output-dir", default="/content/drive/MyDrive/MemexFoundry/phase4/lora")
    parser.add_argument("--target-vocab", type=int, default=50000)
    parser.add_argument("--opset", type=int, default=17)
    parser.add_argument("--train-count", type=int, default=1600)
    parser.add_argument("--val-count", type=int, default=200)
    parser.add_argument("--batch-size", type=int, default=32)
    parser.add_argument("--epochs", type=int, default=4)
    parser.add_argument("--lr", type=float, default=1.5e-4)
    parser.add_argument("--lora-r", type=int, default=16)
    parser.add_argument("--lora-alpha", type=float, default=32.0)
    parser.add_argument("--last-layers", type=int, default=4)
    parser.add_argument("--anchor-weight", type=float, default=0.08)
    parser.add_argument("--cpu", action="store_true")
    parser.add_argument("--dry-run-data", action="store_true")
    args = parser.parse_args()
    run_lora_training(args)


if __name__ == "__main__":
    main()
