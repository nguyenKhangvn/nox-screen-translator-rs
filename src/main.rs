mod capture;
mod config;
mod glossary;
mod ocr;
mod overlay;
mod translator;

use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::capture::{capture_rect, find_nox_window, frame_signature, frames_similar, ScreenRect};
use crate::config::{app_dir, load_config, save_config, AppConfig, SourceLang, TranslateMode};
use crate::glossary::Glossary;
use crate::ocr::OcrEngine;
use crate::overlay::{OverlayItem, OverlayWindow};
use crate::translator::Translator;

enum WorkerMsg {
    RunOnce {
        version: u64,
        lang: SourceLang,
        mode: TranslateMode,
    },
    StartAuto {
        version: u64,
        lang: SourceLang,
        mode: TranslateMode,
        eco: bool,
    },
    Stop,
    TranslateText {
        text: String,
        lang: SourceLang,
    },
}

enum UiEvent {
    Status(String),
    Backend(String),
    Translated {
        src: String,
        vi: String,
        elapsed_ms: u128,
        rect: ScreenRect,
        items: Vec<OverlayItem>,
        is_subtitle: bool,
    },
    ClearOverlay,
}

struct TranslatorApp {
    cfg: AppConfig,
    input_text: String,
    translated_text: String,
    status: String,
    backend_info: String,
    auto_running: bool,
    version: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    tx: Sender<WorkerMsg>,
    rx: Receiver<UiEvent>,
    overlay: Option<OverlayWindow>,
}

