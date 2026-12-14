export type Lang = "vi" | "en";

const MESSAGES = {
  askPlaceholder: { vi: "Hỏi bất cứ điều gì…", en: "Ask anything…" },
  newChat: { vi: "Hội thoại mới", en: "New chat" },
  newChatWith: { vi: "Hội thoại mới · {agent}", en: "New chat · {agent}" },
  send: { vi: "Gửi", en: "Send" },
  stop: { vi: "Dừng", en: "Stop" },
  copy: { vi: "Copy", en: "Copy" },
  copied: { vi: "Đã copy", en: "Copied" },
  folderDefault: { vi: "Thư mục mặc định", en: "Default folder" },
  chooseFolder: { vi: "Thư mục làm việc (tuỳ chọn)", en: "Working folder (optional)" },
  folderLocked: { vi: "Thư mục đã cố định cho hội thoại này. Mở hội thoại mới để đổi.", en: "The folder is fixed for this chat. Start a new chat to change it." },
  contextLost: { vi: "Agent đã được khởi động lại và không còn nhớ các tin nhắn trước trong hội thoại này.", en: "The agent was restarted and no longer remembers earlier messages in this chat." },
  err_session_lost: { vi: "Phiên của agent đã hết hạn. Gửi lại để mở phiên mới.", en: "The agent's session expired. Send again to start a new one." },
  copyFailed: { vi: "Không copy được", en: "Copy failed" },
  err_not_found: { vi: "Không tìm thấy CLI của agent. Hãy cài nó, hoặc kiểm tra PATH.", en: "The agent's CLI was not found. Install it or check your PATH." },
  err_auth_required: { vi: "Agent chưa đăng nhập hoặc phiên đăng nhập đã hết hạn.", en: "The agent is not signed in, or the sign-in expired." },
  err_start_timeout: { vi: "Agent không khởi động được trong 30 giây.", en: "The agent did not start within 30 seconds." },
  err_start_failed: { vi: "Agent không khởi động được.", en: "The agent failed to start." },
  err_crashed: { vi: "Agent dừng đột ngột. Gửi lại để khởi động agent mới.", en: "The agent stopped unexpectedly. Send again to start a new one." },
  err_request_failed: { vi: "Agent báo lỗi khi xử lý yêu cầu.", en: "The agent reported an error for this request." },
  err_busy: { vi: "Hội thoại này đang có một lượt trả lời.", en: "This chat already has a reply in progress." },
  newChatBlocked: { vi: "Hãy dừng lượt đang chạy trước khi mở hội thoại mới.", en: "Stop the running reply before starting a new chat." },
  dismiss: { vi: "Đóng", en: "Dismiss" },
  replying: { vi: "Đang trả lời…", en: "Replying…" },
  errorTitle: { vi: "Có lỗi xảy ra", en: "Something went wrong" },
  runThis: { vi: "Chạy lệnh này trong terminal:", en: "Run this in a terminal:" },
  hotkeyError: { vi: "Không đăng ký được phím tắt: {message}", en: "Could not register the hotkey: {message}" },
  menu: { vi: "Menu", en: "Menu" },
  hideDock: { vi: "Ẩn dock", en: "Hide dock" },
  settings: { vi: "Cài đặt…", en: "Settings…" },
  quit: { vi: "Thoát", en: "Quit" },
  settingsSoon: { vi: "Bảng cài đặt sẽ có ở bản tiếp theo. Hiện tại: phím tắt {hotkey}.", en: "The settings panel lands in the next version. Current hotkey: {hotkey}." },
} as const;

export type MsgKey = keyof typeof MESSAGES;
export const allKeys = Object.keys(MESSAGES) as MsgKey[];

export function detectLanguage(locale: string): Lang {
  return locale.toLowerCase().startsWith("vi") ? "vi" : "en";
}

export function t(key: MsgKey, lang: Lang, vars: Record<string, string | number> = {}): string {
  return MESSAGES[key][lang].replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? ""));
}
