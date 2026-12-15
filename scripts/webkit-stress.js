// Repeated-interaction audit. Node imports it for the count test; webkit-smoke.py strips
// "export " and injects it into the isolated Xvfb view next to webkit-smoke.js.
export function verifyCounts(actual) {
  const expected = { switches: 100, popups: 100, previews: 50, visibility: 100 };
  for (const [name, count] of Object.entries(expected)) {
    if (actual[name] !== count) throw Error(`${name}: ${actual[name]} of ${count} cycles completed`);
  }
}

export async function auditStress({ q, all, until, click, emit, calls }) {
  const done = { switches: 0, popups: 0, previews: 0, visibility: 0 };
  let step = "start", serial = 0, total = 0;
  const fail = (error) => { document.title = `WEBKIT FAIL ${step}: ${error?.message ?? error} ${JSON.stringify(done)}`; };
  addEventListener("error", (e) => fail(e.message));
  addEventListener("unhandledrejection", (e) => fail(e.reason));
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
  const key = (name) => { document.title = `KEY ${name} ${++serial}`; };
  const box = q("textarea");
  const type = (value) => {
    box.value = value;
    box.dispatchEvent(new Event("input", { bubbles: true }));
  };
  // A real X11 click, then time for WebKit to deliver its AT-SPI notifications.
  async function act(control, check, label = "") {
    click(control);
    await until(`${step} ${label}`, check);
    await wait(80);
  }
  const closed = () => !q(".lb,.hist,.picker,.rpop") && document.activeElement === box;

  async function switchOnce(i) {
    await act(q(".chipbtn"), () => all(".picker .ag").length === 3, "open");
    const tab = all(".picker .ag")[[0, 2, 1][i % 3]];
    const before = calls("switch_agent");
    await act(tab, () => calls("switch_agent") === before + 1 && tab.matches(".on") && all(".mo").length > 1, "agent");
    // Picking a model resets the level to that model's default, so set the level afterwards.
    const name = i % 2 ? "Very long" : "Sonnet 4.6";
    await act(all(".mo")[i % 2], () => !q(".picker") && q(".model-chip").title.includes(name), "model");
    const effort = ["low", "high"][i % 2];
    await act(q(".chipbtn"), () => q(".eff button"), "reopen");
    await act(all(".eff button")[[0, 2][i % 2]], () => q(".eff button.on")?.textContent === effort, "effort");
    key("Escape");
    await until(`${step} close`, () => closed() && q(".model-chip").title.includes(`${name}`) && q(".model-chip").title.includes(effort));
    await wait(80);
  }

  async function popupOnce(i) {
    const kind = i % 4;
    if (kind === 0) {
      await act(all(".rings .ring")[0], () => q(".rpop .rmain"));
      await act(all(".rings .ring")[0], closed);
    } else if (kind === 1) {
      await act(all(".rings .ring")[1], () => all(".rwin").length === 2);
      await act(all(".rings .ring")[1], closed);
    } else {
      await act(q(kind === 2 ? ".history-toggle" : ".chipbtn"), () =>
        kind === 2 ? q(".hist input") === document.activeElement : q(".picker .ag"));
      key("Escape");
      await until(step, closed);
      await wait(80);
    }
  }

  async function previewOnce(i) {
    const draft = box.value;
    await act(q(".att .peek img"), () => q(".lb img")?.naturalWidth > 0);
    if (i % 3 === 0) key("Escape");
    else if (i % 3 === 1) click(q(".lb .x"));
    else document.title = `CLICK 20 120 ${++serial}`;
    await until(step, closed);
    await wait(80);
    if (box.value !== draft || !q(".att")) throw Error("lost image draft");
  }

  async function visibilityOnce(i) {
    type("");
    emit("dock-hidden");
    await until(`${step} hide`, () => q(".dock.away"));
    emit("dock-shown");
    await until(`${step} show`, () => !q(".dock.away") && document.activeElement === box);
    await frame();
    await frame();
    if (q(".dock.away") || document.activeElement !== q("textarea")) throw Error("hidden or unfocused");
    // Real X11 key presses, as a user would type right after the dock returns.
    document.title = `TYPE nhap${i} ${++serial}`;
    await until(`${step} typing`, () => box.value === "nhap" + i);
  }

  async function group(name, count, once) {
    for (let i = 0; i < count; i++) {
      step = `${name} ${i + 1}`;
      await once(i);
      done[name]++;
      if (++total % 10 === 0) document.title = `MEM ${name} ${done[name]}`;
      await wait(20);
    }
  }

  try {
    box.focus();
    type("Kiểm tra");
    box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await until("mock reply", () => q(".ai")?.textContent.includes("Xin chào") && !q(".chipbtn").disabled);
    document.title = "MEM startup 0";
    await wait(100);
    await group("switches", 100, switchOnce);
    await group("popups", 100, popupOnce);
    type("Bản nháp ");
    emit("files-dropping", { id: 1, count: 1 });
    await until("attachment", () => q(".att .peek img")?.naturalWidth > 0);
    box.focus();
    await group("previews", 50, previewOnce);
    await act(q(".att .rm"), () => !q(".att"));
    await group("visibility", 100, visibilityOnce);
    step = "counts";
    verifyCounts(done);
    document.title = "MEM end 0";
    await wait(100);
    document.title = `STRESS ${JSON.stringify(done)}`;
    await wait(100);
    document.title = "WEBKIT PASS stress with mock IPC";
  } catch (error) {
    fail(error);
  }
}
