<p align="right">
  <a href="README.md">English</a> | <a href="README.ru.md">Русский</a>
</p>

# DropZone Shelf

<p align="center">
  <strong>A native floating drag-and-drop pocket for Windows 11</strong><br>
  Collect files, strip metadata, run offline OCR, and beam items to your phone via QR.
</p>

<p align="center">
  <a href="https://github.com/omarchels/dropzone-shelf/releases/latest">
    <img src="https://img.shields.io/github/v/release/omarchels/dropzone-shelf?style=flat-square&color=f59e0b" alt="Latest Release">
  </a>
  <a href="https://github.com/omarchels/dropzone-shelf/blob/main/LICENSE">
    <img src="https://img.shields.io/github/license/omarchels/dropzone-shelf?style=flat-square" alt="License">
  </a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6?style=flat-square&logo=windows" alt="Platform">
  <img src="https://img.shields.io/badge/built%20with-Tauri%20v2%20%26%20Rust-orange?style=flat-square&logo=rust" alt="Tauri v2 & Rust">
</p>

<p align="center">
  <a href="https://github.com/omarchels/dropzone-shelf/releases/latest"><strong>Download Latest Installer (.exe)</strong></a>
  ·
  <a href="https://github.com/omarchels/dropzone-shelf/issues">Report Bug</a>
</p>

---

## Features

### Native Two-Way Drag & Drop
* **Drop anything in:** Drag files and folders from File Explorer, images straight from your browser, text snippets, or paste from clipboard (`Ctrl + V`).
* **Drag anywhere out:** Pull single or multiple items directly into Explorer, Telegram, Discord, or browser upload fields via native OLE `DoDragDrop`.
* **Smart edge trigger:** Automatically slides out from the right screen edge when dragging files with the left mouse button held down. Runs quietly in the system tray with optional Windows startup.

### Local Drop (PC ↔ Phone via QR)
* **Instant Wi-Fi transfer:** Scan a QR code to exchange files between your PC and smartphone without cables or cloud accounts.
* **Two network modes:**
  * **Home Wi-Fi (HTTP):** Opens immediately with zero browser certificate warnings.
  * **Public Wi-Fi (HTTPS + TLS):** Generates an ephemeral self-signed certificate on the fly (`rcgen` + `axum-server`).
* **Hardened session:** Locks strictly to the first connected device (`HttpOnly` cookie), supports an optional 4-digit PIN, auto-expires after 5 minutes of inactivity, and can burn items right after download.
* **Two-way sync:** Upload files from your phone onto the shelf or download the entire shelf as a single ZIP archive.

### Offline Windows OCR
* Extracts text from screenshots and images (`PNG`, `JPG`, `WebP`, `BMP`, `GIF`) using the native WinRT `OcrEngine` API.
* Supports all installed Windows language packs (including English and Russian).
* Copies recognized text straight to your clipboard and adds it as a snippet on the shelf.

### Privacy & Metadata Stripping
* Removes `EXIF`, `GPS`, and `XMP` tags from images via pixel re-encoding.
* Clears `Info`, `XMP`, and `/Metadata` dictionaries from PDF files.
* Original files on disk are never overwritten.

### Quick Batch Actions
* **Archive:** Pack selected files and folders into a ZIP archive.
* **Compress:** Batch-convert and compress images to `WebP` or `JPEG` with custom quality.
* **Merge PDF:** Combine multiple PDF documents into one (`lopdf`).
* **Convert:** Images → PDF, PDF → PNG (via WinRT), and `DOCX` / `PPTX` ↔ `PDF` (via local MS Office COM or LibreOffice headless, with built-in fallback text extraction for PDF → DOCX).

---

## Keyboard Shortcuts

* `Alt + S` — Toggle shelf visibility globally
* `Ctrl + V` — Paste files, screenshots, or text from clipboard
* `Ctrl + A` — Select all items on the shelf
* `Delete` — Remove selected items from the shelf
* `Esc` — Clear selection or hide the shelf

---

## Security & Architecture

* **Zero file duplication:** Stores references (`is_temp == false`) to your original files. Clearing the shelf only deletes temporary artifacts (`is_temp == true`) inside `%TEMP%\DropZoneShelf`.
* **Built-in guardrails:** Caps shelf capacity at 50 items, deduplicates paths, blocks recursive drops of its own temp directory, and skips thumbnail generation for images larger than 25 MB.
* **Local Drop protection:** Uses 128-bit CSPRNG tokens with constant-time validation, single-device binding, PIN brute-force limits, filename sanitization against path traversal and reserved Windows names, and upload size limits.
* **No telemetry:** Zero analytics or background tracking. The only outbound network call occurs when you explicitly drag an image URL from a browser (protected against SSRF).

---

## Building from Source

### Prerequisites
* **Windows 10 / 11** (x64)
* **Node.js 20+**
* **Rust** (`stable-x86_64-pc-windows-msvc`) and **Visual Studio C++ Build Tools**

### Steps
```bash
git clone https://github.com/omarchels/dropzone-shelf.git
cd dropzone-shelf
npm install
npm run tauri dev      # Run in development mode
npm run tauri build    # Build NSIS installer (.exe)
```
The compiled installer will be generated in `src-tauri/target/release/bundle/nsis/`.

---

## License

Released under the [MIT License](LICENSE).
