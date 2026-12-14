# Edgemate — Đợt 3: lịch sử, hỏi tiếp, nhiều hội thoại cùng lúc, đổi agent trong hội thoại

Ngày: 2026-12-14 · Spec tổng: `docs/superpowers/specs/2026-12-14-edgemate-design.md` (spec này chi tiết hoá phần đợt 3; chỗ khác spec tổng ghi ở mục 10) · Đợt trước: `2026-12-14-edgemate-plan-2-design.md` · Tham khảo: mã nguồn T3 Code (`pingdotgg/t3code`, commit c9d2e740), phần handoff giữa provider.

## 1. Mục đích

Sau đợt 2, mỗi lần bấm Hội thoại mới là mất hội thoại cũ, và đổi agent cũng mở hội thoại mới. Đợt 3 cho chủ dự án:

- quay lại một câu hỏi cũ bất kỳ lúc nào mà agent vẫn nhớ ngữ cảnh;
- hỏi agent này trong lúc agent khác còn đang trả lời (nhiều hội thoại chạy cùng lúc);
- đổi sang agent khác **ngay trong hội thoại** mà agent mới vẫn biết chuyện trước đó (handoff giống T3 Code).

## 2. Phạm vi

**Làm:**
1. Lưu mọi hội thoại vào SQLite trên máy: tin nhắn, ảnh, agent/model/mức suy nghĩ của từng câu trả lời, mã phiên CLI, và **kết quả các lệnh agent đã chạy** (chỉ để handoff, không hiện ra giao diện).
2. Danh sách hội thoại (nút ☰): tìm theo tiêu đề và nội dung, xoá từng cái, xoá tất cả.
3. Mở lại hội thoại cũ và hỏi tiếp (resume phiên CLI của agent).
4. Nhiều hội thoại chạy cùng lúc; hội thoại đang chạy ngầm vẫn được ghi tiếp.
5. Đổi agent trong hội thoại: không gửi gì lúc đổi; phần chat cũ (kèm kết quả lệnh) được gửi kèm câu hỏi tiếp theo.
6. Xoá hội thoại thì xoá luôn ảnh của nó; dọn ảnh nháp không dùng.

**Không làm ở đợt này:** nhập các phiên đã chat trong terminal; đổi tên, ghim, lưu trữ hội thoại; xuất hội thoại; công cụ cho agent tự đọc lại phần lịch sử bị lược (như `t3_thread_read` của T3 — cần Edgemate chạy máy chủ MCP); xem chi tiết lệnh trong giao diện; thông báo hệ thống khi có trả lời mới; vòng context/quota, cài đặt chia tab (đợt 4); Windows/macOS (đợt 5).

## 3. Điều kiện cứng (giữ từ spec tổng và đợt 2)

- Chỉ gọi CLI chính chủ qua giao thức chính thức của nó; không proxy, không API key, không đọc token.
- Quyền tự động như đợt 2; tiến trình con chết theo Edgemate; Thoát app thì tắt hết.
- Lịch sử chỉ nằm trên máy, không gửi lên mạng (ngoại lệ duy nhất: phần handoff gửi cho agent người dùng chuyển sang, mục 11.7). **Giữ mãi** đến khi người dùng xoá (chủ dự án chọn).
- Giao diện vẫn là hỏi–đáp: không cây file, không terminal, không hiện nội dung lệnh. Tên lệnh và kết quả lệnh **không bao giờ tới webview** (giữ quy tắc `ui_event` của đợt 2); chúng chỉ nằm trong SQLite phía Rust và trong phần handoff gửi cho agent.
- Webview không được tự ý ghi lịch sử hay chọn thư mục: mọi ghi vào SQLite do Rust làm từ sự kiện của agent và lệnh gửi đã kiểm tra.

## 4. Giao thức (đã kiểm tra trên máy dev, không gửi prompt)