impl TranslatorApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = load_config();
        let glossary = Glossary::load_from_file(&app_dir().join("glossary.json"));
        let (tx, wrx) = unbounded::<WorkerMsg>();
        let (utx, rx) = unbounded::<UiEvent>();
        let version = Arc::new(AtomicU64::new(0));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let worker_ver = Arc::clone(&version);
        let worker_stop = Arc::clone(&stop_flag);

        thread::spawn(move || {
            let mut tr = match Translator::new(glossary) {
                Ok(t) => t,
                Err(e) => {
                    let _ = utx.send(UiEvent::Status(format!("Lỗi khởi tạo bộ dịch: {e}")));
                    return;
                }
            };
            let mut ocr: Option<OcrEngine> = None;

            let ensure_ocr = |ocr: &mut Option<OcrEngine>, lang: SourceLang| -> anyhow::Result<()> {
                let need_reload = match ocr {
                    Some(engine) => engine.lang != lang,
                    None => true,
                };
                if need_reload {
                    let _ = utx.send(UiEvent::Status(format!("Đang nạp ONNX OCR ({})…", lang.label())));
                    let engine = OcrEngine::load(lang, true)?;
                    let _ = utx.send(UiEvent::Backend(format!("OCR: {}", engine.backend)));
                    *ocr = Some(engine);
                }
                Ok(())
            };

            let run_frame = |ocr: &mut Option<OcrEngine>,
                             tr: &mut Translator,
                             lang: SourceLang,
                             mode: TranslateMode,
                             last_sig: &mut Option<Vec<i16>>,
                             last_zh: &mut String,
                             skip_same: bool|
             -> anyhow::Result<bool> {
                let nox_rect = find_nox_window()
                    .ok_or_else(|| anyhow::anyhow!("Không thấy cửa sổ NoxPlayer (đảm bảo Nox đang mở)"))?;
                let is_subtitle = mode == TranslateMode::VideoSubtitle;
                let scan_rect = if is_subtitle {
                    nox_rect.subtitle_band()
                } else {
                    nox_rect
                };
                let img = capture_rect(scan_rect)
                    .ok_or_else(|| anyhow::anyhow!("Không chụp được màn hình NoxPlayer"))?;

                if skip_same {
                    let sig = frame_signature(&img);
                    if let Some(prev) = last_sig.as_ref() {
                        if frames_similar(&sig, prev) {
                            return Ok(false);
                        }
                    }
                    *last_sig = Some(sig);
                }

                let t0 = Instant::now();
                ensure_ocr(ocr, lang)?;
                let lines = ocr.as_mut().unwrap().recognize(&img, is_subtitle)?;
                if lines.is_empty() {
                    if !skip_same {
                        let _ = utx.send(UiEvent::Status(
                            "Không nhận diện được chữ trong vùng quét.".to_string(),
                        ));
                    }
                    let _ = utx.send(UiEvent::ClearOverlay);
                    return Ok(false);
                }

                let combined_zh = lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join(if is_subtitle { " " } else { "\n" });

                if skip_same && combined_zh == *last_zh {
                    return Ok(false);
                }
                *last_zh = combined_zh.clone();

                let mut items = Vec::with_capacity(lines.len());
                let mut vi_lines = Vec::with_capacity(lines.len());
                for line in lines {
                    let vi = tr.translate(&line.text, lang)?;
                    vi_lines.push(vi.clone());
                    items.push(OverlayItem {
                        rect: line.rect,
                        text: vi,
                    });
                }

                let vi_full = vi_lines.join(if is_subtitle { " " } else { "\n" });
                let _ = utx.send(UiEvent::Translated {
                    src: combined_zh,
                    vi: vi_full,
                    elapsed_ms: t0.elapsed().as_millis(),
                    rect: scan_rect,
                    items,
                    is_subtitle,
                });
                Ok(true)
            };

            while let Ok(msg) = wrx.recv() {
                match msg {
                    WorkerMsg::Stop => {
                        let _ = utx.send(UiEvent::ClearOverlay);
                        let _ = utx.send(UiEvent::Status("Đã dừng tự dịch.".to_string()));
                    }
                    WorkerMsg::TranslateText { text, lang } => {
                        let t0 = Instant::now();
                        match tr.translate(&text, lang) {
                            Ok(vi) => {
                                let _ = utx.send(UiEvent::Translated {
                                    src: text,
                                    vi,
                                    elapsed_ms: t0.elapsed().as_millis(),
                                    rect: ScreenRect {
                                        left: 0,
                                        top: 0,
                                        right: 0,
                                        bottom: 0,
                                    },
                                    items: Vec::new(),
                                    is_subtitle: true,
                                });
                            }
                            Err(e) => {
                                let _ = utx.send(UiEvent::Status(format!("Lỗi dịch: {e}")));
                            }
                        }
                    }
                    WorkerMsg::RunOnce {
                        version: v,
                        lang,
                        mode,
                    } => {
                        if worker_ver.load(Ordering::SeqCst) != v {
                            continue;
                        }
                        let mut sig = None;
                        let mut zh = String::new();
                        if let Err(e) = run_frame(&mut ocr, &mut tr, lang, mode, &mut sig, &mut zh, false) {
                            let _ = utx.send(UiEvent::Status(format!("Lỗi: {e}")));
                        }
                    }
                    WorkerMsg::StartAuto {
                        version: v,
                        lang,
                        mode,
                        eco,
                    } => {
                        let mut last_sig = None;
                        let mut last_zh = String::new();
                        let interval = Duration::from_millis(if eco { 260 } else { 110 });
                        let _ = utx.send(UiEvent::Status("Đang theo dõi màn hình Nox…".to_string()));
                        while !worker_stop.load(Ordering::SeqCst)
                            && worker_ver.load(Ordering::SeqCst) == v
                        {
                            if let Err(e) = run_frame(
                                &mut ocr,
                                &mut tr,
                                lang,
                                mode,
                                &mut last_sig,
                                &mut last_zh,
                                true,
                            ) {
                                let _ = utx.send(UiEvent::ClearOverlay);
                                let _ = utx.send(UiEvent::Status(format!("Tạm dừng: {e}")));
                                thread::sleep(Duration::from_millis(700));
                                continue;
                            }
                            thread::sleep(interval);
                        }
                        let _ = utx.send(UiEvent::ClearOverlay);
                    }
                }
            }
        });

        let overlay = OverlayWindow::new().ok();

        Self {
            cfg,
            input_text: String::new(),
            translated_text: String::new(),
            status: "Sẵn sàng (Rust + ONNX DirectML + Win32 Overlay)".to_string(),
            backend_info: "OCR: chưa nạp (bấm Dịch để nạp tự động)".to_string(),
            auto_running: false,
            version,
            stop_flag,
            tx,
            rx,
            overlay,
        }
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                UiEvent::Status(msg) => self.status = msg,
                UiEvent::Backend(info) => self.backend_info = info,
                UiEvent::ClearOverlay => {
                    if let Some(ov) = self.overlay.as_mut() {
                        ov.hide();
                    }
                }
                UiEvent::Translated {
                    src,
                    vi,
                    elapsed_ms,
                    rect,
                    items,
                    is_subtitle,
                } => {
                    self.input_text = src;
                    self.translated_text = vi;
                    self.status = format!("OK {elapsed_ms} ms (khóa tên nhân vật)");
                    if !items.is_empty() && rect.width() > 0 {
                        if let Some(ov) = self.overlay.as_mut() {
                            ov.show(rect, &items, is_subtitle);
                        }
                    }
                }
            }
        }
    }

    fn stop_auto(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.version.fetch_add(1, Ordering::SeqCst);
        self.auto_running = false;
        if let Some(ov) = self.overlay.as_mut() {
            ov.hide();
        }
        let _ = self.tx.send(WorkerMsg::Stop);
    }
}

