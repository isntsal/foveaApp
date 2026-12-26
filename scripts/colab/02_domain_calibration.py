#!/usr/bin/env python3
"""
Fovea Foundry (Colab Pro GPU L4/A100) — Phase 4 (Step 2):
Static QDQ INT8 domain calibration for SigLIP 2 Vision (256px) using Fovea's
6 technical domains (dark code, terminal errors, UI dashboards, architecture diagrams
including 21:9 ultrawide letterboxed, plots, and PDF technical pages).

Also packages the release_bundle/ directory with SHA-256 checksums for Cloudflare R2
(`https://models.usefovea.app/models.json`).
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import shutil
from pathlib import Path
from typing import Dict, List

import numpy as np


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def load_lora_helpers():
    script_path = Path(__file__).with_name("03_domain_lora_tune.py")
    spec = importlib.util.spec_from_file_location("fovea_lora_helpers", script_path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Could not import helpers from {script_path}")
    mod = importlib.util.module_from_spec(spec)
    import sys
    sys.modules[spec.name] = mod
    spec.loader.exec_module(mod)
    return mod


def cosine_stats(ref: np.ndarray, cand: np.ndarray) -> Dict[str, float]:
    sims = np.sum(ref * cand, axis=1) / (
        np.linalg.norm(ref, axis=1) * np.linalg.norm(cand, axis=1) + 1e-12
    )
    return {
        "mean": round(float(np.mean(sims)), 6),
        "p5": round(float(np.percentile(sims, 5)), 6),
        "min": round(float(np.min(sims)), 6),
        "max": round(float(np.max(sims)), 6),
    }


def eval_vision_session(
    sess,
    input_name: str,
    val_px: np.ndarray,
    txt_en: np.ndarray,
    txt_es: np.ndarray,
    eval_fn,
    caps_en=None,
    caps_es=None,
) -> tuple[np.ndarray, Dict[str, Dict[str, float]]]:
    embs = []
    for i in range(len(val_px)):
        out = sess.run(None, {input_name: val_px[i : i + 1]})[0][0]
        n = float(np.linalg.norm(out)) + 1e-12
        embs.append(out / n)
    img_embs = np.stack(embs).astype(np.float32)
    caps_all = (list(caps_en) + list(caps_es)) if (caps_en is not None and caps_es is not None) else None
    metrics = {
        "en": eval_fn(img_embs, txt_en, list(caps_en) if caps_en is not None else None),
        "es": eval_fn(img_embs, txt_es, list(caps_es) if caps_es is not None else None),
        "all": eval_fn(np.vstack([img_embs, img_embs]), np.vstack([txt_en, txt_es]), caps_all),
    }
    return img_embs, metrics


def run_calibration(args: argparse.Namespace) -> None:
    helpers = load_lora_helpers()
    calib_samples = helpers.build_split(args.calib_count, seed_offset=900)
    if args.dry_run_data:
        batch = np.stack([helpers.preprocess_siglip_pil(helpers.render_domain_image(s)) for s in calib_samples[:4]])
        assert batch.shape == (4, 3, 256, 256)
        assert batch.dtype == np.float32
        print(f"[dry-run] OK calib_samples={len(calib_samples)} batch={batch.shape} dtype={batch.dtype}")
        return

    import onnxruntime as ort
    from onnxruntime.quantization import (
        CalibrationDataReader,
        CalibrationMethod,
        QuantFormat,
        QuantType,
        quantize_static,
    )
    from onnxruntime.quantization.shape_inference import quant_pre_process

    in_dir = Path(args.input_dir)
    out_dir = Path(args.output_dir)
    bundle_dir = Path(args.bundle_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    bundle_dir.mkdir(parents=True, exist_ok=True)

    vision_fp32 = in_dir / "vision_model_fp32.onnx"
    vision_fp16 = in_dir / "vision_model_fp16.onnx"
    if not vision_fp32.exists():
        raise FileNotFoundError(f"Missing {vision_fp32}; run 03_domain_lora_tune.py first (Cell 3).")

    # Detect exact input tensor name of the exported vision graph.
    probe = ort.InferenceSession(str(vision_fp32), providers=["CPUExecutionProvider"])
    input_name = probe.get_inputs()[0].name
    del probe

    print(f"[calib] building {len(calib_samples)} domain calibration tensors...")
    calib_tensors = [
        helpers.preprocess_siglip_pil(helpers.render_domain_image(s))[None, ...].astype(np.float32)
        for s in calib_samples
    ]

    class DomainReader(CalibrationDataReader):
        def __init__(self, tensors: List[np.ndarray], name: str) -> None:
            self.tensors = tensors
            self.name = name
            self.idx = 0

        def get_next(self):
            if self.idx >= len(self.tensors):
                return None
            item = {self.name: self.tensors[self.idx]}
            self.idx += 1
            return item

        def rewind(self) -> None:
            self.idx = 0

    preprocessed_fp32 = out_dir / "vision_model_preproc.onnx"
    print("[calib] running quant_pre_process...")
    try:
        quant_pre_process(str(vision_fp32), str(preprocessed_fp32), skip_symbolic_shape=False)
    except Exception as exc:
        print(f"[warn] quant_pre_process fallback to raw fp32: {exc}")
        preprocessed_fp32 = vision_fp32

    vision_int8_qdq = out_dir / "vision_model_calibrated_int8.onnx"
    method = CalibrationMethod.Entropy if args.method == "entropy" else CalibrationMethod.MinMax
    print(f"[calib] running Static QDQ INT8 calibration ({args.method})...")
    try:
        quantize_static(
            model_input=str(preprocessed_fp32),
            model_output=str(vision_int8_qdq),
            calibration_data_reader=DomainReader(calib_tensors, input_name),
            quant_format=QuantFormat.QDQ,
            activation_type=QuantType.QUInt8,
            weight_type=QuantType.QInt8,
            per_channel=True,
            calibrate_method=method,
            op_types_to_quantize=["Conv", "MatMul", "Gemm"],
        )
    except Exception as exc:
        print(f"[warn] Entropy calibration failed ({exc}); retrying with MinMax...")
        quantize_static(
            model_input=str(preprocessed_fp32),
            model_output=str(vision_int8_qdq),
            calibration_data_reader=DomainReader(calib_tensors, input_name),
            quant_format=QuantFormat.QDQ,
            activation_type=QuantType.QUInt8,
            weight_type=QuantType.QInt8,
            per_channel=True,
            calibrate_method=CalibrationMethod.MinMax,
            op_types_to_quantize=["Conv", "MatMul", "Gemm"],
        )

    # Evaluate FP16 vs calibrated QDQ INT8 on held-out domain validation split.
    val_cache_path = in_dir / "val_eval_cache.npz"
    eval_report = {}
    if val_cache_path.exists():
        cache = np.load(val_cache_path, allow_pickle=True)
        val_px = cache["val_px"].astype(np.float32)
        txt_en = cache["lora_txt_en"].astype(np.float32)
        txt_es = cache["lora_txt_es"].astype(np.float32)
        caps_en = cache["val_caps_en"] if "val_caps_en" in cache.files else None
        caps_es = cache["val_caps_es"] if "val_caps_es" in cache.files else None

        sess_fp16 = ort.InferenceSession(str(vision_fp16), providers=["CPUExecutionProvider"])
        sess_i8 = ort.InferenceSession(str(vision_int8_qdq), providers=["CPUExecutionProvider"])

        fp16_embs, fp16_metrics = eval_vision_session(sess_fp16, input_name, val_px, txt_en, txt_es, helpers.eval_retrieval, caps_en, caps_es)
        i8_embs, i8_metrics = eval_vision_session(sess_i8, input_name, val_px, txt_en, txt_es, helpers.eval_retrieval, caps_en, caps_es)
        fidelity = cosine_stats(fp16_embs, i8_embs)
        eval_report = {
            "cosine_i8_vs_fp16": fidelity,
            "fp16_metrics": fp16_metrics,
            "calibrated_int8_metrics": i8_metrics,
            "recommended_vision": (
                "vision_model_calibrated_int8.onnx"
                if fidelity["mean"] >= 0.985 and i8_metrics["all"]["recall_at_1"] >= fp16_metrics["all"]["recall_at_1"] - 0.015
                else "vision_model_fp16.onnx"
            ),
        }
        print(f"[eval] cosine(INT8, FP16)={fidelity}")
        print(f"[eval] FP16 ALL={fp16_metrics['all']} | INT8_CAL ALL={i8_metrics['all']}")
        print(f"[eval] recommended={eval_report['recommended_vision']}")

    # Assemble Phase 4 release bundle with SHA-256 manifest draft.
    for fname in ["tokenizer_pruned.json", "text_model_pruned_int8.onnx", "vision_model_fp16.onnx"]:
        src = in_dir / fname
        if src.exists():
            shutil.copy2(src, bundle_dir / fname)
    shutil.copy2(vision_int8_qdq, bundle_dir / vision_int8_qdq.name)
    if (in_dir / "lora_report.json").exists():
        shutil.copy2(in_dir / "lora_report.json", bundle_dir / "lora_report.json")

    recommended_vision = eval_report.get("recommended_vision", "vision_model_fp16.onnx")
    artifacts = []
    for fname, role in [
        ("tokenizer_pruned.json", "tokenizer"),
        ("text_model_pruned_int8.onnx", "text"),
        ("vision_model_fp16.onnx", "vision_fp16"),
        ("vision_model_calibrated_int8.onnx", "vision_int8"),
    ]:
        p = bundle_dir / fname
        if p.exists():
            artifacts.append(
                {
                    "id": fname.replace(".", "_"),
                    "filename": fname,
                    "role": role,
                    "required": fname in ("tokenizer_pruned.json", "text_model_pruned_int8.onnx", recommended_vision),
                    "size_bytes": p.stat().st_size,
                    "sha256": sha256_file(p),
                }
            )

    calib_report = {
        "method": args.method,
        "calib_count": len(calib_samples),
        "fp16_size_bytes": vision_fp16.stat().st_size if vision_fp16.exists() else 0,
        "calibrated_int8_size_bytes": vision_int8_qdq.stat().st_size,
        **eval_report,
    }
    (out_dir / "calibration_report.json").write_text(json.dumps(calib_report, indent=2), encoding="utf-8")
    (bundle_dir / "calibration_report.json").write_text(json.dumps(calib_report, indent=2), encoding="utf-8")
    (bundle_dir / "models_colab.json").write_text(
        json.dumps(
            {
                "schema_version": 1,
                "release_id": "fovea-v1.0-colab",
                "base_url": "https://models.usefovea.app",
                "recommended_vision": recommended_vision,
                "artifacts": artifacts,
            },
            indent=2,
        ),
        encoding="utf-8",
    )
    print(f"[done] release bundle ready in {bundle_dir}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Fovea Phase 4 static INT8 domain calibration")
    parser.add_argument("--input-dir", default="/content/drive/MyDrive/MemexFoundry/phase4/lora")
    parser.add_argument("--output-dir", default="/content/drive/MyDrive/MemexFoundry/phase4/calibration")
    parser.add_argument("--bundle-dir", default="/content/drive/MyDrive/MemexFoundry/phase4/release_bundle")
    parser.add_argument("--calib-count", type=int, default=256)
    parser.add_argument("--method", choices=["entropy", "minmax"], default="entropy")
    parser.add_argument("--dry-run-data", action="store_true")
    args = parser.parse_args()
    run_calibration(args)


if __name__ == "__main__":
    main()
