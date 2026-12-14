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
  err_quota_exceeded: { vi: "Tài khoản đã hết quota của khung giới hạn hiện tại.", en: "The account has used up the current quota window." },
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
  history_unsaved: { vi: "Một phần chat này chưa lưu được vào lịch sử (đang thử lại). Thoát lúc này sẽ mất phần đó.", en: "Part of this chat could not be saved to the history yet (trying again). Quitting now would lose it." },
  quit_blocked: { vi: "{n} phần trả lời chưa lưu được vào lịch sử. Thoát lúc này sẽ mất chúng.", en: "{n} part(s) of answers could not be saved to the history. Quitting now loses them." },
  quit_retry: { vi: "Thử lại", en: "Try again" },
  quit_stay: { vi: "Ở lại", en: "Stay open" },
  quit_anyway: { vi: "Vẫn thoát", en: "Quit anyway" },
  settingsSoon: { vi: "Bảng cài đặt sẽ có ở bản tiếp theo. Hiện tại: phím tắt {hotkey}.", en: "The settings panel lands in the next version. Current hotkey: {hotkey}." },
  thinkingLevel: { vi: "Mức suy nghĩ", en: "Thinking level" },
  pickLoading: { vi: "Đang tải danh sách model…", en: "Loading models…" },
  pickNotFound: { vi: "Chưa cài {cli}. Kiểm tra bằng:", en: "{cli} is not installed. Check with:" },
  pickSignedOut: { vi: "{agent} chưa đăng nhập trên máy này. Chạy:", en: "{agent} is not signed in on this machine. Run:" },
  pickFailed: { vi: "Không đọc được danh sách model của {agent}.", en: "Couldn't read {agent}'s model list." },
  chipTitle: { vi: "Agent, model và mức suy nghĩ", en: "Agent, model and thinking level" },
  acCommands: { vi: "Lệnh và skill của {agent}", en: "{agent} commands and skills" },
  acSkills: { vi: "Skill của {agent}", en: "{agent} skills" },
  acFiles: { vi: "File trong thư mục làm việc", en: "Files in the working folder" },
  acNoDollar: { vi: "{agent} không dùng $. Skill nằm trong /", en: "{agent} has no $ skills. Use / instead" },
  acNone: { vi: "Không tìm thấy", en: "No matches" },
  cmd_new: { vi: "Hội thoại mới", en: "New chat" },
  cmd_model: { vi: "Đổi model", en: "Switch model" },
  cmd_clear: { vi: "Xoá khung chat", en: "Clear chat" },
  askPlaceholderImages: { vi: "Hỏi bất cứ điều gì… (dán hoặc kéo ảnh vào đây)", en: "Ask anything… (paste or drop images here)" },
  attachmentMissing: { vi: "Không tìm thấy một ảnh đã đính kèm. Hãy đính kèm lại.", en: "An attached image could not be found. Attach it again." },
  imagesSaving: { vi: "Đang lưu ảnh, gửi lại sau giây lát.", en: "Images are still being saved. Send again in a moment." },
  removeImage: { vi: "Bỏ ảnh", en: "Remove image" },
  closeImage: { vi: "Đóng ảnh", en: "Close image" },
  imageTooLarge: { vi: "Ảnh lớn hơn 5 MB nên không đính kèm được.", en: "Images over 5 MB can't be attached." },
  imageUnsupported: { vi: "Chỉ nhận ảnh PNG, JPEG, GIF hoặc WebP.", en: "Only PNG, JPEG, GIF or WebP images can be attached." },
  tooManyImages: { vi: "Mỗi tin nhắn tối đa 10 ảnh.", en: "Up to 10 images per message." },
  notice_images_unsupported: { vi: "Agent này không nhận ảnh. Tin nhắn chưa được gửi.", en: "This agent doesn't accept images. The message was not sent." },
  notice_switched: { vi: "Đã chuyển sang {agent}", en: "Switched to {agent}" },
  notice_context_moved: { vi: "Agent không còn nhớ phiên cũ: đã mở phiên mới và chuyển lại phần chat trước.", en: "The agent no longer had the old session: a new session was started with the earlier chat." },
  history: { vi: "Lịch sử hội thoại", en: "Chat history" },
  searchHistory: { vi: "Tìm trong hội thoại…", en: "Search chats…" },
  deleteChat: { vi: "Xoá hội thoại", en: "Delete chat" },
  deleteAll: { vi: "Xoá tất cả", en: "Delete all" },
  deleteAllConfirm: { vi: "Xoá tất cả hội thoại và ảnh của chúng? Không hoàn tác được.", en: "Delete every chat and its images? This cannot be undone." },
  deleteConfirm: { vi: "Xoá hội thoại này?", en: "Delete this chat?" },
  noChats: { vi: "Chưa có hội thoại nào.", en: "No chats yet." },
  noMatches: { vi: "Không tìm thấy hội thoại nào.", en: "No chats match." },
  interrupted: { vi: "Câu trả lời bị ngắt (app đã đóng).", en: "The reply was cut off (the app closed)." },
  answerFailed: { vi: "Câu trả lời dừng vì lỗi.", en: "The reply stopped with an error." },
  err_send: { vi: "Tin nhắn chưa được gửi. Thử gửi lại.", en: "The message was not sent. Try sending it again." },
  err_history: { vi: "Không ghi được lịch sử nên tin nhắn chưa được gửi.", en: "The history could not be written, so the message was not sent." },
  imageMissing: { vi: "Ảnh không còn", en: "Image missing" },
  err_storage: { vi: "Không mở được file lịch sử nên chưa gửi hay xoá được gì. Hãy khởi động lại Edgemate.", en: "The history file could not be opened, so nothing can be sent or deleted. Restart Edgemate." },
  err_gone: { vi: "Cuộc trò chuyện này đã bị xoá.", en: "This chat was deleted." },
  err_cleanup: { vi: "Đã xoá cuộc trò chuyện, nhưng còn vài ảnh chưa xoá được (sẽ thử lại sau).", en: "The chat was deleted, but some of its images could not be removed yet (tried again later)." },
  err_delete: { vi: "Không xoá được cuộc trò chuyện này.", en: "This chat could not be deleted." },
  err_delete_some: { vi: "Có cuộc trò chuyện không xoá được.", en: "Some chats could not be deleted." },
  catalogLoading: { vi: "Đang đọc danh sách model và skill của thư mục này. Gửi lại sau giây lát.", en: "Reading this folder's models and skills. Send again in a moment." },
  err_slot_soon: { vi: "Đang giải phóng chỗ cho agent (kiểm tra model hoặc đóng tiến trình cũ). Gửi lại sau giây lát.", en: "Making room for the agent (a model check or an old process closing). Send again in a moment." },
  err_use_switch: { vi: "Chat này đang ở agent khác: hãy đổi agent trước khi gửi.", en: "This chat is set to another agent: switch agents before sending." },
  err_limit: { vi: "Đang có 4 câu trả lời chạy. Chờ một cái xong rồi gửi lại.", en: "Four replies are running. Wait for one to finish, then send again." },
  running: { vi: "Đang trả lời", en: "Replying" },
  unreadReply: { vi: "Có trả lời mới", en: "New reply" },
  notice_context_pending: { vi: "Agent không còn nhớ phiên cũ: lệnh chạy ở phiên mới, phần chat trước sẽ gửi kèm câu hỏi tiếp theo.", en: "The agent no longer had the old session: the command ran in a new one, and the earlier chat goes with your next question." },
  notice_context_unsent: { vi: "Agent không còn nhớ phiên cũ và chưa mở được phiên mới: phần chat trước sẽ gửi kèm câu hỏi tiếp theo.", en: "The agent no longer had the old session and a new one did not start: the earlier chat goes with your next question." },
  notice_effort_next_chat: { vi: "Mức suy nghĩ mới sẽ áp dụng từ hội thoại sau.", en: "The new thinking level applies from the next chat." },
  ctxPopover: { vi: "{used} / {window} token", en: "{used} / {window} tokens" },
  ctxLeft: { vi: "còn lại {left}", en: "{left} left" },
  ctxCompactAt: { vi: "Agent tự nén khi đạt {n} token", en: "The agent compacts itself at {n} tokens" },
  ctxCompacted: { vi: "Agent vừa tự nén cuộc trò chuyện", en: "The agent just compacted the conversation" },
  ctxUpdatedAt: { vi: "cập nhật lúc {time}", en: "updated at {time}" },
  ctxNone: { vi: "Chưa có số liệu về ngữ cảnh", en: "No context figures yet" },
  ctxTitle: { vi: "Ngữ cảnh đã dùng", en: "Context used" },
  quotaTitle: { vi: "Quota", en: "Quota" },
  quotaOthers: { vi: "Agent khác", en: "Other agents" },
  quotaNone: { vi: "Claude báo quota trong lúc trả lời; chưa có số liệu", en: "Claude reports quota while it replies; no figures yet" },
  quotaNoData: { vi: "chưa có số liệu", en: "no figures yet" },
  quotaExpired: { vi: "đã đặt lại, chờ cập nhật", en: "reset, waiting for an update" },
  quotaAllExpired: { vi: "đã đặt lại, sẽ cập nhật ở lượt tới", en: "reset, will update on the next turn" },
  quotaResetIn: { vi: "đặt lại sau {t}", en: "resets in {t}" },
  quotaResetAt: { vi: "đặt lại lúc {t}", en: "resets at {t}" },
  quotaNoReport: { vi: "agy không báo quota", en: "agy does not report quota" },
  signedOutShort: { vi: "chưa đăng nhập", en: "not signed in" },
  notInstalledShort: { vi: "chưa cài", en: "not installed" },
  quotaOther: { vi: "Khác", en: "Other" },
} as const;

/** Text for a notice code (unknown codes fall back to the restart notice). */
export function noticeText(code: string, lang: Lang, agentName: (agent: string) => string = (a) => a): string {
  if (code.startsWith("switched:")) return t("notice_switched", lang, { agent: agentName(code.slice("switched:".length)) });
  if (code === "context_moved") return t("notice_context_moved", lang);
  if (code === "context_pending") return t("notice_context_pending", lang);
  if (code === "context_unsent") return t("notice_context_unsent", lang);
  if (code === "images_unsupported") return t("notice_images_unsupported", lang);
  if (code === "effort_next_chat") return t("notice_effort_next_chat", lang);
  return t("contextLost", lang);
}

export type MsgKey = keyof typeof MESSAGES;
export const allKeys = Object.keys(MESSAGES) as MsgKey[];

export function detectLanguage(locale: string): Lang {
  return locale.toLowerCase().startsWith("vi") ? "vi" : "en";
}

export function t(key: MsgKey, lang: Lang, vars: Record<string, string | number> = {}): string {
  return MESSAGES[key][lang].replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? ""));
}