impl eframe::App for TranslatorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();
        if self.auto_running {
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Nox Screen Translator (Rust v0.2)");
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label("Ngôn ngữ:");
                egui::ComboBox::from_id_salt("source_lang")
                    .selected_text(self.cfg.lang.label())
                    .show_ui(ui, |ui| {
                        for lang in SourceLang::ALL {
                            if ui
                                .selectable_value(&mut self.cfg.lang, lang, lang.label())
                                .changed()
                            {
                                save_config(&self.cfg);
                            }
                        }
                    });
                if ui.checkbox(&mut self.cfg.eco, "Tiết kiệm CPU").changed() {
                    save_config(&self.cfg);
                }
            });

            ui.horizontal(|ui| {
                if ui
                    .selectable_label(
                        self.cfg.mode == TranslateMode::NovelPage,
                        "Truyện • toàn trang",
                    )
                    .clicked()
                {
                    self.cfg.mode = TranslateMode::NovelPage;
                    save_config(&self.cfg);
                }
                if ui
                    .selectable_label(
                        self.cfg.mode == TranslateMode::VideoSubtitle,
                        "Phụ đề • video",
                    )
                    .clicked()
                {
                    self.cfg.mode = TranslateMode::VideoSubtitle;
                    save_config(&self.cfg);
                }
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let auto_label = if self.auto_running {
                    "⏹ Dừng tự dịch"
                } else {
                    "▶ Bật tự dịch realtime"
                };
                if ui.button(auto_label).clicked() {
                    if self.auto_running {
                        self.stop_auto();
                    } else {
                        self.stop_flag.store(false, Ordering::SeqCst);
                        let v = self.version.fetch_add(1, Ordering::SeqCst) + 1;
                        self.auto_running = true;
                        let _ = self.tx.send(WorkerMsg::StartAuto {
                            version: v,
                            lang: self.cfg.lang,
                            mode: self.cfg.mode,
                            eco: self.cfg.eco,
                        });
                    }
                }
                if ui.button("📖 Dịch một lần").clicked() {
                    let v = self.version.fetch_add(1, Ordering::SeqCst) + 1;
                    self.auto_running = false;
                    let _ = self.tx.send(WorkerMsg::RunOnce {
                        version: v,
                        lang: self.cfg.lang,
                        mode: self.cfg.mode,
                    });
                }
                if ui.button("Ẩn overlay").clicked() {
                    self.stop_auto();
                }
            });

            ui.separator();
            ui.colored_label(egui::Color32::from_rgb(165, 223, 222), &self.backend_info);
            ui.colored_label(egui::Color32::from_rgb(255, 209, 122), &self.status);
            ui.add_space(4.0);

            ui.label("Chữ gốc (OCR hoặc dán thử):");
            ui.add(
                egui::TextEdit::multiline(&mut self.input_text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            if ui.button("Dịch chữ đang nhập").clicked() {
                let text = self.input_text.trim().to_string();
                if !text.is_empty() {
                    let _ = self.tx.send(WorkerMsg::TranslateText {
                        text,
                        lang: self.cfg.lang,
                    });
                }
            }

            ui.add_space(4.0);
            ui.label("Bản dịch tiếng Việt:");
            ui.add(
                egui::TextEdit::multiline(&mut self.translated_text)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
        });
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([600.0, 440.0])
            .with_always_on_top(),
        ..Default::default()
    };
    eframe::run_native(
        "Nox Screen Translator (Rust v0.2)",
        options,
        Box::new(|cc| Ok(Box::new(TranslatorApp::new(cc)))),
    )
}
