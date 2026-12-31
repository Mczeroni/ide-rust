# ide-rust

Trình soạn thảo mã nguồn / IDE native tối giản viết bằng Rust (`eframe` / `egui` / `syntect` / `rfd`).

## Tính năng

- **Mở thư mục & duyệt cây tệp**: chọn thư mục dự án, lọc nhanh tệp theo tên.
- **Quản lý tệp/thư mục**: tạo tệp mới, tạo thư mục, đổi tên, xóa trực tiếp trên cây tệp.
- **Soạn thảo đa tab**: mở nhiều tệp cùng lúc, chuyển tab nhanh, hiển thị dấu chấm chưa lưu (dirty indicator).
- **Tô màu cú pháp (`syntect`)**: hỗ trợ nhiều ngôn ngữ, đồng bộ theo giao diện Sáng/Tối.
- **Hỗ trợ soạn thảo**: đánh số dòng, font monospace, lưu bằng `Ctrl+S`, chuyển phím `Tab` thành khoảng trắng.
- **Điều hướng & hiển thị**: tìm kiếm trong tệp, nhảy tới dòng (Go To Line), bật/tắt xuống dòng tự động (Word Wrap), phóng to/thu nhỏ cỡ chữ (Zoom).
- **Giao diện Sáng / Tối**: bảng màu trung tính, gọn nhẹ, độ tương phản dễ đọc.

## Phím tắt

| Phím tắt | Chức năng |
| --- | --- |
| `Ctrl+O` | Mở thư mục |
| `Ctrl+S` | Lưu tệp hiện tại (mở hộp thoại Lưu thành... nếu chưa có đường dẫn) |
| `Ctrl+Shift+S` | Lưu tất cả tệp đã sửa (Save All; bỏ qua tab chưa đặt tên) |
| `Ctrl+N` | Tạo tệp mới trong thư mục đang mở (hoặc tab trống nếu chưa mở thư mục) |
| `Ctrl+W` | Đóng tab hiện tại |
| `Ctrl+B` | Ẩn/hiện thanh cây tệp (Sidebar) |
| `Ctrl+F` | Tìm kiếm trong tệp |
| `Ctrl+G` | Đi tới dòng (Go To Line) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Phóng to / thu nhỏ / đặt lại cỡ chữ |
| `Alt+Z` | Bật/tắt xuống dòng tự động (Word Wrap) |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Chuyển tab tiếp theo / trước đó |
| `F2` | Đổi tên tệp/thư mục đang chọn |
| `Esc` | Đóng hộp thoại / thanh tìm kiếm đang mở |

## Cấu trúc dự án

```text
Cargo.toml
src/
  main.rs      # Khởi tạo cửa sổ eframe và đọc tham số đường dẫn CLI
  app.rs       # Vòng lặp giao diện chính, thanh công cụ, tab, sidebar, phím tắt, modal
  editor.rs    # Bộ đệm văn bản, layouter, số dòng, tìm kiếm, Go To Line
  fs_tree.rs   # Đọc, lọc và thao tác tệp/thư mục
  syntax.rs    # Tích hợp syntect để tô màu cú pháp
  theme.rs     # ThemeMode, Palette (Dark/Light) và egui Visuals
```

## Biên dịch & chạy

```bash
# Chạy ở chế độ debug
cargo run

# Mở trực tiếp một thư mục hoặc tệp dự án
cargo run -- /path/to/project

# Chạy bản tối ưu
cargo run --release

# Chạy kiểm thử
cargo test
```

### Lưu ý phụ thuộc trên Linux

Nếu thiếu thư viện tiêu đề X11, Wayland, OpenGL hoặc GTK (cho hộp thoại `rfd`), cài đặt các gói phát triển tương ứng trước khi biên dịch (ví dụ trên Debian/Ubuntu):

```bash
sudo apt-get install libgtk-3-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libgl1-mesa-dev libwayland-dev
```
