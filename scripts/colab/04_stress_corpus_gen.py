#!/usr/bin/env python3
"""
Memex Foundry (Colab Pro GPU L4/A100) — Phase 1:
Generate 100,000 real SigLIP 2 int8[768] embeddings + bilingual EN/ES technical
metadata for Gate 2 hybrid search stress benchmarking.

Outputs in --output-dir:
  - stress_100k.bin          (count * 768 raw signed int8 bytes, L2-normed * 127)
  - stress_100k_meta.jsonl   (1 JSON line per unit: unit_id, rel_path, kind, extracted_text)
  - manifest.json            (count, dim, sha256 checksums, elapsed seconds)
"""

from __future__ import annotations

import argparse
import hashlib
import json
import time
from pathlib import Path
from typing import List

import numpy as np

DOMAINS = [
    ("dark_code", "image", "png", [
        "dark mode rust code screenshot DirectMLExecutionProvider commit_from_file",
        "captura de pantalla código rust error 32 retry backoff FILE_SHARE_READ",
        "SQLite PRAGMA journal_mode WAL FTS5 bm25 unicode61 units_fts",
        "Win32 HeapCompact GetProcessHeaps PrivateUsage memory profiling",
        "TypeScript PixiJS WebGL2 texture.source.unload LRU cache 128MB VRAM",
        "configuración de caché de miniaturas WebP 256px y 640px local-first",
    ]),
    ("diagram", "image", "png", [
        "software architecture diagram NTFS watcher bounded queue SQLite WAL",
        "diagrama de arquitectura con bloques búsqueda híbrida BM25 HNSW RRF",
        "three tier LOD canvas spatial index rbush 60 FPS GPU budget",
        "Colab Pro GPU foundry calibration INT8 LoRA SHA-256 Cloudflare R2",
    ]),
    ("pdf_page", "pdf", "pdf", [
        "technical specification PDF page vector plot matplotlib latency curve",
        "página de documento PDF técnico diagrama vectorial trazado PdfPageObject",
        "multimodal PDF extraction UTF-8 text plus 640px rasterized diagram",
        "arquitectura de recuperación híbrida local-first sin suscripciones nube",
    ]),
    ("note", "text", "md", [
        "markdown engineering note benchmark latency memory retention Gate 1",
        "nota técnica sobre reconciliación NTFS volume_serial file_id_128 BLAKE3",
        "Svelte 5 Spotlight global hotkey Alt+Space tauri-specta bindings",
        "plan de ejecución minimalista puertas de revisión pruebas automatizadas",
    ]),
]

TOPICS_EN = [
    "memory optimization", "vector index compaction", "error recovery", "search latency",
    "file watcher debounce", "GPU fallback", "thumbnail caching", "query tokenization",
    "relational schema", "batch ingestion", "cosine similarity", "zero lock-in storage",
]
TOPICS_ES = [
    "optimización de memoria", "compactación vectorial", "recuperación de errores", "latencia de búsqueda",
    "monitor NTFS", "respaldo CPU AVX2", "caché de miniaturas", "tokenización bilingüe",
    "esquema relacional", "ingesta acotada", "similitud coseno", "almacenamiento sin bloqueo",
]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def build_prompt_pool(base_n: int = 2000) -> List[dict]:
    rng = np.random.default_rng(42)
    pool = []
    for i in range(base_n):
        cat, kind, ext, templates = DOMAINS[i % len(DOMAINS)]
        tpl = templates[i % len(templates)]
        t_en = TOPICS_EN[int(rng.integers(0, len(TOPICS_EN)))]
        t_es = TOPICS_ES[int(rng.integers(0, len(TOPICS_ES)))]
        pool.append({
            "cat": cat,
            "kind": kind,
            "ext": ext,
            "text": f"{tpl} | {t_en} | {t_es} | mod_{i % 256}",
        })
    return pool


