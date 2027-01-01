use anyhow::{anyhow, Result};
use image::{imageops::FilterType, RgbImage};
use lru::LruCache;
use ndarray::Array4;
use ort::environment::Environment;
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::Tensor;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use crate::config::{app_dir, SourceLang};

#[derive(Debug, Clone, Copy)]
pub struct TextBox {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl TextBox {
    pub fn width(self) -> u32 {
        self.right.saturating_sub(self.left)
    }

    pub fn height(self) -> u32 {
        self.bottom.saturating_sub(self.top)
    }
}

#[derive(Debug, Clone)]
pub struct OcrLine {
    pub rect: TextBox,
    pub text: String,
    #[allow(dead_code)]
    pub score: f32,
}

pub struct OcrEngine {
    _env: Environment,
    det: Session,
    rec: Session,
    chars: Vec<char>,
    pub lang: SourceLang,
    pub backend: String,
    rec_cache: LruCache<u64, (String, f32)>,
}

fn find_models_dir() -> PathBuf {
    let exe_models = app_dir().join("models");
    if exe_models.join("det.onnx").is_file() {
        return exe_models;
    }
    let cwd_models = PathBuf::from("models");
    if cwd_models.join("det.onnx").is_file() {
        return cwd_models;
    }
    // Development fallback when running from target/release/
    if let Some(parent) = app_dir().parent().and_then(|p| p.parent()) {
        let repo_models = parent.join("models");
        if repo_models.join("det.onnx").is_file() {
            return repo_models;
        }
    }
    exe_models
}

fn rec_model_filename(lang: SourceLang) -> &'static str {
    match lang {
        SourceLang::Chinese => "zh.onnx",
        SourceLang::Japanese => "ja.onnx",
        SourceLang::English => "en.onnx",
        SourceLang::Auto => "auto.onnx",
    }
}

