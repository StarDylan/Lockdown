// The connection to the agent, against a stand-in for the agent's socket
// (`crates/agent/src/deck.rs`): same file, same key check, same messages.

import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { WebSocketServer } from "ws";
import { AgentLink, agentDir, DECK_FILE, retryDelay } from "./agent.ts";
import { Board } from "./board.ts";
import type { Command, Status } from "./protocol.ts";

const fixture = readFileSync(new URL("../fixtures/status.json", import.meta.url), "utf8");

test("finds the agent's config directory on each OS", () => {
	assert.equal(agentDir("darwin", {}, "/Users/dylan"), "/Users/dylan/Library/Application Support/Lockdown");
	assert.equal(agentDir("win32", { APPDATA: "C:\\Users\\dylan\\AppData\\Roaming" }, "C:\\Users\\dylan"), join("C:\\Users\\dylan\\AppData\\Roaming", "Lockdown"));
	assert.equal(agentDir("linux", {}, "/home/dylan"), "/home/dylan/.config/lockdown");
});

test("retries gently while the agent isn't running", () => {
	assert.deepEqual([0, 1, 2, 5, 9].map(retryDelay), [1000, 2000, 4000, 30000, 30000]);
});

/** A fake agent socket: checks `?key=`, sends the fixture, records commands. */
async function fakeAgent(key: string) {
	const got: Command[] = [];
	const wss = new WebSocketServer({
		host: "127.0.0.1",
		port: 0,
		verifyClient: (info: { req: { url?: string } }) => new URL(info.req.url ?? "/", "ws://x").searchParams.get("key") === key,
	});
	wss.on("connection", (ws) => {
		ws.send(fixture);
		ws.on("message", (d) => got.push(JSON.parse(d.toString())));
	});
	await new Promise((r) => wss.once("listening", r));
	const port = (wss.address() as { port: number }).port;
	return { wss, port, got };
}

function until(check: () => boolean, ms = 3000): Promise<void> {
	const start = Date.now();
	return new Promise((resolve, reject) => {
		const tick = () => {
			if (check()) return resolve();
			if (Date.now() - start > ms) return reject(new Error("timed out"));
			setTimeout(tick, 10);
		};
		tick();
	});
}

test("connects with the key from streamdeck.json, gets the status, sends presses", async () => {
	const dir = mkdtempSync(join(tmpdir(), "lockdown-deck-"));
	const agent = await fakeAgent("right-key");
	const seen: (Status | null)[] = [];
	const link = new AgentLink({ dir, onStatus: (s) => seen.push(s), delay: () => 20 });
	try {
		// No file yet: the agent isn't running.
		link.start();
		await until(() => seen.length === 1);
		assert.equal(seen[0], null);
		assert.equal(link.send({ type: "open_list" }), false);

		// A stale key is refused; it keeps trying and reports nothing new.
		writeFileSync(join(dir, DECK_FILE), JSON.stringify({ port: agent.port, key: "old-key" }));
		await new Promise((r) => setTimeout(r, 120));
		assert.equal(seen.length, 1);

		writeFileSync(join(dir, DECK_FILE), JSON.stringify({ port: agent.port, key: "right-key" }));
		await until(() => seen.length === 2);
		assert.equal(seen[1]?.sheet_for, 7);

		assert.equal(link.send({ type: "press", alarm_id: 7 }), true);
		assert.equal(link.send({ type: "open_all_clear", alarm_id: null }), true);
		await until(() => agent.got.length === 2);
		assert.deepEqual(agent.got, [
			{ type: "press", alarm_id: 7 },
			{ type: "open_all_clear", alarm_id: null },
		]);

		// The agent quits: keys go grey.
		for (const c of agent.wss.clients) c.terminate();
		await until(() => seen.length === 3);
		assert.equal(seen[2], null);
	} finally {
		link.stop();
		agent.wss.close();
		rmSync(dir, { recursive: true, force: true });
	}
});

test("the status key's flash timer runs only while something needs this person", () => {
	const board = new Board({ send: () => true, poke: () => {} });
	let redraws = 0;
	board.onChange(() => redraws++);
	const s = JSON.parse(fixture) as Status;
	board.set(s);
	assert.equal(board.flashing, true);
	board.set({ ...s, alarms: s.alarms.map((a) => ({ ...a, acked_by_me: true })) });
	assert.equal(board.flashing, false);
	assert.equal(board.lit, true);
	board.set(null);
	assert.equal(board.flashing, false);
	assert.equal(redraws, 3);
	board.stop();
});
