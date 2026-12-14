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
  contextLost: { vi: "Agent đã được khởi động lại sau thời gian rảnh và không còn nhớ các tin nhắn trước trong hội thoại này.", en: "The agent was restarted after being idle and no longer remembers earlier messages in this chat." },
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
