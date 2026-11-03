import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { KeyCache, statusView } from "./model.ts";
import { type AgentAlarm, parseDeckFile, parseStatus, type Status } from "./protocol.ts";

const fixture = readFileSync(new URL("../fixtures/status.json", import.meta.url), "utf8");

function alarm(over: Partial<AgentAlarm>): AgentAlarm {
	return {
		id: 1,
		title: "Freezer warm",
		level: "p2",
		state: "triggered",
		is_drill: false,
		acked_by_me: false,
		held: false,
		fired_at: 0,
		...over,
	};
}

const status = (alarms: AgentAlarm[], online = true): Status => ({ type: "status", online, alarms });

test("reads the agent's status message (shared fixture with crates/protocol)", () => {
	const s = parseStatus(fixture);
	assert.ok(s);
	assert.equal(s.online, true);
	assert.deepEqual(
		s.alarms.map((a) => [a.id, a.level, a.state, a.is_drill, a.acked_by_me]),
		[
			[7, "e", "triggered", false, false],
			[3, "p2", "acknowledged", true, true],
		],
	);
});

test("ignores anything that isn't a status, and bad alarms in one", () => {
	assert.equal(parseStatus("not json"), null);
	assert.equal(parseStatus(`{"type":"other"}`), null);
	const s = parseStatus(`{"type":"status","online":true,"alarms":[{"id":"x"}]}`);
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
	assert.equal(statusView(status([alarm({ held: true, level: "e" })])).tone, "clear");
	assert.equal(statusView(status([alarm({ level: "p2" })])).tone, "amber");
	const red = statusView(status([alarm({ level: "p1" }), alarm({ id: 2 })]));
	assert.deepEqual([red.tone, red.count, red.flashing], ["red", 2, true]);
	// Once this person has acked, it stops flashing but stays active.
	assert.equal(statusView(status([alarm({ level: "e", acked_by_me: true })])).tone, "amber");
	// Someone else acked: no longer triggered, so no flashing here either.
	assert.equal(statusView(status([alarm({ level: "e", state: "acknowledged" })])).tone, "amber");
	// An agent from before the levels changed still turns it red.
	assert.equal(statusView(status([alarm({ level: "critical" as AgentAlarm["level"] })])).tone, "red");
});

test("a key is redrawn only when its image changes", () => {
	const c = new KeyCache();
	assert.equal(c.update("k", "one"), true);
	assert.equal(c.update("k", "one"), false);
	assert.equal(c.update("k", "two"), true);
	c.forget("k");
	assert.equal(c.update("k", "two"), true);
});
