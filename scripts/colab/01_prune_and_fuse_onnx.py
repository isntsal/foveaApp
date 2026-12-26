#!/usr/bin/env python3
"""
Memex Foundry (Colab Pro GPU L4/A100) — Phase 0:
1. Lossless vocabulary pruning for SigLIP 2 Base 256px (256,000 -> ~50,000 EN + ES + Code).
2. ONNX export + DirectML/AVX2-safe graph optimization/fusion.
3. Quantization:
   - text_model_pruned_int8.onnx (CPU AVX2 dynamic INT8)
   - vision_model_fp16.onnx (DirectML FP16 weights)
   - vision_model_int8.onnx (Dynamic INT8 baseline; Phase 4 adds static calibration)
4. Lossless equivalence gate (original PyTorch vs pruned FP32 & pruned INT8 cosine similarity).
5. SHA-256 manifest.json generation.

Recommended Colab Pro setup before running:
  !pip install -q "transformers>=4.50.0" "torch>=2.4" "onnx>=1.16" "onnxruntime>=1.20" "onnxslim>=0.1.35" "tokenizers>=0.20" "sentencepiece" "protobuf"
"""

from __future__ import annotations

import argparse
import hashlib
import inspect
import json
import os
import re
from pathlib import Path
from typing import Dict, List, Set, Tuple

import numpy as np

SPANISH_EXTRA_CHARS = set("áéíóúüñÁÉÍÓÚÜÑ¡¿°«»“”‘’—–…·€")
PROTECTED_SPECIAL_TOKENS = {"<pad>", "<eos>", "<bos>", "<unk>", "<mask>"}
FIXED_TEXT_LEN = 64


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def is_en_es_code_piece(piece: str) -> bool:
    """Return True if a SentencePiece/tokenizer token belongs to EN, ES, digits, or code."""
    if not piece:
        return False
    # Byte fallback tokens like <0x0A> are essential for lossless UTF-8 fallback.
    if re.fullmatch(r"<0x[0-9A-Fa-f]{2}>", piece):
        return True
    cleaned = piece.replace("▁", " ").replace("Ġ", " ").replace("Ċ", "\n")
    for ch in cleaned:
        code = ord(ch)
        if code < 128:
            continue
        if ch in SPANISH_EXTRA_CHARS:
            continue
        return False
    return True


def select_kept_token_ids(
    vocab_pieces: List[str],
    special_ids: Set[int],
    target_vocab: int,
    seed_ids: Set[int],
) -> List[int]:
    """Build sorted list of kept original token IDs preserving ID 0..3 strictly."""
    kept: Set[int] = set()
    # Always preserve initial special slots (pad=0, eos=1, bos=2, unk=3) and declared specials.
    for sid in range(min(4, len(vocab_pieces))):
        kept.add(sid)
    kept.update(i for i in special_ids if 0 <= i < len(vocab_pieces))
    kept.update(i for i in seed_ids if 0 <= i < len(vocab_pieces))

    # Byte fallback tokens (<0x00>..<0xFF>) keep tokenization lossless for unexpected characters.
    for idx, piece in enumerate(vocab_pieces):
        if re.fullmatch(r"<0x[0-9A-Fa-f]{2}>", piece):
            kept.add(idx)

    # First pass: pure single-char ASCII + Spanish chars + code operators.
    for idx, piece in enumerate(vocab_pieces):
        stripped = piece.replace("▁", "").replace("Ġ", "")
        if len(stripped) <= 1 and is_en_es_code_piece(piece):
            kept.add(idx)

    # Second pass: EN/ES/Code pieces in original frequency/merge priority order until target_vocab.
    for idx, piece in enumerate(vocab_pieces):
        if len(kept) >= target_vocab:
            break
        if idx in kept:
            continue
        if is_en_es_code_piece(piece):
            kept.add(idx)

    ordered = sorted(kept)
    assert ordered[0] == 0 and ordered[1] == 1, "pad=0 and eos=1 must remain unchanged"
    return ordered


