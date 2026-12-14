// Test fixture: echoes each JSON line back as {"echo": value}.
import readline from "node:readline";
const out = (v) => process.stdout.write(JSON.stringify(v) + "\n");
out({ pid: process.pid });
if (process.env.ECHO_GARBAGE === "1") process.stdout.write("not json\n");
const rl = readline.createInterface({ input: process.stdin });
rl.on("line", (l) => {
  const v = JSON.parse(l);
  if (v.exit) process.exit(0);
  out({ echo: v });
});
