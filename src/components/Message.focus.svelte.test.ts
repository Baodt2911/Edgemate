import { afterEach, expect, it, vi } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import Message from "./Message.svelte";

vi.mock("#lib/api", () => ({ openLocalFile: vi.fn() }));

let app: ReturnType<typeof mount> | null = null;
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

it("a re-render of the text moves focus off a replaced file button first", () => {
  const props = $state({ role: "assistant", text: "[Open](C:/Work/a.html)", lang: "en", convId: "chat-1" });
  app = mount(Message, { target: document.body, props: props as never });
  flushSync();
  const b = document.querySelector<HTMLButtonElement>(".fopen")!;
  b.focus();
  expect(document.activeElement).toBe(b);
  props.text = "[Open](C:/Work/a.html) and more";
  flushSync();
  expect(document.activeElement).not.toBe(document.body);
  expect(document.activeElement?.classList.contains("md")).toBe(true);
});
