// The local agent's Stream Deck socket (P39). These mirror `DeckMessage`
// and `DeckCommand` in `crates/protocol/src/deck.rs`; the shared fixture in
// `fixtures/status.json` is checked by tests on both sides.

/**
 * The levels as the agent sends them: `e` Emergency, `p1` P-high, `p2`
 * P-medium, `p3` P-low. The wire keeps the names from before D63.
 */
export type LevelName = "e" | "p1" | "p2" | "p3";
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
}

/** Plugin → agent: the status key opens the most severe alarm's sheet. */
export type Command = { type: "open_list" };

/** `{"port", "key"}`, written by the agent to its config directory. */
export interface DeckFile {
	port: number;
	key: string;
}

/** Stored level, 1 P3 … 4 E. An agent from before D55 sends the old names. */
export const LEVELS: Record<string, number> = {
	p3: 1,
	p2: 2,
	p1: 3,
	e: 4,
	info: 1,
	notice: 1,
	warning: 2,
	critical: 3,
	emergency: 4,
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
