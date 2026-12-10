import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { KeyCache, statusView } from "./model.ts";
import { parseDeckFile, parseStatus, type Status } from "./protocol.ts";

const fixture = readFileSync(new URL("../fixtures/status.json", import.meta.url), "utf8");

const status = (over: Partial<Status>): Status => ({
	type: "status",
	online: true,
	triggered: 0,
	acknowledged: 0,
	colour: null,
	newest: null,
	...over,
});

test("reads the agent's status message (shared fixture with crates/protocol)", () => {
	assert.deepEqual(parseStatus(fixture), {
		type: "status",
		online: true,
		triggered: 1,
		acknowledged: 1,
		colour: "red",
		newest: "Freezer warm",
	});
});

test("ignores anything that isn't a status, and bad fields in one", () => {
	assert.equal(parseStatus("not json"), null);
	assert.equal(parseStatus(`{"type":"other"}`), null);
	const s = parseStatus(`{"type":"status","online":true,"triggered":-1,"colour":"purple","newest":3}`);
	assert.deepEqual(s, status({}));
	// An agent from before v2 sends a list of alarms: it reads as all clear.
	assert.equal(statusView(parseStatus(`{"type":"status","online":true,"alarms":[]}`)).tone, "clear");
});

test("reads the agent's streamdeck.json", () => {
	assert.deepEqual(parseDeckFile(`{"port":5123,"key":"abc"}`), { port: 5123, key: "abc" });
	assert.equal(parseDeckFile(`{"port":5123}`), null);
	assert.equal(parseDeckFile(`{"port":`), null);
});

test("status key: grey, green, or the worst colour, flashing while high urgency is triggered", () => {
	assert.equal(statusView(null).tone, "offline");
	assert.deepEqual(statusView(status({ online: false, triggered: 1, colour: "red" })), {
		tone: "hub-offline",
		count: 1,
		flashing: false,
		label: "HUB OFFLINE",
	});
	assert.equal(statusView(status({})).tone, "clear");
	assert.deepEqual(statusView(status({ triggered: 2, acknowledged: 1, colour: "red" })), {
		tone: "red",
		count: 2,
		flashing: true,
		label: "ACK NEEDED",
	});
	assert.equal(statusView(status({ triggered: 1, colour: "orange" })).flashing, true);
	// Low urgency doesn't flash.
	assert.deepEqual(statusView(status({ triggered: 1, colour: "blue" })), {
		tone: "blue",
		count: 1,
		flashing: false,
		label: "TRIGGERED",
	});
	// All acknowledged: steady, counting the acknowledged ones.
	assert.deepEqual(statusView(status({ acknowledged: 3, colour: "red" })), {
		tone: "red",
		count: 3,
		flashing: false,
		label: "ACKED",
	});
});

test("a key is redrawn only when its image changes", () => {
	const c = new KeyCache();
	assert.equal(c.update("k", "one"), true);
	assert.equal(c.update("k", "one"), false);
	assert.equal(c.update("k", "two"), true);
	c.forget("k");
	assert.equal(c.update("k", "two"), true);
});
