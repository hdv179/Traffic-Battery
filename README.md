# traffic-battery

App Rust nhỏ (Win32 thuần) gộp **TrafficMonitor** + **Wireless-Device-Battery-Monitor**, có icon riêng.

## Hiển thị (bật/tắt từng mục trong Options)
- Tốc độ mạng ↑↓ (đổi chỗ, tổng tốc độ), CPU, RAM (%/đã dùng/còn trống), GPU, nhiệt độ CPU/GPU.
- **Lưu lượng hôm nay / tháng này**, tooltip khi rê chuột, biểu đồ lịch sử 30 ngày.
- Thanh trạng thái CPU/RAM/GPU, bố cục **1 hoặc 2 hàng** (như cửa sổ taskbar của TrafficMonitor).
- Pin thiết bị không dây: AULA SC580 (2.4G / cáp / BLE), mọi thiết bị BLE có Battery Service, Razer, tay cầm Xbox.

## Options (chuột phải → Tùy chọn…, hoặc nhấp đúp)
Chung (ngôn ngữ, theme, chu kỳ cập nhật, tooltip, hành động nhấp đúp, tự khởi động, icon khay, cảnh báo pin yếu) ·
Mục hiển thị · Định dạng (đơn vị KB/MB/Auto, chế độ gọn, ẩn đơn vị, ẩn %, font, cỡ chữ, màu chữ/nền) ·
Nhãn (đổi chữ "↑", "CPU"…) · Cửa sổ (taskbar / nổi, hàng, khoảng cách, độ đục, luôn trên cùng, khóa vị trí,
chuột xuyên qua, ẩn khi toàn màn hình, **skin TrafficMonitor**) · Cảnh báo (lưu lượng hôm nay, RAM).

## Skin
Cửa sổ nổi dùng được skin TrafficMonitor (`skin.ini` + `background(.png|.bmp)`). Thư mục `skins\` đi kèm bản này;
copy `skins\` cạnh `traffic-battery.exe` (hoặc `target\release\`) rồi chọn trong Options → Cửa sổ. Không hỗ trợ `skin.xml`.

## Build (Windows 10/11, Rust + MSVC Build Tools + Windows SDK)
    cargo build --release
    target\release\traffic-battery.exe

CLI: `--list`, `--quit`. Dữ liệu và log: %APPDATA%\TrafficBattery\ (config.json, history.json, log.txt).
Skin: app tìm thư mục `skins` cạnh exe và 4 cấp thư mục cha (chạy từ target\release vẫn thấy), chọn qua menu → Skin hoặc Options → Cửa sổ (skin chỉ hiện ở cửa sổ nổi, chọn skin sẽ tự chuyển sang cửa sổ nổi).
Nếu không thấy widget: tìm icon TrafficBattery ở khay (có thể trong mũi tên ^), chuột phải để mở menu.

Test: `cargo test` chạy được trên mọi OS (giao thức, layout, skin, cấu hình, lịch sử…).
License: GPL-3.0-or-later (dẫn xuất từ hai dự án GPL-3.0; skins/ lấy từ TrafficMonitor).
