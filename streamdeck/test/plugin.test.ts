// End to end: the built plugin (bin/plugin.js), started the way the Stream
// Deck app starts it, with a fake Stream Deck app and a fake agent socket.
// `npm test` builds first.

import assert from "node:assert/strict";
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { type WebSocket, WebSocketServer } from "ws";

const pluginDir = new URL("../com.lockdown.streamdeck.sdPlugin/", import.meta.url).pathname;
const fixture = JSON.parse(readFileSync(new URL("../fixtures/status.json", import.meta.url), "utf8"));
const UUID = "com.lockdown.streamdeck";

type Msg = { event: string; context?: string; payload?: { image?: string } };

async function server(opts: object = {}) {
	const wss = new WebSocketServer({ host: "127.0.0.1", port: 0, ...opts });
	await new Promise((r) => wss.once("listening", r));
	return { wss, port: (wss.address() as { port: number }).port };
}

function until(check: () => boolean, what: string, ms = 10_000): Promise<void> {
	const start = Date.now();
	return new Promise((resolve, reject) => {
		const tick = () => {
			if (check()) return resolve();
			if (Date.now() - start > ms) return reject(new Error(`timed out waiting for ${what}`));
			setTimeout(tick, 20);
		};
		tick();
	});
}

const svgOf = (m: Msg) => decodeURIComponent((m.payload?.image ?? "").replace(/^data:image\/svg\+xml;charset=utf8,/, ""));

test("the built plugin draws keys from the agent's status and sends presses", async () => {
	const home = mkdtempSync(join(tmpdir(), "lockdown-plugin-"));
	mkdirSync(join(home, "lockdown"));

	// The fake agent.
	const agent = await server();
	const commands: unknown[] = [];
	const agentSockets: WebSocket[] = [];
	agent.wss.on("connection", (ws) => {
		agentSockets.push(ws);
		ws.send(JSON.stringify(fixture));
		ws.on("message", (d) => commands.push(JSON.parse(d.toString())));
	});
	writeFileSync(join(home, "lockdown", "streamdeck.json"), JSON.stringify({ port: agent.port, key: "k" }));

	// The fake Stream Deck app.
	const sd = await server();
	const sent: Msg[] = [];
	let deck: WebSocket | undefined;
	sd.wss.on("connection", (ws) => {
		deck = ws;
		ws.on("message", (d) => sent.push(JSON.parse(d.toString())));
	});
	const info = {
		application: { font: "", language: "en", platform: "mac", platformVersion: "15.0", version: "7.1.0.0" },
		colors: {},
		devicePixelRatio: 2,
		devices: [{ id: "dev1", name: "Deck", size: { columns: 5, rows: 3 }, type: 0 }],
		plugin: { uuid: UUID, version: "0.1.0.0" },
	};
	let child: ChildProcess | undefined;
	try {
		child = spawn(process.execPath, ["bin/plugin.js", "-port", String(sd.port), "-pluginUUID", UUID, "-registerEvent", "registerPlugin", "-info", JSON.stringify(info)], {
			cwd: pluginDir,
			env: { ...process.env, XDG_CONFIG_HOME: home },
			stdio: ["ignore", "inherit", "inherit"],
		});
		await until(() => sent.some((m) => m.event === "registerPlugin"), "registration");

		const appear = (action: string, context: string, column: number, row = 0) =>
			deck!.send(
				JSON.stringify({
					action: `${UUID}.${action}`,
					event: "willAppear",
					context,
					device: "dev1",
					payload: { controller: "Keypad", coordinates: { column, row }, isInMultiAction: false, settings: {}, state: 0 },
				}),
			);
		appear("status", "s1", 0);
		appear("alarm", "a1", 1);
		appear("alarm", "a2", 2);
		appear("alarm", "a3", 3);
		appear("all-clear", "c1", 4);

		const last = (ctx: string) => sent.filter((m) => m.event === "setImage" && m.context === ctx).at(-1);
		await until(() => !!last("a3") && svgOf(last("a1")!).includes("PRESS: ACK"), "alarm keys");

		// Smoke (Level 5, sheet open) first, then the freezer drill, then nothing.
		assert.match(svgOf(last("a1")!), />L5</);
		assert.match(svgOf(last("a2")!), />DRILL</);
		assert.doesNotMatch(svgOf(last("a3")!), /<text/);
		assert.match(svgOf(last("c1")!), /ALL CLEAR/);
		// The status key flashes: both phases get drawn.
		await until(() => new Set(sent.filter((m) => m.context === "s1").map((m) => m.payload?.image)).size >= 2, "flashing");

		// Pressing the first alarm key presses that alarm in the agent.
		deck!.send(JSON.stringify({ action: `${UUID}.alarm`, event: "keyDown", context: "a1", device: "dev1", payload: { coordinates: { column: 1, row: 0 }, isInMultiAction: false, settings: {}, state: 0 } }));
		await until(() => commands.length === 1, "press");
		assert.deepEqual(commands[0], { type: "press", alarm_id: 7 });

		// The agent stops: the status key goes grey.
		agentSockets.forEach((s) => s.terminate());
		await until(() => svgOf(last("s1")!).includes("AGENT OFF"), "offline key");
	} finally {
		child?.kill();
		agent.wss.close();
		sd.wss.close();
		rmSync(home, { recursive: true, force: true });
	}
});