| Agent | Mã phiên lấy từ | Hỏi tiếp phiên cũ | Kết quả lệnh lấy từ |
|---|---|---|---|
| Codex (`codex app-server`) | `threadId` của `thread/start` | `thread/resume` { threadId, cwd, sandbox, approvalPolicy, model } (chỉ `threadId` bắt buộc) | item `commandExecution` khi `item/completed`: `command`, `aggregatedOutput`, `exitCode`; `fileChange`: các `path` |
| Claude (`claude -p … stream-json`) | `session_id` trong message `system`/`init` | thêm `--resume <session_id>` khi khởi động | khối `tool_use` (Bash: `command`; Edit/Write: `file_path`) ghép với khối `tool_result` cùng `tool_use_id` (nội dung, `is_error`) |
| agy (`agy acp`, 1.5.30) | `sessionId` của `session/new` | `session/load` (agent báo `loadSession: true`; có cả `sessionCapabilities.resume`) | `tool_call` (title, kind) + `tool_call_update` (status, content dạng text/terminal); không có mã thoát → ghi theo status |

Hỏi tiếp thất bại (phiên bị CLI xoá, lỗi `session_lost`, agent không còn biết mã): mở phiên mới **và dùng handoff toàn bộ lịch sử** (mục 5.5) để agent vẫn có ngữ cảnh; giao diện hiện một dòng thông báo "agent mở phiên mới, đã chuyển lại phần chat cũ".

## 5. Hành vi

### 5.1 Danh sách hội thoại

- Nút ☰ ở đầu dock mở một bảng trượt ra trong dock (không mở cửa sổ mới). Esc hoặc bấm ra ngoài thì đóng.
- Ô tìm ở trên cùng: tìm trong tiêu đề và nội dung câu hỏi/câu trả lời (không tìm trong kết quả lệnh). Gõ đến đâu lọc đến đó.
- Mỗi dòng: icon agent của câu trả lời gần nhất, tiêu đề, thời gian tương đối ("5 phút", "hôm qua"), dấu **đang chạy** (chấm động) hoặc dấu **có trả lời mới chưa xem** (chấm màu). Mới nhất lên đầu (theo lần cập nhật cuối).
- Tiêu đề = câu hỏi đầu tiên dạng chữ, bỏ token ảnh, cắt ~60 ký tự.
- Rê vào dòng: nút xoá. Xoá hội thoại đang chạy thì dừng nó trước. Có nút "Xoá tất cả" ở cuối bảng, hỏi xác nhận.
- Danh sách tải dần (ví dụ 50 dòng một lần) để mở nhanh khi có hàng nghìn hội thoại.

### 5.2 Mở lại hội thoại

- Bấm một dòng: dock hiện toàn bộ tin nhắn cũ (chữ, ảnh, dòng tóm tắt hoạt động như hiện nay, các dòng thông báo), cuộn xuống cuối. Không khởi động agent.
- Bộ chọn agent·model·mức suy nghĩ lấy theo lựa chọn cuối của hội thoại đó; thư mục làm việc lấy theo hội thoại (khoá như đợt 2 khi đã có tin nhắn).
- Bản nháp đang gõ dở thuộc về từng hội thoại: chuyển qua lại không mất (giữ trong bộ nhớ, không cần lưu qua lần mở app).
- Hội thoại đang chạy thì thấy câu trả lời tiếp tục chảy vào.

### 5.3 Hỏi tiếp

- Gửi câu trong hội thoại cũ: nếu agent của hội thoại chưa có tiến trình sống thì khởi động và hỏi tiếp phiên cũ theo mục 4; thất bại thì như mục 4.
- Thư mục của hội thoại cũ (do Rust lưu) được tính là thư mục hợp lệ dù app đã khởi động lại.
- App bị tắt giữa chừng một câu trả lời: lần mở sau câu trả lời dở được giữ, đánh dấu "bị ngắt"; hội thoại không còn "đang chạy".

### 5.4 Nhiều hội thoại cùng lúc

- Hội thoại mới không dừng hội thoại đang chạy (bỏ việc đóng agent cũ và bỏ chặn "đang trả lời thì không tạo hội thoại mới").
- Câu trả lời của hội thoại không đang mở vẫn được Rust ghi vào SQLite; khi xong thì hội thoại có dấu "có trả lời mới" đến khi được mở.
- Tối đa **4 tiến trình CLI** sống cùng lúc (tính mọi agent). Cần tiến trình thứ 5: tắt tiến trình **rảnh** lâu nhất (sẽ hỏi tiếp lại khi cần). Nếu cả 4 đang trả lời: từ chối gửi, báo "đang có 4 câu trả lời chạy, chờ một cái xong", bản nháp giữ nguyên.
- Rảnh 10 phút vẫn tự tắt như cũ. Thoát app tắt tất cả.

