<p align="center">
  <img src="crates/app/assets/brand/aiths-256.png" alt="aiths logo" width="128" height="128" />
</p>

<h1 align="center">aiths-manager</h1>

<p align="center">
  <strong>Trình quản lý tệp nhanh, mượt cho Windows x64 — xây dựng trên nền Arke v0.12.1 với Tiếng Việt chuyên sâu và hiệu ứng xóa tệp mượt mà lấy cảm hứng từ Atlas.</strong>
</p>

<p align="center">
  <a href="https://github.com/aiThss/aiths-manager/releases/latest"><strong>Tải xuống Windows x64 (.exe)</strong></a> ·
  <a href="#tính-năng-nổi-bật">Tính năng</a> ·
  <a href="#cài-đặt--sử-dụng">Cài đặt</a> ·
  <a href="#tự-biên-dịch-từ-mã-nguồn">Biên dịch</a>
</p>

---

## Tính năng nổi bật

- **Hiệu năng & Thiết kế gốc của Arke v0.12.1 (GPU / Direct3D 11 + Mica):**
  - Giao diện hiện đại chuẩn Windows 11 (Dark/Light, Mica/Acrylic), hệ thống biểu tượng sắc nét, đa thẻ (vertical/horizontal tabs), chia đôi cửa sổ (split pane), xem nhanh (Quick Look), tìm kiếm tức thì (tích hợp sẵn `indexd` trong cùng một file `.exe`).
- **Bộ ngôn ngữ Tiếng Việt (`vi`) chuyên sâu & tối giản EN/VI:**
  - Dịch tự nhiên, sát nghĩa toàn bộ **1.794 khóa giao diện** trên 9 tệp locales (hiển thị mặc định bằng **Tiếng Việt**).
  - Loại bỏ 9 gói ngôn ngữ không dùng, trong **Cài đặt → Chung → Ngôn ngữ** chỉ giữ lại **Tiếng Việt** và **English**.
- **Hiệu ứng xóa tệp mượt mà (trích xuất theo thiết kế Atlas):**
  - **Mục bị xóa:** mờ dần theo lò xo tắt dần tới hạn (`ω = 32.0 rad/s, ζ = 1.0`, opacity `1.0 → 0.0`, lớp ghost không chặn tương tác nằm dưới danh sách).
  - **Các mục lân cận:** hiệu ứng FLIP trượt khít lên mượt mà (`ROW_REORDER_SPRING` cho chế độ Chi tiết/Cột và lướt 2D `180 ms ease_out_quart` cho lưới Biểu tượng), tự động snap tức thì khi đổi thư mục, cuộn trang, đổi bộ lọc hoặc tắt hiệu ứng hệ thống.
  - **Thùng rác trên thanh bên & thanh thu gọn:** xung sáng `ActionPulse` (`140 ms ease_out_quart`) theo màu nhấn của chủ đề khi chuyển tệp vào Thùng rác.
- **Nhận diện riêng & Cô lập hoàn toàn:**
  - Logo thương hiệu riêng (`aiths`), dữ liệu cấu hình tách biệt tại `%APPDATA%\aiths` và `%LOCALAPPDATA%\aiths`, Named Pipe riêng (`\\.\pipe\aiths...`), AppUserModelID riêng (`aiThs.aiths`) — chạy song song an toàn không xung đột với Arke gốc.
- **Tự động cập nhật có chữ ký số Minisign:**
  - Từ bản **`v0.12.2`** trở đi, `aiths` tự động kiểm tra bản phát hành mới trên `aiThss/aiths-manager` (hỗ trợ kênh Ổn định / RC / Hằng ngày), tải nền, xác thực chữ ký số mật mã **Minisign + SHA-256** và cập nhật ngay khi khởi động lại.
- **Một tệp duy nhất, không cần cài VC++ Redistributable:**
  - Biên dịch tĩnh (`+crt-static`, `-O3`, ThinLTO), chạy trực tiếp ngay khi tải về.

---

## Cài đặt & Sử dụng

