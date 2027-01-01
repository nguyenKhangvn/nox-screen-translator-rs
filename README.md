# Nox Screen Translator (Rust Edition)

Bản viết lại bằng **Rust** siêu nhẹ hướng tới đóng gói thành ứng dụng Windows thương mại độc lập (`.exe`, không cần cài Python, ít RAM, khởi động nhanh).

## Kiến trúc module

- `src/config.rs` — cấu hình (`SourceLang`, `TranslateMode`, `eco`) tự lưu/đọc `config.json` (mặc định **Trung `zh-CN`**).
- `src/glossary.rs` — từ điển khóa tên nhân vật (`glossary.json`) với cơ chế khôi phục token bằng regex chống lỗi Google Dịch biến dạng (`_G 0_`, `g0`, v.v.).
- `src/translator.rs` — client HTTP `reqwest` giữ kết nối **TLS Keep-Alive**, **LRU cache 5.000 dòng**, fallback tự động sang `clients5.google.com`.
- `src/capture.rs` — Win32 `EnumWindows` tìm cửa sổ `NoxPlayer1` (`subWin`), chụp màn hình nhanh bằng `BitBlt`, và hàm `frame_signature` / `frames_similar` bỏ qua khung hình chưa đổi.
- `src/main.rs` — giao diện `eframe / egui` luôn nổi (`always_on_top`) chạy nền đa luồng.

## Lộ trình tiếp theo

1. Gắn **`ort` (ONNX Runtime + DirectML)** chạy bộ model `PP-OCRv4` (`zh-CN` / `japan.onnx` / `en.onnx` / `auto.onnx`).
2. Gắn **`Win32 Overlay`** trong suốt bấm xuyên chuột (`WS_EX_LAYERED | TRANSPARENT | NOACTIVATE | TOOLWINDOW` + `SetWindowDisplayAffinity(0x11)`).
3. Đóng gói bản phát hành thương mại: `cargo build --release` → `target/release/nox-screen-translator.exe`.

## Build & test

```powershell
cargo test
cargo build --release
```
