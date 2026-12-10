// What the status key shows, worked out from the agent's status. No Stream Deck
// or network code here, so it's all tested directly.

import type { Status } from "./protocol.ts";

export type Tone = "offline" | "hub-offline" | "clear" | "blue" | "orange" | "red";

export interface StatusView {
	tone: Tone;
	/** Triggered incidents, or acknowledged ones when none is triggered. */
	count: number;
	/** Flashes while a high-urgency incident is triggered. */
	flashing: boolean;
	label: string;
}

/**
 * The status key: grey when the agent isn't running or the hub can't be
 * reached, a green check when nothing is open, otherwise the worst
 * incident's colour, flashing while a high-urgency one is triggered.
 */
export function statusView(s: Status | null): StatusView {
	if (!s) {
		return { tone: "offline", count: 0, flashing: false, label: "AGENT OFF" };
	}
	const open = s.triggered + s.acknowledged;
	if (!s.online) {
		return { tone: "hub-offline", count: open, flashing: false, label: "HUB OFFLINE" };
	}
	if (open === 0 || s.colour === "green") {
		return { tone: "clear", count: 0, flashing: false, label: "ALL CLEAR" };
	}
	const tone: Tone = s.colour ?? "orange";
	if (s.triggered === 0) {
		return { tone, count: s.acknowledged, flashing: false, label: "ACKED" };
	}
	const flashing = tone !== "blue";
	return { tone, count: s.triggered, flashing, label: flashing ? "ACK NEEDED" : "TRIGGERED" };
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
