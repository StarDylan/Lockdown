// Writes the plugin's images into the .sdPlugin folder:
// `node --experimental-strip-types scripts/images.ts` (then commit them).
// Key defaults come from the same drawing code the plugin uses at run
// time. The plugin icon must be PNG: render scripts/icon.svg at 256 and
// 512 px to imgs/plugin/icon.png and icon@2x.png (any SVG tool will do).

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { statusKey } from "../src/keys.ts";
import { statusView } from "../src/model.ts";

const root = join(import.meta.dirname, "..", "com.lockdown.streamdeck.sdPlugin", "imgs");
const put = (path: string, svg: string) => {
	mkdirSync(join(root, path, ".."), { recursive: true });
	writeFileSync(join(root, path), svg + "\n");
};

// Action-list icons: 20×20, white on transparent.
const icon = (body: string) =>
	`<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="#fff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
put("actions/status.svg", icon(`<circle cx="10" cy="10" r="7.5"/><path d="M6.5 10.2l2.4 2.4 4.6-4.8"/>`));
put(
	"plugin/category.svg",
	`<svg xmlns="http://www.w3.org/2000/svg" width="28" height="28" viewBox="0 0 28 28" fill="none" stroke="#fff" stroke-width="2" stroke-linejoin="round"><path d="M14 3l11 20H3z"/><path d="M14 11v6" stroke-linecap="round"/><circle cx="14" cy="20" r="1" fill="#fff"/></svg>`,
);

// The key's default, before the plugin draws over it.
put("keys/status.svg", statusKey(statusView(null)));

// The plugin icon (Stream Deck's preferences).
const ICON = `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
<defs><clipPath id="c"><rect width="256" height="256" rx="48"/></clipPath></defs>
<g clip-path="url(#c)"><rect width="256" height="256" fill="#160606"/>
<rect y="196" width="256" height="60" fill="#e01e1e"/>
${Array.from({ length: 8 }, (_, i) => `<polygon points="${i * 48 - 24},256 ${i * 48},256 ${i * 48 + 30},196 ${i * 48 + 6},196" fill="#000"/>`).join("")}
<path d="M128 34l78 140H50z" fill="none" stroke="#e01e1e" stroke-width="14" stroke-linejoin="round"/>
<rect x="120" y="82" width="16" height="52" rx="8" fill="#fff"/><circle cx="128" cy="152" r="9" fill="#fff"/></g></svg>`;
writeFileSync(join(import.meta.dirname, "icon.svg"), ICON + "\n");
