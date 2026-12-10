// The one key, Status (D56). Pressing it opens the worst open incident's
// sheet on this computer, through the agent; acknowledging happens there.

import {
	action,
	type Action,
	type KeyAction,
	type KeyDownEvent,
	SingletonAction,
	type WillAppearEvent,
	type WillDisappearEvent,
} from "@elgato/streamdeck";
import type { JsonObject } from "@elgato/utils";
import type { Board } from "./board.ts";
import { dataUrl, statusKey } from "./keys.ts";
import { statusView } from "./model.ts";

type Key = KeyAction<JsonObject>;

function keys(all: Iterable<Action<JsonObject>>, without?: string): Key[] {
	const out: Key[] = [];
	for (const a of all) {
		if (a.isKey() && a.id !== without) {
			out.push(a);
		}
	}
	return out;
}

@action({ UUID: "com.lockdown.streamdeck.status" })
export class StatusAction extends SingletonAction {
	private readonly board: Board;

	constructor(board: Board) {
		super();
		this.board = board;
		board.onChange(() => this.render());
	}

	/** Redraws the keys whose image changed. */
	render(without?: string): void {
		const svg = statusKey(statusView(this.board.status), this.board.lit);
		for (const k of keys(this.actions, without)) {
			if (this.board.cache.update(k.id, svg)) {
				void k.setImage(dataUrl(svg));
			}
		}
	}

	override onWillAppear(ev: WillAppearEvent): void {
		this.board.cache.forget(ev.action.id);
		this.render();
	}

	override onWillDisappear(ev: WillDisappearEvent): void {
		this.board.cache.forget(ev.action.id);
		this.render(ev.action.id);
	}

	override onKeyDown(ev: KeyDownEvent): void {
		if (!ev.action.isKey()) return;
		const s = this.board.status;
		if (s && s.triggered + s.acknowledged === 0) {
			void ev.action.showOk();
		} else if (!s || !this.board.link.send({ type: "open_list" })) {
			// The agent isn't there: say so on the key and try to reach it now.
			this.board.link.poke();
			void ev.action.showAlert();
		}
	}
}
