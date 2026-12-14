// Test fixture: echoes each JSON line back as {"echo": value}.
import readline from "node:readline";
import { spawn } from "node:child_process";
const out = (v) => process.stdout.write(JSON.stringify(v) + "\n");
out({ pid: process.pid });
if (process.env.ECHO_GARBAGE === "1") process.stdout.write("not json\n");
if (process.env.ECHO_BADUTF8 === "1") process.stdout.write(Buffer.from([0xff, 0xfe, 0x7b, 0x0a]));
if (process.env.ECHO_HELPER === "1") {
  // A helper in the same process group that keeps our stdout open after we exit.
  const h = spawn("sleep", ["30"], { stdio: ["ignore", "inherit", "ignore"] });
  out({ helper: h.pid });
  h.unref();
}
if (process.env.ECHO_STALL === "1") {
  out({ stalled: true });
  process.stdin.pause();
  setInterval(() => {}, 1000);
} else {
  const rl = readline.createInterface({ input: process.stdin });
  rl.on("line", (l) => {
    const v = JSON.parse(l);
    if (v.exit) process.exit(0);
    out({ echo: v });
  });
}