fn build_session(
    env: &Environment,
    model_path: &Path,
    use_dml: bool,
    device_id: i32,
) -> Result<(Session, bool)> {
    if use_dml {
        let dml = ort::ep::DirectML::default().with_device_id(device_id);
        let attempt = (|| -> Result<Session> {
            let b = Session::builder(env).map_err(|e| anyhow!("{e}"))?;
            let b = b
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .map_err(|e| anyhow!("{e}"))?;
            let mut b = b
                .with_execution_providers([dml.build()])
                .map_err(|e| anyhow!("{e}"))?;
            b.commit_from_file(model_path).map_err(|e| anyhow!("{e}"))
        })();
        if let Ok(sess) = attempt {
            return Ok((sess, true));
        }
    }
    let sess = Session::builder(env)
        .map_err(|e| anyhow!("{e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| anyhow!("{e}"))?
        .with_intra_threads(4)
        .map_err(|e| anyhow!("{e}"))?
        .commit_from_file(model_path)
        .map_err(|e| anyhow!("Không nạp được model ONNX {}: {e}", model_path.display()))?;
    Ok((sess, false))
}

fn load_character_dict(rec: &Session) -> Result<Vec<char>> {
    let meta = rec.metadata()?;
    let raw = meta
        .custom("character")
        .ok_or_else(|| anyhow!("Model rec không có metadata 'character'"))?;
    let mut chars = Vec::with_capacity(raw.lines().count() + 2);
    // Index 0 is always CTC blank token
    chars.push('\0');
    for line in raw.lines() {
        if let Some(ch) = line.chars().next() {
            chars.push(ch);
        } else {
            chars.push(' ');
        }
    }
    // Space token at the end for PP-OCRv3/v4 convention
    chars.push(' ');
    Ok(chars)
}

fn crop_hash(img: &RgbImage) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    img.width().hash(&mut hasher);
    img.height().hash(&mut hasher);
    img.as_raw().hash(&mut hasher);
    hasher.finish()
}

pub fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

pub fn valid_text(text: &str, lang: SourceLang) -> bool {
    let han = has_cjk(text);
    let kana = text
        .chars()
        .any(|c| ('\u{3041}'..='\u{30ff}').contains(&c) || ('\u{ff66}'..='\u{ff9f}').contains(&c));
    let latin = text.chars().any(|c| c.is_ascii_alphabetic());
    match lang {
        SourceLang::English => latin,
        SourceLang::Japanese => han || kana,
        SourceLang::Chinese => han,
        SourceLang::Auto => han || kana || latin,
    }
}

impl OcrEngine {
    pub fn load(lang: SourceLang, try_directml: bool) -> Result<Self> {
        let dir = find_models_dir();
        let det_path = dir.join("det.onnx");
        let rec_path = dir.join(rec_model_filename(lang));
        if !det_path.is_file() {
            return Err(anyhow!(
                "Thiếu file model detector: {} (đặt det.onnx + zh.onnx/ja.onnx/en.onnx/auto.onnx vào thư mục models/)",
                det_path.display()
            ));
        }
        if !rec_path.is_file() {
            return Err(anyhow!(
                "Thiếu file model recognizer: {}",
                rec_path.display()
            ));
        }

        let device_id: i32 = std::env::var("NOX_GPU")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        let env = ort::init()
            .with_name("nox-screen-translator")
            .build()
            .map_err(|e| anyhow!("{e}"))?;
        let (det, det_dml) = build_session(&env, &det_path, try_directml, device_id)?;
        let (rec, rec_dml) = build_session(&env, &rec_path, try_directml, device_id)?;
        let chars = load_character_dict(&rec)?;
        let backend = match (det_dml, rec_dml) {
            (true, true) => format!("DirectML GPU #{device_id}"),
            (true, false) | (false, true) => format!("DirectML #{device_id} + CPU"),
            (false, false) => "CPU".to_string(),
        };
        let cap = NonZeroUsize::new(1600).expect("non-zero");
        Ok(Self {
            _env: env,
            det,
            rec,
            chars,
            lang,
            backend,
            rec_cache: LruCache::new(cap),
        })
    }

    pub fn recognize(&mut self, img: &RgbImage, is_subtitle: bool) -> Result<Vec<OcrLine>> {
        let mut boxes = self.detect_boxes(img)?;
        if boxes.is_empty() {
            // Fallback for tightly cropped single subtitle strip
            if is_subtitle && img.height() <= 220 {
                boxes.push(TextBox {
                    left: 0,
                    top: 0,
                    right: img.width(),
                    bottom: img.height(),
                });
            } else {
                return Ok(Vec::new());
            }
        }

        // Sort top-to-bottom, left-to-right
        boxes.sort_by_key(|b| ((b.top / 16), b.left));

        let mut lines = Vec::new();
        for rect in boxes {
            if rect.width() < 8 || rect.height() < 8 {
                continue;
            }
            let crop = image::imageops::crop_imm(
                img,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
            )
            .to_image();
            let (text, score) = self.recognize_crop(&crop)?;
            let clean = text.trim().to_string();
            if !clean.is_empty() && score >= 0.48 && valid_text(&clean, self.lang) {
                lines.push(OcrLine {
                    rect,
                    text: clean,
                    score,
                });
            }
        }

        Ok(lines)
    }

    fn detect_boxes(&mut self, img: &RgbImage) -> Result<Vec<TextBox>> {
        let (orig_w, orig_h) = (img.width(), img.height());
        if orig_w < 8 || orig_h < 8 {
            return Ok(Vec::new());
        }

        // Resize longest side <= 960, dimensions multiples of 32
        let max_side = 960.0f32;
        let scale = (max_side / (orig_w.max(orig_h) as f32)).min(1.0);
        let det_w = (((orig_w as f32 * scale) / 32.0).round() as u32 * 32).max(32);
        let det_h = (((orig_h as f32 * scale) / 32.0).round() as u32 * 32).max(32);

        let resized = if det_w == orig_w && det_h == orig_h {
            img.clone()
        } else {
            image::imageops::resize(img, det_w, det_h, FilterType::Triangle)
        };

        // ImageNet normalization (BGR order matches PaddleOCR PP-OCRv3/v4 det)
        let mean = [0.485f32, 0.456, 0.406];
        let std = [0.229f32, 0.224, 0.225];
        let mut input = Array4::<f32>::zeros((1, 3, det_h as usize, det_w as usize));
        for (x, y, p) in resized.enumerate_pixels() {
            let b = p[2] as f32 / 255.0;
            let g = p[1] as f32 / 255.0;
            let r = p[0] as f32 / 255.0;
            input[[0, 0, y as usize, x as usize]] = (b - mean[0]) / std[0];
            input[[0, 1, y as usize, x as usize]] = (g - mean[1]) / std[1];
            input[[0, 2, y as usize, x as usize]] = (r - mean[2]) / std[2];
        }

        let tensor = Tensor::from_array(input)?;
        let outputs = self.det.run(ort::inputs!["x" => tensor])?;
        let (_, slice) = outputs[0].try_extract_tensor::<f32>()?;

        let dw = det_w as usize;
        let dh = det_h as usize;
        let thresh = 0.30f32;
        let mut visited = vec![false; dw * dh];
        let mut queue = VecDeque::new();
        let mut boxes = Vec::new();

        let sx = orig_w as f32 / dw as f32;
        let sy = orig_h as f32 / dh as f32;

        for y in 0..dh {
            for x in 0..dw {
                let idx = y * dw + x;
                if visited[idx] || slice[idx] < thresh {
                    continue;
                }
                visited[idx] = true;
                queue.clear();
                queue.push_back((x, y));

                let (mut min_x, mut max_x) = (x, x);
                let (mut min_y, mut max_y) = (y, y);
                let mut area = 0usize;
                let mut score_sum = 0.0f32;

                while let Some((cx, cy)) = queue.pop_front() {
                    let cidx = cy * dw + cx;
                    area += 1;
                    score_sum += slice[cidx];
                    min_x = min_x.min(cx);
                    max_x = max_x.max(cx);
                    min_y = min_y.min(cy);
                    max_y = max_y.max(cy);

                    let neighbors = [
                        (cx.wrapping_sub(1), cy),
                        (cx + 1, cy),
                        (cx, cy.wrapping_sub(1)),
                        (cx, cy + 1),
                    ];
                    for (nx, ny) in neighbors {
                        if nx < dw && ny < dh {
                            let nidx = ny * dw + nx;
                            if !visited[nidx] && slice[nidx] >= thresh {
                                visited[nidx] = true;
                                queue.push_back((nx, ny));
                            }
                        }
                    }
                }

                if area < 18 {
                    continue;
                }
                let mean_score = score_sum / area as f32;
                if mean_score < 0.50 {
                    continue;
                }

                // Slight unclip padding around DB shrink box
                let bh = (max_y - min_y + 1) as f32;
                let pad_y = (bh * 0.35).max(3.0);
                let pad_x = (bh * 0.45).max(4.0);

                let left = (((min_x as f32 - pad_x) * sx).max(0.0)) as u32;
                let top = (((min_y as f32 - pad_y) * sy).max(0.0)) as u32;
                let right = (((max_x as f32 + pad_x) * sx).min(orig_w as f32)) as u32;
                let bottom = (((max_y as f32 + pad_y) * sy).min(orig_h as f32)) as u32;
                if right > left + 6 && bottom > top + 6 {
                    boxes.push(TextBox {
                        left,
                        top,
                        right,
                        bottom,
                    });
                }
            }
        }
        Ok(boxes)
    }

    fn recognize_crop(&mut self, crop: &RgbImage) -> Result<(String, f32)> {
        let key = crop_hash(crop);
        if let Some(hit) = self.rec_cache.get(&key) {
            return Ok(hit.clone());
        }

        let target_h = 48u32;
        let ratio = crop.width() as f32 / crop.height().max(1) as f32;
        let target_w = ((target_h as f32 * ratio).ceil() as u32).clamp(16, 1280);
        let resized = image::imageops::resize(crop, target_w, target_h, FilterType::Triangle);

        let mut input = Array4::<f32>::zeros((1, 3, target_h as usize, target_w as usize));
        for (x, y, p) in resized.enumerate_pixels() {
            // Normalize to [-1, 1] (BGR order)
            input[[0, 0, y as usize, x as usize]] = (p[2] as f32 / 255.0 - 0.5) / 0.5;
            input[[0, 1, y as usize, x as usize]] = (p[1] as f32 / 255.0 - 0.5) / 0.5;
            input[[0, 2, y as usize, x as usize]] = (p[0] as f32 / 255.0 - 0.5) / 0.5;
        }

        let tensor = Tensor::from_array(input)?;
        let outputs = self.rec.run(ort::inputs!["x" => tensor])?;
        let (shape, slice) = outputs[0].try_extract_tensor::<f32>()?;
        if shape.len() != 3 {
            return Err(anyhow!("Unexpected rec output shape: {:?}", shape));
        }
        let seq_len = shape[1] as usize;
        let num_cls = shape[2] as usize;

        let mut text = String::new();
        let mut prev_idx: Option<usize> = None;
        let mut score_sum = 0.0f32;
        let mut score_cnt = 0usize;

        for t in 0..seq_len {
            let row = &slice[t * num_cls..(t + 1) * num_cls];
            let (mut best_i, mut best_v) = (0usize, f32::NEG_INFINITY);
            for (i, &v) in row.iter().enumerate() {
                if v > best_v {
                    best_v = v;
                    best_i = i;
                }
            }
            if best_i != 0 && Some(best_i) != prev_idx {
                if let Some(&ch) = self.chars.get(best_i) {
                    if ch != '\0' {
                        text.push(ch);
                        score_sum += best_v;
                        score_cnt += 1;
                    }
                }
            }
            prev_idx = Some(best_i);
        }

        let score = if score_cnt > 0 {
            score_sum / score_cnt as f32
        } else {
            0.0
        };
        let res = (text, score);
        self.rec_cache.put(key, res.clone());
        Ok(res)
    }
}
