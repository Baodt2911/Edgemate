# Product

Edgemate is a chat dock attached to the right edge of the screen that drives the agent CLIs already installed on the machine (`claude`, `codex`, `agy`).

| ID | Requirement | Status | Verification |
|---|---|---|---|
| PRODUCT-1 | Edgemate MUST drive only CLIs the user has installed and signed in; it MUST NOT install CLIs or hold API keys or passwords. | Not run | Reviewed against README "Privacy" only; no automated check |
| PRODUCT-2 | Agents MUST run in the chosen working folder with the permission mode set for them (Full access by default, AGENTS-13), and the README MUST say what each mode allows. | Not run | Reviewed against README "Agent permissions" only; no automated check |
| PRODUCT-3 | Edgemate MUST NOT send data anywhere beyond what the user's own CLIs send, except the update check (one request for `latest.json` on github.com, which the user can turn off) and the package download the user asks for; no telemetry. | Not run | Checked by code reading only; no automated network check yet |
| PRODUCT-4 | Linux X11 is the verified platform; Windows and macOS MUST build in CI. | Pass | CI workflow on three operating systems; `scripts/check-workflows.py` |
| PRODUCT-5 | Windows (AppBar) and macOS (floating panel) MUST behave like Linux for the dock. | Not run | `docs/testing/hardware-checklist.md` |
| PRODUCT-6 | Every UI string MUST exist in both Vietnamese and English. | Pass | `src/lib/i18n.test.ts` |
| PRODUCT-7 | When idle (dock hidden, no turn running) Edgemate SHOULD use almost no CPU. | Not run | No CPU measurement yet; `npm run test:stress` checks stability only |
| PRODUCT-8 | Out of scope: multiple monitors (primary only), native Wayland, docking on other edges, third-party plugins, cloud sync. | Not run | Reviewed by reading the code only |
