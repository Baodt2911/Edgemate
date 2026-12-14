// Fake one-shot CLI commands (`--version`, `auth status`, `login --status`, login, logout) for tests.
// Prints personal fields on purpose: Edgemate must not carry them anywhere.
import fs from "node:fs";
const env = process.env;
const args = process.argv.slice(2);
const log = (s) => env.FAKE_LOG && fs.appendFileSync(env.FAKE_LOG, s + "\n");
log("pid:" + process.pid);
log("argv:" + JSON.stringify(args));
const exit = (code) => process.exit(code);
const mode = args[0] === "--version" ? "version" : args.join(" ");
if (mode === "version") {
  if (env.FAKE_HANG_VERSION === "1") setInterval(() => {}, 1000);
  else {
    process.stdout.write((env.FAKE_VERSION_OUT ?? "2.1.346 (Claude Code)") + "\n");
    exit(0);
  }
} else if (mode === "auth status") {
  if (env.FAKE_HANG_STATUS === "1") setInterval(() => {}, 1000);
  else {
    process.stdout.write(env.FAKE_AUTH_OUT ?? JSON.stringify({ loggedIn: true, authMethod: "claude.ai", apiProvider: "firstParty", email: "someone@example.com", orgId: "org-123", orgName: "Secret Org", subscriptionType: "team" }) + "\n");
    exit(Number(env.FAKE_AUTH_EXIT ?? 0));
  }
} else if (mode === "login --status") {
  process.stdout.write("Logged in as someone@example.com (Secret Org)\n");
  process.stderr.write("token=abc123\n");
  exit(Number(env.FAKE_STATUS_EXIT ?? 0));
} else {
  exit(2);
}
