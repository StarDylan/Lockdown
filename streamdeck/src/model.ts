// What the status key shows, worked out from the agent's status. No Stream Deck
// or network code here, so it's all tested directly.

import { type AgentAlarm, LEVELS, type Status } from "./protocol.ts";

export type Tone = "offline" | "hub-offline" | "clear" | "amber" | "red";

export interface StatusView {
	tone: Tone;
	/** Active alarms, not counting ones held by `depends`. */
	count: number;
	/** Flashes while something urgent waits for this person. */
	flashing: boolean;
	label: string;
}

export const level = (a: AgentAlarm): number => LEVELS[a.level];

/** Alarms that count: active and not held quiet. */
export function active(s: Status): AgentAlarm[] {
	return s.alarms.filter((a) => a.state !== "resolved" && !a.held);
}

/** E or P-high, triggered, and not yet acknowledged by this person. */
export function needsMe(a: AgentAlarm): boolean {
	return level(a) >= 3 && a.state === "triggered" && !a.acked_by_me && !a.held;
}

/**
 * The status key: grey when the agent isn't running or the hub can't be
 * reached, a green check when all is clear, flashing red while an E or
 * P-high alarm waits for this person, amber for anything else active.
 */
export function statusView(s: Status | null): StatusView {
	if (!s) {
		return { tone: "offline", count: 0, flashing: false, label: "AGENT OFF" };
	}
	const list = active(s);
	if (!s.online) {
		return { tone: "hub-offline", count: list.length, flashing: false, label: "HUB OFFLINE" };
	}
	if (list.length === 0) {
		return { tone: "clear", count: 0, flashing: false, label: "ALL CLEAR" };
	}
	if (list.some(needsMe)) {
		return { tone: "red", count: list.length, flashing: true, label: "ACK NEEDED" };
	}
	return { tone: "amber", count: list.length, flashing: false, label: "ACTIVE" };
}

/** Only sends a key's image when it differs from what it already shows. */
export class KeyCache {
	private shown = new Map<string, string>();

	/** True if `image` is new for this key (and remembers it). */
	update(id: string, image: string): boolean {
		if (this.shown.get(id) === image) {
			return false;
		}
		this.shown.set(id, image);
		return true;
	}

	forget(id: string): void {
		this.shown.delete(id);
	}
}
