#!/usr/bin/env python3
"""
Fovea Foundry — Phase 5A (Colab Pro GPU L4/A100):
Bilingual EN <-> ES distillation of SigLIP 2 Base 256px TEXT TOWER ONLY.
- Vision tower (`vision_model_fp16.onnx`) stays 100% FROZEN -> 0 user re-indexing.
- Permissive datasets only:
  * phiyodr/coco2017 captions (CC-BY-4.0, metadata only; translated EN->ES via
    Helsinki-NLP/opus-mt-en-es Apache-2.0 on GPU)
  * google/smol (CC-BY-4.0: gatitos__en_es + smolsent__en_es)
  * sentence-transformers/parallel-sentences-tatoeba (CC-BY-2.0: en-es/train)
  * General desktop/technical/visual short-query combinatorics (~25k train + 400 val;
    zero overlap with golden_semantic_v2 benchmark queries)
- Corrected ~64.5k Spanish-preserving BPE pruning with recursive merge closure.
- Triple Verification Gate:
  * Base (frozen 256k FP32)
  * Checkpoint A: LoRA-merged FP32 (256k)
  * Checkpoint B: LoRA-merged FP32 pruned (~64.5k BPE closed)
  * Checkpoint C1: Dynamic INT8 full
  * Checkpoint C2: Dynamic INT8 selective (excludes head/pooler/layers.10/layers.11/final_layer_norm)
  * Checkpoint C3: FP16 (keep_io_types=True)
- All heavy work stays on local NVMe (`/content/work_phase5a`). Only compact
  artifacts + reports + SHA-256 candidate manifest are copied to `--bundle-dir`.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import inspect
import json
import math
import os
import random
import re
import shutil
import time
import unicodedata
from pathlib import Path
from typing import Dict, List, Set, Tuple

import numpy as np

SPANISH_EXTRA_CHARS = set("áéíóúüñÁÉÍÓÚÜÑ¡¿°«»“”‘’—–…·€")
SPANISH_DIACRITICS = set("áéíóúüñÁÉÍÓÚÜÑ¡¿")
PROTECTED_SPECIAL_TOKENS = {"<pad>", "<eos>", "<bos>", "<unk>", "<mask>"}
FIXED_TEXT_LEN = 64
PAD_ID = 0
EOS_ID = 1

# General Spanish suffixes & seed vocabulary (matches prune_siglip2_bpe_es.py — zero benchmark leakage).
ES_SUFFIXES = (
    "ción", "sión", "cion", "sion", "miento", "dad", "tad", "aje", "ura",
    "anza", "encia", "ancia", "ista", "ismo", "able", "ible", "oso", "osa",
    "ando", "iendo", "ado", "ido", "ar", "er", "ir", "mente", "ería", "eria",
)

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
    "diseño", "diseno", "estilo", "forma", "tamaño", "tamano", "pequeño",
    "pequeno", "grande", "rápido", "rapido", "lento", "nuevo", "antiguo",
    "abierto", "cerrado", "activo", "oculto", "local", "remoto", "público",
    "publico", "privado", "seguro", "contraseña", "contrasena", "clave",
    "firma", "verificación", "verificacion", "descarga", "copia", "fusión",
    "fusion", "selección", "seleccion", "orden", "filtro", "etiqueta",
    "barras", "líneas", "lineas", "dispersión", "dispersion", "curva", "eje",
    "avión", "avion", "coche", "tren", "barco", "bicicleta", "camino",
    "persona", "hombre", "mujer", "niño", "nino", "mano", "rostro", "ojo",
]

# Domain-matched desktop/technical & visual short-query blocks (semantically coherent, zero leakage).
TECH_HEADS: List[Tuple[str, str]] = [
    ("source code", "código fuente"),
    ("programming snippet", "fragmento de programación"),
    ("function implementation", "implementación de función"),
    ("script file", "archivo de script"),
    ("IDE editor", "editor de desarrollo"),
    ("console log", "registro de consola"),
    ("shell output", "salida de consola"),
    ("compiler error", "error de compilación"),
    ("build status", "estado de compilación"),
    ("command prompt", "línea de órdenes"),
    ("system diagram", "diagrama del sistema"),
    ("network topology", "topología de red"),
    ("database schema", "esquema de base de datos"),
    ("block flowchart", "diagrama de bloques"),
    ("sequence diagram", "diagrama de secuencia"),
    ("bar graph", "gráfico de barras"),
    ("line chart", "gráfica de línea"),
    ("scatter plot", "diagrama de dispersión"),
    ("histogram chart", "gráfica de histograma"),
    ("performance curve", "curva de rendimiento"),
    ("benchmark table", "tabla de comparativas"),
    ("financial table", "tabla financiera"),
    ("inventory sheet", "hoja de inventario"),
    ("pricing matrix", "matriz de precios"),
    ("search window", "ventana de búsqueda"),
    ("finder panel", "panel de archivos"),
    ("folder tree", "árbol de carpetas"),
    ("task board", "tablero de tareas"),
    ("moodboard grid", "mosaico de referencias"),
    ("spatial board", "tablero de notas"),
    ("preferences dialog", "cuadro de preferencias"),
    ("warning modal", "aviso emergente"),
    ("error popup", "ventana de error"),
    ("download progress", "progreso de descarga"),
    ("technical report", "informe técnico"),
    ("research paper", "artículo de investigación"),
    ("user manual", "manual de usuario"),
    ("scanned invoice", "factura escaneada"),
    ("service contract", "contrato de servicios"),
    ("payment receipt", "comprobante de pago"),
    ("tax summary", "resumen fiscal"),
    ("meeting minutes", "acta de reunión"),
    ("budget report", "informe de presupuesto"),
    ("legal notice", "aviso legal"),
    ("audit log", "bitácora de auditoría"),
]

TECH_MODS: List[Tuple[str, str]] = [
    ("", ""),
    ("dark mode", "en modo oscuro"),
    ("light theme", "en tema claro"),
    ("dark background", "fondo oscuro"),
    ("light background", "fondo claro"),
    ("high resolution", "alta resolución"),
    ("wide screen", "pantalla ancha"),
    ("minimalist", "minimalista"),
    ("detailed", "detallado"),
    ("clean layout", "diseño limpio"),
    ("compact view", "vista compacta"),
    ("in rust", "en rust"),
    ("in python", "en python"),
    ("in sql", "en sql"),
    ("in typescript", "en typescript"),
    ("in java", "en java"),
    ("in windows", "en windows"),
    ("in spanish", "en español"),
    ("bilingual", "bilingüe"),
    ("scanned", "escaneado"),
    ("printed", "impreso"),
    ("modern", "moderno"),
    ("summary", "de resumen"),
    ("monthly", "mensual"),
    ("annual", "anual"),
    ("dense", "denso"),
    ("with sidebar", "con barra lateral"),
    ("with borders", "con bordes"),
    ("with headers", "con encabezados"),
    ("with arrows", "con flechas"),
    ("with metrics", "con métricas"),
    ("with numbers", "con números"),
    ("two column", "a dos columnas"),
    ("full page", "de página completa"),
]

PHOTO_HEADS: List[Tuple[str, str]] = [
    ("sunset sky", "cielo al atardecer"),
    ("mountain peak", "cumbre de montaña"),
    ("valley landscape", "paisaje de valle"),
    ("snowy mountains", "montañas nevadas"),
    ("ocean waves", "olas del mar"),
    ("coastal beach", "costa de playa"),
    ("calm sea", "mar tranquilo"),
    ("dense forest", "bosque frondoso"),
    ("tall pine trees", "pinos altos"),
    ("autumn woodland", "bosque de otoño"),
    ("city buildings", "edificios urbanos"),
    ("steel bridge", "puente metálico"),
    ("downtown street", "calle céntrica"),
    ("office desk", "escritorio de oficina"),
    ("laptop computer", "ordenador portátil"),
    ("coffee mug", "taza de café"),
    ("ceramic cup", "taza de cerámica"),
    ("notebook and pen", "cuaderno y bolígrafo"),
    ("brown dog", "perro marrón"),
    ("fluffy puppy", "cachorro peludo"),
    ("tabby cat", "gato atigrado"),
    ("sleeping kitten", "gatito dormido"),
    ("wild bird", "ave silvestre"),
    ("wooden chair", "silla de madera"),
    ("modern kitchen", "cocina moderna"),
]

PHOTO_MODS: List[Tuple[str, str]] = [
    ("", ""),
    ("sunny", "soleado"),
    ("foggy", "con niebla"),
    ("at night", "de noche"),
    ("in the morning", "por la mañana"),
    ("golden hour", "a luz dorada"),
    ("close up", "en primer plano"),
    ("aerial view", "vista aérea"),
    ("outdoors", "al aire libre"),
    ("indoors", "en interiores"),
    ("colorful", "a color"),
    ("monochrome", "en blanco y negro"),
    ("bright", "luminoso"),
    ("peaceful", "tranquilo"),
    ("scenic", "panorámico"),
    ("high resolution", "alta resolución"),
    ("modern", "moderno"),
    ("vintage", "antiguo"),
    ("blurry background", "fondo desenfocado"),
    ("natural light", "luz natural"),
]

TECH_PREFIXES: List[Tuple[str, str]] = [
    ("", ""),
    ("screenshot of ", "captura de "),
    ("picture of ", "imagen de "),
    ("view of ", "vista de "),
    ("page showing ", "página con "),
    ("window with ", "ventana con "),
    ("document with ", "documento con "),
    ("example of ", "ejemplo de "),
    ("preview of ", "vista previa de "),
    ("summary of ", "resumen de "),
    ("layout of ", "disposición de "),
    ("export of ", "exportación de "),
]

PHOTO_PREFIXES: List[Tuple[str, str]] = [
    ("", ""),
    ("photo of ", "foto de "),
    ("picture of ", "imagen de "),
    ("view of ", "vista de "),
    ("shot of ", "toma de "),
    ("scene of ", "escena de "),
]

EXTRA_TECH_TERMS: List[Tuple[str, str]] = [
    ("sqlite wal database", "base de datos sqlite wal"),
    ("fts5 full text search", "búsqueda de texto completo fts5"),
    ("vector index hnsw", "índice vectorial hnsw"),
    ("onnx runtime cpu fallback", "respaldo cpu de onnx runtime"),
    ("directml gpu acceleration", "aceleración gpu directml"),
    ("ocr text recognition", "reconocimiento óptico de texto ocr"),
    ("memory usage monitor", "monitor de uso de memoria"),
    ("latency benchmark plot", "gráfica de latencia de pruebas"),
    ("version control commit history", "historial de cambios de git"),
    ("unit test passed output", "salida de pruebas unitarias exitosas"),
    ("keyboard shortcut list", "lista de atajos de teclado"),
    ("folder merge dialog", "diálogo de fusión de carpetas"),
    ("sidebar navigation menu", "menú lateral de navegación"),
    ("kanban workflow columns", "columnas de flujo kanban"),
    ("monthly calendar schedule", "calendario mensual de eventos"),
    ("invoice total euros", "total de factura en euros"),
    ("bank transfer confirmation", "confirmación de transferencia bancaria"),
    ("software architecture notes", "notas de arquitectura de software"),
    ("hardware inventory list", "lista de inventario de hardware"),
    ("model download verification sha256", "verificación sha256 de descarga de modelos"),
]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def strip_accents(s: str) -> str:
    nfd = unicodedata.normalize("NFD", s)
    return "".join(c for c in nfd if unicodedata.category(c) != "Mn")


def has_diacritic(s: str) -> bool:
    return any(c in SPANISH_DIACRITICS for c in s)


def runtime_prompt(query: str) -> str:
    """Exact mirror of crates/core-inference/src/siglip.rs."""
    trimmed = " ".join(query.strip().lower().split())
    if trimmed.startswith("this is a photo of ") or trimmed.startswith("a photo of "):
        return trimmed
    return f"this is a photo of {trimmed}."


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


def normalize_merge(m) -> Tuple[str, str] | None:
    if isinstance(m, list) and len(m) == 2:
        return (str(m[0]), str(m[1]))
    if isinstance(m, str):
        parts = m.split(" ")
        if len(parts) == 2:
            return (parts[0], parts[1])
    return None


def compile_tokenizer(tok_path: Path):
    from tokenizers import Tokenizer

    tok = Tokenizer.from_file(str(tok_path))
    return tok.compile() if hasattr(tok, "compile") else tok


def encode_ids_padded(compiled_tok, text: str) -> np.ndarray:
    enc = compiled_tok.encode(runtime_prompt(text), add_special_tokens=False)
    ids = [int(i) for i in enc.ids if int(i) not in (0, 1, 2)]
    ids = ids[: FIXED_TEXT_LEN - 1] + [EOS_ID]
    if len(ids) < FIXED_TEXT_LEN:
        ids.extend([PAD_ID] * (FIXED_TEXT_LEN - len(ids)))
    return np.array(ids, dtype=np.int64)


def generate_desktop_pairs(rng: random.Random, train_n: int, val_n: int) -> Tuple[List[dict], List[dict]]:
    """Generate diverse, semantically coherent EN<->ES short desktop/technical & photo queries."""
    seen: Set[Tuple[str, str]] = set()
    pool: List[Tuple[str, str, str]] = []

    for en_h, es_h in TECH_HEADS + PHOTO_HEADS:
        key = (en_h.lower(), es_h.lower())
        if key not in seen:
            seen.add(key)
            pool.append((en_h, es_h, "desktop_head"))

    for en_t, es_t in EXTRA_TECH_TERMS:
        key = (en_t.lower(), es_t.lower())
        if key not in seen:
            seen.add(key)
            pool.append((en_t, es_t, "desktop_tech"))

    attempts = 0
    target_total = train_n + val_n + 2000
    while len(pool) < target_total and attempts < target_total * 12:
        attempts += 1
        if rng.random() < 0.72:
            eh, esh = rng.choice(TECH_HEADS)
            em, esm = rng.choice(TECH_MODS)
            ep, esp = rng.choice(TECH_PREFIXES) if rng.random() < 0.55 else ("", "")
            src_tag = "desktop_tech_combo"
        else:
            eh, esh = rng.choice(PHOTO_HEADS)
            em, esm = rng.choice(PHOTO_MODS)
            ep, esp = rng.choice(PHOTO_PREFIXES) if rng.random() < 0.55 else ("", "")
            src_tag = "desktop_photo_combo"

        en_q = f"{ep}{eh} {em}".strip() if rng.random() < 0.55 else f"{ep}{em} {eh}".strip()
        es_q = f"{esp}{esh} {esm}".strip()
        en_q = " ".join(en_q.split()).lower()
        es_q = " ".join(es_q.split()).lower()
        if not en_q or not es_q:
            continue
        key = (en_q, es_q)
        if key in seen:
            continue
        seen.add(key)
        pool.append((en_q, es_q, src_tag))

    rng.shuffle(pool)
    val_raw = pool[:val_n]
    train_raw = pool[val_n : val_n + train_n]

    def materialize(items: List[Tuple[str, str, str]], unacc_prob: float) -> List[dict]:
        rows = []
        for idx, (en_q, es_q, src) in enumerate(items):
            use_unacc = rng.random() < unacc_prob
            es_final = strip_accents(es_q) if (use_unacc and has_diacritic(es_q)) else es_q
            rows.append({
                "en": en_q,
                "es": es_final,
                "es_orig": es_q,
                "source": src,
                "unaccented": bool(es_final != es_q or not has_diacritic(es_final)),
            })
        return rows

    return materialize(train_raw, 0.40), materialize(val_raw, 0.40)


def translate_batch_gpu(texts: List[str], model_id: str, batch_size: int = 256) -> List[str]:
    """Translate English captions to Spanish using Apache-2.0 Helsinki-NLP/opus-mt-en-es."""
    import torch
    from transformers import AutoModelForSeq2SeqLM, AutoTokenizer

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    print(f"[mt] loading {model_id} on {device} to translate {len(texts)} captions...")
    tok = AutoTokenizer.from_pretrained(model_id)
    dtype = torch.float16 if device.type == "cuda" else torch.float32
    try:
        mt = AutoModelForSeq2SeqLM.from_pretrained(model_id, dtype=dtype).to(device)
    except TypeError:
        mt = AutoModelForSeq2SeqLM.from_pretrained(model_id, torch_dtype=dtype).to(device)
    mt.eval()

    out_texts: List[str] = []
    t0 = time.time()
    for start in range(0, len(texts), batch_size):
        chunk = texts[start : start + batch_size]
        inp = tok(chunk, return_tensors="pt", padding=True, truncation=True, max_length=64).to(device)
        with torch.no_grad():
            gen = mt.generate(**inp, max_new_tokens=52, num_beams=1, do_sample=False)
        decoded = tok.batch_decode(gen, skip_special_tokens=True)
        out_texts.extend(" ".join(s.strip().split()) for s in decoded)
        if (start // batch_size) % 25 == 0 or start + batch_size >= len(texts):
            done = min(start + batch_size, len(texts))
            print(f"  [mt] {done}/{len(texts)} ({time.time() - t0:.1f}s)")

    del mt, tok
    if device.type == "cuda":
        torch.cuda.empty_cache()
    return out_texts


def build_or_load_dataset(args: argparse.Namespace, work_dir: Path) -> Tuple[List[dict], List[dict]]:
    cache_path = work_dir / "pairs_cache.jsonl"
    val_cache_path = work_dir / "val_pairs_cache.jsonl"
    if cache_path.exists() and val_cache_path.exists() and not args.rebuild_data:
        train_rows = [json.loads(ln) for ln in cache_path.read_text(encoding="utf-8").splitlines() if ln.strip()]
        val_rows = [json.loads(ln) for ln in val_cache_path.read_text(encoding="utf-8").splitlines() if ln.strip()]
        print(f"[data] loaded cached dataset: train={len(train_rows)} val={len(val_rows)}")
        return train_rows, val_rows

    from datasets import load_dataset

    rng = random.Random(args.seed)
    train_rows: List[dict] = []
    val_rows: List[dict] = []
    seen: Set[Tuple[str, str]] = set()

    def add_pair(dst: List[dict], en: str, es: str, source: str, unacc_prob: float = 0.40) -> bool:
        en_c = " ".join(en.strip().lower().split()).rstrip(".")
        es_c = " ".join(es.strip().lower().split()).rstrip(".")
        if not en_c or not es_c or len(en_c) < 2 or len(es_c) < 2:
            return False
        if len(en_c.split()) > 24 or len(es_c.split()) > 28:
            return False
        es_final = strip_accents(es_c) if (rng.random() < unacc_prob and has_diacritic(es_c)) else es_c
        key = (en_c, es_final)
        if key in seen:
            return False
        seen.add(key)
        dst.append({
            "en": en_c,
            "es": es_final,
            "es_orig": es_c,
            "source": source,
            "unaccented": bool(es_final != es_c or not has_diacritic(es_final)),
        })
        return True

    # 1. Desktop / technical / visual short queries (~25k train + 400 val)
    desk_train, desk_val = generate_desktop_pairs(rng, args.desktop_train, args.desktop_val)
    for r in desk_train:
        seen.add((r["en"], r["es"]))
        train_rows.append(r)
    for r in desk_val:
        seen.add((r["en"], r["es"]))
        val_rows.append(r)
    print(f"[data] desktop short queries: train={len(desk_train)} val={len(desk_val)}")

    # 2. google/smol (CC-BY-4.0): gatitos short lexicon + smolsent sentences
    try:
        ds_gat = load_dataset("google/smol", "gatitos__en_es", split="train")
        gat_added = 0
        indices = list(range(len(ds_gat)))
        rng.shuffle(indices)
        for idx in indices:
            if gat_added >= args.gatitos_max:
                break
            row = ds_gat[int(idx)]
            en = str(row.get("src", "")).strip()
            trgs = row.get("trgs") or []
            if not en or not trgs or len(en.split()) > 4:
                continue
            es = str(trgs[0]).strip()
            if add_pair(train_rows, en, es, "smol_gatitos"):
                gat_added += 1
        print(f"[data] google/smol gatitos__en_es: +{gat_added}")
    except Exception as exc:
        print(f"[warn] google/smol gatitos skipped: {exc}")

    try:
        ds_ss = load_dataset("google/smol", "smolsent__en_es", split="train")
        ss_added = 0
        for row in ds_ss:
            if ss_added >= args.smolsent_max:
                break
            if add_pair(train_rows, str(row.get("src", "")), str(row.get("trg", "")), "smol_sent"):
                ss_added += 1
        print(f"[data] google/smol smolsent__en_es: +{ss_added}")
    except Exception as exc:
        print(f"[warn] google/smol smolsent skipped: {exc}")

    # 3. sentence-transformers/parallel-sentences-tatoeba (CC-BY-2.0)
    try:
        ds_tat = load_dataset("sentence-transformers/parallel-sentences-tatoeba", "en-es", split="train")
        indices = list(range(len(ds_tat)))
        rng.shuffle(indices)
        tat_added = 0
        for idx in indices:
            if tat_added >= args.tatoeba_max:
                break
            row = ds_tat[int(idx)]
            en = str(row.get("english", ""))
            es = str(row.get("non_english", ""))
            if len(en.split()) <= 14:
                if add_pair(train_rows, en, es, "tatoeba"):
                    tat_added += 1
        print(f"[data] tatoeba en-es: +{tat_added}")
    except Exception as exc:
        print(f"[warn] tatoeba skipped: {exc}")

    # 4. phiyodr/coco2017 captions (CC-BY-4.0, metadata only — NO image download) + MarianMT EN->ES
    if args.coco_train > 0 or args.coco_val > 0:
        ds_coco_tr = load_dataset("phiyodr/coco2017", split="train")
        ds_coco_va = load_dataset("phiyodr/coco2017", split="validation")

        def sample_coco_caps(ds, limit: int) -> List[str]:
            idxs = list(range(len(ds)))
            rng.shuffle(idxs)
            caps: List[str] = []
            for idx in idxs:
                if len(caps) >= limit:
                    break
                row_caps = ds[int(idx)].get("captions") or []
                if not row_caps:
                    continue
                # Prefer the shortest crisp caption per image for Spotlight-style retrieval.
                best = min((str(c).strip() for c in row_caps if str(c).strip()), key=len, default="")
                if 6 <= len(best) <= 110:
                    caps.append(best)
            return caps

        coco_en_tr = sample_coco_caps(ds_coco_tr, args.coco_train)
        coco_en_va = sample_coco_caps(ds_coco_va, args.coco_val)
        all_en = coco_en_tr + coco_en_va
        all_es = translate_batch_gpu(all_en, args.mt_model, batch_size=args.mt_batch_size)
        c_tr_added = 0
        for en, es in zip(coco_en_tr, all_es[: len(coco_en_tr)]):
            if add_pair(train_rows, en, es, "coco2017_mt"):
                c_tr_added += 1
        c_va_added = 0
        for en, es in zip(coco_en_va, all_es[len(coco_en_tr) :]):
            if add_pair(val_rows, en, es, "coco2017_mt_val"):
                c_va_added += 1
        print(f"[data] coco2017 MT EN->ES: train=+{c_tr_added}, val=+{c_va_added}")

    # Guarantee exact held-out val count capped at 1000
    rng.shuffle(train_rows)
    if len(val_rows) > 1000:
        val_rows = val_rows[:1000]

    cache_path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in train_rows), encoding="utf-8")
    val_cache_path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in val_rows), encoding="utf-8")
    print(f"[data] saved cache on local NVMe: train={len(train_rows)} val={len(val_rows)}")
    return train_rows, val_rows


def build_corrected_es_bpe_tokenizer(orig_tok_path: Path, out_tok_path: Path, base_fill: int = 56000, target_vocab: int = 62000) -> Tuple[List[int], dict]:
    """Exact Spanish-preserving BPE pruning with recursive merge closure (zero benchmark leakage)."""
    data = json.loads(orig_tok_path.read_text(encoding="utf-8"))
    model = data["model"]
    assert model.get("type") == "BPE", f"Expected BPE tokenizer, got {model.get('type')}"
    vocab: Dict[str, int] = model["vocab"]
    id_to_tok = {v: k for k, v in vocab.items()}
    orig_size = len(vocab)
    merges_raw = model.get("merges", [])

    first_merge_for: Dict[str, Tuple[str, str]] = {}
    for m in merges_raw:
        pair = normalize_merge(m)
        if pair is None:
            continue
        prod = pair[0] + pair[1]
        if prod not in first_merge_for and prod in vocab:
            first_merge_for[prod] = pair

    kept_tokens: Set[str] = set()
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

    orig_tok = compile_tokenizer(orig_tok_path)
    seed_es_added = 0
    for w in GENERAL_ES_WORDS:
        for variant in (w, f"▁{w}", w.capitalize(), f"▁{w.capitalize()}"):
            if variant in vocab and variant not in kept_tokens:
                kept_tokens.add(variant)
                seed_es_added += 1
        enc = orig_tok.encode(w, add_special_tokens=False)
        for tid in enc.ids:
            if int(tid) in (0, 1, 2):
                continue
            t = id_to_tok.get(int(tid))
            if t and t not in kept_tokens:
                kept_tokens.add(t)
                seed_es_added += 1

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

    for idx in range(orig_size):
        if len(kept_tokens) >= base_fill:
            break
        tok = id_to_tok[idx]
        if tok not in kept_tokens and is_en_es_code_piece(tok):
            kept_tokens.add(tok)

    pre_closure = len(kept_tokens)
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

    for idx in range(orig_size):
        if len(kept_tokens) >= target_vocab:
            break
        tok = id_to_tok[idx]
        if tok in kept_tokens or not is_en_es_code_piece(tok):
            continue
        pair = first_merge_for.get(tok)
        if pair is None or (pair[0] in kept_tokens and pair[1] in kept_tokens):
            kept_tokens.add(tok)

    kept_ids = sorted(vocab[t] for t in kept_tokens)
    assert kept_ids[0] == 0 and kept_ids[1] == 1, "pad=0 and eos=1 must remain unchanged"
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
    data["added_tokens"] = [
        {**e, "id": old_to_new[int(e["id"])]} for e in data.get("added_tokens", []) if int(e["id"]) in old_to_new
    ]
    pp = data.get("post_processor")
    if isinstance(pp, dict) and "special_tokens" in pp:
        for spec in pp["special_tokens"].values():
            if "ids" in spec:
                spec["ids"] = [old_to_new[int(i)] for i in spec["ids"] if int(i) in old_to_new]

    out_tok_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
    es_acc_final = sum(1 for t in new_vocab if any(c in SPANISH_DIACRITICS for c in t))
    stats = {
        "orig_vocab": orig_size,
        "pruned_vocab": len(kept_ids),
        "orig_merges": len(merges_raw),
        "pruned_merges": len(new_merges),
        "pre_closure": pre_closure,
        "closure_added": closure_added,
        "es_accented_added": es_accented_added,
        "es_unaccented_added": es_unaccented_added,
        "seed_es_added": seed_es_added,
        "suffix_added": suffix_added,
        "es_accented_tokens_final": es_acc_final,
    }
    print(f"[prune] {orig_size} -> {len(kept_ids)} tokens | merges={len(new_merges)} | es_accented={es_acc_final}")
    return kept_ids, stats


def cosine_stats(a: np.ndarray, b: np.ndarray) -> Dict[str, float]:
    dots = np.sum(a * b, axis=-1)
    return {
        "mean": round(float(np.mean(dots)), 6),
        "p5": round(float(np.percentile(dots, 5)), 6),
        "min": round(float(np.min(dots)), 6),
    }


def retrieval_metrics(q_embs: np.ndarray, target_embs: np.ndarray) -> Dict[str, float]:
    sim = q_embs @ target_embs.T
    ranks = []
    for i in range(sim.shape[0]):
        # Rank of diagonal match i (ties resolved pessimistically as >=)
        score_i = sim[i, i]
        rank = int(np.sum(sim[i] > score_i)) + 1
        ranks.append(rank)
    return {
        "n": int(len(ranks)),
        "recall_at_1": round(float(np.mean([1.0 if r <= 1 else 0.0 for r in ranks])), 4),
        "recall_at_5": round(float(np.mean([1.0 if r <= 5 else 0.0 for r in ranks])), 4),
        "mrr": round(float(np.mean([1.0 / r for r in ranks])), 4),
    }


def unwrap_pooled(out):
    if hasattr(out, "pooler_output") and out.pooler_output is not None:
        return out.pooler_output
    if isinstance(out, (tuple, list)):
        return out[0]
    return out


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


def eval_onnx_model(onnx_path: Path, en_ids: np.ndarray, es_ids: np.ndarray, ref_en: np.ndarray, ref_es: np.ndarray, unacc_mask: np.ndarray) -> Dict[str, object]:
    import onnxruntime as ort

    sess = ort.InferenceSession(str(onnx_path), providers=["CPUExecutionProvider"])
    in_name = sess.get_inputs()[0].name
    out_names = [o.name for o in sess.get_outputs()]
    out_name = "pooler_output" if "pooler_output" in out_names else out_names[0]

    def run_all(ids: np.ndarray) -> Tuple[np.ndarray, float]:
        embs = []
        lats = []
        bs = 64
        # Warmup
        _ = sess.run([out_name], {in_name: ids[:2]})
        for start in range(0, len(ids), bs):
            chunk = ids[start : start + bs]
            t0 = time.perf_counter()
            out = sess.run([out_name], {in_name: chunk})[0].astype(np.float32)
            lats.append((time.perf_counter() - t0) * 1000.0 / max(1, len(chunk)))
            norms = np.linalg.norm(out, axis=-1, keepdims=True) + 1e-12
            embs.append(out / norms)
        return np.concatenate(embs, axis=0), float(np.median(lats))

    e_en, p50_en = run_all(en_ids)
    e_es, p50_es = run_all(es_ids)
    acc_mask = ~unacc_mask
    return {
        "file": onnx_path.name,
        "size_mib": round(onnx_path.stat().st_size / 1_048_576.0, 2),
        "cpu_ms_per_item_est": round((p50_en + p50_es) / 2.0, 3),
        "cos_en_vs_ref": cosine_stats(e_en, ref_en),
        "cos_es_vs_ref": cosine_stats(e_es, ref_es),
        "cos_es_vs_teacher_en": cosine_stats(e_es, ref_en),
        "es_to_en_all": retrieval_metrics(e_es, ref_en),
        "es_to_en_accented": retrieval_metrics(e_es[acc_mask], ref_en[acc_mask]) if np.any(acc_mask) else None,
        "es_to_en_unaccented": retrieval_metrics(e_es[unacc_mask], ref_en[unacc_mask]) if np.any(unacc_mask) else None,
        "en_to_en_anchor": retrieval_metrics(e_en, ref_en),
    }


def run_dry_run_local(args: argparse.Namespace) -> None:
    rng = random.Random(args.seed)
    tr, va = generate_desktop_pairs(rng, 2000, 400)
    unacc_tr = sum(1 for r in tr if r["unaccented"]) / len(tr)
    unacc_va = sum(1 for r in va if r["unaccented"]) / len(va)
    sample_prompt = runtime_prompt(tr[0]["es"])
    assert sample_prompt.startswith("this is a photo of ") and sample_prompt.endswith(".")
    assert unacc_tr >= 0.35 and unacc_va >= 0.35, f"unaccented ratio low: tr={unacc_tr:.2f} va={unacc_va:.2f}"
    print(f"[dry-run] OK desktop pairs: train={len(tr)} (unacc={unacc_tr*100:.1f}%), val={len(va)} (unacc={unacc_va*100:.1f}%)")
    print(f"[dry-run] sample EN: {tr[0]['en']!r} -> {runtime_prompt(tr[0]['en'])!r}")
    print(f"[dry-run] sample ES: {tr[0]['es']!r} -> {sample_prompt!r}")

    # Verify tokenizer pruning closure function if local tokenizer exists
    local_tok = Path(os.environ.get("LOCALAPPDATA", "")) / "memex-dev" / "models" / "tokenizer.json"
    if local_tok.is_file():
        tmp_tok = Path(os.environ.get("TEMP", ".")) / "fovea_5a_dry_tok.json"
        kept_ids, stats = build_corrected_es_bpe_tokenizer(local_tok, tmp_tok, args.base_fill, args.target_vocab)
        assert stats["es_accented_tokens_final"] >= 7000
        tmp_tok.unlink(missing_ok=True)
        print(f"[dry-run] pruning verified OK: {stats}")
    print("[dry-run] Phase 5A script ready for Colab L4.")


def run_distill(args: argparse.Namespace) -> None:
    import onnx
    import torch
    import torch.nn as nn
    import torch.nn.functional as F
    from onnxruntime.quantization import QuantType, quantize_dynamic
    from onnxruntime.transformers.float16 import convert_float_to_float16
    from transformers import AutoModel, AutoProcessor

    work_dir = Path(args.work_dir)
    bundle_dir = Path(args.bundle_dir)
    work_dir.mkdir(parents=True, exist_ok=True)
    bundle_dir.mkdir(parents=True, exist_ok=True)

    torch.manual_seed(args.seed)
    np.random.seed(args.seed)
    random.seed(args.seed)

    device = torch.device("cuda" if torch.cuda.is_available() and not args.cpu else "cpu")
    use_bf16 = device.type == "cuda" and torch.cuda.is_bf16_supported()
    print(f"[phase5a] device={device} bf16={use_bf16} work_dir={work_dir} bundle_dir={bundle_dir}")

    # 1. Build/load EN<->ES dataset on local NVMe
    train_rows, val_rows = build_or_load_dataset(args, work_dir)
    unacc_tr_pct = 100.0 * sum(1 for r in train_rows if r["unaccented"]) / max(1, len(train_rows))
    unacc_va_pct = 100.0 * sum(1 for r in val_rows if r["unaccented"]) / max(1, len(val_rows))
    print(f"[data] summary: train={len(train_rows)} (unacc={unacc_tr_pct:.1f}%) | val={len(val_rows)} (unacc={unacc_va_pct:.1f}%)")

    # 2. Save original tokenizer and encode all prompts once
    processor = AutoProcessor.from_pretrained(args.model_id)
    orig_tok_path = work_dir / "tokenizer_original.json"
    processor.tokenizer.backend_tokenizer.save(str(orig_tok_path))
    orig_tok = compile_tokenizer(orig_tok_path)

    print("[tok] encoding train & val prompts with exact runtime template...")
    train_en_ids = np.stack([encode_ids_padded(orig_tok, r["en"]) for r in train_rows])
    train_es_ids = np.stack([encode_ids_padded(orig_tok, r["es"]) for r in train_rows])
    val_en_ids = np.stack([encode_ids_padded(orig_tok, r["en"]) for r in val_rows])
    val_es_ids = np.stack([encode_ids_padded(orig_tok, r["es"]) for r in val_rows])
    val_unacc_mask = np.array([bool(r["unaccented"]) for r in val_rows], dtype=bool)

    # 3. Load SigLIP 2 text model (vision tower untouched & dropped immediately after extracting text_model)
    print(f"[model] loading {args.model_id} (text tower only; vision stays frozen/untouched)...")
    try:
        full_model = AutoModel.from_pretrained(args.model_id, dtype=torch.float32)
    except TypeError:
        full_model = AutoModel.from_pretrained(args.model_id, torch_dtype=torch.float32)
    full_model.eval()

    class TextWrapper(nn.Module):
        def __init__(self, text_mod: nn.Module) -> None:
            super().__init__()
            self.text_model = text_mod

        def forward(self, input_ids: torch.Tensor) -> torch.Tensor:
            out = self.text_model(input_ids=input_ids)
            return unwrap_pooled(out)

    teacher = TextWrapper(copy.deepcopy(full_model.text_model)).to(device)
    student = TextWrapper(full_model.text_model).to(device)
    del full_model
    if device.type == "cuda":
        torch.cuda.empty_cache()

    teacher.eval()
    for p in teacher.parameters():
        p.requires_grad_(False)

    @torch.no_grad()
    def encode_numpy(mod: nn.Module, ids_np: np.ndarray, bs: int = 256) -> np.ndarray:
        out_chunks = []
        for start in range(0, len(ids_np), bs):
            b = torch.from_numpy(ids_np[start : start + bs]).to(device)
            with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                vec = mod(b)
            vec = F.normalize(vec.float(), dim=-1)
            out_chunks.append(vec.cpu().numpy())
        return np.concatenate(out_chunks, axis=0)

    print("[eval] computing frozen Teacher EN anchors & Base ES metrics...")
    t_en_train = torch.from_numpy(encode_numpy(teacher, train_en_ids, bs=256))
    t_en_val = encode_numpy(teacher, val_en_ids, bs=256)
    base_es_val = encode_numpy(teacher, val_es_ids, bs=256)
    acc_mask = ~val_unacc_mask

    base_metrics = {
        "cos_es_vs_teacher_en": cosine_stats(base_es_val, t_en_val),
        "es_to_en_all": retrieval_metrics(base_es_val, t_en_val),
        "es_to_en_accented": retrieval_metrics(base_es_val[acc_mask], t_en_val[acc_mask]) if np.any(acc_mask) else None,
        "es_to_en_unaccented": retrieval_metrics(base_es_val[val_unacc_mask], t_en_val[val_unacc_mask]) if np.any(val_unacc_mask) else None,
    }
    print(f"[BASE] cos(es,en)={base_metrics['cos_es_vs_teacher_en']['mean']:.4f} | ES->EN R@1={base_metrics['es_to_en_all']['recall_at_1']:.4f} MRR={base_metrics['es_to_en_all']['mrr']:.4f}")
    del teacher
    if device.type == "cuda":
        torch.cuda.empty_cache()

    # 4. Inject pure-PyTorch LoRA adapters into last N layers + head projections
    class LoRALinear(nn.Module):
        def __init__(self, base: nn.Linear, r: int, alpha: float, dropout: float = 0.05) -> None:
            super().__init__()
            self.base = base
            self.base.weight.requires_grad_(False)
            if self.base.bias is not None:
                self.base.bias.requires_grad_(False)
            self.scaling = alpha / r
            self.drop = nn.Dropout(dropout)
            self.lora_a = nn.Parameter(torch.empty((r, base.in_features), device=base.weight.device, dtype=base.weight.dtype))
            self.lora_b = nn.Parameter(torch.zeros((base.out_features, r), device=base.weight.device, dtype=base.weight.dtype))
            nn.init.kaiming_uniform_(self.lora_a, a=math.sqrt(5))

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            return self.base(x) + (self.drop(x) @ self.lora_a.T @ self.lora_b.T) * self.scaling

        def merged_linear(self) -> nn.Linear:
            with torch.no_grad():
                delta = (self.lora_b.float() @ self.lora_a.float()) * self.scaling
                self.base.weight.add_(delta.to(self.base.weight.dtype))
            return self.base

    for p in student.parameters():
        p.requires_grad_(False)

    layer_targets = {"q_proj", "k_proj", "v_proj", "out_proj", "fc1", "fc2"}
    replaced: List[Tuple[nn.Module, str, LoRALinear]] = []
    enc_layers = list(student.text_model.encoder.layers)
    for block in enc_layers[-args.last_layers :]:
        for _, parent_mod in block.named_modules():
            for child_name, child_mod in list(parent_mod.named_children()):
                if child_name in layer_targets and isinstance(child_mod, nn.Linear):
                    wrapped = LoRALinear(child_mod, r=args.lora_r, alpha=args.lora_alpha, dropout=args.lora_dropout)
                    setattr(parent_mod, child_name, wrapped)
                    replaced.append((parent_mod, child_name, wrapped))

    if hasattr(student.text_model, "head"):
        for _, parent_mod in student.text_model.head.named_modules():
            for child_name, child_mod in list(parent_mod.named_children()):
                if isinstance(child_mod, nn.Linear):
                    wrapped = LoRALinear(child_mod, r=args.lora_r, alpha=args.lora_alpha, dropout=args.lora_dropout)
                    setattr(parent_mod, child_name, wrapped)
                    replaced.append((parent_mod, child_name, wrapped))

    trainable = [p for p in student.parameters() if p.requires_grad]
    print(f"[lora] injected {len(replaced)} adapters ({sum(p.numel() for p in trainable):,} trainable params) on last {args.last_layers} layers + head")

    # 5. Train with Cosine + Symmetric InfoNCE + Strong EN Anchor
    n_train = len(train_rows)
    bs = args.batch_size
    steps_per_epoch = max(1, n_train // bs)
    total_steps = args.epochs * steps_per_epoch
    warmup_steps = max(1, int(0.05 * total_steps))
    optimizer = torch.optim.AdamW(trainable, lr=args.lr, weight_decay=0.01)

    def lr_lambda(step: int) -> float:
        if step < warmup_steps:
            return float(step + 1) / float(warmup_steps)
        prog = (step - warmup_steps) / max(1, total_steps - warmup_steps)
        return 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    scheduler = torch.optim.lr_scheduler.LambdaLR(optimizer, lr_lambda)
    train_en_t = torch.from_numpy(train_en_ids)
    train_es_t = torch.from_numpy(train_es_ids)

    student.train()
    t_start = time.time()
    for epoch in range(args.epochs):
        perm = torch.randperm(n_train)
        sum_loss = sum_cos = sum_nce = sum_anc = 0.0
        steps = 0
        for s_idx in range(0, n_train - bs + 1, bs):
            idx = perm[s_idx : s_idx + bs]
            b_en = train_en_t[idx].to(device)
            b_es = train_es_t[idx].to(device)
            anchor_en = t_en_train[idx].to(device)

            with torch.amp.autocast("cuda", dtype=torch.bfloat16, enabled=use_bf16):
                e_es = F.normalize(student(b_es).float(), dim=-1)
                e_en = F.normalize(student(b_en).float(), dim=-1)

                loss_cos = (1.0 - (e_es * anchor_en).sum(dim=-1)).mean()
                logits = (e_es @ anchor_en.T) / 0.05
                targets = torch.arange(len(idx), device=device)
                loss_nce = 0.5 * (F.cross_entropy(logits, targets) + F.cross_entropy(logits.T, targets))
                loss_anc = (1.0 - (e_en * anchor_en).sum(dim=-1)).mean()
                loss = loss_cos + args.nce_weight * loss_nce + args.anchor_weight * loss_anc

            optimizer.zero_grad(set_to_none=True)
            loss.backward()
            torch.nn.utils.clip_grad_norm_(trainable, 1.0)
            optimizer.step()
            scheduler.step()

            sum_loss += float(loss.item())
            sum_cos += float(loss_cos.item())
            sum_nce += float(loss_nce.item())
            sum_anc += float(loss_anc.item())
            steps += 1

        print(
            f"[epoch {epoch + 1}/{args.epochs}] loss={sum_loss/steps:.4f} "
            f"(cos={sum_cos/steps:.4f} nce={sum_nce/steps:.4f} anc={sum_anc/steps:.4f}) "
            f"lr={scheduler.get_last_lr()[0]:.2e} elapsed={time.time()-t_start:.0f}s"
        )

    # 6. Merge LoRA into native nn.Linear (+0 MB, +0 ms)
    print("[merge] fusing LoRA weights into native linear layers...")
    for parent_mod, child_name, wrapper in replaced:
        setattr(parent_mod, child_name, wrapper.merged_linear())
    student.eval()

    # Checkpoint A: FP32 unpruned 256k
    ckpt_a_en = encode_numpy(student, val_en_ids, bs=256)
    ckpt_a_es = encode_numpy(student, val_es_ids, bs=256)
    ckpt_a_metrics = {
        "cos_en_anchor_vs_base": cosine_stats(ckpt_a_en, t_en_val),
        "cos_es_vs_teacher_en": cosine_stats(ckpt_a_es, t_en_val),
        "es_to_en_all": retrieval_metrics(ckpt_a_es, t_en_val),
        "es_to_en_accented": retrieval_metrics(ckpt_a_es[acc_mask], t_en_val[acc_mask]) if np.any(acc_mask) else None,
        "es_to_en_unaccented": retrieval_metrics(ckpt_a_es[val_unacc_mask], t_en_val[val_unacc_mask]) if np.any(val_unacc_mask) else None,
    }
    print(
        f"[CKPT-A 256k FP32] cos(en_anchor)={ckpt_a_metrics['cos_en_anchor_vs_base']['mean']:.5f} | "
        f"cos(es,en)={ckpt_a_metrics['cos_es_vs_teacher_en']['mean']:.4f} | "
        f"ES->EN R@1={ckpt_a_metrics['es_to_en_all']['recall_at_1']:.4f} MRR={ckpt_a_metrics['es_to_en_all']['mrr']:.4f}"
    )

    # 7. Corrected Spanish-preserving ~64.5k BPE pruning with recursive merge closure
    pruned_tok_path = bundle_dir / "tokenizer_pruned.json"
    kept_ids, prune_stats = build_corrected_es_bpe_tokenizer(
        orig_tok_path, pruned_tok_path, base_fill=args.base_fill, target_vocab=args.target_vocab
    )
    pruned_tok = compile_tokenizer(pruned_tok_path)
    val_en_pruned = np.stack([encode_ids_padded(pruned_tok, r["en"]) for r in val_rows])
    val_es_pruned = np.stack([encode_ids_padded(pruned_tok, r["es"]) for r in val_rows])

    student.to("cpu")
    with torch.no_grad():
        emb_layer = student.text_model.embeddings.token_embedding
        kept_tensor = torch.tensor(kept_ids, dtype=torch.long)
        new_weight = emb_layer.weight.index_select(0, kept_tensor).clone()
        new_emb = nn.Embedding(len(kept_ids), emb_layer.embedding_dim, padding_idx=PAD_ID)
        new_emb.weight.copy_(new_weight)
        student.text_model.embeddings.token_embedding = new_emb
        student.text_model.config.vocab_size = len(kept_ids)

    # 8. Export ONNX (opset 17, dynamo=False) + onnxslim + C1/C2/C3 quantization variants
    text_raw = work_dir / "text_model_pruned_raw.onnx"
    text_fp32 = work_dir / "text_model_pruned_fp32.onnx"
    text_int8_full = bundle_dir / "text_model_pruned_int8_full.onnx"
    text_int8_sel = bundle_dir / "text_model_pruned_int8_selective.onnx"
    text_fp16 = bundle_dir / "text_model_pruned_fp16.onnx"

    export_kwargs = {"dynamo": False} if "dynamo" in inspect.signature(torch.onnx.export).parameters else {}
    print("[onnx] exporting pruned FP32 text encoder...")
    torch.onnx.export(
        student,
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

    print("[onnx] evaluating Checkpoint B (pruned FP32)...")
    ckpt_b_metrics = eval_onnx_model(text_fp32, val_en_pruned, val_es_pruned, ckpt_a_en, ckpt_a_es, val_unacc_mask)
    print(
        f"[CKPT-B 64.5k FP32] size={ckpt_b_metrics['size_mib']}MiB | "
        f"cos_es_ref={ckpt_b_metrics['cos_es_vs_ref']['mean']:.5f} | "
        f"ES->EN R@1={ckpt_b_metrics['es_to_en_all']['recall_at_1']:.4f}"
    )

    # C1: full dynamic INT8
    print("[quant] C1: full dynamic INT8...")
    quantize_dynamic(
        model_input=str(text_fp32),
        model_output=str(text_int8_full),
        weight_type=QuantType.QInt8,
        per_channel=True,
    )
    ckpt_c1_metrics = eval_onnx_model(text_int8_full, val_en_pruned, val_es_pruned, ckpt_a_en, ckpt_a_es, val_unacc_mask)
    print(
        f"[CKPT-C1 INT8 FULL] size={ckpt_c1_metrics['size_mib']}MiB | "
        f"cos_es_ref={ckpt_c1_metrics['cos_es_vs_ref']['mean']:.4f} | "
        f"ES->EN R@1={ckpt_c1_metrics['es_to_en_all']['recall_at_1']:.4f}"
    )

    # C2: selective dynamic INT8 (keep head, pooler, last 2 transformer layers, final LN in FP32)
    print("[quant] C2: selective dynamic INT8 (excluding sensitive tail layers)...")
    m_fp32 = onnx.load(str(text_fp32))
    exclude_substrings = ("head", "pooler", "layers.10", "layers.11", "final_layer_norm")
    nodes_to_exclude = [
        n.name for n in m_fp32.graph.node
        if n.name and any(tok in n.name.lower() for tok in exclude_substrings)
    ]
    print(f"  [quant] excluding {len(nodes_to_exclude)} sensitive nodes from INT8 quantization")
    quantize_dynamic(
        model_input=str(text_fp32),
        model_output=str(text_int8_sel),
        weight_type=QuantType.QInt8,
        per_channel=True,
        nodes_to_exclude=nodes_to_exclude,
    )
    ckpt_c2_metrics = eval_onnx_model(text_int8_sel, val_en_pruned, val_es_pruned, ckpt_a_en, ckpt_a_es, val_unacc_mask)
    print(
        f"[CKPT-C2 INT8 SEL ] size={ckpt_c2_metrics['size_mib']}MiB | "
        f"cos_es_ref={ckpt_c2_metrics['cos_es_vs_ref']['mean']:.4f} | "
        f"ES->EN R@1={ckpt_c2_metrics['es_to_en_all']['recall_at_1']:.4f}"
    )

    # C3: FP16 compact reference
    print("[quant] C3: FP16 (keep_io_types=True)...")
    m_fp16 = convert_float_to_float16(m_fp32, keep_io_types=True)
    onnx.save(m_fp16, str(text_fp16))
    ckpt_c3_metrics = eval_onnx_model(text_fp16, val_en_pruned, val_es_pruned, ckpt_a_en, ckpt_a_es, val_unacc_mask)
    print(
        f"[CKPT-C3 FP16     ] size={ckpt_c3_metrics['size_mib']}MiB | "
        f"cos_es_ref={ckpt_c3_metrics['cos_es_vs_ref']['mean']:.4f} | "
        f"ES->EN R@1={ckpt_c3_metrics['es_to_en_all']['recall_at_1']:.4f}"
    )

    # Choose default text_model_pruned_int8.onnx winner between C2_selective and C1_full
    sel_score = (ckpt_c2_metrics["es_to_en_all"]["recall_at_1"], ckpt_c2_metrics["cos_es_vs_ref"]["mean"])
    full_score = (ckpt_c1_metrics["es_to_en_all"]["recall_at_1"], ckpt_c1_metrics["cos_es_vs_ref"]["mean"])
    if sel_score >= full_score:
        winner_src = text_int8_sel
        winner_label = "C2_int8_selective"
    else:
        winner_src = text_int8_full
        winner_label = "C1_int8_full"
    default_int8 = bundle_dir / "text_model_pruned_int8.onnx"
    shutil.copy2(winner_src, default_int8)
    print(f"[winner] {winner_label} copied to {default_int8.name}")

    # Manifest & full SHA-256 report
    bundle_files = [
        pruned_tok_path,
        default_int8,
        text_int8_full,
        text_int8_sel,
        text_fp16,
    ]
    artifacts = [
        {
            "file": p.name,
            "size_bytes": p.stat().st_size,
            "size_mib": round(p.stat().st_size / 1_048_576.0, 2),
            "sha256": sha256_file(p),
        }
        for p in bundle_files
    ]

    report = {
        "phase": "5A",
        "model_id": args.model_id,
        "vision_tower": "FROZEN (vision_model_fp16.onnx untouched — 0 re-indexing)",
        "dataset": {
            "train_count": len(train_rows),
            "val_count": len(val_rows),
            "train_unaccented_es_pct": round(unacc_tr_pct, 2),
            "val_unaccented_es_pct": round(unacc_va_pct, 2),
            "sources": {
                k: sum(1 for r in train_rows if r["source"] == k)
                for k in sorted({r["source"] for r in train_rows})
            },
        },
        "training": {
            "lora_r": args.lora_r,
            "lora_alpha": args.lora_alpha,
            "last_layers": args.last_layers,
            "epochs": args.epochs,
            "batch_size": args.batch_size,
            "lr": args.lr,
            "nce_weight": args.nce_weight,
            "anchor_weight": args.anchor_weight,
            "adapters_count": len(replaced),
            "elapsed_sec": round(time.time() - t_start, 1),
        },
        "pruning": prune_stats,
        "base_frozen_256k": base_metrics,
        "checkpoint_a_fp32_256k": ckpt_a_metrics,
        "checkpoint_b_fp32_pruned": ckpt_b_metrics,
        "checkpoint_c1_int8_full": ckpt_c1_metrics,
        "checkpoint_c2_int8_selective": ckpt_c2_metrics,
        "checkpoint_c3_fp16": ckpt_c3_metrics,
        "int8_winner": winner_label,
        "excluded_node_count": len(nodes_to_exclude),
        "artifacts": artifacts,
    }
    (bundle_dir / "phase5a_report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")

    # Draft candidate manifest (NOT uploaded to R2)
    cand_manifest = {
        "schema_version": 1,
        "release_id": "fovea-phase5a-candidate",
        "base_url": "https://models.usefovea.app",
        "notes": "CANDIDATE ONLY — validate locally on golden_semantic_v2 before publishing to R2. Vision model untouched.",
        "artifacts": [
            {
                "id": "text_model",
                "filename": default_int8.name,
                "relative_url": default_int8.name,
                "size_bytes": default_int8.stat().st_size,
                "sha256": sha256_file(default_int8),
                "required": True,
                "role": f"Distilled EN/ES text encoder ({winner_label})",
            },
            {
                "id": "tokenizer",
                "filename": pruned_tok_path.name,
                "relative_url": pruned_tok_path.name,
                "size_bytes": pruned_tok_path.stat().st_size,
                "sha256": sha256_file(pruned_tok_path),
                "required": True,
                "role": f"Spanish-preserving BPE tokenizer ({prune_stats['pruned_vocab']} tokens)",
            },
        ],
    }
    (bundle_dir / "models_phase5a_candidate.json").write_text(
        json.dumps(cand_manifest, indent=2, ensure_ascii=False), encoding="utf-8"
    )
    print(f"[DONE] Phase 5A release bundle ready in {bundle_dir}")


def main() -> None:
    ap = argparse.ArgumentParser(description="Fovea Phase 5A — SigLIP 2 ES text distillation (vision frozen)")
    ap.add_argument("--model-id", default="google/siglip2-base-patch16-256")
    ap.add_argument("--mt-model", default="Helsinki-NLP/opus-mt-en-es")
    ap.add_argument("--work-dir", default="/content/work_phase5a")
    ap.add_argument("--bundle-dir", default="/content/drive/MyDrive/MemexFoundry/phase5a/release_bundle")
    ap.add_argument("--desktop-train", type=int, default=25000)
    ap.add_argument("--desktop-val", type=int, default=400)
    ap.add_argument("--gatitos-max", type=int, default=4000)
    ap.add_argument("--smolsent-max", type=int, default=1000)
    ap.add_argument("--tatoeba-max", type=int, default=15000)
    ap.add_argument("--coco-train", type=int, default=50000)
    ap.add_argument("--coco-val", type=int, default=600)
    ap.add_argument("--mt-batch-size", type=int, default=256)
    ap.add_argument("--base-fill", type=int, default=56000)
    ap.add_argument("--target-vocab", type=int, default=62000)
    ap.add_argument("--last-layers", type=int, default=8)
    ap.add_argument("--lora-r", type=int, default=16)
    ap.add_argument("--lora-alpha", type=float, default=32.0)
    ap.add_argument("--lora-dropout", type=float, default=0.05)
    ap.add_argument("--epochs", type=int, default=3)
    ap.add_argument("--batch-size", type=int, default=512)
    ap.add_argument("--lr", type=float, default=2e-4)
    ap.add_argument("--nce-weight", type=float, default=0.5)
    ap.add_argument("--anchor-weight", type=float, default=2.5)
    ap.add_argument("--opset", type=int, default=17)
    ap.add_argument("--seed", type=int, default=42)
    ap.add_argument("--rebuild-data", action="store_true")
    ap.add_argument("--cpu", action="store_true")
    ap.add_argument("--dry-run-local", action="store_true")
    args = ap.parse_args()

    if args.dry_run_local:
        run_dry_run_local(args)
    else:
        run_distill(args)


if __name__ == "__main__":
    main()
