// The four keys. Every action goes through the agent: a press opens its
// confirmation sheet, and pressing the same alarm's key again confirms it.
// "All clear" and "Test alarm" open the hub page, where a person confirms.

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
import { allClearKey, alarmKey, dataUrl, emptyKey, statusKey, testKey } from "./keys.ts";
import { active, assignSlots, type KeySpot, statusView } from "./model.ts";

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

/** Redraws a key only when its image changed. */
function draw(board: Board, key: Key, svg: string): void {
	if (board.cache.update(key.id, svg)) {
		void key.setImage(dataUrl(svg));
	}
}

abstract class LockdownKey extends SingletonAction {
	protected readonly board: Board;

	constructor(board: Board) {
		super();
		this.board = board;
		board.onChange(() => this.render());
	}

	abstract render(without?: string): void;

	override onWillAppear(ev: WillAppearEvent): void {
		this.board.cache.forget(ev.action.id);
		this.render();
	}

	override onWillDisappear(ev: WillDisappearEvent): void {
		this.board.cache.forget(ev.action.id);
		// Per-alarm keys move up to fill the gap.
		this.render(ev.action.id);
	}

	/** The agent isn't there: say so on the key and try to reach it now. */
	protected unreachable(key: Key): void {
		this.board.link.poke();
		void key.showAlert();
	}
}

@action({ UUID: "com.lockdown.streamdeck.status" })
export class StatusAction extends LockdownKey {
	render(without?: string): void {
		const svg = statusKey(statusView(this.board.status), this.board.lit);
		keys(this.actions, without).forEach((k) => draw(this.board, k, svg));
	}

	override onKeyDown(ev: KeyDownEvent): void {
		const s = this.board.status;
		if (!s || !ev.action.isKey()) {
			if (ev.action.isKey()) this.unreachable(ev.action);
			return;
		}
		if (s.alarms.length === 0) {
			void ev.action.showOk();
		} else if (!this.board.link.send({ type: "open_list" })) {
			this.unreachable(ev.action);
		}
	}
}

@action({ UUID: "com.lockdown.streamdeck.alarm" })
export class AlarmAction extends LockdownKey {
	private slots(without?: string) {
		const ks = keys(this.actions, without);
		const spots: KeySpot[] = ks.map((k) => ({
			id: k.id,
			device: k.device.id,
			row: k.coordinates?.row ?? 0,
			column: k.coordinates?.column ?? 0,
		}));
		return { ks, slots: assignSlots(spots, this.board.status?.alarms ?? []) };
	}

	render(without?: string): void {
		const { ks, slots } = this.slots(without);
		const open = this.board.status?.sheet_for ?? null;
		for (const k of ks) {
			const a = slots.get(k.id);
			draw(this.board, k, a ? alarmKey(a, open === a.id) : emptyKey());
		}
	}

	override onKeyDown(ev: KeyDownEvent): void {
		if (!ev.action.isKey()) return;
		const a = this.slots().slots.get(ev.action.id);
		if (!this.board.status) {
			this.unreachable(ev.action);
		} else if (a && !this.board.link.send({ type: "press", alarm_id: a.id })) {
			this.unreachable(ev.action);
		}
	}
}

@action({ UUID: "com.lockdown.streamdeck.all-clear" })
export class AllClearAction extends LockdownKey {
	private enabled(): boolean {
		const s = this.board.status;
		return !!s && s.online && active(s).length > 0;
	}

	render(without?: string): void {
		const svg = allClearKey(this.enabled());
		keys(this.actions, without).forEach((k) => draw(this.board, k, svg));
	}

	override onKeyDown(ev: KeyDownEvent): void {
		if (!ev.action.isKey()) return;
		if (!this.enabled()) {
			void ev.action.showAlert();
		} else if (!this.board.link.send({ type: "open_all_clear", alarm_id: null })) {
			this.unreachable(ev.action);
		}
	}
}

@action({ UUID: "com.lockdown.streamdeck.test-alarm" })
export class TestAlarmAction extends LockdownKey {
	render(without?: string): void {
		const svg = testKey(this.board.status !== null);
		keys(this.actions, without).forEach((k) => draw(this.board, k, svg));
	}

	override onKeyDown(ev: KeyDownEvent): void {
		if (!ev.action.isKey()) return;
		if (!this.board.link.send({ type: "open_test_alarm" })) {
			this.unreachable(ev.action);
		}
	}
}
