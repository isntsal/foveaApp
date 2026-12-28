use crate::InferenceError;
use crate::env::{build_cpu_session, build_directml_session};
use crate::preprocess::{SIGLIP_IMAGE_SIZE, l2_normalize, preprocess_siglip_image};
use half::f16;
use image::DynamicImage;
use memex_types::{EMBEDDING_DIM, ModelSessionMeta};
use ort::session::Session;
use ort::value::{Tensor, TensorElementType, TensorRef};
use std::path::Path;
use tokenizers::{EncodeOptions, Tokenizer};

const SIGLIP_TEXT_MAX_LEN: usize = 64;

fn pick_pooled_output(session: &Session) -> Result<(String, TensorElementType), InferenceError> {
    let outputs = session.outputs();
    if outputs.is_empty() {
        return Err(InferenceError::Contract("model exposes no outputs".into()));
    }

    let is_pooled_2d = |shape: Option<&ort::value::Shape>| -> bool {
        match shape {
            Some(s) if s.len() == 2 => {
                let d1 = s[1];
                d1 == EMBEDDING_DIM as i64 || d1 == -1
            }
            _ => false,
        }
    };

    let preferred = outputs
        .iter()
        .find(|o| {
            let n = o.name().to_ascii_lowercase();
            (n.contains("pooler") || n.contains("embed") || n.contains("features"))
                && is_pooled_2d(o.dtype().tensor_shape())
        })
        .or_else(|| {
            outputs
                .iter()
                .find(|o| is_pooled_2d(o.dtype().tensor_shape()))
        })
        .ok_or_else(|| {
            let desc: Vec<String> = outputs
                .iter()
                .map(|o| format!("{}:{:?}", o.name(), o.dtype().tensor_shape()))
                .collect();
            InferenceError::Contract(format!(
                "no 2D [batch, {EMBEDDING_DIM}] pooled output found in {:?}",
                desc
            ))
        })?;

    let dtype = preferred.dtype().tensor_type().ok_or_else(|| {
        InferenceError::Contract(format!("output {} is not a tensor", preferred.name()))
    })?;
    Ok((preferred.name().to_string(), dtype))
}

fn extract_unit_embedding(
    value: &ort::value::DynValue,
    is_f16: bool,
) -> Result<[f32; EMBEDDING_DIM], InferenceError> {
    let mut out = [0.0f32; EMBEDDING_DIM];
    if is_f16 {
        let (_shape, data) = value.try_extract_tensor::<f16>()?;
        if data.len() != EMBEDDING_DIM {
            return Err(InferenceError::Contract(format!(
                "expected {EMBEDDING_DIM} f16 embedding floats, got {}",
                data.len()
            )));
        }
        for (dst, &src) in out.iter_mut().zip(data.iter()) {
            *dst = src.to_f32();
        }
    } else {
        let (_shape, data) = value.try_extract_tensor::<f32>()?;
        if data.len() != EMBEDDING_DIM {
            return Err(InferenceError::Contract(format!(
                "expected {EMBEDDING_DIM} f32 embedding floats, got {}",
                data.len()
            )));
        }
        out.copy_from_slice(data);
    }

    if out.iter().any(|v| !v.is_finite()) {
        return Err(InferenceError::Contract(
            "embedding contains NaN or Inf values".into(),
        ));
    }
    l2_normalize(&mut out);
    Ok(out)
}

pub struct SiglipTextEncoder {
    session: Session,
    tokenizer: Tokenizer,
    input_name: String,
    output_name: String,
    input_dtype: TensorElementType,
    output_dtype: TensorElementType,
    eos_id: i64,
    pad_id: i64,
    bos_id: Option<i64>,
}

impl SiglipTextEncoder {
    pub fn load(
        model_path: &Path,
        tokenizer_path: &Path,
        intra_threads: usize,
    ) -> Result<Self, InferenceError> {
        let session = build_cpu_session(model_path, intra_threads)?;
        let tokenizer = tokenizers::from_file(tokenizer_path)
            .map_err(|e| InferenceError::Tokenizer(e.to_string()))?;

        let input = session
            .inputs()
            .first()
            .ok_or_else(|| InferenceError::Contract("text model exposes no inputs".into()))?;
        let input_name = input.name().to_string();
        let input_dtype = input.dtype().tensor_type().ok_or_else(|| {
            InferenceError::Contract(format!("text input {input_name} is not a tensor"))
        })?;
        let (output_name, output_dtype) = pick_pooled_output(&session)?;

        let eos_id = tokenizer.token_to_id("<eos>").unwrap_or(1) as i64;
        let pad_id = tokenizer.token_to_id("<pad>").unwrap_or(0) as i64;
        let bos_id = tokenizer.token_to_id("<bos>").map(|v| v as i64);

        Ok(Self {
            session,
            tokenizer,
            input_name,
            output_name,
            input_dtype,
            output_dtype,
            eos_id,
            pad_id,
            bos_id,
        })
    }

    pub fn meta(&self) -> ModelSessionMeta {
        ModelSessionMeta {
            input_name: self.input_name.clone(),
            input_dtype: format!("{:?}", self.input_dtype),
            output_name: self.output_name.clone(),
            output_dtype: format!("{:?}", self.output_dtype),
        }
    }

