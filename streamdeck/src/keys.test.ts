import assert from "node:assert/strict";
import { test } from "node:test";
import { dataUrl, escapeXml, statusKey } from "./keys.ts";
import { statusView } from "./model.ts";
import type { AgentAlarm } from "./protocol.ts";

const smoke: AgentAlarm = {
	id: 7,
	title: "Smoke in the kitchen",
	level: "e",
	state: "triggered",
	is_drill: true,
	acked_by_me: false,
	held: false,
	fired_at: Date.UTC(2026, 10, 3, 17, 31),
};

const wellFormed = (svg: string) => {
	assert.match(svg, /^<svg [^>]*viewBox="0 0 144 144">/);
	assert.ok(svg.endsWith("</svg>"));
};

test("status keys", () => {
	const off = statusKey(statusView(null));
	wellFormed(off);
	assert.match(off, /AGENT OFF/);
	const clear = statusKey(statusView({ type: "status", online: true, alarms: [] }));
	wellFormed(clear);
	assert.match(clear, /ALL CLEAR/);
	const red = statusView({ type: "status", online: true, alarms: [smoke] });
	// The two flash phases differ, so the key visibly flashes.
	assert.notEqual(statusKey(red, true), statusKey(red, false));
	assert.match(statusKey(red, true), />1</);
	assert.match(statusKey(statusView({ type: "status", online: false, alarms: [smoke] })), /HUB OFFLINE/);
});

test("helpers", () => {
	assert.equal(escapeXml(`<a & "b">`), "&#60;a &#38; &#34;b&#34;&#62;");
	assert.ok(dataUrl("<svg/>").startsWith("data:image/svg+xml;charset=utf8,%3Csvg"));
});
