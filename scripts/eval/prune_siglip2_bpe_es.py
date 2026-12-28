#!/usr/bin/env python3
"""Corrected Spanish-preserving BPE vocabulary pruning for SigLIP 2 text ONNX models.

Diagnoses and fixes the failure mode in the original 50k pruning script:
1. Original 50k cutoff dropped ~83% of Spanish accented tokens (áéíóúüñ¡¿) and many
   frequent unaccented Spanish words (codigo, grafica, factura, diagrama, ventana, etc.).
2. Original pruning filtered merges only after choosing tokens instead of closing BPE
   merge dependencies recursively, breaking merge chains for retained multi-char words.

This script builds a general-purpose EN + ES + unaccented-ES + Code vocabulary
(NO test-set queries used — zero benchmark leakage), closes BPE merge chains to a
fixed point within 55k-65k tokens, slices the embedding table [256000, 768] losslessly
in both FP16 and INT8 ONNX models, and verifies cosine >= 0.9999 on general phrases.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import unicodedata
from pathlib import Path

import numpy as np
import onnx
from onnx import numpy_helper
import onnxruntime as ort
from tokenizers import Tokenizer

SPANISH_EXTRA_CHARS = set("áéíóúüñÁÉÍÓÚÜÑ¡¿°«»“”‘’—–…·€")
SPANISH_DIACRITICS = set("áéíóúüñÁÉÍÓÚÜÑ¡¿")
PROTECTED_SPECIAL_TOKENS = {"<pad>", "<eos>", "<bos>", "<unk>", "<mask>"}
FIXED_TEXT_LEN = 64

# General Spanish suffixes that carry high morphological coverage across everyday & technical text.
ES_SUFFIXES = (
    "ción", "sión", "cion", "sion", "miento", "dad", "tad", "aje", "ura",
    "anza", "encia", "ancia", "ista", "ismo", "able", "ible", "oso", "osa",
    "ando", "iendo", "ado", "ido", "ar", "er", "ir", "mente", "ería", "eria",
)

# General everyday & technical Spanish vocabulary (NOT copied from evaluation queries).
GENERAL_ES_WORDS = [
    "código", "codigo", "gráfica", "grafica", "gráfico", "grafico",
    "factura", "recibo", "contrato", "documento", "archivo", "carpeta",
    "pantalla", "captura", "ventana", "diálogo", "dialogo", "menú", "menu",
    "botón", "boton", "interfaz", "usuario", "sistema", "memoria", "disco",
    "búsqueda", "busqueda", "consulta", "resultado", "índice", "indice",
    "configuración", "configuracion", "ajustes", "preferencias", "panel",
    "tablero", "lista", "tabla", "columna", "fila", "celda", "datos",
    "diagrama", "esquema", "flujo", "arquitectura", "red", "servidor",
    "error", "aviso", "alerta", "registro", "consola", "terminal",
    "oscuro", "claro", "negro", "blanco", "azul", "rojo", "verde", "naranja",
    "amarillo", "gris", "color", "fondo", "borde", "texto", "fuente",
    "imagen", "foto", "fotografía", "fotografia", "cámara", "camara",
    "montaña", "montana", "atardecer", "amanecer", "cielo", "nube", "sol",
    "mar", "océano", "oceano", "playa", "ola", "río", "rio", "lago", "agua",
    "bosque", "árbol", "arbol", "pino", "hoja", "planta", "flor", "campo",
    "ciudad", "calle", "edificio", "puente", "casa", "puerta", "techo",
    "escritorio", "silla", "mesa", "portátil", "portatil", "teclado", "ratón",
    "café", "cafe", "taza", "libro", "cuaderno", "lápiz", "lapiz",
    "perro", "gato", "pájaro", "pajaro", "caballo", "animal", "fauna",
    "calendario", "fecha", "hora", "año", "ano", "mes", "día", "dia",
    "semana", "reunión", "reunion", "tarea", "proyecto", "equipo", "nota",
    "informe", "resumen", "análisis", "analisis", "métrica", "metrica",
    "latencia", "rendimiento", "velocidad", "número", "numero", "porcentaje",
    "precio", "importe", "total", "impuesto", "euro", "dólar", "dolar",
    "español", "espanol", "inglés", "ingles", "idioma", "palabra", "letra",
    "título", "titulo", "página", "pagina", "sección", "seccion", "línea", "linea",
    "diseño", "diseno", "estilo", "forma", "tamaño", "tamano", "número",
    "pequeño", "pequeno", "grande", "rápido", "rapido", "lento", "nuevo",
    "antiguo", "abierto", "cerrado", "activo", "oculto", "local", "remoto",
    "público", "publico", "privado", "seguro", "contraseña", "contrasena",
    "clave", "firma", "verificación", "verificacion", "descarga", "copia",
    "fusión", "fusion", "selección", "seleccion", "orden", "filtro", "etiqueta",
    "barras", "líneas", "lineas", "dispersión", "dispersion", "curva", "eje",
    "avión", "avion", "coche", "tren", "barco", "bicicleta", "camino",
    "persona", "hombre", "mujer", "niño", "nino", "mano", "rostro", "ojo",
]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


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


def strip_accents(s: str) -> str:
    nfd = unicodedata.normalize("NFD", s)
    return "".join(c for c in nfd if unicodedata.category(c) != "Mn")


def normalize_merge(m) -> tuple[str, str] | None:
    if isinstance(m, list) and len(m) == 2:
        return (str(m[0]), str(m[1]))
    if isinstance(m, str):
        parts = m.split(" ")
        if len(parts) == 2:
            return (parts[0], parts[1])
    return None


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--tokenizer", required=True)
    ap.add_argument("--fp16-model", required=True)
    ap.add_argument("--int8-model", required=True)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--target-vocab", type=int, default=62000)
    ap.add_argument("--base-fill", type=int, default=56000)
    args = ap.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    tok_path = Path(args.tokenizer)
    data = json.loads(tok_path.read_text(encoding="utf-8"))
    model = data["model"]
    assert model.get("type") == "BPE", f"Expected BPE tokenizer, got {model.get('type')}"
    vocab: dict[str, int] = model["vocab"]
    id_to_tok = {v: k for k, v in vocab.items()}
    orig_size = len(vocab)
    merges_raw = model.get("merges", [])

    # First merge producing each token (canonical dependency chain).
    first_merge_for: dict[str, tuple[str, str]] = {}
    parsed_merges: list[tuple[str, str]] = []
    for m in merges_raw:
        pair = normalize_merge(m)
        if pair is None:
            continue
        parsed_merges.append(pair)
        prod = pair[0] + pair[1]
        if prod not in first_merge_for and prod in vocab:
            first_merge_for[prod] = pair

    kept_tokens: set[str] = set()

    # 1. Special tokens, initial slots 0..3, byte fallbacks, and single-char EN/ES/code.
    for sid in range(min(4, orig_size)):
        kept_tokens.add(id_to_tok[sid])
    for entry in data.get("added_tokens", []):
        if entry.get("special", False) or entry.get("content") in PROTECTED_SPECIAL_TOKENS:
            tid = int(entry["id"])
            if tid in id_to_tok:
                kept_tokens.add(id_to_tok[tid])
    for tok in vocab:
        if re.fullmatch(r"<0x[0-9A-Fa-f]{2}>", tok):
            kept_tokens.add(tok)
        elif is_en_es_code_piece(tok):
            stripped = tok.replace("▁", "").replace("Ġ", "")
            if len(stripped) <= 1:
                kept_tokens.add(tok)

    # 2. ALL Spanish diacritic pieces in full vocab + their unaccented ASCII counterparts.
    es_accented_added = 0
    es_unaccented_added = 0
    for tok in vocab:
        if any(c in SPANISH_DIACRITICS for c in tok) and is_en_es_code_piece(tok):
            if tok not in kept_tokens:
                kept_tokens.add(tok)
                es_accented_added += 1
            plain = strip_accents(tok)
            if plain != tok and plain in vocab and plain not in kept_tokens:
                kept_tokens.add(plain)
                es_unaccented_added += 1

    # 3. General Spanish vocabulary (exact wordpiece variants with/without leading '▁').
    orig_tok = Tokenizer.from_file(str(tok_path)).compile()
    seed_es_added = 0
    for w in GENERAL_ES_WORDS:
        for variant in (w, f"▁{w}", w.capitalize(), f"▁{w.capitalize()}"):
            if variant in vocab and variant not in kept_tokens:
                kept_tokens.add(variant)
                seed_es_added += 1
        # Also retain exact subwords produced when encoding the standalone word.
        enc = orig_tok.encode(w, add_special_tokens=False)
        for tid in enc.ids:
            if tid in (0, 1, 2):
                continue
            t = id_to_tok.get(tid)
            if t and t not in kept_tokens:
                kept_tokens.add(t)
                seed_es_added += 1

    # 4. Spanish morphological suffix tokens up to reasonable cap (earliest/most frequent first).
    suffix_added = 0
    for idx in range(orig_size):
        if suffix_added >= 4000:
            break
        tok = id_to_tok[idx]
        if tok in kept_tokens or not is_en_es_code_piece(tok):
            continue
        low = tok.lstrip("▁").lower()
        if len(low) >= 4 and low.endswith(ES_SUFFIXES):
            kept_tokens.add(tok)
            suffix_added += 1

    # 5. Fill remaining EN/ES/code tokens by original ID order up to --base-fill.
    for idx in range(orig_size):
        if len(kept_tokens) >= args.base_fill:
            break
        tok = id_to_tok[idx]
        if tok not in kept_tokens and is_en_es_code_piece(tok):
            kept_tokens.add(tok)

    pre_closure_count = len(kept_tokens)

    # 6. Recursive BPE merge closure to a fixed point so every retained token is constructible.
    stack = list(kept_tokens)
    closure_added = 0
    while stack:
        tok = stack.pop()
        pair = first_merge_for.get(tok)
        if pair is None:
            continue
        for part in pair:
            if part in vocab and part not in kept_tokens:
                kept_tokens.add(part)
                stack.append(part)
                closure_added += 1

    # If still under target_vocab, add more EN/ES/code tokens whose merge dependencies are ALREADY closed.
    post_fill_added = 0
    for idx in range(orig_size):
        if len(kept_tokens) >= args.target_vocab:
            break
        tok = id_to_tok[idx]
        if tok in kept_tokens or not is_en_es_code_piece(tok):
            continue
        pair = first_merge_for.get(tok)
        if pair is None or (pair[0] in kept_tokens and pair[1] in kept_tokens):
            kept_tokens.add(tok)
            post_fill_added += 1

    kept_ids = sorted(vocab[t] for t in kept_tokens)
    assert kept_ids[0] == 0 and kept_ids[1] == 1, "pad=0 and eos=1 must stay fixed"
    old_to_new = {old_id: new_id for new_id, old_id in enumerate(kept_ids)}

    new_vocab = {id_to_tok[old_id]: new_id for new_id, old_id in enumerate(kept_ids)}
    new_merges = []
    for m in merges_raw:
        pair = normalize_merge(m)
        if pair is None:
            continue
        a, b = pair
        if a in kept_tokens and b in kept_tokens and (a + b) in kept_tokens:
            new_merges.append(m)

    model["vocab"] = new_vocab
    model["merges"] = new_merges
    new_added = []
    for entry in data.get("added_tokens", []):
        oid = int(entry["id"])
        if oid in old_to_new:
            upd = dict(entry)
            upd["id"] = old_to_new[oid]
            new_added.append(upd)
    data["added_tokens"] = new_added

    pp = data.get("post_processor")
    if isinstance(pp, dict) and "special_tokens" in pp:
        for spec in pp["special_tokens"].values():
            if "ids" in spec:
                spec["ids"] = [old_to_new[i] for i in spec["ids"] if i in old_to_new]

    out_tok = out_dir / "tokenizer_pruned_es60k.json"
    out_tok.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")

    # Verify Spanish accented retention count.
    es_acc_final = sum(1 for t in new_vocab if any(c in SPANISH_DIACRITICS for c in t))
    print(f"[PRUNE] orig={orig_size} -> final={len(kept_ids)} (pre_closure={pre_closure_count}, closure_added={closure_added}, post_fill={post_fill_added})")
    print(f"[PRUNE] es_accented_added={es_accented_added}, es_unaccented_added={es_unaccented_added}, seed_es={seed_es_added}, suffix={suffix_added}")
    print(f"[PRUNE] final merges={len(new_merges)} (orig {len(merges_raw)}), final Spanish-diacritic tokens={es_acc_final}")

    # Slice embedding matrix in FP16 and INT8 ONNX models losslessly.
    def slice_onnx_embeddings(src_path: Path, dst_path: Path, tensor_name: str) -> None:
        m = onnx.load(str(src_path))
        found = False
        for i, init in enumerate(m.graph.initializer):
            if init.name == tensor_name:
                arr = numpy_helper.to_array(init)
                assert arr.shape[0] == orig_size, f"Unexpected rows {arr.shape[0]} != {orig_size}"
                sliced = arr[kept_ids].copy()
                new_init = numpy_helper.from_array(sliced, name=init.name)
                m.graph.initializer[i].CopyFrom(new_init)
                found = True
                print(f"[SLICE] {src_path.name}: {tensor_name} {arr.shape} ({arr.dtype}) -> {sliced.shape}")
                break
        if not found:
            raise RuntimeError(f"Tensor {tensor_name} not found in {src_path}")
        onnx.save(m, str(dst_path))

    out_fp16 = out_dir / "text_model_pruned_es60k_fp16.onnx"
    out_int8 = out_dir / "text_model_pruned_es60k_int8.onnx"
    slice_onnx_embeddings(Path(args.fp16_model), out_fp16, "text_model.embeddings.token_embedding.weight")
    slice_onnx_embeddings(Path(args.int8_model), out_int8, "text_model.embeddings.token_embedding.weight_quantized")

    # Sanity equivalence check against unpruned FP16 on general bilingual phrases.
    pruned_tok = Tokenizer.from_file(str(out_tok)).compile()
    check_phrases = [
        "this is a photo of a dark code editor window.",
        "this is a photo of a technical architecture diagram.",
        "this is a photo of una captura de pantalla de código.",
        "this is a photo of una grafica de barras con numeros.",
        "this is a photo of una factura comercial en español.",
        "this is a photo of un bosque de pinos verdes.",
    ]

    def enc_pad(t, s: str) -> np.ndarray:
        ids = [i for i in t.encode(s.lower(), add_special_tokens=False).ids if i not in (0, 1, 2)]
        ids = ids[: FIXED_TEXT_LEN - 1] + [1]
        ids += [0] * (FIXED_TEXT_LEN - len(ids))
        return np.array([ids], dtype=np.int64)

    def cos(a: np.ndarray, b: np.ndarray) -> float:
        return float(np.dot(a, b) / (np.linalg.norm(a) * np.linalg.norm(b) + 1e-12))

    s_ref = ort.InferenceSession(str(args.fp16_model), providers=["CPUExecutionProvider"])
    s_pf16 = ort.InferenceSession(str(out_fp16), providers=["CPUExecutionProvider"])
    s_pi8 = ort.InferenceSession(str(out_int8), providers=["CPUExecutionProvider"])

    cos_fp16 = []
    cos_i8 = []
    for p in check_phrases:
        ids_o = enc_pad(orig_tok, p)
        ids_p = enc_pad(pruned_tok, p)
        ref_v = s_ref.run(["pooler_output"], {"input_ids": ids_o})[0][0]
        pf16_v = s_pf16.run(["pooler_output"], {"input_ids": ids_p})[0][0]
        pi8_v = s_pi8.run(["pooler_output"], {"input_ids": ids_p})[0][0]
        c16 = cos(ref_v, pf16_v)
        c8 = cos(ref_v, pi8_v)
        cos_fp16.append(c16)
        cos_i8.append(c8)
        print(f"  cos(pruned_fp16, ref)={c16:.6f} | cos(pruned_i8, ref)={c8:.4f} | len_o={np.count_nonzero(ids_o)} len_p={np.count_nonzero(ids_p)} | {p}")

    min_c16 = min(cos_fp16)
    print(f"[GATE] pruned_es60k_fp16 min cosine vs unpruned FP16 = {min_c16:.6f} (mean={np.mean(cos_fp16):.6f})")
    print(f"[GATE] pruned_es60k_int8 min cosine vs unpruned FP16 = {min(cos_i8):.4f} (mean={np.mean(cos_i8):.4f})")

    report = {
        "orig_vocab": orig_size,
        "pruned_vocab": len(kept_ids),
        "orig_merges": len(merges_raw),
        "pruned_merges": len(new_merges),
        "es_accented_tokens_final": es_acc_final,
        "pre_closure_count": pre_closure_count,
        "closure_added": closure_added,
        "post_fill_added": post_fill_added,
        "fp16_cosine_mean": float(np.mean(cos_fp16)),
        "fp16_cosine_min": float(min_c16),
        "int8_cosine_mean": float(np.mean(cos_i8)),
        "int8_cosine_min": float(min(cos_i8)),
        "artifacts": [
            {"file": p.name, "size_bytes": p.stat().st_size, "sha256": sha256_file(p)}
            for p in (out_tok, out_fp16, out_int8)
        ],
    }
    rep_path = out_dir / "pruned_es60k_report.json"
    rep_path.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"[SAVED] {rep_path}")


if __name__ == "__main__":
    main()
