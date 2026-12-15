# Edgemate

*Đọc bản tiếng Anh: [README.md](README.md).*

## Edgemate là gì

Edgemate là thanh chat mã nguồn mở bám cạnh phải màn hình, giúp hỏi nhanh nhiều AI coding agent mà không phải rời chỗ đang làm việc. Ứng dụng chỉ gọi trực tiếp các CLI chính chủ đã cài trên máy (`claude`, `codex`, `agy`), giữ toàn bộ lịch sử trên máy, và hoạt động như một thanh cạnh phải gọn nhẹ thay vì một cửa sổ ứng dụng đầy đủ.

![Ảnh chụp Edgemate](docs/screenshot.png)

## Yêu cầu

Cài đặt và đăng nhập ít nhất một trong các CLI chính chủ trước khi dùng Edgemate:

- **Claude Code (`claude`):** `npm install -g @anthropic-ai/claude-code` (cần Node.js), sau đó chạy `claude auth login`
- **Codex (`codex`):** `npm install -g @openai/codex` (cần Node.js), sau đó chạy `codex login`
- **Antigravity (`agy`):** tải từ [trang chính chủ Antigravity CLI](https://antigravity.google/product/antigravity-cli), sau đó chạy `agy login`

## Cài đặt

Mỗi bản phát hành gồm sáu gói cài chưa ký và tệp kiểm tra `SHA256SUMS.txt`.

> **Nền tảng thử nghiệm:** Windows và macOS được kiểm tự động trên CI và tạm gắn nhãn **thử nghiệm** cho tới khi có người thử trên máy thật. Xem [docs/testing/hardware-checklist.md](docs/testing/hardware-checklist.md) nếu bạn muốn hỗ trợ kiểm thử.

### Kiểm tra mã băm (checksum)

Tải `SHA256SUMS.txt` cùng gói cài rồi kiểm tra:

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

### Linux

- `.deb` (Debian/Ubuntu/Mint)
- `.AppImage` (tệp chạy độc lập)

### Windows *(thử nghiệm)*

- `.msi` (trình cài Windows Installer)
- `.exe` (trình cài NSIS)

Vì gói chưa ký số, Windows SmartScreen sẽ hiện cảnh báo. Bấm **More info → Run anyway** để tiếp tục cài.

### macOS *(thử nghiệm)*

- `.dmg` cho **Apple Silicon** (`aarch64-apple-darwin`)
- `.dmg` cho **Intel** (`x86_64-apple-darwin`)

Vì ứng dụng chỉ ký ad-hoc và chưa notarize:

- **macOS 15 (Sequoia) trở lên:** cách chuột phải → Open đã bị bỏ. Mở Edgemate một lần → bấm **Done** → vào **System Settings → Privacy & Security → Open Anyway**.
- **macOS 14 trở xuống:** chuột phải vào ứng dụng trong Applications rồi chọn **Open**.
- **Hoặc chỉ gỡ thuộc tính quarantine:**
  ```bash
  xattr -dr com.apple.quarantine /Applications/Edgemate.app
  ```

## Phím tắt

Mọi phím tắt đều đổi được trong **Cài đặt → Phím tắt**.

| Hành động | Linux | Windows | macOS |
|---|---|---|---|
| Hiện / ẩn dock (toàn cục) | `Ctrl+Alt+A` | `Ctrl+Alt+A` | `Ctrl+Option+A` |
| Hội thoại mới (trong dock) | `Ctrl+N` | `Ctrl+N` | `Cmd+N` |
| Đổi model (trong dock) | `Ctrl+Shift+M` | `Ctrl+Shift+M` | `Cmd+Shift+M` |

*Lưu ý cho bàn phím châu Âu trên Windows:* một số bố cục coi `Ctrl+Alt` là `AltGr`; hãy đổi phím tắt toàn cục trong Cài đặt nếu bị trùng.

## Wayland và `--toggle`

Chạy `edgemate --toggle` sẽ bật/tắt dock (và khởi động Edgemate đồng thời hiện dock ngay nếu app chưa chạy).

- **Linux Wayland:** gán `edgemate --toggle` vào phím tắt của hệ thống (Wayland không cho đăng ký phím tắt toàn cục hay giữ chỗ cạnh màn hình, nên dock nổi đè mép phải).
- **macOS:** gọi thẳng binary bên trong gói `.app` (`open -a` không chuyển tham số):
  ```bash
  /Applications/Edgemate.app/Contents/MacOS/edgemate --toggle
  ```

## Giới hạn

- **Chỉ màn hình chính:** dock luôn hiện ở cạnh phải màn hình chính.
- **UIPI trên Windows:** cơ chế cách ly quyền của Windows không cho app thường lấy focus từ cửa sổ đang chạy quyền Administrator.
- **Kích hoạt ứng dụng trên macOS:** bản hiện tại dùng cửa sổ nổi chế độ `Accessory` có kích hoạt Edgemate khi hiện để đảm bảo `Cmd+C`/`Cmd+V` hoạt động ổn định; đánh đổi là hiện dock có thể kéo bạn rời khỏi Space toàn màn hình.
- **Đường lui khi dọn tiến trình con:** Linux dùng `setpriv --pdeathsig KILL` (rơi về tiến trình guard nếu thiếu `setpriv`); Windows gắn cả tiến trình Edgemate vào Job Object tự huỷ khi đóng (rơi về Job con và quét cây tiến trình nếu gán lỗi); macOS dùng tiến trình phụ `--guard` (nếu guard không khởi động được, Thoát bình thường vẫn tắt hết các agent).

## Quyền riêng tư

- **Không proxy, không máy chủ trung gian:** Edgemate gọi trực tiếp các CLI cài trên máy bạn.
- **Không đọc token:** Edgemate không bao giờ đọc API key, OAuth token hay tệp đăng nhập.
- **Lịch sử lưu tại máy:** nội dung hội thoại và ảnh đính kèm chỉ nằm trên máy bạn.
- **Đổi agent giữa chừng:** khi bạn chuyển hội thoại sang agent khác, Edgemate gửi lại các lượt trao đổi trước — bao gồm **nguyên văn các dòng lệnh trước và 2,000 ký tự cuối của đầu ra lệnh** — cho nhà cung cấp của agent mới để tiếp tục mạch trò chuyện. Phần chat cũ chỉ được gửi cho agent bạn chuyển sang.

## Quyền của agent

Edgemate chạy cả ba agent ở chế độ **tự động hoàn toàn** (tự đọc/sửa tệp và chạy lệnh không hỏi duyệt). Chỉ dùng Edgemate trong những thư mục làm việc mà bạn tin tưởng cho phép agent thao tác tự động.

## Build từ mã nguồn

Yêu cầu: **Rust stable ≥ 1.88**, **Node.js 22+**, và các thư viện hệ thống của Tauri v2 (trên Debian/Ubuntu: `build-essential curl wget file libxdo-dev libssl-dev libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf xdg-utils`).

```bash
npm ci
npm run tauri build
```

Trên Linux, chạy các nhóm kiểm tra của đợt 4 và 5 bằng `npm run test:plans`. Dùng `npm run test:plans -- ui` để kiểm tra riêng giao diện và khôi phục WebKitGTK. Xem [hướng dẫn kiểm thử](docs/testing/linux-test-runner.vi.md) để biết các gói cần cài và phần cần thử trên máy thật.

## Giấy phép

Edgemate phát hành theo [Giấy phép MIT](LICENSE).
