// What each key shows, worked out from the agent's status. No Stream Deck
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

/** Level 4 or 5, triggered, and not yet acknowledged by this person. */
export function needsMe(a: AgentAlarm): boolean {
	return level(a) >= 4 && a.state === "triggered" && !a.acked_by_me && !a.held;
}

/**
 * The status key: grey when the agent isn't running or the hub can't be
 * reached, a green check when all is clear, flashing red while a Level 4
 * or 5 alarm waits for this person, amber for anything else active.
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

export interface KeySpot {
	id: string;
	device: string;
	row: number;
	column: number;
}

/**
 * Per-alarm keys fill in reading order (device, then row, then column)
 * with the alarms in the agent's order, most severe first, so placing
 * more keys just shows more alarms. Nothing to set up per key.
 */
export function assignSlots(keys: KeySpot[], alarms: AgentAlarm[]): Map<string, AgentAlarm | undefined> {
	const order = [...keys].sort(
		(a, b) => a.device.localeCompare(b.device) || a.row - b.row || a.column - b.column,
	);
	return new Map(order.map((k, i) => [k.id, alarms[i]]));
}

/** "5:31 PM" (D32: 12-hour times everywhere a person sees one). */
export function clockTime(ms: number): string {
	return new Date(ms).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
}

/** Word-wraps for a key: at most `lines` lines of `width` characters. */
export function wrap(text: string, width: number, lines: number): string[] {
	const out: string[] = [];
	let cur = "";
	const words = text.trim().split(/\s+/).filter(Boolean);
	for (let i = 0; i < words.length; i++) {
		let w = words[i];
		while (w.length > width) {
			// A word longer than the key: break it.
			if (cur) {
				out.push(cur);
				cur = "";
			}
			out.push(w.slice(0, width));
			w = w.slice(width);
		}
		if (!cur) {
			cur = w;
		} else if (cur.length + 1 + w.length <= width) {
			cur += " " + w;
		} else {
			out.push(cur);
			cur = w;
		}
	}
	if (cur) {
		out.push(cur);
	}
	if (out.length > lines) {
		const kept = out.slice(0, lines);
		const last = kept[lines - 1];
		kept[lines - 1] = (last.length >= width ? last.slice(0, width - 1) : last) + "…";
		return kept;
	}
	return out;
}

/** What a per-alarm key says at the bottom. */
export function alarmFoot(a: AgentAlarm, sheetOpen: boolean): string {
	if (sheetOpen) {
		return a.acked_by_me ? "PRESS: CLOSE" : "PRESS: ACK";
	}
	if (a.held) {
		return "HELD";
	}
	if (a.acked_by_me) {
		return "ACKED";
	}
	return a.state === "acknowledged" ? "ACKED · OTHERS" : "NEEDS ACK";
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