### Cách 1: Chạy trực tiếp file `.exe` (Khuyên dùng)
1. Tải **`aiths-<phiên-bản>.exe`** (ví dụ `aiths-0.12.2.exe`) tại trang [Releases mới nhất](https://github.com/aiThss/aiths-manager/releases/latest).
2. Đặt vào thư mục tùy ý (ví dụ `D:\Apps\aiths\aiths.exe`) và nhấp đúp để chạy ngay.
3. Trong ứng dụng, vào **Cài đặt (`Ctrl+,`) → Chung** để bật **Khởi động cùng Windows** hoặc **Tích hợp hệ thống** để bật **Hiển thị trong Start Menu**.

### Cách 2: Cài đặt nhanh 1-click (Gói `.zip`)
1. Tải **`aiths-<phiên-bản>-windows-x64.zip`** từ [Releases](https://github.com/aiThss/aiths-manager/releases/latest) và giải nén.
2. Chạy **`install-aiths.cmd`** — script sẽ tự sao chép `aiths.exe` vào `%LOCALAPPDATA%\Programs\aiths\`, tạo lối tắt trên Start Menu & Desktop (không yêu cầu quyền Admin) rồi mở ứng dụng.

### Gán phím tắt `Win + E` mở `aiths`
- **Qua PowerToys Keyboard Manager:** Mở PowerToys → **Keyboard Manager** → **Remap a shortcut** → `Win + E` → **Start App** → trỏ tới `aiths.exe` (bật **Run at startup** trong PowerToys → General).
- **Hoặc dùng tùy chọn có sẵn trong `aiths`:** Mở **Cài đặt → Chung** → bật **Mở thư mục trong aiths** và **Phím Win + E mở aiths**.

---

## Tóm tắt thay đổi so với Arke v0.12.1 (Code Review)

| Khu vực | Tệp chính | Mô tả thay đổi |
|---|---|---|
| **Hiệu ứng xóa tệp** | `crates/app/src/explorer/delete_motion.rs`, `events.rs`, `view/list.rs`, `ops.rs`, `sidebar/favorites.rs`, `rail.rs` | Triển khai spring fade-out ghost, FLIP reflow cho Details/Columns/Grid và `ActionPulse` cho Thùng rác; dùng 100% `theme::*` token, có unit test đầy đủ |
| **Bản địa hóa VI & EN** | `crates/*/locales/*.yml`, `settings.rs`, `settings_panel/general.rs`, `explorer/menu/access.rs`, `platform/src/windows.rs` | Thêm đầy đủ 1.794 khóa tiếng Việt (`vi` mặc định), giữ lại duy nhất `vi` và `en`, hỗ trợ phím tắt menu `(C)/(D)/(O)` sạch sẽ cho tiếng Việt |
| **Thương hiệu & Cô lập** | `crates/app/Cargo.toml`, `build.rs`, `arke.rc`, `assets/brand/*`, `crates/platform/src/paths.rs`, `app_id.rs`, `tray.rs`, `pipe.rs` | Đổi binary sang `aiths.exe`, nhúng bộ icon/logo mới (`16–256 px`), tách thư mục dữ liệu `%APPDATA%\aiths`, `%LOCALAPPDATA%\aiths`, Named Pipe & AppUserModelID |

---

## Tự biên dịch từ mã nguồn

Yêu cầu trên Windows x64:
- **Rust `1.100.0`+** (`rust-toolchain.toml`)
- **Visual Studio Build Tools (MSVC)** + **Windows 11 SDK**

```powershell
# Chạy kiểm thử đơn vị
cargo test -p arke-platform
cargo test -p arke-app --lib -- delete_motion ui_code_uses_theme_tokens ui_text_comes_from_locales code_stays_in_its_layer

# Biên dịch bản phát hành Windows x64 (static CRT)
$env:ARKE_CHANNEL = "stable"
$env:ARKE_RELEASES_REPO = ""
$env:CARGO_PROFILE_RELEASE_LTO = "thin"
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16"
cargo build --release --locked --bin aiths
```

Tệp chạy đầu ra nằm tại `target\release\aiths.exe`.

---

## Giấy phép & Ghi công

- Dự án phát hành theo giấy phép **GNU Affero General Public License v3.0 (AGPL-3.0-only)** — xem chi tiết tại [LICENSE](LICENSE).
- Xây dựng dựa trên mã nguồn mở **[Arke](https://github.com/Koimsurai/Arke)** (`v0.12.1`) của Koimsurai.
- Thiết kế chuyển động xóa tệp (spring fade-out, FLIP neighbor glide và Recycle Bin pulse) lấy cảm hứng từ **[Atlas File Manager](https://github.com/neondeex/atlas-filemanager)**.
