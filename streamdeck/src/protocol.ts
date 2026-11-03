// The local agent's Stream Deck socket (P39). These mirror `DeckMessage`
// and `DeckCommand` in `crates/protocol/src/deck.rs`; the shared fixture in
// `fixtures/status.json` is checked by tests on both sides.

export type LevelName = "info" | "notice" | "warning" | "critical" | "emergency";
export type AlarmState = "triggered" | "acknowledged" | "resolved";

export interface AgentAlarm {
	id: number;
	title: string;
	level: LevelName;
	state: AlarmState;
	is_drill: boolean;
	/** This computer's person has acknowledged it. */
	acked_by_me: boolean;
	my_ack_at?: number | null;
	/** Held quiet by `depends` while its parent is active. */
	held?: boolean;
	/** Unix milliseconds. */
	fired_at: number;
}

/** Agent → plugin, on connect and whenever anything changes. */
export interface Status {
	type: "status";
	/** The agent is connected to the hub. */
	online: boolean;
	/** Every active alarm, highest level first. */
	alarms: AgentAlarm[];
	/** The alarm whose confirmation sheet is open. */
	sheet_for: number | null;
}

/** Plugin → agent. Every action goes through the agent's sheets. */
export type Command =
	| { type: "press"; alarm_id: number }
	| { type: "open_list" }
	| { type: "open_all_clear"; alarm_id?: number | null }
	| { type: "open_test_alarm" };

/** `{"port", "key"}`, written by the agent to its config directory. */
export interface DeckFile {
	port: number;
	key: string;
}

export const LEVELS: Record<LevelName, number> = {
	info: 1,
	notice: 2,
	warning: 3,
	critical: 4,
	emergency: 5,
};

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

function isAlarm(v: unknown): v is AgentAlarm {
	return (
		isObj(v) &&
		typeof v.id === "number" &&
		typeof v.title === "string" &&
		typeof v.level === "string" &&
		v.level in LEVELS &&
		typeof v.state === "string" &&
		typeof v.acked_by_me === "boolean" &&
		typeof v.fired_at === "number"
	);
}

/** A status message, or null for anything else (newer agents may send more). */
export function parseStatus(text: string): Status | null {
	let v: unknown;
	try {
		v = JSON.parse(text);
	} catch {
		return null;
	}
	if (!isObj(v) || v.type !== "status" || typeof v.online !== "boolean" || !Array.isArray(v.alarms)) {
		return null;
	}
	return {
		type: "status",
		online: v.online,
		alarms: v.alarms.filter(isAlarm).map((a) => ({ ...a, is_drill: a.is_drill === true, held: a.held === true })),
		sheet_for: typeof v.sheet_for === "number" ? v.sheet_for : null,
	};
}

export function parseDeckFile(text: string): DeckFile | null {
	try {
		const v: unknown = JSON.parse(text);
		if (isObj(v) && typeof v.port === "number" && typeof v.key === "string" && v.key !== "") {
			return { port: v.port, key: v.key };
		}
	} catch {
		// Half-written or missing: try again later.
	}
	return null;
}
