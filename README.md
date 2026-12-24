# truenikon-core

Fast, headless Rust engine for Nikon **`.NEF`** decoding and **`.NP3` (Picture Control / Flexible Color)** processing on **Apple Silicon**, bypassing Nikon NX Studio.

> **This repository is the clean, headless processing foundation behind [TRUENIKON 1.0.0](https://github.com/phkondakov/truenikon)** — an open-source RAW photo editor for macOS (**Apple Silicon**, Nikon-focused workflow) built on [greycard](https://github.com/jessolmstead/greycard).

---

## 🇬🇧 About & Connection to TRUENIKON

Nikon NX Studio handles native `.NP3` Picture Control profiles accurately, but it tends to be sluggish on macOS and cumbersome for fast batch workflows.

**`truenikon-core`** was written from scratch as a standalone Rust library **with no UI dependencies**. It replaces the slowest bottleneck in a Nikon workflow: decoding raw `.NEF` files, parsing `.NP3` profiles, applying color transforms via **OKLab / OKLCh** and **3D LUT**, transferring **EXIF** metadata, and exporting JPEGs natively on **Apple Silicon** without round-tripping through NX Studio.

In **[TRUENIKON 1.0.0](https://github.com/phkondakov/truenikon)**, this core is paired with a Slint UI, bundled ONNX/WebGPU runtime, CoreML (fp16) denoising, unified RAW/JPEG profiles, and Capture One–style keyboard shortcuts.

### Where else it can be used
* **CLI batch converter:** process a folder of 1,000+ wedding or event `.NEF` files through a favorite `.NP3` preset in a single command, outputting JPEGs with preserved EXIF and no GUI overhead.
* **Watch Folder automation:** hook the engine into a background script on a Mac mini — drop `.NEF` files from a card or tethered camera into a folder and get ready-to-share JPEGs seconds later for culling or client previews.
* **Embedding into any editor or viewer:** with zero UI dependencies, it drops cleanly as a `crate` into Tauri, Slint, egui, SwiftUI (via C ABI), or Python (via PyO3) apps.
* **Preset & color utility:** use `np3.rs` standalone to parse `.NP3` binaries, inspect tone curves and HSL shifts, generate **3D LUTs**, or transfer looks to JPEGs and video.
* **Client gallery / preview backend:** run a lightweight server (e.g., `axum`) that renders previews on the fly straight from `.NEF` files with a chosen profile without storing duplicates.

### Architecture & Modules
* **`src/np3.rs`** — Nikon `.NP3` engine & color pipeline:
  * binary `.NP3` parser (custom tone curves, HSL shifts, Color Grading);
  * Bradford chromatic adaptation (`apply_bradford_wb`) and camera color matching (`apply_camera_match`);
  * **OKLab / OKLCh** color math;
  * **3D LUT** building & sampling (`ColorLut3D`);
  * multithreaded linear-to-sRGB8 conversion (`apply_linear_to_srgb8`);
  * sidecar persistence for non-destructive edits.
* **`src/raw.rs`** — `.NEF` decoding:
  * decodes Nikon RAW files into a linear `f32` buffer via `rawler`;
  * TIFF orientation detection and transform (`read_tiff_orientation`, `apply_orientation_f32`);
  * fast linear buffer resizing (`resize_linear_f32`).
* **`src/exif.rs`** — metadata & JPEG export:
  * extracts the EXIF (APP1) segment directly from the source `.NEF` and embeds it into the exported JPEG (`build_exif_app1_from_nef`, `save_jpeg`).

### Build
```bash
cargo check
cargo build --release
```

### Usage as a dependency
Add this to your project's `Cargo.toml`:
```toml
[dependencies]
imtruenikon-core = { git = "[https://github.com/phkondakov/truenikon-core.git](https://github.com/phkondakov/truenikon-core.git)" }
```

---

## 🇷🇺 О проекте и зачем это нужно

Легковесный headless-движок на Rust для быстрой проявки **Nikon `.NEF`** и работы с профилями **`.NP3` (Picture Control / Flexible Color)** на **Apple Silicon (M-серия)** в обход медленного Nikon NX Studio.

> **Этот репозиторий — чистая алгоритмическая основа (ядро), на которой построен [TRUENIKON 1.0.0](https://github.com/phkondakov/truenikon)** — открытый RAW-фоторедактор для macOS на базе [greycard](https://github.com/jessolmstead/greycard).

Nikon NX Studio корректно применяет фирменные `.NP3`-профили, но на macOS (даже на Apple Silicon) работает медленно и неудобен для быстрого отбора и пакетной проявки.

**`truenikon-core`** создан с нуля как автономная библиотека на Rust **без графической оболочки (UI)**. Он берёт на себя самую ресурсоёмкую часть работы с файлами Nikon: читает сырые `.NEF`, разбирает `.NP3`-профили, применяет цвет через **OKLab / OKLCh** и **3D LUT**, переносит **EXIF** и быстро сохраняет готовый JPEG — напрямую и в обход NX Studio.

В **[TRUENIKON 1.0.0](https://github.com/phkondakov/truenikon)** поверх этого ядра добавлены интерфейс на Slint, упакованный ONNX/WebGPU-рантайм, шумоподавление CoreML (fp16), единые профили для RAW/JPEG и горячие клавиши в стиле Capture One.

### Куда ещё можно применить
* **Свой CLI-скрипт или пакетный конвертер:** прогнать папку из 1000 свадебных или репортажных `.NEF` через нужный `.NP3`-пресет одной командой, сразу получив JPEG с сохранённым EXIF — без запуска графических редакторов.
* **Автоматизация «Горячая папка» (Watch Folder):** подключить движок к фоновому скрипту на Mac mini: скидываешь `.NEF` с флешки или камеры в папку — через секунду рядом появляется проявленный JPEG для быстрого отбора или отправки клиенту.
* **Встраивание в любой редактор или просмотрщик:** поскольку у библиотеки нет UI-зависимостей, её можно подключить как обычный `crate` к приложению на Tauri, Slint, egui, SwiftUI (через C ABI) или Python (через PyO3).
* **Инструмент для работы с пресетами и цветом:** использовать модуль `np3.rs` отдельно, чтобы парсить `.NP3`, вытаскивать тоновые кривые и HSL-сдвиги, анализировать параметры, генерировать **3D LUT** или переносить цвет на JPEG и видео.
* **Веб-сервер или галерея для клиентов:** развернуть лёгкий бэкенд (например, на `axum`), который на лету генерирует превью прямо из `.NEF` с нужным профилем без хранения дубликатов.

### Архитектура и модули
* **`src/np3.rs`** — работа с профилями Nikon `.NP3` и цветовым конвейером:
  * бинарный парсинг `.NP3` (кастомные тоновые кривые, HSL-сдвиги, Color Grading);
  * хроматическая адаптация Брэдфорда (`apply_bradford_wb`) и матрица подгонки цвета под камеру (`apply_camera_match`);
  * цветовые пространства **OKLab / OKLCh** для корректной работы с яркостью и оттенками;
  * генерация и сэмплирование **3D LUT** (`ColorLut3D`);
  * финальный многопоточный проход в sRGB (`apply_linear_to_srgb8`);
  * сохранение и загрузка правок в sidecar-файлы.
* **`src/raw.rs`** — декодирование `.NEF`:
  * чтение RAW-файлов напрямую в линейный `f32`-буфер через `rawler`;
  * определение и применение TIFF-ориентации (`read_tiff_orientation`, `apply_orientation_f32`);
  * быстрый ресайз линейного буфера (`resize_linear_f32`).
* **`src/exif.rs`** — работа с метаданными и экспортом:
  * прямое извлечение EXIF-сегмента (APP1) из заголовка исходного `.NEF` и перенос его в итоговый JPEG без потерь метаданных (`build_exif_app1_from_nef`, `save_jpeg`).

### Сборка
```bash
cargo check
cargo build --release
```

### Подключение как библиотеки
Добавьте в `Cargo.toml` вашего проекта:
```toml
[dependencies]
imtruenikon-core = { git = "[https://github.com/phkondakov/truenikon-core.git](https://github.com/phkondakov/truenikon-core.git)" }
```