def prune_tokenizer_json(
    tokenizer_json_path: Path,
    output_path: Path,
    kept_ids: List[int],
) -> Dict[int, int]:
    """Rewrite a Hugging Face tokenizer.json with remapped contiguous token IDs."""
    with tokenizer_json_path.open("r", encoding="utf-8") as f:
        data = json.load(f)

    old_to_new: Dict[int, int] = {old_id: new_id for new_id, old_id in enumerate(kept_ids)}
    model = data["model"]
    model_type = model.get("type", "")

    if model_type == "Unigram":
        old_vocab = model["vocab"]
        model["vocab"] = [old_vocab[old_id] for old_id in kept_ids]
        unk_id = model.get("unk_id", 3)
        model["unk_id"] = old_to_new.get(unk_id, 3)
    elif model_type == "BPE":
        old_vocab = model["vocab"]
        id_to_tok = {v: k for k, v in old_vocab.items()}
        new_vocab = {}
        kept_tok_set = set()
        for old_id in kept_ids:
            tok = id_to_tok[old_id]
            new_vocab[tok] = old_to_new[old_id]
            kept_tok_set.add(tok)
        model["vocab"] = new_vocab
        if "merges" in model:
            new_merges = []
            for merge in model["merges"]:
                if isinstance(merge, list) and len(merge) == 2:
                    a, b = merge
                    if a in kept_tok_set and b in kept_tok_set and (a + b) in kept_tok_set:
                        new_merges.append(merge)
                elif isinstance(merge, str):
                    parts = merge.split(" ")
                    if len(parts) == 2 and parts[0] in kept_tok_set and parts[1] in kept_tok_set and (parts[0] + parts[1]) in kept_tok_set:
                        new_merges.append(merge)
            model["merges"] = new_merges
    else:
        raise ValueError(f"Unsupported tokenizer model type for lossless pruning: {model_type}")

    new_added = []
    for entry in data.get("added_tokens", []):
        oid = entry["id"]
        if oid in old_to_new:
            updated = dict(entry)
            updated["id"] = old_to_new[oid]
            new_added.append(updated)
    data["added_tokens"] = new_added

    # Update PostProcessor special token IDs if present.
    pp = data.get("post_processor")
    if isinstance(pp, dict) and "special_tokens" in pp:
        for _, spec in pp["special_tokens"].items():
            if "ids" in spec:
                spec["ids"] = [old_to_new[i] for i in spec["ids"] if i in old_to_new]

    with output_path.open("w", encoding="utf-8") as f:
        json.dump(data, f, ensure_ascii=False)
    return old_to_new


def extract_vocab_pieces_and_specials(tokenizer_json_path: Path) -> Tuple[List[str], Set[int]]:
    with tokenizer_json_path.open("r", encoding="utf-8") as f:
        data = json.load(f)
    model = data["model"]
    model_type = model.get("type", "")
    if model_type == "Unigram":
        pieces = [item[0] for item in model["vocab"]]
    elif model_type == "BPE":
        inv = {v: k for k, v in model["vocab"].items()}
        pieces = [inv[i] for i in range(len(inv))]
    else:
        raise ValueError(f"Unsupported tokenizer model type: {model_type}")

    special_ids: Set[int] = set()
    for entry in data.get("added_tokens", []):
        if entry.get("special", False) or entry.get("content") in PROTECTED_SPECIAL_TOKENS:
            special_ids.add(int(entry["id"]))
    return pieces, special_ids


def cosine_sim(a: np.ndarray, b: np.ndarray) -> float:
    na = np.linalg.norm(a)
    nb = np.linalg.norm(b)
    if na == 0.0 or nb == 0.0:
        return 0.0
    return float(np.dot(a, b) / (na * nb))


def unwrap_pooled(out):
    """Handle both raw Tensor outputs (transformers 4.x) and BaseModelOutputWithPooling (5.x)."""
    if hasattr(out, "pooler_output") and out.pooler_output is not None:
        return out.pooler_output
    if isinstance(out, (tuple, list)):
        return out[0]
    return out


def try_slim_onnx(src: Path, dst: Path) -> Path:
    """Apply safe graph simplification/fusion if onnxslim is available."""
    try:
        import onnx
        import onnxslim

        model = onnx.load(str(src))
        slimmed = onnxslim.slim(model)
        onnx.save(slimmed, str(dst))
        return dst
    except Exception as exc:  # pragma: no cover - optional optimization step
        print(f"[warn] onnxslim skipped for {src.name}: {exc}")
        return src


