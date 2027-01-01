# Nox Screen Translator (Rust Edition — v0.2)

Ứng dụng Windows nhẹ, độc lập viết bằng **Rust + ONNX Runtime (DirectML GPU) + Win32 Transparent Overlay** để dịch truyện chữ và phụ đề video *realtime* (Trung / Nhật / Anh → Việt) đè trực tiếp lên **NoxPlayer**.

## Tính năng chính

- **ONNX Runtime + DirectML (`src/ocr.rs`)**: chạy trực tiếp bộ model `PP-OCRv3/v4` (`det.onnx` + `zh.onnx` / `ja.onnx` / `en.onnx` / `auto.onnx`), tự đọc từ điển `character` nhúng sẵn trong metadata ONNX, tự fallback về CPU nếu DirectML lỗi, kèm **LRU cache 1.600 crop ảnh**.
- **Win32 Transparent Click-Through Overlay (`src/overlay.rs`)**: cửa sổ nổi bấm xuyên chuột (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`) và **`SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE = 0x11)`** để tự ẩn khỏi chính ảnh chụp OCR (không bao giờ tự quét lại chữ Việt do chính app vẽ ra).
- **Capture tốc độ cao (`src/capture.rs`)**: Win32 `EnumWindows` tự bám cửa sổ `NoxPlayer1` (`subWin`), chụp màn hình `BitBlt` DPI-aware (`Per-Monitor Aware V2`), bỏ qua khung hình chưa đổi (`frame_signature` / `frames_similar`).
- **Bộ dịch Keep-Alive (`src/translator.rs`)**: `reqwest` tái sử dụng kết nối **TLS Keep-Alive**, **LRU cache 5.000 dòng**, fallback `clients5.google.com`.
- **Khóa tên nhân vật (`src/glossary.rs`)**: hỗ trợ file `glossary.json` riêng, khôi phục token bằng regex kể cả khi Google Dịch đổi chữ hoa/khoảng trắng (`_G 0_`, `g0`, v.v.).
- **Cấu hình tự lưu (`src/config.rs`)**: tự lưu `lang` *(mặc định `zh-CN`)*, `mode`, `eco` vào `config.json`.

## Chuẩn bị model OCR (`models/`)

Đặt các file model ONNX vào thư mục `models/` cạnh file `nox-screen-translator.exe` (không commit file `.onnx` lên Git):

```text
models/
  det.onnx    # Text detector (ch_PP-OCRv3_det_infer.onnx)
  zh.onnx     # Chinese recognizer (ch_PP-OCRv3_rec_infer.onnx)
  ja.onnx     # Japanese recognizer (tùy chọn)
  en.onnx     # English recognizer (tùy chọn)
  auto.onnx   # Multilingual recognizer (tùy chọn)
```

## Build & chạy

```powershell
cargo test
cargo build --release
# File chạy nằm tại: target/release/nox-screen-translator.exe
```

- **Chọn GPU trên máy có 2 card (NVIDIA + Intel):** mặc định `NOX_GPU=0`. Đặt `$env:NOX_GPU="1"` trước khi chạy nếu muốn chuyển OCR sang GPU phụ.
- **Tùy chỉnh tên nhân vật:** copy `glossary.example.json` thành `glossary.json` rồi sửa theo ý thích.
