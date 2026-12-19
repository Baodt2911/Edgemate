// Tauri doesn't have a Node.js server to do proper SSR
// so the app is a static SPA: adapter-static is configured in vite.config.js and
// falls back to index.html (https://svelte.dev/docs/kit/single-page-apps)
// See: https://v2.tauri.app/start/frontend/sveltekit/ for more info
export const ssr = false;
