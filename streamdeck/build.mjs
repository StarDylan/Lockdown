// Bundles the plugin into one file for Stream Deck's own Node (no
// node_modules ship with it): `npm run build`.
import { build } from "esbuild";

await build({
	entryPoints: ["src/plugin.ts"],
	outfile: "com.lockdown.streamdeck.sdPlugin/bin/plugin.js",
	bundle: true,
	platform: "node",
	target: "node24",
	format: "esm",
	minify: true,
	sourcemap: false,
	legalComments: "none",
	// ws can use these native add-ons if present; it works without them.
	external: ["bufferutil", "utf-8-validate"],
	banner: {
		// Some bundled dependencies still call require().
		js: "import { createRequire } from 'node:module'; const require = createRequire(import.meta.url);",
	},
	logLevel: "info",
});
