# Kế hoạch và Báo cáo Kiểm thử Sửa lỗi `rs-telex` trên Ubuntu 26.04 LTS

Tài liệu này tổng hợp kế hoạch kỹ thuật, kết quả chạy giả lập kiểm thử (Fuzzing & Stress Testing) bộ gõ trên môi trường máy ảo, kiến trúc tích hợp **AI Typing Agent ([onnx-community/Qwen2.5-0.5B-Instruct](https://huggingface.co/onnx-community/Qwen2.5-0.5B-Instruct))**, và toàn bộ các bản vá đã được áp dụng vào mã nguồn `rs-telex` để tương thích trên **Ubuntu 26.04 LTS (Resolute Raccoon — GNOME 50 thuần Wayland)** mà **không hiện gạch dưới (Zero-Preedit)**.

## 1. Phân tích Nguyên nhân Gốc rễ về Kiến trúc IBus / Wayland

| Tệp mã nguồn | Vấn đề trong phiên bản cũ | Hậu quả thực tế trên Ubuntu 26.04 LTS |
| --- | --- | --- |
| `rs-telex/src/ibus/engine.rs` | Chỉ gọi cứng `delete_surrounding_text` khi nhận `TelexAction::Replace`, không có nhánh dự phòng `forward_key_event(BackSpace)` | Không xóa được ký tự cũ trên Terminal ([Ptyxis](https://ubuntu.com/desktop/docs/en/latest/how-to/change-the-default-terminal/), GNOME Terminal, Alacritty, Kitty), XWayland và terminal tích hợp, gây nhân đôi từ (`chaochào`) |
| `rs-telex/src/ibus/engine.rs` | Kiểm tra đồng bộ `before_cursor.ends_with(prev_composed)` trên dữ liệu `SetSurroundingText` bất đồng bộ và tính theo byte UTF-8 | Khi gõ `"d d e e r"` (`để`), ký tự `'đ'` (2 bytes UTF-8) và phím `PassThrough('e')` làm lệch kiểm tra hậu tố khiến phím 4 và 5 rớt sang `ForwardKeyEvent`, biến `"để"` thành `"đeêể"`. Đã sửa bằng cách giữ cố định `SurroundingText` xuyên suốt từ khi ứng dụng hỗ trợ `IBUS_CAP_SURROUNDING_TEXT` ([IBus.Engine](https://lazka.github.io/pgi-docs/IBus-1.0/classes/Engine.html)) |
| `rs-telex/src/telex.rs` | Luôn xóa toàn bộ độ dài từ (`backspaces = old_len`) và chèn lại cả từ ở mỗi phím biến âm hoặc dấu thanh | Xóa lùi về 0 ký tự làm đóng sập popup gợi ý code (IntelliSense / Autocomplete) trong VS Code và [JetBrains IDEs](https://youtrack.jetbrains.com/tickets/JBR-5672/Wayland-support-input-methods) ở mỗi lần bấm phím dấu |
| `rs-telex/src/ibus/engine.rs` | Chặn mọi ký tự không phải chữ cái (`!ch.is_alphabetic()`) trước khi đưa vào `TelexBuffer`, bao gồm cả dấu gạch dưới `_` | Làm hỏng nhận diện `snake_case` (`my_var` bị tách thành `my` + `_` + `var` $\rightarrow$ `my_vả`) |
| `rs-telex/src/ibus/engine.rs` | Kiểm tra tổ hợp `Ctrl + Shift` sau bộ lọc `is_modifier_key`, đồng thời không hủy trạng thái `undo_history` khi kết thúc từ | Phím tắt `Ctrl + Shift` không hoạt động; nhấn `Ctrl + Z` trong IDE bị bộ gõ chặn nhầm và chèn lại từ tiếng Việt cũ |
| `rs-telex/src/telex.rs` & `engine.rs` | Trả về `TelexAction::PassThrough('\0')` khi gõ `chf`, `nghx` nhưng `engine.rs` lại trả về `false` cho IBus | Phím `f`, `x` vẫn lọt xuống màn hình ứng dụng trong khi bộ đệm nội bộ không lưu, gây lệch số lượng `BackSpace` ở nguyên âm tiếp theo |

## 2. Báo cáo 9 Bugs Thuật toán Gõ Phát hiện và Khắc phục

| STT | Nhóm lỗi khi gõ | Đầu vào thử nghiệm | Kết quả lỗi trước khi sửa | Kết quả chuẩn sau khi sửa | Nguyên nhân & Cách khắc phục |
| --- | --- | --- | --- | --- | --- |
| **1** | **Hỏng toàn bộ họ từ `quă-`** | `quaw`, `quawn`, `quanw`, `quawns`, `quansw`, `quawng`, `quangw` | `qưa`, `qưan`, `qứan`, `qưán` (2 dấu), `qưang` | `quă`, `quăn`, `quắn`, `quăng` | Case 4 (`ua` $\rightarrow$ `ưa`) và Case 7 (`u` $\rightarrow$ `ư`) trong `telex.rs` không bỏ qua chữ `u` thuộc cụm phụ âm đầu `qu`. Đã thêm kiểm tra `starts_with_qu`. |
| **2** | **Kẹt dấu thanh ở nguyên âm đầu khi gõ mũ/móc sau dấu thanh** | `tiese`, `tiefe`, `cuoso`, `muofo`, `tuosw`, `buosw`, `yeuse` | `tíê`, `tìê`, `cúô`, `mùô`, `tứơ`, `bứơ`, `ýêu` | `tiế`, `tiề`, `cuố`, `muồ`, `tướ`, `bướ`, `yếu` | `try_modify_vowel_or_d` không gọi `rebalance_tone_str` sau khi gắn mũ/móc cho nguyên âm thứ hai. Đã bổ sung hàm `finish_vowel_modification`. |
| **3** | **Hỏng kiểu gõ `tuwongf`, `nuwocs`, `nguwoif` (1 lần phím `w`)** | `tuwongf`, `dduwongf`, `nuwocs`, `duwocj`, `nguwoif`, `muwoif` | `tuwongf`, `đuwongf`, `nuwocs`, `duwocj`, `nguwoif`, `muwoif` | `tường`, `đường`, `nước`, `dược`, `người`, `mười` | Cụm trung gian `"ưo"` chưa có trong `is_valid_vietnamese_vowel_cluster` và chưa tự động chuẩn hóa thành `"ươ"` khi có phụ âm/bán nguyên âm cuối. Đã thêm `normalize_uo_horn_str`. |
| **4** | **Từ chối bỏ dấu cho vần `uay`, `uây`, `oây` và `cuusw`** | `khuayr`, `khuaayr`, `khuayar`, `khuayra`, `xoaays`, `cuusw` | `khuayr`, `khuaayr`, `khuayar`, `khuayra`, `xoaays`, `cuusw` | `khuảy`, `khuẩy`, `xoấy`, `cứu` | Bổ sung các vần `"uay"`, `"uây"`, `"uai"`, `"oây"`, `"uu"`, `"ưo"`, `"ưoi"`, `"ưou"` vào `syllable.rs`. |
| **5** | **Mất chữ hoa khi hoàn tác dấu mũ (`AAA`, `EEE`, `OOO`)** | `AAA`, `EEE`, `OOO` | `aA`, `eE`, `oO` | `AA`, `EE`, `OO` | Nhánh hoàn tác mũ trong `telex.rs` truyền cứng ký tự thường `'a'`, `'e'`, `'o'` vào `apply_tone`. Đã sửa để kiểm tra `ch.is_uppercase()`. |
| **6** | **Lỗi chữ hoa `'Đ'` trong `DDAF NAWNGX`** | `DDAF NAWNGX` | `DDAF NẴNG` | `ĐÀ NẴNG` | `to_ascii_lowercase()` trong `syllable.rs` không hạ chữ hoa Unicode `'Đ'` thành `'đ'`, khiến `parse_syllable` đẩy `'Đ'` vào cụm nguyên âm `"đa"` không hợp lệ. Đã đổi sang `.to_lowercase()`. |
| **7** | **Biến dạng từ tiếng Anh bắt đầu bằng phụ âm đơn `f-`, `j-`, `z-`** | `for`, `form`, `first`, `file`, `find`, `json`, `zero` | `fỏ`, `fỏm`, `fít`, `fỉle`, `fỉnd`, `jón`, `zẻo` | `for`, `form`, `first`, `file`, `find`, `json`, `zero` | Đổi điều kiện kiểm tra phụ âm đầu không phải tiếng Việt trong `syllable.rs` từ `>= 2` sang `!leading_consonants.is_empty()`. |
| **8** | **Biến `d` thành `đ` trên từ có cụm nguyên âm tiếng Anh (`dead`, `defined`)** | `dead`, `defined`, `died`, `deed` | `đea`, `đêìn`, `đie`, `đê` | `dead`, `defined`, `died`, `deed` | Kiểm tra `is_valid_vietnamese_vowel_cluster` trước khi biến `d` đầu từ thành `đ`. |
| **9** | **Biến dạng các từ khóa lập trình & Linux thông dụng** | `user`, `uses`, `sort`, `term`, `text`, `this`, `turn`, `does`, `down` | `ủe`, `ues`, `sỏt`, `tẻm`, `tẽt`, `thí`, `tủn`, `dóe`, `dơn` | `user`, `uses`, `sort`, `term`, `text`, `this`, `turn`, `does`, `down` | Bổ sung các từ khóa tiếng Anh/IDE phổ biến vào `is_programming_or_english` và `is_exact_code_keyword`. |

## 3. Tích hợp AI Typing Agent (`onnx-community/Qwen2.5-0.5B-Instruct`)

Để kiểm tra chính tả theo ngữ cảnh và gợi ý từ tiếp theo cho cả **tiếng Việt** và **tiếng Anh** mà **tuyệt đối không gây gạch chân (Zero-Preedit)** và **không chặn luồng gõ phím (`process_key_event` < 1ms)**:

* **Model sử dụng:** [onnx-community/Qwen2.5-0.5B-Instruct](https://huggingface.co/onnx-community/Qwen2.5-0.5B-Instruct) (sử dụng bản lượng tử hóa `onnx/model_int8.onnx` ~523 MB hoặc `onnx/model_q4f16.onnx` ~373 MB trong thư mục [onnx/](https://huggingface.co/onnx-community/Qwen2.5-0.5B-Instruct/tree/main/onnx) kèm [tokenizer.json](https://huggingface.co/onnx-community/Qwen2.5-0.5B-Instruct/blob/main/tokenizer.json)).
* **Kiến trúc bất đồng bộ 2 tầng (`rs-telex/src/agent.rs` & `scripts/qwen_onnx_worker.py`):**
  1. **Tầng 1 (Instant Bilingual N-gram & Contextual Spell Engine trong Rust, độ trễ `< 0.1ms`):** Phát hiện tức thì các lỗi chính tả/đồng âm ghép từ tiếng Việt (`"sử lý"` $\rightarrow$ `"xử lý"`, `"bổ xung"` $\rightarrow$ `"bổ sung"`, `"xác xuất"` $\rightarrow$ `"xác suất"`, `"chuẩn đoán"` $\rightarrow$ `"chẩn đoán"`, `"dữ lệu"` $\rightarrow$ `"dữ liệu"`), lỗi gõ tiếng Anh/Code (`"teh"` $\rightarrow$ `"the"`, `"funtion"` $\rightarrow$ `"function"`, `"improt"` $\rightarrow$ `"import"`) và gợi ý 3 từ tiếp theo ngay khi bấm `Space`.
  2. **Tầng 2 (Background ONNX Worker `Qwen2.5-0.5B-Instruct` qua `mpsc::SyncSender`):** Luồng nền trong `TypingAgent` giao tiếp qua JSON-lines IPC với daemon `scripts/qwen_onnx_worker.py` chạy `onnxruntime`, tự động suy luận ngữ cảnh câu song ngữ Việt–Anh mà không làm trễ phím bấm.
* **Hiển thị Zero-Preedit qua `IBus.Engine.UpdateAuxiliaryText` & Hệ thống Phím tắt Home-Row Không Trùng IDE:**
  * Mọi gợi ý sửa chính tả và từ tiếp theo được đẩy lên thanh nổi phụ trợ của IBus (`update_auxiliary_text` / `hide_auxiliary_text`), **không dùng `update_preedit_text`**, nên văn bản trong trình soạn thảo không bao giờ bị gạch chân:
    * Thanh hiển thị mẫu: `Sửa: "sử lý" → "xử lý" [Ctrl+;]  |  Gợi ý: 1.dữ liệu  2.hệ thống  3.lỗi [Ctrl+' | Alt+[ ] \]`
  * **Phím tắt đặt ngay tại hàng phím cơ sở (Home Row), tránh hoàn toàn `Ctrl+.` (Quick Fix của VS Code) và `Alt+1..3` (Tool Windows của JetBrains / Chuyển Tab trình duyệt):**
    * **`Ctrl + ;` (phím chấm phẩy ngay dưới ngón út phải trên Home Row):** Tự động xóa từ/cụm từ bị sai chính tả vừa gõ và thay thế bằng từ đúng ngay tại chỗ.
    * **`Ctrl + '` (phím nháy đơn ngay cạnh phím `;` trên Home Row):** Chèn nhanh từ gợi ý số 1 (`#1` — từ có xác suất cao nhất) mà không cần rời tay khỏi hàng phím cơ sở.
    * **`Alt + [` , `Alt + ]` , `Alt + \` (3 phím liền kề ngay phía trên `;` và `'`):** Chèn trực tiếp từ gợi ý số 1, số 2 hoặc số 3.
    * Tất cả các phím tắt trên **chỉ kích hoạt khi thanh gợi ý AI đang hiển thị ngay sau dấu `Space`**; trong mọi lúc khác, phím bấm được trả nguyên vẹn (`false`) cho IDE.

## 4. Hướng dẫn Build, Cài đặt Model ONNX và Chạy Kiểm thử trên Ubuntu 26.04 LTS

```bash
# 1. Giải nén mã nguồn đã vá
unzip rs-telex-ubuntu-26.04-fixed.zip
cd rs-telex-fix-typing-engine-improvements

# 2. Chạy toàn bộ bộ kiểm thử (28 unit tests bao gồm test_ai_agent_spell_correction_and_next_word_prediction)
cargo test

# 3. Chạy thử nghiệm AI Typing Agent trên CLI
cargo run -- --agent-test

# 4. (Tùy chọn) Tải model onnx-community/Qwen2.5-0.5B-Instruct (model_int8.onnx + tokenizer.json)
make install-model

# 5. Cài đặt và nạp lại bộ gõ vào IBus
make reload
```