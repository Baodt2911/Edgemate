// Fake one-shot CLI commands (`--version`, `auth status`, `login --status`, login, logout) for tests.
// Prints personal fields on purpose: Edgemate must not carry them anywhere.
import fs from "node:fs";
const env = process.env;
const args = process.argv.slice(2);
const log = (s) => env.FAKE_LOG && fs.appendFileSync(env.FAKE_LOG, s + "\n");
log("pid:" + process.pid);
log("argv:" + JSON.stringify(args));
const exit = (code) => process.exit(code);
// FAKE_STATE: a file holding "in" or "out"; sign-in/out commands change it and the status commands read it.
const signedIn = () => (env.FAKE_STATE && fs.existsSync(env.FAKE_STATE) ? fs.readFileSync(env.FAKE_STATE, "utf8").trim() === "in" : env.FAKE_SIGNED_OUT !== "1");
const setState = (v) => env.FAKE_STATE && fs.writeFileSync(env.FAKE_STATE, v);
const readLater = (fn) => (env.FAKE_READ_DELAY ? setTimeout(fn, Number(env.FAKE_READ_DELAY)) : fn());
const later = (fn) => (env.FAKE_DELAY ? setTimeout(fn, Number(env.FAKE_DELAY)) : fn());
const mode = args[0] === "--version" ? "version" : args.join(" ");
if (mode === "version") {
  if (env.FAKE_HANG_VERSION === "1") setInterval(() => {}, 1000);
  else {
    readLater(() => {
      process.stdout.write((env.FAKE_VERSION_OUT ?? "2.1.346 (Claude Code)") + "\n");
      exit(0);
    });
  }
} else if (mode === "auth status") {
  if (env.FAKE_HANG_STATUS === "1") setInterval(() => {}, 1000);
  else {
    readLater(() => {
      process.stdout.write(env.FAKE_AUTH_OUT ?? JSON.stringify({ loggedIn: signedIn(), authMethod: "claude.ai", apiProvider: "firstParty", email: "someone@example.com", orgId: "org-123", orgName: "Secret Org", subscriptionType: "team" }) + "\n");
      exit(Number(env.FAKE_AUTH_EXIT ?? 0));
    });
  }
} else if (mode === "login --status") {
  process.stdout.write("Logged in as someone@example.com (Secret Org)\n");
  process.stderr.write("token=abc123\n");
  exit(env.FAKE_STATE ? (signedIn() ? 0 : 1) : Number(env.FAKE_STATUS_EXIT ?? 0));
} else if (mode === "auth login" || mode === "auth login --claudeai" || mode === "login") {
  // FAKE_LOGIN_EXIT: how it ends (0 signs in; anything else leaves the state alone).
  const code = Number(env.FAKE_LOGIN_EXIT ?? 0);
  log("login:" + mode);
  if (env.FAKE_HANG_LOGIN === "1") setInterval(() => {}, 1000);
  else later(() => { if (code === 0) setState("in"); exit(code); });
} else if (mode === "auth logout" || mode === "logout") {
  log("logout:" + mode);
  later(() => { setState("out"); exit(Number(env.FAKE_LOGOUT_EXIT ?? 0)); });
} else {
  exit(2);
}
