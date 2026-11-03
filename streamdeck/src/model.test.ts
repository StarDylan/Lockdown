import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { alarmFoot, assignSlots, clockTime, KeyCache, statusView, wrap } from "./model.ts";
import { type AgentAlarm, parseDeckFile, parseStatus, type Status } from "./protocol.ts";

const fixture = readFileSync(new URL("../fixtures/status.json", import.meta.url), "utf8");

function alarm(over: Partial<AgentAlarm>): AgentAlarm {
	return {
		id: 1,
		title: "Freezer warm",
		level: "warning",
		state: "triggered",
		is_drill: false,
		acked_by_me: false,
		held: false,
		fired_at: 0,
		...over,
	};
}

const status = (alarms: AgentAlarm[], online = true): Status => ({ type: "status", online, alarms, sheet_for: null });

test("reads the agent's status message (shared fixture with crates/protocol)", () => {
	const s = parseStatus(fixture);
	assert.ok(s);
	assert.equal(s.online, true);
	assert.equal(s.sheet_for, 7);
	assert.deepEqual(
		s.alarms.map((a) => [a.id, a.level, a.state, a.is_drill, a.acked_by_me]),
		[
			[7, "emergency", "triggered", false, false],
			[3, "warning", "acknowledged", true, true],
		],
	);
});

test("ignores anything that isn't a status, and bad alarms in one", () => {
	assert.equal(parseStatus("not json"), null);
	assert.equal(parseStatus(`{"type":"other"}`), null);
	const s = parseStatus(`{"type":"status","online":true,"alarms":[{"id":"x"}],"sheet_for":null}`);
	assert.deepEqual(s?.alarms, []);
});

test("reads the agent's streamdeck.json", () => {
	assert.deepEqual(parseDeckFile(`{"port":5123,"key":"abc"}`), { port: 5123, key: "abc" });
	assert.equal(parseDeckFile(`{"port":5123}`), null);
	assert.equal(parseDeckFile(`{"port":`), null);
});

test("status key: grey, green, amber or flashing red", () => {
	assert.equal(statusView(null).tone, "offline");
	assert.deepEqual(statusView(status([alarm({})], false)), {
		tone: "hub-offline",
		count: 1,
		flashing: false,
		label: "HUB OFFLINE",
	});
	assert.equal(statusView(status([])).tone, "clear");
	// Held alarms don't count.
	assert.equal(statusView(status([alarm({ held: true, level: "emergency" })])).tone, "clear");
	assert.equal(statusView(status([alarm({ level: "warning" })])).tone, "amber");
	const red = statusView(status([alarm({ level: "critical" }), alarm({ id: 2 })]));
	assert.deepEqual([red.tone, red.count, red.flashing], ["red", 2, true]);
	// Once this person has acked, it stops flashing but stays active.
	assert.equal(statusView(status([alarm({ level: "emergency", acked_by_me: true })])).tone, "amber");
	// Someone else acked: no longer triggered, so no flashing here either.
	assert.equal(statusView(status([alarm({ level: "emergency", state: "acknowledged" })])).tone, "amber");
});

test("per-alarm keys fill in reading order, most severe alarm first", () => {
	const keys = [
		{ id: "b", device: "D1", row: 1, column: 0 },
		{ id: "a", device: "D1", row: 0, column: 3 },
		{ id: "c", device: "D1", row: 1, column: 2 },
		{ id: "z", device: "D2", row: 0, column: 0 },
	];
	const alarms = [alarm({ id: 9 }), alarm({ id: 4 }), alarm({ id: 2 })];
	const slots = assignSlots(keys, alarms);
	assert.deepEqual(
		["a", "b", "c", "z"].map((k) => slots.get(k)?.id),
		[9, 4, 2, undefined],
	);
});

test("12-hour times", () => {
	const t = clockTime(Date.UTC(2026, 10, 3, 17, 31));
	assert.match(t, /^\d{1,2}:\d{2}\s?[AP]M$/);
});

test("titles wrap to the key", () => {
	assert.deepEqual(wrap("Smoke in the kitchen", 13, 3), ["Smoke in the", "kitchen"]);
	assert.deepEqual(wrap("A very long alarm title that keeps going on", 10, 2), ["A very", "long alar…"]);
	assert.deepEqual(wrap("Supercalifragilistic", 8, 3), ["Supercal", "ifragili", "stic"]);
	assert.deepEqual(wrap("   ", 8, 3), []);
});

test("alarm key footer says what a press does", () => {
	assert.equal(alarmFoot(alarm({}), false), "NEEDS ACK");
	assert.equal(alarmFoot(alarm({}), true), "PRESS: ACK");
	assert.equal(alarmFoot(alarm({ acked_by_me: true }), true), "PRESS: CLOSE");
	assert.equal(alarmFoot(alarm({ acked_by_me: true }), false), "ACKED");
	assert.equal(alarmFoot(alarm({ state: "acknowledged" }), false), "ACKED · OTHERS");
	assert.equal(alarmFoot(alarm({ held: true }), false), "HELD");
});

test("a key is redrawn only when its image changes", () => {
	const c = new KeyCache();
	assert.equal(c.update("k", "one"), true);
	assert.equal(c.update("k", "one"), false);
	assert.equal(c.update("k", "two"), true);
	c.forget("k");
	assert.equal(c.update("k", "two"), true);
});
