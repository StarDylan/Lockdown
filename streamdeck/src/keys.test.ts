import assert from "node:assert/strict";
import { test } from "node:test";
import { alarmKey, allClearKey, dataUrl, emptyKey, escapeXml, statusKey, testKey } from "./keys.ts";
import { statusView } from "./model.ts";
import type { AgentAlarm } from "./protocol.ts";

const smoke: AgentAlarm = {
	id: 7,
	title: `Smoke in the <kitchen> & "hall"`,
	level: "emergency",
	state: "triggered",
	is_drill: true,
	acked_by_me: false,
	held: false,
	fired_at: Date.UTC(2026, 10, 3, 17, 31),
};

const wellFormed = (svg: string) => {
	assert.match(svg, /^<svg [^>]*viewBox="0 0 144 144">/);
	assert.ok(svg.endsWith("</svg>"));
	// Every text is escaped: no stray markup from titles.
	assert.doesNotMatch(svg, /<kitchen>/);
};

test("status keys", () => {
	const off = statusKey(statusView(null));
	wellFormed(off);
	assert.match(off, /AGENT OFF/);
	assert.match(statusKey(statusView({ type: "status", online: true, alarms: [], sheet_for: null })), /ALL CLEAR/);
	const red = statusView({ type: "status", online: true, alarms: [smoke], sheet_for: null });
	// The two flash phases differ, so the key visibly flashes.
	assert.notEqual(statusKey(red, true), statusKey(red, false));
	assert.match(statusKey(red, true), />1</);
});

test("alarm keys show the level, a drill stamp, the title and what a press does", () => {
	const k = alarmKey(smoke, false);
	wellFormed(k);
	assert.match(k, />L5</);
	assert.match(k, />DRILL</);
	assert.match(k, /&#38;/);
	assert.match(k, /NEEDS ACK/);
	// A three-line title leaves no room for the time; a short one has it.
	assert.doesNotMatch(k, /\d{1,2}:\d{2}\s?[AP]M/);
	assert.match(alarmKey({ ...smoke, title: "Smoke" }, false), /\d{1,2}:\d{2}\s?[AP]M/);
	const open = alarmKey(smoke, true);
	assert.match(open, /PRESS: ACK/);
	assert.notEqual(open, k);
});

test("other keys", () => {
	for (const k of [emptyKey(), allClearKey(true), allClearKey(false), testKey(true)]) {
		wellFormed(k);
	}
	assert.notEqual(allClearKey(true), allClearKey(false));
});

test("helpers", () => {
	assert.equal(escapeXml(`<a & "b">`), "&#60;a &#38; &#34;b&#34;&#62;");
	assert.ok(dataUrl("<svg/>").startsWith("data:image/svg+xml;charset=utf8,%3Csvg"));
});