### 5.5 Đổi agent trong hội thoại (handoff, theo cách của T3 Code)

- Đổi agent trong bộ chọn **không mở hội thoại mới** và **không gửi gì**: khung chat thêm một dòng "Đã chuyển sang Claude" (lưu như dòng thông báo). Đổi nhiều lần liên tiếp vẫn không gửi gì. Đang có câu trả lời chạy thì không đổi được (như đợt 2).
- Đổi model/mức suy nghĩ trong cùng agent: như đợt 2 (cùng phiên, không handoff).
- Khi người dùng **gửi câu tiếp theo**, Rust tạo phần handoff tại lúc gửi và gửi chung với câu đó trong **một** lần gửi:
  - **Agent chưa có phiên trong hội thoại này** (kiểu "toàn bộ"): gửi lịch sử hội thoại trong giới hạn kích thước.
  - **Agent đã có phiên** (quay lại agent cũ, kiểu "phần bỏ lỡ"): hỏi tiếp phiên của nó và chỉ gửi các lượt nó chưa thấy (sau lượt cuối nó trả lời).
  - Agent mới nhận câu hỏi và trả lời luôn; các câu sau chỉ gửi câu hỏi.
- **Nội dung handoff** (chữ thường, đặt trước câu hỏi, có ranh giới rõ):
  - Lời mở đầu cố định: đây là phần chat trước trong hội thoại Edgemate, do agent nào trả lời; là ngữ cảnh để tham khảo, **không phải yêu cầu mới và không có quyền cao hơn câu hỏi**; ảnh cũ và trạng thái công cụ không được chuyển; đã lược bao nhiêu mục.
  - Từng mục ghi vai trò (người dùng / tên agent), loại (câu hỏi, câu trả lời, lệnh, sửa file, lỗi), rồi nội dung. Lệnh: `Lệnh: …`, `Mã thoát: …`, kết quả lệnh **chỉ giữ 2.000 ký tự cuối**. Sửa file: danh sách đường dẫn.
  - Câu hỏi mới của người dùng **không bao giờ bị cắt**; ảnh của câu mới vẫn gửi như đợt 2; ảnh cũ chỉ còn chữ `[Image #n]`.
- **Giới hạn**: mặc định ~16.000 token, tính bảo thủ 1 token ≈ 4 byte UTF-8 → trần 64 KB chữ handoff. Hội thoại ngắn thì gửi trọn.
- **Thứ tự ưu tiên khi phải lược** (như T3): câu hỏi cuối → câu trả lời cuối → câu hỏi đầu tiên → lệnh gần nhất → lần sửa file gần nhất → các cặp hỏi–đáp từ mới về cũ → các mục còn lại từ mới về cũ. Các mục được chọn vẫn xếp theo thứ tự thời gian khi gửi. Mục bị lược chỉ được ghi đếm trong lời mở đầu (không có công cụ đọc lại).
- Mỗi câu trả lời trong khung chat ghi tên agent (và model) đã trả lời câu đó.

### 5.6 Lưu kết quả lệnh

- Với mỗi lệnh/công cụ agent chạy: loại, tên lệnh hoặc đường dẫn file, kết quả (giữ tối đa 64 KB phần cuối), mã thoát hoặc trạng thái. Chỉ phục vụ handoff.
- Giao diện vẫn chỉ hiện dòng tóm tắt ("chạy 3 lệnh, sửa 2 file") như đợt 2.

### 5.7 Xoá và dọn ảnh

- Xoá hội thoại: dừng tiến trình của nó (nếu có), xoá dữ liệu trong SQLite và các file ảnh chỉ hội thoại đó dùng.
- Ảnh trong thư mục `attachments/` không thuộc hội thoại nào (dán rồi bỏ, không gửi) và cũ hơn 1 ngày: xoá khi khởi động app.
- Không xoá phiên của CLI (file phiên do CLI tự quản).

## 6. Dữ liệu

SQLite một file `<app data>/history.sqlite` (WAL), Rust là bên duy nhất mở nó. Bảng tối thiểu (tên cột để người làm chọn):

