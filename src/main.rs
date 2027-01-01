mod capture;
mod config;
mod glossary;
mod translator;

use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use std::thread;

use crate::config::{app_dir, load_config, save_config, AppConfig, SourceLang, TranslateMode};
use crate::glossary::Glossary;
use crate::translator::Translator;

enum WorkerMsg {
    Translate { text: String, lang: SourceLang },
}

enum UiEvent {
    Translated {
        src: String,
        vi: String,
        elapsed_ms: u128,
    },
    Error(String),
}

struct TranslatorApp {
    cfg: AppConfig,
    input_text: String,
    translated_text: String,
    status: String,
    nox_info: String,
    tx: Sender<WorkerMsg>,
    rx: Receiver<UiEvent>,
}

impl TranslatorApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = load_config();
        let glossary = Glossary::load_from_file(&app_dir().join("glossary.json"));
        let (tx, wrx) = unbounded::<WorkerMsg>();
        let (utx, rx) = unbounded::<UiEvent>();

        thread::spawn(move || {
            let mut tr = match Translator::new(glossary) {
                Ok(t) => t,
                Err(e) => {
                    let _ = utx.send(UiEvent::Error(format!("Khởi tạo bộ dịch lỗi: {e}")));
                    return;
                }
            };
            while let Ok(msg) = wrx.recv() {
                match msg {
                    WorkerMsg::Translate { text, lang } => {
                        let start = std::time::Instant::now();
                        match tr.translate(&text, lang) {
                            Ok(vi) => {
                                let _ = utx.send(UiEvent::Translated {
                                    src: text,
                                    vi,
                                    elapsed_ms: start.elapsed().as_millis(),
                                });
                            }
                            Err(e) => {
                                let _ = utx.send(UiEvent::Error(format!("Lỗi dịch: {e}")));
                            }
                        }
                    }
                }
            }
        });

        let nox_info = match capture::find_nox_window() {
            Some(r) => format!(
                "Đã thấy NoxPlayer: {}×{} px tại ({}, {})",
                r.width(),
                r.height(),
                r.left,
                r.top
            ),
            None => "Chưa thấy cửa sổ NoxPlayer (đang chạy hoặc bị thu nhỏ)".to_string(),
        };

        Self {
            cfg,
            input_text: String::new(),
            translated_text: String::new(),
            status: "Sẵn sàng (Rust core • Keep-Alive TLS + Glossary + Cache)".to_string(),
            nox_info,
            tx,
            rx,
        }
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                UiEvent::Translated {
                    src,
                    vi,
                    elapsed_ms,
                } => {
                    self.input_text = src;
                    self.translated_text = vi;
                    self.status = format!("Đã dịch xong trong {elapsed_ms} ms (khóa tên nhân vật)");
                }
                UiEvent::Error(msg) => {
                    self.status = msg;
                }
            }
        }
    }
}

impl eframe::App for TranslatorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Nox Screen Translator (Rust)");
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label("Ngôn ngữ nguồn:");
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
                if ui.button("Quét Nox").clicked() {
                    self.nox_info = match capture::find_nox_window() {
                        Some(r) => {
                            let b = match self.cfg.mode {
                                TranslateMode::VideoSubtitle => r.subtitle_band(),
                                TranslateMode::NovelPage => r,
                            };
                            format!(
                                "Nox: {}×{} px | Vùng quét: {}×{} px ({}, {})",
                                r.width(),
                                r.height(),
                                b.width(),
                                b.height(),
                                b.left,
                                b.top
                            )
                        }
                        None => "Không thấy cửa sổ NoxPlayer".to_string(),
                    };
                }
            });

            ui.separator();
            ui.colored_label(egui::Color32::from_rgb(165, 223, 222), &self.nox_info);
            ui.colored_label(egui::Color32::from_rgb(255, 209, 122), &self.status);
            ui.add_space(6.0);

            ui.label("Văn bản gốc (dán thử để test nhanh bộ dịch + glossary):");
            ui.add(
                egui::TextEdit::multiline(&mut self.input_text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            if ui.button("Dịch ngay (→ Tiếng Việt)").clicked() {
                let text = self.input_text.trim().to_string();
                if !text.is_empty() {
                    self.status = "Đang dịch…".to_string();
                    let _ = self.tx.send(WorkerMsg::Translate {
                        text,
                        lang: self.cfg.lang,
                    });
                }
            }

            ui.add_space(6.0);
            ui.label("Bản dịch tiếng Việt:");
            ui.add(
                egui::TextEdit::multiline(&mut self.translated_text)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY),
            );
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([620.0, 460.0])
            .with_always_on_top(),
        ..Default::default()
    };
    eframe::run_native(
        "Nox Screen Translator (Rust)",
        options,
        Box::new(|cc| Ok(Box::new(TranslatorApp::new(cc)))),
    )
}