    fn count_query_tokens(&self, trimmed_lower: &str) -> u32 {
        let core = trimmed_lower
            .strip_prefix("this is a photo of ")
            .or_else(|| trimmed_lower.strip_prefix("a photo of "))
            .unwrap_or(trimmed_lower)
            .trim()
            .trim_end_matches('.');
        if core.is_empty() {
            return 0;
        }
        let mut opts = EncodeOptions::default();
        opts.add_special_tokens = false;
        let Ok(enc) = self.tokenizer.encode(format!(" {core}"), &opts).wait() else {
            return 0;
        };
        let Some(first) = enc.first() else {
            return 0;
        };
        first
            .ids()
            .iter()
            .map(|&id| id as i64)
            .filter(|&id| id != self.pad_id && id != self.eos_id && Some(id) != self.bos_id)
            .count() as u32
    }

    pub fn encode_with_stats(
        &mut self,
        query: &str,
    ) -> Result<([f32; EMBEDDING_DIM], u32), InferenceError> {
        let trimmed = query.trim().to_lowercase();
        let query_tokens = self.count_query_tokens(&trimmed);
        // SigLIP 2 text tower was trained with the canonical "this is a photo of {}." prompt
        // template, which substantially improves short zero-shot visual queries in EN & ES.
        let prompt =
            if trimmed.starts_with("this is a photo of ") || trimmed.starts_with("a photo of ") {
                trimmed
            } else {
                format!("this is a photo of {trimmed}.")
            };
        let mut opts = EncodeOptions::default();
        opts.add_special_tokens = false;
        let enc = self
            .tokenizer
            .encode(prompt, &opts)
            .wait()
            .map_err(|e| InferenceError::Tokenizer(e.to_string()))?;

        let first = enc
            .first()
            .ok_or_else(|| InferenceError::Tokenizer("tokenizer returned empty batch".into()))?;
        let mut ids: Vec<i64> = first
            .ids()
            .iter()
            .map(|&id| id as i64)
            .filter(|&id| id != self.pad_id && id != self.eos_id && Some(id) != self.bos_id)
            .collect();
        ids.truncate(SIGLIP_TEXT_MAX_LEN - 1);
        ids.push(self.eos_id);
        ids.resize(SIGLIP_TEXT_MAX_LEN, self.pad_id);

        let tensor = TensorRef::from_array_view(([1usize, SIGLIP_TEXT_MAX_LEN], ids.as_slice()))?;
        let outputs = self
            .session
            .run(ort::inputs![self.input_name.as_str() => tensor])?;
        let val = outputs.get(self.output_name.as_str()).ok_or_else(|| {
            InferenceError::Contract(format!("missing output {}", self.output_name))
        })?;
        let emb = extract_unit_embedding(val, self.output_dtype == TensorElementType::Float16)?;
        Ok((emb, query_tokens))
    }

    pub fn encode(&mut self, query: &str) -> Result<[f32; EMBEDDING_DIM], InferenceError> {
        Ok(self.encode_with_stats(query)?.0)
    }
}

pub struct SiglipVisionEncoder {
    session: Session,
    input_name: String,
    output_name: String,
    input_dtype: TensorElementType,
    output_dtype: TensorElementType,
}

impl SiglipVisionEncoder {
    pub fn load(model_path: &Path) -> Result<Self, InferenceError> {
        let session = build_directml_session(model_path, 4)?;
        let input = session
            .inputs()
            .first()
            .ok_or_else(|| InferenceError::Contract("vision model exposes no inputs".into()))?;
        let input_name = input.name().to_string();
        let input_dtype = input.dtype().tensor_type().ok_or_else(|| {
            InferenceError::Contract(format!("vision input {input_name} is not a tensor"))
        })?;
        let (output_name, output_dtype) = pick_pooled_output(&session)?;

        Ok(Self {
            session,
            input_name,
            output_name,
            input_dtype,
            output_dtype,
        })
    }

    pub fn meta(&self) -> ModelSessionMeta {
        ModelSessionMeta {
            input_name: self.input_name.clone(),
            input_dtype: format!("{:?}", self.input_dtype),
            output_name: self.output_name.clone(),
            output_dtype: format!("{:?}", self.output_dtype),
        }
    }

    pub fn encode_image(
        &mut self,
        img: &DynamicImage,
    ) -> Result<[f32; EMBEDDING_DIM], InferenceError> {
        let pixels = preprocess_siglip_image(img);
        self.encode_preprocessed(pixels)
    }

    pub fn encode_preprocessed(
        &mut self,
        pixels_nchw: Vec<f32>,
    ) -> Result<[f32; EMBEDDING_DIM], InferenceError> {
        let s = SIGLIP_IMAGE_SIZE as usize;
        let out_is_f16 = self.output_dtype == TensorElementType::Float16;
        let outputs = if self.input_dtype == TensorElementType::Float16 {
            let f16_pixels: Vec<f16> = pixels_nchw.into_iter().map(f16::from_f32).collect();
            let tensor = Tensor::from_array(([1usize, 3, s, s], f16_pixels))?;
            self.session
                .run(ort::inputs![self.input_name.as_str() => tensor])?
        } else {
            let tensor = Tensor::from_array(([1usize, 3, s, s], pixels_nchw))?;
            self.session
                .run(ort::inputs![self.input_name.as_str() => tensor])?
        };
        let val = outputs.get(self.output_name.as_str()).ok_or_else(|| {
            InferenceError::Contract(format!("missing output {}", self.output_name))
        })?;
        extract_unit_embedding(val, out_is_f16)
    }

    pub fn encode_path(&mut self, path: &Path) -> Result<[f32; EMBEDDING_DIM], InferenceError> {
        let img = image::open(path)?;
        self.encode_image(&img)
    }
}
