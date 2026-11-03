// The latest status from the agent, shared by every key, and the flash
// timer. The plugin is otherwise idle: it only reacts to the agent and to
// key presses (`desktop-agent.md`).

import { KeyCache, statusView } from "./model.ts";
import type { Command, Status } from "./protocol.ts";

/** Half a flash cycle for the red status key. */
export const FLASH_MS = 600;

export interface Sender {
	send(cmd: Command): boolean;
	poke(): void;
}

export class Board {
	status: Status | null = null;
	/** Flash phase for the red status key. */
	lit = true;
	readonly cache = new KeyCache();
	private listeners: (() => void)[] = [];
	private flash: NodeJS.Timeout | null = null;

	readonly link: Sender;

	constructor(link: Sender) {
		this.link = link;
	}

	/** Calls `fn` whenever any key might need redrawing. */
	onChange(fn: () => void): void {
		this.listeners.push(fn);
	}

	set(s: Status | null): void {
		this.status = s;
		const flashing = statusView(s).flashing;
		if (flashing && !this.flash) {
			this.flash = setInterval(() => {
				this.lit = !this.lit;
				this.changed();
			}, FLASH_MS);
		} else if (!flashing && this.flash) {
			clearInterval(this.flash);
			this.flash = null;
			this.lit = true;
		}
		this.changed();
	}

	/** The flash timer runs only while something is flashing. */
	get flashing(): boolean {
		return this.flash !== null;
	}

	changed(): void {
		for (const fn of this.listeners) {
			fn();
		}
	}

	stop(): void {
		if (this.flash) {
			clearInterval(this.flash);
			this.flash = null;
		}
	}
}
