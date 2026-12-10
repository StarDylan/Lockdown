import assert from "node:assert/strict";
import { test } from "node:test";
import { dataUrl, escapeXml, statusKey } from "./keys.ts";
import { statusView } from "./model.ts";
import type { Status } from "./protocol.ts";

const smoke: Status = { type: "status", online: true, triggered: 1, acknowledged: 0, colour: "red", newest: "Smoke" };

const wellFormed = (svg: string) => {
	assert.match(svg, /^<svg [^>]*viewBox="0 0 144 144">/);
	assert.ok(svg.endsWith("</svg>"));
};

test("status keys", () => {
	const off = statusKey(statusView(null));
	wellFormed(off);
	assert.match(off, /AGENT OFF/);
	const clear = statusKey(statusView({ ...smoke, triggered: 0, colour: null }));
	wellFormed(clear);
	assert.match(clear, /ALL CLEAR/);
	const red = statusView(smoke);
	// The two flash phases differ, so the key visibly flashes.
	assert.notEqual(statusKey(red, true), statusKey(red, false));
	assert.match(statusKey(red, true), />1</);
	assert.match(statusKey(statusView({ ...smoke, online: false })), /HUB OFFLINE/);
	const blue = statusKey(statusView({ ...smoke, colour: "blue" }));
	wellFormed(blue);
	assert.match(blue, /#3d8bfd/);
	assert.match(blue, /TRIGGERED/);
});

test("helpers", () => {
	assert.equal(escapeXml(`<a & "b">`), "&#60;a &#38; &#34;b&#34;&#62;");
	assert.ok(dataUrl("<svg/>").startsWith("data:image/svg+xml;charset=utf8,%3Csvg"));
});