- **conversations**: id, tiêu đề, thời điểm tạo/cập nhật, thư mục, agent/model/mức suy nghĩ chọn cuối, cờ chưa xem, trạng thái (rảnh / đang chạy / bị ngắt).
- **sessions**: hội thoại, agent, mã phiên CLI, tới lượt nào agent đó đã thấy (để tính "phần bỏ lỡ").
- **messages**: hội thoại, thứ tự, vai trò (user / assistant / notice), agent + model + mức suy nghĩ (với assistant), chữ (giữ marker ảnh như đợt 2), trạng thái (xong / bị ngắt / lỗi), thời điểm.
- **message_images**: tin nhắn, thứ tự, đường dẫn file.
- **tool_calls**: tin nhắn, thứ tự, loại, tên lệnh/đường dẫn, kết quả (≤ 64 KB cuối), mã thoát/trạng thái.
- Chỉ mục tìm kiếm cho tiêu đề + chữ tin nhắn (FTS5 hoặc tương đương).

Chữ câu trả lời đang chảy được ghi gộp (ví dụ mỗi ~0,5 giây và khi kết thúc lượt), không ghi từng mẩu.

## 7. Kiến trúc

**Cách lưu đã cân nhắc:**
- **A. SQLite trong Rust (rusqlite, bản đóng gói sẵn) — chọn.** Rust nhận sự kiện của mọi hội thoại kể cả hội thoại chạy ngầm, nên ghi ở Rust là tự nhiên; tìm nội dung nhanh; webview chỉ đọc qua vài lệnh có kiểm tra; giống T3 Code (SQLite riêng + mã phiên CLI).
- B. Mỗi hội thoại một file JSON: đơn giản nhưng tìm nội dung phải đọc hết file, ghi đè dễ hỏng khi đang chạy song song.
- C. Plugin SQL của Tauri gọi từ webview: webview chạy được câu SQL tuỳ ý, phá ranh giới an toàn của đợt 2.

**Luồng:**
- Mỗi sự kiện agent → **bộ ghi lịch sử** (Rust) ghi SQLite → sau đó mới qua `ui_event` lên webview (tên/kết quả lệnh bị bỏ ở bước này như cũ).
- Bộ chọn tiến trình (manager) giữ tối đa 4 tiến trình, có hàm khởi động "mới" hoặc "hỏi tiếp mã X".
- Handoff được tạo trong Rust từ SQLite lúc gửi (hàm thuần, kiểm thử được: đầu vào là danh sách mục + giới hạn, đầu ra là chữ handoff).
- Webview: lệnh đọc danh sách (kèm chuỗi tìm, phân trang), đọc một hội thoại, xoá một/tất cả; sự kiện "danh sách thay đổi" (đang chạy, chưa xem, tiêu đề mới). Dock giữ hội thoại đang mở + bản nháp từng hội thoại; hội thoại khác chỉ cần trạng thái trong danh sách.
- Thư mục hợp lệ = thư mục mặc định + thư mục đã chọn bằng hộp thoại + thư mục của các hội thoại trong SQLite.

## 8. Mục tiêu / thất bại

**Thành công khi:** mở app, bấm ☰, tìm được câu hỏi tuần trước bằng một chữ trong câu trả lời, mở ra hỏi tiếp và agent trả lời đúng ngữ cảnh; hỏi Claude trong lúc Codex đang chạy ở hội thoại khác; đổi Codex → Claude giữa hội thoại, hỏi tiếp, Claude biết Codex vừa chạy lệnh gì và kết quả ra sao.

**Thất bại dù chạy được:** giao diện bắt đầu giống IDE (hiện lệnh, kết quả lệnh); mở danh sách hay mở hội thoại dài bị chậm; đổi agent mà agent mới trả lời ngay khi chưa hỏi; lịch sử mất khi app bị tắt đột ngột; hội thoại xoá rồi mà ảnh vẫn nằm lại.

## 9. Để người làm tự quyết

Tên bảng/cột và cách đánh chỉ mục; cách gộp ghi chữ đang chảy; thời gian tương đối hiển thị; bố cục chi tiết bảng ☰ (theo phong cách kính mờ hiện có); cách thử resume bằng fake CLI trong test; chuỗi lời mở đầu handoff cụ thể (theo nội dung mục 5.5).

## 10. Khác với spec tổng (đã quyết)