def main() -> None:
    parser = argparse.ArgumentParser(description="Generate 100k SigLIP 2 int8[768] stress corpus")
    parser.add_argument("--model-id", default="google/siglip2-base-patch16-256")
    parser.add_argument("--count", type=int, default=100000)
    parser.add_argument("--seed-prompts", type=int, default=2048)
    parser.add_argument("--batch-size", type=int, default=256)
    parser.add_argument("--output-dir", default="/content/drive/MyDrive/MemexFoundry/phase1")
    parser.add_argument("--cpu", action="store_true")
    args = parser.parse_args()

    import torch
    from transformers import AutoModel, AutoTokenizer

    out_dir = Path(args.output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    device = torch.device("cuda" if torch.cuda.is_available() and not args.cpu else "cpu")
    print(f"[stress] device={device} count={args.count} seed_prompts={args.seed_prompts}")

    t0 = time.time()
    tokenizer = AutoTokenizer.from_pretrained(args.model_id)
    model = AutoModel.from_pretrained(args.model_id, dtype=torch.float16 if device.type == "cuda" else torch.float32)
    model.to(device).eval()

    def unwrap_pooled(out):
        if hasattr(out, "pooler_output") and out.pooler_output is not None:
            return out.pooler_output
        if isinstance(out, (tuple, list)):
            return out[0]
        return out

    pool = build_prompt_pool(args.seed_prompts)
    seed_vecs = []
    with torch.no_grad():
        for start in range(0, len(pool), args.batch_size):
            batch_texts = [item["text"].lower() for item in pool[start : start + args.batch_size]]
            enc = tokenizer(
                batch_texts,
                padding="max_length",
                max_length=64,
                truncation=True,
                return_tensors="pt",
            ).to(device)
            feats = unwrap_pooled(model.get_text_features(input_ids=enc["input_ids"])).float()
            feats = torch.nn.functional.normalize(feats, p=2, dim=-1)
            seed_vecs.append(feats.cpu().numpy())
    base_matrix = np.concatenate(seed_vecs, axis=0)  # [seed_prompts, 768] unit vectors

    # Expand deterministically around real SigLIP 2 anchor vectors with tiny isotropic jitter
    # so the 100k HNSW graph has realistic semantic clusters and cosine geometry.
    rng = np.random.default_rng(2026)
    bin_path = out_dir / "stress_100k.bin"
    meta_path = out_dir / "stress_100k_meta.jsonl"
    chunk_size = 5000

    with bin_path.open("wb") as fbin, meta_path.open("w", encoding="utf-8") as fmeta:
        for start in range(0, args.count, chunk_size):
            end = min(args.count, start + chunk_size)
            n = end - start
            idx = np.arange(start, end) % len(pool)
            anchors = base_matrix[idx]
            jitter = rng.normal(0.0, 0.025, size=anchors.shape).astype(np.float32)
            vecs = anchors + jitter
            norms = np.linalg.norm(vecs, axis=1, keepdims=True)
            norms = np.maximum(norms, 1e-8)
            vecs /= norms
            q = np.clip(np.rint(vecs * 127.0), -127, 127).astype(np.int8)
            fbin.write(q.tobytes())

            lines = []
            for offset in range(n):
                uid = start + offset + 1
                item = pool[int(idx[offset])]
                rel = f"{item['cat']}/bucket_{uid % 100:02d}/item_{uid:06d}.{item['ext']}"
                lines.append(json.dumps({
                    "unit_id": uid,
                    "rel_path": rel,
                    "kind": item["kind"],
                    "extracted_text": f"{item['text']} id={uid}",
                }, ensure_ascii=False))
            fmeta.write("\n".join(lines) + "\n")

    elapsed = time.time() - t0
    manifest = {
        "model_id": args.model_id,
        "count": args.count,
        "dim": 768,
        "seed_prompts": args.seed_prompts,
        "elapsed_seconds": round(elapsed, 2),
        "artifacts": [
            {"file": bin_path.name, "size_bytes": bin_path.stat().st_size, "sha256": sha256_file(bin_path)},
            {"file": meta_path.name, "size_bytes": meta_path.stat().st_size, "sha256": sha256_file(meta_path)},
        ],
    }
    manifest_path = out_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(f"[done] generated {args.count} vectors in {elapsed:.1f}s -> {manifest_path}")


if __name__ == "__main__":
    main()
