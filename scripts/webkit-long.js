async function verifyLongChat(q, all, readingTop) {
  if (Math.abs(q(".chat").scrollTop - readingTop) > 1) throw Error("reader jumped")
  if (all(".chat .msg").length !== 500) throw Error("message count")
  if (all(".md pre").length !== 250 || all(".md .copy").length !== 250) throw Error("copy duplication")
  if (q(".md script,.md img,.md [onclick]")) throw Error("unsafe Markdown")
  if (!q(".md table") || !q(".me .imgbtn")) throw Error("missing fixture")
  if (q("textarea").value !== "đang nhập") throw Error("lost input")
}

window.auditLong = async ({q, all, until}) => {
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  const pause = () => new Promise(resolve => setTimeout(resolve, 80));
  const rows = ["a","b"].map(id => ({id, title:id, updated_at:Date.now(), agent:"codex", running:false}));
  const ipc = window.__TAURI_INTERNALS__, invoke = ipc.invoke.bind(ipc);
  let round = 0, release;
  const md = "| x | y |\n|---|---|\n| 1 | 2 |\n\n```js\nconst n = 1;\n```\n\n<script>void 0</script><b onclick='void 0'>test</b>";
  ipc.invoke = async (cmd, args) => {
    if (cmd === "list_conversations") return rows;
    if (cmd === "image_data") {
      if (args.path.endsWith("-225.png")) await new Promise(r => release = r);
      return window.previewImage;
    }
    if (cmd === "load_conversation") return {
      id:args.id, folder:"/mock", running:false, choice:{agent:"codex",model:null,effort:null},
      messages:Array.from({length:250}, (_,i) => [
        {seq:2*i+1,role:"user",text:args.id + i,agent:null,status:"done",tools:[],images:i%25 ? [] : ["/mock/" + round + "-" + i + ".png"]},
        {seq:2*i+2,role:"assistant",text:md,agent:"codex",status:"done",tools:[],images:[]},
      ]).flat(),
    };
    return invoke(cmd,args);
  };
  const chat = q(".chat"), box = q("textarea");
  const type = text => {box.value=text; box.dispatchEvent(new Event("input",{bubbles:true}));};
  const p95 = times => Math.round(times.sort((a,b) => a-b)[28]*10)/10;
  for (; round < 3; round++) {
    document.title = "BASE " + round;
    await pause();
    q(".history-toggle").click();
    await until("history", () => all(".hist .open").length === 2);
    const start = performance.now();
    all(".hist .open")[round%2].click();
    await until("render", () => release && all(".me .imgbtn").length === 9);
    await frame();
    const renderMs = Math.round(performance.now()-start);
    chat.scrollTop = chat.scrollHeight;
    await frame();
    if (Math.abs(chat.scrollHeight-chat.scrollTop-chat.clientHeight)>2) throw Error("bottom");
    chat.scrollTop = Math.floor(chat.scrollHeight/2);
    await frame();
    const readingTop = chat.scrollTop;
    release(); release = null;
    await until("last PNG", () => all(".me .imgbtn").length === 10);
    const input=[], scroll=[];
    for (let i=0;i<30;i++) {
      const t=performance.now();
      type(i%2 ? "đang nhập" : "đang nhập.");
      await frame(); input.push(performance.now()-t);
    }
    await verifyLongChat(q,all,readingTop);
    for (let i=0;i<30;i++) {
      const t=performance.now();
      chat.scrollTop += 24;
      await frame(); scroll.push(performance.now()-t);
    }
    if (chat.scrollTop <= readingTop) throw Error("scroll stalled");
    document.title = "LONG " + JSON.stringify({round,messages:500,copyButtons:250,renderMs,inputP95Ms:p95(input),scrollP95Ms:p95(scroll)});
    await pause();
  }
  document.title = "WEBKIT PASS long chat";
};