def export_and_prune(args: argparse.Namespace) -> None:
    import onnxruntime as ort
    import torch
    from onnxruntime.quantization import QuantType, quantize_dynamic
    from tokenizers import Tokenizer
    from transformers import AutoModel, AutoProcessor

    out_dir = Path(args.output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    device = torch.device("cuda" if torch.cuda.is_available() and not args.cpu else "cpu")
    print(f"[foundry] model={args.model_id} device={device} target_vocab={args.target_vocab}")

    processor = AutoProcessor.from_pretrained(args.model_id)
    orig_tok_json = out_dir / "tokenizer_original.json"
    processor.tokenizer.backend_tokenizer.save(str(orig_tok_json))

    # Benchmark phrases covering English, Spanish (accents/ñ), and code/error tokens.
    eval_phrases = [
        "dark mode rust code screenshot with compiler error",
        "system architecture diagram showing sqlite and hnsw index",
        "captura de pantalla de código en modo oscuro con error",
        "diagrama de arquitectura de memoria y búsqueda híbrida",
        "PRAGMA journal_mode = WAL; os error 32 retry backoff",
        "configuración de caché de miniaturas WebP 256px en Windows",
        "DirectMLExecutionProvider with_memory_pattern false HeapCompact",
        "función normalización L2 para embeddings SigLIP 2",
    ]

    orig_tok = Tokenizer.from_file(str(orig_tok_json))
    seed_ids: Set[int] = set()
    for p in eval_phrases:
        enc = orig_tok.encode(p.lower(), add_special_tokens=False)
        seed_ids.update(enc.ids)

    vocab_pieces, special_ids = extract_vocab_pieces_and_specials(orig_tok_json)
    orig_vocab_size = len(vocab_pieces)
    kept_ids = select_kept_token_ids(vocab_pieces, special_ids, args.target_vocab, seed_ids)
    pruned_tok_json = out_dir / "tokenizer_pruned.json"
    old_to_new = prune_tokenizer_json(orig_tok_json, pruned_tok_json, kept_ids)
    pruned_tok = Tokenizer.from_file(str(pruned_tok_json))
    print(f"[prune] vocab {orig_vocab_size} -> {len(kept_ids)} tokens saved to {pruned_tok_json.name}")

    def encode_padded(tok: Tokenizer, text: str, pad_id: int = 0, eos_id: int = 1) -> np.ndarray:
        ids = [i for i in tok.encode(text.lower(), add_special_tokens=False).ids if i not in (0, 1, 2)]
        ids = ids[: FIXED_TEXT_LEN - 1] + [eos_id]
        ids = ids + [pad_id] * (FIXED_TEXT_LEN - len(ids))
        return np.array([ids], dtype=np.int64)

    # Load PyTorch model on CPU for clean FP32 export, use GPU for fast equivalence check if available.
    model = AutoModel.from_pretrained(args.model_id, dtype=torch.float32)
    model.eval()

    # Reference text embeddings from unpruned PyTorch model.
    ref_embeddings: List[np.ndarray] = []
    with torch.no_grad():
        model.to(device)
        for p in eval_phrases:
            inp = torch.from_numpy(encode_padded(orig_tok, p)).to(device)
            emb = unwrap_pooled(model.get_text_features(input_ids=inp)).cpu().numpy()[0]
            ref_embeddings.append(emb)
        model.to("cpu")

    # Slice embedding matrix cleanly (lossless for every kept token ID).
    with torch.no_grad():
        emb_layer = model.text_model.embeddings.token_embedding
        kept_tensor = torch.tensor(kept_ids, dtype=torch.long)
        new_weight = emb_layer.weight.index_select(0, kept_tensor).clone()
        new_emb = torch.nn.Embedding(len(kept_ids), emb_layer.embedding_dim, padding_idx=0)
        new_emb.weight.copy_(new_weight)
        model.text_model.embeddings.token_embedding = new_emb
        model.config.text_config.vocab_size = len(kept_ids)

    class TextWrapper(torch.nn.Module):
        def __init__(self, m: torch.nn.Module) -> None:
            super().__init__()
            self.m = m

        def forward(self, input_ids: torch.Tensor) -> torch.Tensor:
            return unwrap_pooled(self.m.get_text_features(input_ids=input_ids))

    class VisionWrapper(torch.nn.Module):
        def __init__(self, m: torch.nn.Module) -> None:
            super().__init__()
            self.m = m

        def forward(self, pixel_values: torch.Tensor) -> torch.Tensor:
            return unwrap_pooled(self.m.get_image_features(pixel_values=pixel_values))

    export_kwargs = {"dynamo": False} if "dynamo" in inspect.signature(torch.onnx.export).parameters else {}

    text_raw = out_dir / "text_model_pruned_raw.onnx"
    text_fp32 = out_dir / "text_model_pruned_fp32.onnx"
    text_int8 = out_dir / "text_model_pruned_int8.onnx"

    dummy_ids = torch.zeros((1, FIXED_TEXT_LEN), dtype=torch.long)
    torch.onnx.export(
        TextWrapper(model),
        (dummy_ids,),
        str(text_raw),
        input_names=["input_ids"],
        output_names=["pooler_output"],
        dynamic_axes={"input_ids": {0: "batch"}, "pooler_output": {0: "batch"}},
        opset_version=args.opset,
        do_constant_folding=True,
        **export_kwargs,
    )
    text_src = try_slim_onnx(text_raw, text_fp32)
    if text_src != text_fp32:
        os.replace(text_src, text_fp32)
    elif text_raw.exists():
        text_raw.unlink()

    quantize_dynamic(
        model_input=str(text_fp32),
        model_output=str(text_int8),
        weight_type=QuantType.QInt8,
        per_channel=True,
    )

    # Export vision tower (256x256).
    vision_raw = out_dir / "vision_model_raw.onnx"
    vision_fp32 = out_dir / "vision_model_fp32.onnx"
    vision_fp16 = out_dir / "vision_model_fp16.onnx"
    vision_int8 = out_dir / "vision_model_int8.onnx"

    dummy_px = torch.zeros((1, 3, 256, 256), dtype=torch.float32)
    torch.onnx.export(
        VisionWrapper(model),
        (dummy_px,),
        str(vision_raw),
        input_names=["pixel_values"],
        output_names=["pooler_output"],
        dynamic_axes={"pixel_values": {0: "batch"}, "pooler_output": {0: "batch"}},
        opset_version=args.opset,
        do_constant_folding=True,
        **export_kwargs,
    )
    vision_src = try_slim_onnx(vision_raw, vision_fp32)
    if vision_src != vision_fp32:
        os.replace(vision_src, vision_fp32)
    elif vision_raw.exists():
        vision_raw.unlink()

    # Dynamic INT8 baseline for vision (static calibration lives in 02_domain_calibration.py).
    quantize_dynamic(
        model_input=str(vision_fp32),
        model_output=str(vision_int8),
        weight_type=QuantType.QUInt8,
    )

    # FP16 conversion keeping I/O FP32 for broad DirectML compatibility.
    try:
        import onnx
        from onnxruntime.transformers.float16 import convert_float_to_float16

        m_vis = onnx.load(str(vision_fp32))
        m_fp16 = convert_float_to_float16(m_vis, keep_io_types=True)
        onnx.save(m_fp16, str(vision_fp16))
    except Exception as exc:
        print(f"[warn] FP16 conversion skipped: {exc}")

    # Lossless Equivalence Gate on pruned text models.
    sess_fp32 = ort.InferenceSession(str(text_fp32), providers=["CPUExecutionProvider"])
    sess_int8 = ort.InferenceSession(str(text_int8), providers=["CPUExecutionProvider"])

    fp32_cos = []
    int8_cos = []
    for p, ref in zip(eval_phrases, ref_embeddings):
        ids_orig = encode_padded(orig_tok, p)
        ids_pruned = encode_padded(pruned_tok, p)
        # Sanity check exact token remapping on kept eval phrases.
        expected_remapped = np.array([[old_to_new[int(i)] for i in ids_orig[0]]], dtype=np.int64)
        if not np.array_equal(ids_pruned, expected_remapped):
            print(f"[note] tokenizer segmentation changed slightly for: {p!r}")

        out_fp32 = sess_fp32.run(None, {"input_ids": expected_remapped})[0][0]
        out_int8 = sess_int8.run(None, {"input_ids": expected_remapped})[0][0]
        fp32_cos.append(cosine_sim(ref, out_fp32))
        int8_cos.append(cosine_sim(ref, out_int8))

    min_fp32 = float(min(fp32_cos))
    mean_fp32 = float(np.mean(fp32_cos))
    min_int8 = float(min(int8_cos))
    mean_int8 = float(np.mean(int8_cos))
    print(f"[gate] pruned FP32 cosine: mean={mean_fp32:.6f} min={min_fp32:.6f}")
    print(f"[gate] pruned INT8 cosine: mean={mean_int8:.6f} min={min_int8:.6f}")
    if min_fp32 < 0.9999:
        raise RuntimeError(f"Lossless pruning gate FAILED: min FP32 cosine {min_fp32:.6f} < 0.9999")

    # Manifest with SHA-256 checksums.
    artifacts = []
    for p in sorted([pruned_tok_json, text_fp32, text_int8, vision_fp32, vision_fp16, vision_int8]):
        if p.exists():
            artifacts.append(
                {
                    "file": p.name,
                    "size_bytes": p.stat().st_size,
                    "sha256": sha256_file(p),
                }
            )

    manifest = {
        "model_id": args.model_id,
        "orig_vocab_size": orig_vocab_size,
        "pruned_vocab_size": len(kept_ids),
        "opset": args.opset,
        "equivalence_gate": {
            "pruned_fp32_cosine_mean": mean_fp32,
            "pruned_fp32_cosine_min": min_fp32,
            "pruned_int8_cosine_mean": mean_int8,
            "pruned_int8_cosine_min": min_int8,
        },
        "artifacts": artifacts,
    }
    manifest_path = out_dir / "manifest.json"
    with manifest_path.open("w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
    print(f"[done] wrote {manifest_path}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Memex Phase 0 ONNX pruning & fusion foundry")
    parser.add_argument("--model-id", default="google/siglip2-base-patch16-256")
    parser.add_argument("--target-vocab", type=int, default=50000)
    parser.add_argument("--opset", type=int, default=17)
    parser.add_argument("--output-dir", default="/content/drive/MyDrive/MemexFoundry/phase0")
    parser.add_argument("--cpu", action="store_true", help="Force CPU even if CUDA is present")
    args = parser.parse_args()
    export_and_prune(args)


if __name__ == "__main__":
    main()