- Spec tổng: "Đổi agent giữa chừng → hội thoại mới". **Nay:** đổi agent giữ hội thoại, dùng handoff (chủ dự án chọn, theo T3 Code).
- Spec tổng: giới hạn mềm "ví dụ 4" tiến trình. **Nay:** chốt 4; cả 4 đang trả lời thì từ chối gửi mới.
- Spec tổng không nói thời hạn lưu. **Nay:** giữ mãi đến khi xoá; có "Xoá tất cả".
- Spec tổng không lưu chi tiết lệnh. **Nay:** lưu kết quả lệnh phía Rust để handoff, không hiện ra giao diện.

## 11. Chốt thêm sau khi rà (quyết định của người viết spec, chủ dự án xem lại)

1. **Tiến trình gắn với (hội thoại, agent).** Đổi Codex → Claude thì tiến trình Codex của hội thoại vẫn sống tới khi rảnh 10 phút hoặc bị đẩy ra khi vượt 4; nó tính vào giới hạn 4. Quay lại Codex mà tiến trình còn sống thì dùng luôn, không thì hỏi tiếp phiên. Xoá/dừng hội thoại là dừng mọi tiến trình của nó. Bảng `sessions` khoá theo (hội thoại, agent).
2. **Mất phiên giữa lượt thì không tự gửi lại.** Cách "mở phiên mới + handoff toàn bộ" chỉ dùng khi hỏi tiếp thất bại **trước khi** câu hỏi được agent nhận. Đã nhận rồi mà tiến trình chết/mất phiên: giữ phần trả lời dở, đánh dấu "lỗi", người dùng tự gửi lại (tránh chạy lệnh hai lần).
3. **Câu bắt đầu bằng `/` (lệnh của agent) không mang handoff**; handoff vẫn chờ và đi cùng câu thường tiếp theo. Câu có `$skill` (Codex) mang handoff bình thường (skill đi riêng như đợt 2). Handoff luôn là phần chữ đặt trước câu hỏi trong cùng một lần gửi.
4. **Ảnh cũ trong handoff** được viết lại thành `[ảnh cũ #n, không gửi lại]`; chỉ ảnh thật sự gửi kèm câu mới mới mang dạng `[Image #n]`.
5. **Tìm kiếm** không phân biệt dấu và hoa/thường ("hoi thoai" tìm ra "hội thoại"), khớp cả một phần chữ. Rust lưu thêm bản chữ đã bỏ dấu để tìm (FTS5 trigram hoặc quét LIKE — người làm chọn, có test tìm tiếng Việt).
6. **"Agent đã thấy tới đâu"**: một câu hỏi tính là đã thấy khi agent nhận nó (gửi thành công); câu trả lời của chính agent đó (kể cả dở do Dừng/lỗi/app tắt) tính là đã thấy. Câu hỏi bị từ chối trước khi gửi (Busy, ảnh thiếu) không tính. Khi fallback mở phiên mới thì phiên cũ bị bỏ, mốc tính lại từ phiên mới.
7. **Không che thông tin trong handoff** (chủ dự án chọn, như T3 Code): lệnh và kết quả lệnh (2.000 ký tự cuối mỗi lệnh) được gửi nguyên văn cho agent mới, tức là sang nhà cung cấp của agent đó. Đây là ngoại lệ đã chấp nhận của câu "lịch sử không gửi lên mạng" ở mục 3: chỉ phần handoff, chỉ tới agent người dùng tự chọn.
8. **Lệnh webview gọi**: `open_conversation` (Rust biết hội thoại nào đang mở, xoá cờ chưa xem; câu trả lời xong ở hội thoại đang mở thì không bật cờ), `switch_agent` (Rust ghi dòng "Đã chuyển sang X" và lựa chọn agent/model/mức suy nghĩ của hội thoại), `set_choice` (đổi model/mức trong cùng agent), cùng các lệnh đọc/xoá ở mục 7. Rust kiểm tra mọi tham số (agent hợp lệ, hội thoại tồn tại, không đổi agent khi đang chạy).

**Lưu ý giao thức cho người làm:**
- agy `session/load` phát lại cả hội thoại cũ dưới dạng `session/update`: phải bỏ các sự kiện này cho tới khi `session/load` trả lời, không ghi lại vào SQLite hay hiện lên dock.
- Claude có thể báo `session_id` khác sau `--resume`: luôn cập nhật mã phiên theo message `system`/`init` mới nhất.

