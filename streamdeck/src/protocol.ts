// The local agent's Stream Deck socket (P39). These mirror `DeckMessage`
// and `DeckCommand` in `crates/protocol/src/deck.rs`; the shared fixture in
// `fixtures/status.json` is checked by tests on both sides.

/**
 * An incident's colour (`docs/v2/clients.md`): red is high urgency with P1
 * or P2, orange any other high urgency, blue low urgency, green resolved.
 */
export type Colour = "green" | "blue" | "orange" | "red";

/** Agent → plugin, on connect and whenever anything changes. */
export interface Status {
	type: "status";
	/** The agent is connected to the hub. */
	online: boolean;
	/** Open incidents by status. */
	triggered: number;
	acknowledged: number;
	/** The worst colour among triggered incidents, or acknowledged ones when none is triggered. */
	colour: Colour | null;
	/** The newest open incident's title. */
	newest: string | null;
}

/** Plugin → agent: the status key opens the worst open incident's sheet. */
export type Command = { type: "open_list" };

/** `{"port", "key"}`, written by the agent to its config directory. */
export interface DeckFile {
	port: number;
	key: string;
}

const COLOURS: readonly string[] = ["green", "blue", "orange", "red"];

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

const count = (v: unknown): number => (typeof v === "number" && Number.isInteger(v) && v >= 0 ? v : 0);

/** A status message, or null for anything else (newer agents may send more). */
export function parseStatus(text: string): Status | null {
	let v: unknown;
	try {
		v = JSON.parse(text);
	} catch {
		return null;
	}
	if (!isObj(v) || v.type !== "status" || typeof v.online !== "boolean") {
		return null;
	}
	return {
		type: "status",
		online: v.online,
		triggered: count(v.triggered),
		acknowledged: count(v.acknowledged),
		colour: typeof v.colour === "string" && COLOURS.includes(v.colour) ? (v.colour as Colour) : null,
		newest: typeof v.newest === "string" ? v.newest : null,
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
