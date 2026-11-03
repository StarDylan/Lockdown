// The one connection this plugin makes: a WebSocket to the desktop agent
// on 127.0.0.1 (D35). Never to the hub, and no sign-in of its own: the
// port and key come from a file only this user can read.

import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import WebSocket from "ws";
import { type Command, parseDeckFile, parseStatus, type Status } from "./protocol.ts";

export const DECK_FILE = "streamdeck.json";

/** The agent's config directory, as `crates/agent/src/settings.rs` has it. */
export function agentDir(
	platform: string = process.platform,
	env: Record<string, string | undefined> = process.env,
	home: string = homedir(),
): string {
	if (platform === "darwin") {
		return join(home, "Library", "Application Support", "Lockdown");
	}
	if (platform === "win32") {
		return join(env.APPDATA ?? join(home, "AppData", "Roaming"), "Lockdown");
	}
	return join(env.XDG_CONFIG_HOME ?? join(home, ".config"), "lockdown");
}

/** Retry gaps while the agent isn't running: 1 s, growing to 30 s. */
export function retryDelay(attempt: number): number {
	return Math.min(30_000, 1000 * 2 ** Math.min(attempt, 5));
}

export interface LinkOptions {
	dir?: string;
	/** A new status, or null when the agent can't be reached. */
	onStatus: (s: Status | null) => void;
	log?: (msg: string) => void;
	delay?: (attempt: number) => number;
}

export class AgentLink {
	private ws: WebSocket | null = null;
	private timer: NodeJS.Timeout | null = null;
	private attempt = 0;
	private stopped = false;
	private reported: Status | null | undefined = undefined;
	private readonly dir: string;
	private readonly opts: LinkOptions;

	constructor(opts: LinkOptions) {
		this.opts = opts;
		this.dir = opts.dir ?? agentDir();
	}

	start(): void {
		this.stopped = false;
		void this.connect();
	}

	stop(): void {
		this.stopped = true;
		if (this.timer) {
			clearTimeout(this.timer);
			this.timer = null;
		}
		this.ws?.terminate();
		this.ws = null;
	}

	/** Sends a command; false if the agent isn't connected. */
	send(cmd: Command): boolean {
		if (this.ws?.readyState !== WebSocket.OPEN) {
			return false;
		}
		this.ws.send(JSON.stringify(cmd));
		return true;
	}

	/** Reconnects now, e.g. after a key press while offline. */
	poke(): void {
		if (!this.ws && !this.stopped) {
			if (this.timer) {
				clearTimeout(this.timer);
				this.timer = null;
			}
			void this.connect();
		}
	}

	private report(s: Status | null): void {
		if (s === null && this.reported === null) {
			return;
		}
		this.reported = s;
		this.opts.onStatus(s);
	}

	private async connect(): Promise<void> {
		if (this.stopped || this.ws) {
			return;
		}
		// Re-read every time: the agent picks a new port and key at start.
		const file = await readFile(join(this.dir, DECK_FILE), "utf8")
			.then(parseDeckFile)
			.catch(() => null);
		if (this.stopped || this.ws) {
			return;
		}
		if (!file) {
			this.report(null);
			this.retry();
			return;
		}
		const ws = new WebSocket(`ws://127.0.0.1:${file.port}/?key=${encodeURIComponent(file.key)}`, {
			handshakeTimeout: 5000,
		});
		this.ws = ws;
		ws.on("open", () => {
			this.attempt = 0;
			this.opts.log?.(`connected to the agent on port ${file.port}`);
		});
		ws.on("message", (data) => {
			const s = parseStatus(data.toString());
			if (s) {
				this.report(s);
			}
		});
		ws.on("error", (e) => this.opts.log?.(`agent socket: ${e.message}`));
		ws.on("close", () => {
			if (this.ws === ws) {
				this.ws = null;
				this.report(null);
				this.retry();
			}
		});
	}

	private retry(): void {
		if (this.stopped || this.timer) {
			return;
		}
		const wait = (this.opts.delay ?? retryDelay)(this.attempt++);
		this.timer = setTimeout(() => {
			this.timer = null;
			void this.connect();
		}, wait);
	}
}
